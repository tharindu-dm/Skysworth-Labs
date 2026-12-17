//! Asking the root service, with answers a person can act on.
use skysworthlabs_common::root::{call_root, RootCommand, RootResponse, RootStatus};
use std::io::ErrorKind;
use std::path::Path;

pub const NOT_INSTALLED: &str = "Root service not installed. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
pub const OUTDATED: &str = "Root service is outdated. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
pub const NO_ACCESS: &str = "No access to the root service. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
pub const NO_ANSWER: &str = "The root service did not answer. Check: systemctl status skysworthlabs-rootd";

/// The running root service's version, or why it cannot be used.
pub fn status(socket: &Path) -> Result<RootStatus, String> {
    match ask(socket, RootCommand::Status)? {
        RootResponse::Status(status) => Ok(status),
        _ => Err(OUTDATED.into()),
    }
}

/// Asks for a change.
pub fn send(socket: &Path, command: RootCommand) -> Result<(), String> {
    match ask(socket, command)? {
        RootResponse::Done => Ok(()),
        _ => Err(OUTDATED.into()),
    }
}

/// One request; every refusal and failure comes back as words.
pub fn ask(socket: &Path, command: RootCommand) -> Result<RootResponse, String> {
    match call_root(socket, command) {
        Ok(RootResponse::Unsupported { .. }) => Err(OUTDATED.into()),
        Ok(RootResponse::Error(e)) if e == "not allowed" => Err(NO_ACCESS.into()),
        // A command it cannot read comes from a newer user service.
        Ok(RootResponse::Error(e)) if e.starts_with("bad request") => Err(OUTDATED.into()),
        Ok(RootResponse::Error(e)) => Err(format!("The root service reported: {e}")),
        Ok(reply) => Ok(reply),
        Err(e) => Err(match e.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => NOT_INSTALLED.into(),
            ErrorKind::PermissionDenied => NO_ACCESS.into(),
            ErrorKind::InvalidData => OUTDATED.into(),
            ErrorKind::UnexpectedEof
            | ErrorKind::ConnectionReset
            | ErrorKind::BrokenPipe
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut => NO_ANSWER.into(),
            _ => format!("Could not reach the root service: {e}"),
        }),
    }
}
