use skysworthlabs_common::root::RootResponse;
use skysworthlabs_common::MAX_MESSAGE;
use skysworthlabs_rootd::power::Power;
use skysworthlabs_rootd::{authorize, peer_uid, restore_fans, restore_fans_with, Controls};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

/// Controls that point nowhere: these tests never change anything.
fn controls() -> Controls {
    Controls::new(Power::new("/nonexistent".into(), "/nonexistent".into()))
}
fn handle_line(line: &str) -> RootResponse {
    skysworthlabs_rootd::handle_line(line, &controls())
}
fn serve_client(stream: &UnixStream, peer: u32, allowed: u32) -> std::io::Result<()> {
    skysworthlabs_rootd::serve_client(stream, peer, allowed, &controls())
}

#[test]
fn status_reports_version() {
    match handle_line("{\"v\":1,\"cmd\":\"status\"}\n") {
        RootResponse::Status(status) => {
            assert_eq!(status.protocol, 1);
            assert_eq!(status.version, env!("CARGO_PKG_VERSION"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn other_version_is_unsupported() {
    let reply = handle_line("{\"v\":2,\"cmd\":\"something_new\"}\n");
    assert_eq!(reply, RootResponse::Unsupported { protocol: 1 });
}

#[test]
fn unknown_command_is_an_error() {
    let reply = handle_line("{\"v\":1,\"cmd\":\"reboot\"}\n");
    assert!(matches!(reply, RootResponse::Error(_)), "{reply:?}");
}

/// Sends raw bytes to a served connection and returns the reply.
fn exchange(request: Vec<u8>, peer: u32, allowed: u32) -> RootResponse {
    let (mut client, server) = UnixStream::pair().unwrap();
    let served = thread::spawn(move || serve_client(&server, peer, allowed));
    client.write_all(&request).unwrap();
    let mut reply = Vec::new();
    let mut chunk = [0; 4096];
    while !reply.contains(&b'\n') {
        let n = client.read(&mut chunk).unwrap();
        assert!(n > 0, "closed without a reply");
        reply.extend_from_slice(&chunk[..n]);
    }
    served.join().unwrap().unwrap();
    serde_json::from_slice(&reply).unwrap()
}

#[test]
fn stranger_is_refused() {
    assert!(!authorize(1001, 1000));
    assert!(authorize(1000, 1000));
    assert!(authorize(0, 1000));
    let reply = exchange(b"{\"v\":1,\"cmd\":\"status\"}\n".to_vec(), 1001, 1000);
    assert_eq!(reply, RootResponse::Error("not allowed".into()));
}

#[test]
fn the_allowed_user_is_served() {
    let reply = exchange(b"{\"v\":1,\"cmd\":\"status\"}\n".to_vec(), 1000, 1000);
    assert!(matches!(reply, RootResponse::Status(_)), "{reply:?}");
}

#[test]
fn bad_input_gets_a_reply() {
    let not_utf8 = vec![0xff, 0xfe, b'\n'];
    let mut too_long = vec![b'x'; MAX_MESSAGE as usize + 100];
    too_long.push(b'\n');
    for request in [not_utf8, too_long] {
        let reply = exchange(request, 1000, 1000);
        assert!(matches!(reply, RootResponse::Error(_)), "{reply:?}");
    }
}

#[test]
fn malformed_requests_get_an_error_and_change_nothing() {
    for request in [
        &b"not json\n"[..],
        b"{}\n",
        b"{\"cmd\":\"status\"}\n",
        b"{\"v\":\"1\",\"cmd\":\"status\"}\n",
        b"{\"v\":1,\"cmd\":\"set_fan\",\"mode\":\"turbo\"}\n",
        b"{\"v\":1,\"cmd\":\"set_cool\",\"on\":\"yes\"}\n",
    ] {
        let reply = exchange(request.to_vec(), 1000, 1000);
        assert!(matches!(reply, RootResponse::Error(_)), "{request:?}: {reply:?}");
    }
}

#[test]
fn a_stranger_is_refused_whatever_they_send() {
    for request in
        [&b"garbage\n"[..], b"{\"v\":2,\"cmd\":\"x\"}\n", b"{\"v\":1,\"cmd\":\"set_cool\",\"on\":true}\n"]
    {
        let reply = exchange(request.to_vec(), 1001, 1000);
        assert_eq!(reply, RootResponse::Error("not allowed".into()), "{request:?}");
    }
}

#[test]
fn a_newer_client_is_told_so_over_the_socket() {
    let reply = exchange(b"{\"v\":99,\"cmd\":\"status\"}\n".to_vec(), 1000, 1000);
    assert_eq!(reply, RootResponse::Unsupported { protocol: 1 });
}

#[test]
fn peer_uid_is_the_caller() {
    let (client, _server) = UnixStream::pair().unwrap();
    // SAFETY: getuid cannot fail and touches no memory.
    assert_eq!(peer_uid(&client).unwrap(), unsafe { libc::getuid() });
}

/// A copy of the sysfs entries the fan restore uses.
fn fake_sys(patched: bool) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let sys = std::env::temp_dir().join(format!("skysworthlabs-sys-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&sys);
    for (dir, name) in [("hwmon0", "coretemp"), ("hwmon3", "hp")] {
        let dir = sys.join("class/hwmon").join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("name"), format!("{name}\n")).unwrap();
        fs::write(dir.join("pwm1_enable"), "0").unwrap();
    }
    fs::create_dir_all(sys.join("devices/platform/hp-wmi")).unwrap();
    if patched {
        fs::write(targets(&sys), "4000 3700").unwrap();
    }
    sys
}

fn targets(sys: &std::path::Path) -> PathBuf {
    sys.join("devices/platform/hp-wmi/victuslabs_fan_targets")
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn restore_writes_release_then_auto() {
    let sys = fake_sys(true);
    let actions = restore_fans(&sys, false).unwrap();
    assert_eq!(read(targets(&sys)), "0 0");
    assert_eq!(read(sys.join("class/hwmon/hwmon3/pwm1_enable")), "2");
    assert_eq!(read(sys.join("class/hwmon/hwmon0/pwm1_enable")), "0", "only the hp device");
    assert_eq!(actions.len(), 2);
    assert!(actions[0].contains("victuslabs_fan_targets"), "{actions:?}");
    assert!(actions[1].contains("pwm1_enable"), "{actions:?}");
}

#[test]
fn restore_works_without_the_patch() {
    let sys = fake_sys(false);
    let actions = restore_fans(&sys, false).unwrap();
    assert_eq!(actions.len(), 1);
    assert!(!targets(&sys).exists());
    assert_eq!(read(sys.join("class/hwmon/hwmon3/pwm1_enable")), "2");
}

#[test]
fn a_failed_release_still_sets_auto() {
    let sys = fake_sys(false);
    fs::create_dir(targets(&sys)).unwrap(); // writing to it fails
    assert!(restore_fans(&sys, false).is_err());
    assert_eq!(read(sys.join("class/hwmon/hwmon3/pwm1_enable")), "2");
}

#[test]
fn dry_run_writes_nothing() {
    let sys = fake_sys(true);
    let actions = restore_fans(&sys, true).unwrap();
    assert_eq!(actions.len(), 2);
    assert_eq!(read(targets(&sys)), "4000 3700");
    assert_eq!(read(sys.join("class/hwmon/hwmon3/pwm1_enable")), "0");
}

#[test]
fn restore_without_hp_driver_is_ok() {
    let sys = std::env::temp_dir().join(format!("skysworthlabs-nosys-{}", std::process::id()));
    assert!(restore_fans(&sys, false).unwrap().is_empty());
}

#[test]
fn a_driver_without_manual_control_is_not_a_failure() {
    // The patched driver answers ENODEV while manual fan control is off.
    let sys = fake_sys(true);
    let mut written = Vec::new();
    let actions = restore_fans_with(&sys, false, |path, value| {
        if path.ends_with("victuslabs_fan_targets") {
            return Err(std::io::Error::from_raw_os_error(libc::ENODEV));
        }
        written.push(value.to_string());
        Ok(())
    })
    .unwrap();
    assert_eq!(written, ["2"]);
    assert_eq!(actions.len(), 1, "only what really happened: {actions:?}");
}

#[test]
fn a_firmware_refusal_is_a_failure() {
    let sys = fake_sys(true);
    let result = restore_fans_with(&sys, false, |path, _| {
        if path.ends_with("victuslabs_fan_targets") {
            return Err(std::io::Error::from_raw_os_error(libc::EIO));
        }
        Ok(())
    });
    assert!(result.is_err());
}
