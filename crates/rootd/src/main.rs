//! `skysworthlabs-rootd`: started by systemd on the first connection to its socket.
use serde::Deserialize;
use skysworthlabs_rootd::network::{Network, Programs};
use skysworthlabs_rootd::{gpu, peer_creds, power::Power, serve_client, tuning::Tuner, Controls};
use std::error::Error;
use std::fs;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const CONFIG: &str = "/etc/skysworthlabs/rootd.json";
/// Holds the saved originals; cleared by a reboot, which also resets the hardware.
const RUN: &str = "/run/skysworthlabs";
/// How often chosen settings are written again if something changed them.
const REASSERT: Duration = Duration::from_secs(10);
/// How soon a newly started app or a changed link is picked up.
const FOLLOW: Duration = Duration::from_secs(1);
const USAGE: &str = "usage: skysworthlabs-rootd [--restore] [--teardown] [--dry-run]";

#[derive(Deserialize)]
struct Config {
    allowed_uid: u32,
    #[serde(default)]
    allowed_gids: Vec<u32>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let (mut restore, mut teardown, mut dry_run) = (false, false, false);
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--restore" => restore = true,
            "--teardown" => teardown = true,
            "--dry-run" => dry_run = true,
            _ => return Err(USAGE.into()),
        }
    }
    // The network first, and both even if one fails.
    let network = if teardown { remove_network(dry_run) } else { Ok(()) };
    if restore {
        restore_laptop(dry_run)?;
    }
    network?;
    if restore || teardown {
        return Ok(());
    }
    if dry_run {
        return Err(USAGE.into());
    }
    serve()
}

/// Takes back the power limits, the fans and the GPU. Each is tried whatever happens to the others.
fn restore_laptop(dry_run: bool) -> Result<(), Box<dyn Error>> {
    let mut saved = power();
    let limits = if !saved.has_saved_limits() {
        Ok(())
    } else if dry_run {
        println!("would restore the power limits");
        Ok(())
    } else {
        saved.restore_limits().map(|_| println!("restored the power limits"))
    };
    let fans = saved.release_fans(dry_run).map(|actions| {
        for action in actions {
            println!("{}{action}", if dry_run { "would " } else { "" });
        }
    });
    if !dry_run {
        // Told but not counted as a failure: this runs before the service starts, and a graphics driver
        // that does not answer must not keep the other controls from working.
        if let Err(e) = tuner().reset_if_applied() {
            eprintln!("could not reset the GPU: {e}");
        }
    }
    let failed: Vec<String> =
        [limits.err().map(|e| format!("power limits: {e}")), fans.err().map(|e| format!("fans: {e}"))]
            .into_iter()
            .flatten()
            .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; ").into())
    }
}

fn remove_network(dry_run: bool) -> Result<(), Box<dyn Error>> {
    // Removing needs no user id: only listing apps does.
    let mut saved = network(0);
    if !saved.has_changes() {
        println!("no network changes to remove");
    } else if dry_run {
        println!("would remove the network rules");
    } else {
        saved.teardown()?;
        println!("removed the network rules");
    }
    Ok(())
}

fn network(uid: u32) -> Network {
    Network::new("/sys".into(), "/proc".into(), RUN.into(), uid, Box::new(Programs))
}

fn power() -> Power {
    Power::new("/sys".into(), RUN.into())
}

fn tuner() -> Tuner {
    Tuner::new(Path::new(RUN), Box::new(gpu::open))
}

fn serve() -> Result<(), Box<dyn Error>> {
    let text = fs::read_to_string(CONFIG).map_err(|e| format!("cannot read {CONFIG}: {e}"))?;
    let config: Config = serde_json::from_str(&text).map_err(|e| format!("bad {CONFIG}: {e}"))?;
    let listener = systemd_socket().ok_or("no socket from systemd; start skysworthlabs-rootd.socket")?;
    eprintln!("skysworthlabs-rootd ready");
    let controls =
        Arc::new(Controls::new(power()).with_network(network(config.allowed_uid)).with_gpu(tuner()));
    let followed = Arc::clone(&controls);
    thread::spawn(move || loop {
        thread::sleep(FOLLOW);
        if let Some(mut network) = followed.network() {
            network.tick();
        }
    });
    let kept = Arc::clone(&controls);
    thread::spawn(move || {
        let mut failing = false;
        loop {
            thread::sleep(REASSERT);
            let result = kept.power().reassert();
            // Said once per failure, not every ten seconds.
            if let (Err(e), false) = (&result, failing) {
                eprintln!("could not keep the chosen setting: {e}");
            }
            failing = result.is_err();
        }
    });
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                eprintln!("accept failed: {e}");
                continue;
            }
        };
        let controls = Arc::clone(&controls);
        let allowed_gids = config.allowed_gids.clone();
        thread::spawn(move || {
            let served = peer_creds(&stream).and_then(|(uid, gid)| {
                let allowed = if allowed_gids.contains(&gid) { uid } else { config.allowed_uid };
                serve_client(&stream, uid, allowed, &controls)
            });
            if let Err(e) = served {
                eprintln!("client error: {e}");
            }
        });
    }
    Ok(())
}

/// The listening socket systemd passes as file descriptor 3.
fn systemd_socket() -> Option<UnixListener> {
    let pid: u32 = std::env::var("LISTEN_PID").ok()?.parse().ok()?;
    let count: u32 = std::env::var("LISTEN_FDS").ok()?.parse().ok()?;
    if pid != std::process::id() || count < 1 {
        return None;
    }
    // SAFETY: systemd opened descriptor 3 for this process, and nothing else here owns it.
    Some(unsafe { UnixListener::from_raw_fd(3) })
}
