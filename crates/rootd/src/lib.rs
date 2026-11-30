//! The root service: a short list of reversible laptop controls, offered to one user.
pub mod apps;
pub mod gpu;
pub mod network;
pub mod power;
pub mod ruleset;

use network::Network;
use power::Power;
use serde::Deserialize;
use skysworthlabs_common::root::{RootCommand, RootRequest, RootResponse, RootStatus, ROOT_PROTOCOL_VERSION};
use skysworthlabs_common::{read_message, write_message};
use std::fs;
use std::io;
use std::mem;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// What requests act on. One lock each, so changes never interleave.
pub struct Controls {
    power: Mutex<Power>,
    network: Option<Mutex<Network>>,
}

impl Controls {
    pub fn new(power: Power) -> Self {
        Self { power: Mutex::new(power), network: None }
    }

    pub fn with_network(mut self, network: Network) -> Self {
        self.network = Some(Mutex::new(network));
        self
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
            RootCommand::SetGpuOverclock(tuning) => {
                match gpu::apply_tracked(&tuning, Path::new("/run/skysworthlabs")) {
                    Ok(()) => RootResponse::Done,
                    Err(e) => RootResponse::Error(e),
                }
            }
            RootCommand::ResetGpuOverclock => {
                let res = gpu::reset();
                if res.is_ok() {
                    let _ = fs::remove_file("/run/skysworthlabs/gpu.json");
                }
                match res {
                    Ok(()) => RootResponse::Done,
                    Err(e) => RootResponse::Error(e),
                }
            }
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

/// Answers the one request on a connection.
pub fn serve_client(stream: &UnixStream, peer: u32, allowed: u32, controls: &Controls) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    // Read even from strangers, so that they receive the refusal.
    let response = match read_message(stream) {
        Ok(None) => return Ok(()),
        _ if !authorize(peer, allowed) => RootResponse::Error("not allowed".into()),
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
    if let Ok(entries) = fs::read_dir(sys.join("class/hwmon")) {
        for entry in entries.flatten() {
            let name = fs::read_to_string(entry.path().join("name")).unwrap_or_default();
            if power::FAN_CHIPS.contains(&name.trim()) {
                let path = entry.path().join("pwm1_enable");
                if path.exists() {
                    writes.push((path, "2"));
                }
            }
        }
    }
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
