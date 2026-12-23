//! The user service reaching the root service, against a stand-in that answers once.
use skysworthlabs_common::root::RootStatus;
use skysworthlabs_common::{Command, Response};
use skysworthlabs_daemon::{handle_line, root_client, Service};
use skysworthlabs_hidpp::fake::FakeDevice;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::{self, JoinHandle};

const NOT_INSTALLED: &str = "Root service not installed. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
const OUTDATED: &str = "Root service is outdated. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
const NO_ACCESS: &str = "No access to the root service. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";
const NO_ANSWER: &str = "The root service did not answer. Check: systemctl status skysworthlabs-rootd";

fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skysworthlabs-root-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Answers one request with `reply`; returns the socket and the request it got.
fn answering(reply: &'static str) -> (PathBuf, JoinHandle<String>) {
    let socket = temp_dir().join("rootd.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let served = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(&stream).read_line(&mut request).unwrap();
        (&stream).write_all(reply.as_bytes()).unwrap();
        request
    });
    (socket, served)
}

fn service(root: PathBuf) -> Service<FakeDevice> {
    Service::new(temp_dir(), Box::new(|| Ok(Some(FakeDevice::new())))).with_root(root)
}

#[test]
fn reports_a_running_root_service() {
    let (socket, served) = answering("{\"status\":{\"version\":\"9.9.9\",\"protocol\":1}}\n");
    let reply = service(socket).handle(Command::RootStatus);
    assert_eq!(reply, Response::Root(RootStatus { version: "9.9.9".into(), protocol: 1, cool: None }));
    assert_eq!(served.join().unwrap(), "{\"v\":1,\"cmd\":\"status\"}\n");
}

#[test]
fn a_missing_socket_means_not_installed() {
    let reply = service(temp_dir().join("absent.sock")).handle(Command::RootStatus);
    assert_eq!(reply, Response::Unavailable { reason: NOT_INSTALLED.into() });
}

#[test]
fn a_dead_socket_means_not_installed() {
    let socket = temp_dir().join("dead.sock");
    drop(UnixListener::bind(&socket).unwrap());
    assert_eq!(root_client::status(&socket), Err(NOT_INSTALLED.into()));
}

#[test]
fn no_socket_configured_means_not_installed() {
    let mut service = Service::new(temp_dir(), Box::new(|| Ok(Some(FakeDevice::new()))));
    assert_eq!(service.handle(Command::RootStatus), Response::Unavailable { reason: NOT_INSTALLED.into() });
}

#[test]
fn another_version_or_nonsense_means_outdated() {
    for reply in ["{\"unsupported\":{\"protocol\":2}}\n", "nonsense\n", "{\"error\":\"bad request: x\"}\n"] {
        let (socket, served) = answering(reply);
        assert_eq!(root_client::status(&socket), Err(OUTDATED.into()), "{reply}");
        served.join().unwrap();
    }
}

#[test]
fn a_refusal_means_no_access() {
    let (socket, served) = answering("{\"error\":\"not allowed\"}\n");
    assert_eq!(root_client::status(&socket), Err(NO_ACCESS.into()));
    served.join().unwrap();
}

#[test]
fn a_closed_socket_permission_means_no_access() {
    // Root ignores file permissions, so there is nothing to observe as root.
    let socket = temp_dir().join("closed.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o000)).unwrap();
    if std::os::unix::net::UnixStream::connect(&socket).is_ok() {
        return;
    }
    assert_eq!(root_client::status(&socket), Err(NO_ACCESS.into()));
}

#[test]
fn closing_without_a_reply_means_no_answer() {
    let (socket, served) = answering("");
    assert_eq!(root_client::status(&socket), Err(NO_ANSWER.into()));
    served.join().unwrap();
}

#[test]
fn devices_work_without_a_root_service() {
    let mut service = service(temp_dir().join("absent.sock"));
    match handle_line(&mut service, r#"{"v":2,"cmd":"state"}"#) {
        Response::Ok(state) => assert!(state.mouse.is_some()),
        other => panic!("{other:?}"),
    }
}
