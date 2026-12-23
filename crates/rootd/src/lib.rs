//! The root service: a short list of reversible laptop controls, offered to one user.
pub mod apps;
pub mod gpu;
pub mod network;
pub mod power;
pub mod ruleset;
pub mod tuning;

use network::Network;
use power::Power;
use serde::Deserialize;
use skysworthlabs_common::root::{
    fan_switches, RootCommand, RootRequest, RootResponse, RootStatus, ROOT_PROTOCOL_VERSION,
};
use skysworthlabs_common::{read_message, write_message};
use std::fs;
use std::io::{self, Read};
use std::mem;
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;
use tuning::Tuner;

/// What requests act on. One lock each, so changes never interleave.
pub struct Controls {
    power: Mutex<Power>,
    network: Option<Mutex<Network>>,
    gpu: Option<Mutex<Tuner>>,
}

impl Controls {
    pub fn new(power: Power) -> Self {
        Self { power: Mutex::new(power), network: None, gpu: None }
    }

    pub fn with_network(mut self, network: Network) -> Self {
        self.network = Some(Mutex::new(network));
        self
    }

    pub fn with_gpu(mut self, gpu: Tuner) -> Self {
        self.gpu = Some(Mutex::new(gpu));
        self
    }

    fn tune(&self, change: impl FnOnce(&Tuner) -> Result<(), String>) -> RootResponse {
        let Some(gpu) = &self.gpu else { return RootResponse::Error(NO_GPU.into()) };
        match change(&gpu.lock().unwrap_or_else(PoisonError::into_inner)) {
            Ok(()) => RootResponse::Done,
            Err(e) => RootResponse::Error(e),
        }
    }

    pub fn network(&self) -> Option<MutexGuard<'_, Network>> {
        self.network.as_ref().map(|n| n.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn power(&self) -> MutexGuard<'_, Power> {
        // A panic elsewhere must not stop the restore that follows it.
        self.power.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

const NO_NETWORK: &str = "network control is not set up";
const NO_GPU: &str = "GPU tuning is not set up";

fn done(result: io::Result<()>) -> RootResponse {
    match result {
        Ok(()) => RootResponse::Done,
        Err(e) => RootResponse::Error(e.to_string()),
    }
}

/// Decodes one request line and handles it.
pub fn handle_line(line: &str, controls: &Controls) -> RootResponse {
    // The version is read first, so a newer client learns that it is newer.
    #[derive(Deserialize)]
    struct Version {
        v: u32,
    }
    match serde_json::from_str::<Version>(line) {
        Ok(Version { v }) if v != ROOT_PROTOCOL_VERSION => {
            return RootResponse::Unsupported { protocol: ROOT_PROTOCOL_VERSION };
        }
        Ok(_) => {}
        Err(e) => return RootResponse::Error(format!("bad request: {e}")),
    }
    match serde_json::from_str::<RootRequest>(line) {
        Ok(request) => match request.command {
            RootCommand::Status => RootResponse::Status(RootStatus {
                version: env!("CARGO_PKG_VERSION").into(),
                protocol: ROOT_PROTOCOL_VERSION,
                cool: Some(controls.power().is_cool()),
            }),
            RootCommand::SetFan { mode } => done(controls.power().set_fan(mode)),
            RootCommand::SetCool { on } => done(controls.power().set_cool(on)),
            RootCommand::Network => match controls.network() {
                Some(mut network) => RootResponse::Network(network.status()),
                None => RootResponse::Error(NO_NETWORK.into()),
            },
            RootCommand::SetNetwork { config } => match controls.network() {
                Some(mut network) => match network.set(config) {
                    Ok(()) => RootResponse::Done,
                    Err(e) => RootResponse::Error(e),
                },
                None => RootResponse::Error(NO_NETWORK.into()),
            },
            RootCommand::SetGpuOverclock(tuning) => controls.tune(|gpu| gpu.apply(&tuning)),
            RootCommand::ResetGpuOverclock => controls.tune(Tuner::reset),
        },
        Err(e) => RootResponse::Error(format!("bad request: {e}")),
    }
}

/// Only the installing user, and root itself, may ask for anything.
pub fn authorize(peer: u32, allowed: u32) -> bool {
    peer == allowed || peer == 0
}

/// The user and group id of the process at the other end, as the kernel recorded them.
pub fn peer_creds(stream: &UnixStream) -> io::Result<(u32, u32)> {
    let mut credentials = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut length = mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: the pointers refer to a live `ucred` and its exact size.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut length,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((credentials.uid, credentials.gid))
}

/// The user id of the process at the other end, as the kernel recorded it.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    peer_creds(stream).map(|(uid, _)| uid)
}

/// How many connections are answered at a time; any more are closed. Strangers have places of
/// their own, so that they cannot take the person's.
const PLACES: usize = 16;
const PLACES_FOR_STRANGERS: usize = 4;

/// Answers connections for good. Members of `allowed_gids` count as the allowed user.
pub fn serve(listener: &UnixListener, allowed_uid: u32, allowed_gids: &[u32], controls: &Arc<Controls>) {
    // Each served connection holds a clone.
    let (known, strangers) = (Arc::new(()), Arc::new(()));
    for stream in listener.incoming() {
        let (stream, uid, gid) = match stream.and_then(|s| peer_creds(&s).map(|(uid, gid)| (s, uid, gid))) {
            Ok(caller) => caller,
            Err(e) => {
                eprintln!("accept failed: {e}");
                // Most likely out of file handles, which takes a moment to pass.
                thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        let allowed = if allowed_gids.contains(&gid) { uid } else { allowed_uid };
        let (places, most) = match authorize(uid, allowed) {
            true => (&known, PLACES),
            false => (&strangers, PLACES_FOR_STRANGERS),
        };
        if Arc::strong_count(places) > most {
            continue;
        }
        let (place, controls) = (Arc::clone(places), Arc::clone(controls));
        let started = thread::Builder::new().spawn(move || {
            let _place = place;
            if let Err(e) = serve_client(&stream, uid, allowed, &controls) {
                eprintln!("client error: {e}");
            }
        });
        if let Err(e) = started {
            eprintln!("cannot answer: {e}");
        }
    }
}

/// Answers the one request on a connection.
pub fn serve_client(stream: &UnixStream, peer: u32, allowed: u32, controls: &Controls) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    if !authorize(peer, allowed) {
        // One small read, because a caller who is still sending would miss the refusal.
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        let _ = (&*stream).read(&mut [0; 4096]);
        return write_message(stream, &RootResponse::Error("not allowed".into()));
    }
    let response = match read_message(stream) {
        Ok(None) => return Ok(()),
        Ok(Some(line)) => handle_line(&line, controls),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => RootResponse::Error(format!("bad request: {e}")),
        Err(e) => return Err(e),
    };
    write_message(stream, &response)
}

/// Hands the fans back to the firmware. Returns what was (or would be) written.
/// Every write is attempted even if an earlier one fails.
pub fn restore_fans(sys: &Path, dry_run: bool) -> io::Result<Vec<String>> {
    restore_fans_with(sys, dry_run, |path, value| fs::write(path, value))
}

/// [`restore_fans`] with the writing supplied by the caller.
pub fn restore_fans_with(
    sys: &Path,
    dry_run: bool,
    mut write: impl FnMut(&Path, &str) -> io::Result<()>,
) -> io::Result<Vec<String>> {
    let mut writes = Vec::new();
    // Present only with the patched driver: releases a manual fan speed.
    let targets = sys.join("devices/platform/hp-wmi/victuslabs_fan_targets");
    if targets.exists() {
        writes.push((targets, "0 0"));
    }
    writes.extend(fan_switches(sys).into_iter().map(|(path, chip)| (path, chip.auto)));
    let mut actions = Vec::new();
    let mut failure = None;
    for (path, value) in writes {
        if !dry_run {
            match write(&path, value) {
                Ok(()) => {}
                // Manual control is off, so no manual speed can be set either.
                Err(e) if e.raw_os_error() == Some(libc::ENODEV) && value == "0 0" => continue,
                Err(e) => {
                    failure.get_or_insert(io::Error::new(e.kind(), format!("{}: {e}", path.display())));
                }
            }
        }
        actions.push(format!("write {value} to {}", path.display()));
    }
    match failure {
        Some(e) => Err(e),
        None => Ok(actions),
    }
}
