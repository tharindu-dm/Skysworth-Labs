//! Every command, through the same door the daemon's socket uses.
mod common;

use common::{setup, Absent};
use skysworthlabs_common::root::{AppRule, FanMode, Link};
use skysworthlabs_common::{
    AmbientMode, BackupSchedule, Command, Effect, GpuTuning, HeadsetView, KeyboardLighting, PerfMode,
    ProfileSettings, Request, Response, StorageView, PROTOCOL_VERSION,
};
use skysworthlabs_daemon::headset::Headsets;
use skysworthlabs_daemon::hub::{Hub, Setup};
use skysworthlabs_daemon::performance::Profiles;
use skysworthlabs_hidpp::fake::{FakeDevice, KeyboardLog};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sl-hub-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// A root service that agrees to everything.
fn agreeing_root(dir: &Path) -> PathBuf {
    let socket = dir.join("rootd.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut request = String::new();
            BufReader::new(&stream).read_line(&mut request).unwrap();
            let reply = match request {
                r if r.contains("\"cmd\":\"status\"") => "{\"status\":{\"version\":\"1\",\"protocol\":1}}\n",
                _ => "\"done\"\n",
            };
            (&stream).write_all(reply.as_bytes()).unwrap();
        }
    });
    socket
}

#[derive(Clone, Default)]
struct Headset(Arc<Mutex<Vec<String>>>);

impl Headset {
    fn did(&self, what: String) -> Result<HeadsetView, String> {
        self.0.lock().unwrap().push(what);
        Ok(HeadsetView::default())
    }
}

impl Headsets for Headset {
    fn read(&self) -> HeadsetView {
        HeadsetView::default()
    }
    fn set_ambient(&self, mode: AmbientMode) -> Result<HeadsetView, String> {
        self.did(format!("{mode:?}"))
    }
    fn set_volume(&self, pct: u8) -> Result<HeadsetView, String> {
        self.did(format!("{pct}%"))
    }
    fn set_mute(&self, muted: bool) -> Result<HeadsetView, String> {
        self.did(format!("muted {muted}"))
    }
}

struct Balanced;

impl Profiles for Balanced {
    fn get(&mut self) -> Result<String, String> {
        Ok("balanced".into())
    }
    fn set(&mut self, _name: &str) -> Result<(), String> {
        Ok(())
    }
}

/// The kind of answer each command gets when all is well. A new command does not compile here
/// until it is listed; give it an example in the test below too.
fn expected(command: &Command) -> &'static str {
    match command {
        Command::State
        | Command::SaveProfile { .. }
        | Command::ActivateProfile { .. }
        | Command::SaveMouseLighting { .. }
        | Command::SetKeyboardLighting { .. } => "ok",
        Command::PreviewKeyboardLighting { .. }
        | Command::PreviewMouseLighting { .. }
        | Command::EndPreview => "done",
        Command::RootStatus => "root",
        Command::Performance | Command::SetMode { .. } | Command::SetFan { .. } => "performance",
        Command::Network
        | Command::SetCenter { .. }
        | Command::SetOtherApps { .. }
        | Command::SetAppRule { .. } => "network",
        Command::Vitals => "vitals",
        Command::Gear => "gear",
        Command::Headset
        | Command::SetHeadsetAmbient { .. }
        | Command::SetHeadsetVolume { .. }
        | Command::SetHeadsetMute { .. } => "headset",
        Command::Overclock | Command::SetGpuOverclock(_) | Command::ResetGpuOverclock => "overclock",
        Command::Settings | Command::SetNotifications { .. } => "settings",
        Command::Storage
        | Command::AddMirrorJob { .. }
        | Command::RemoveMirrorJob { .. }
        | Command::RunMirrorJob { .. }
        | Command::AddBackupJob { .. }
        | Command::RemoveBackupJob { .. }
        | Command::RunBackupJob { .. }
        | Command::RestoreBackup { .. } => "storage",
        // Real drives are never touched here, so these two are only seen to be refused.
        Command::MountPartition { .. } | Command::EjectDrive { .. } => "error",
    }
}

fn kind(response: &Response) -> &'static str {
    match response {
        Response::Ok(_) => "ok",
        Response::Done => "done",
        Response::Root(_) => "root",
        Response::Performance(_) => "performance",
        Response::Network(_) => "network",
        Response::Vitals(_) => "vitals",
        Response::Gear(_) => "gear",
        Response::Headset(_) => "headset",
        Response::Overclock(_) => "overclock",
        Response::Settings(_) => "settings",
        Response::Storage(_) => "storage",
        Response::Unavailable { .. } => "unavailable",
        Response::Error(_) => "error",
    }
}

/// Sends `command` as the app does: as a line of JSON.
fn ask(hub: &Hub<FakeDevice>, command: Command) -> Response {
    let wanted = expected(&command);
    let line = serde_json::to_string(&Request { v: PROTOCOL_VERSION, command }).unwrap();
    let response = hub.handle_line(&line);
    assert_eq!(kind(&response), wanted, "{line} gave {response:?}");
    response
}

fn storage(hub: &Hub<FakeDevice>, command: Command) -> StorageView {
    match ask(hub, command) {
        Response::Storage(view) => view,
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_device_and_system_command_reaches_its_part() {
    let dir = temp_dir();
    let keyboard: Arc<Mutex<KeyboardLog>> = Arc::default();
    let log = Arc::clone(&keyboard);
    let headset = Headset::default();
    let hub = Hub::new(Setup {
        root: agreeing_root(&dir),
        mouse: Box::new(|| Ok(Some(FakeDevice::new()))),
        keyboard: Box::new(move || Ok(Some(FakeDevice::keyboard_logging_to(Arc::clone(&log))))),
        headsets: Box::new(headset.clone()),
        profiles: Box::new(Balanced),
        ..setup(&dir)
    });
    let red = Effect::Static { color: [255, 0, 0] };
    let lighting = KeyboardLighting::Effect { effect: red };
    let settings = ProfileSettings {
        report_rate_ms: 2,
        dpi: [800, 1600, 3200, 0, 0],
        default_dpi_index: 1,
        shift_dpi_index: 0,
    };
    for command in [
        Command::State,
        Command::SaveProfile { sector: 2, settings },
        Command::ActivateProfile { sector: 4 },
        Command::SaveMouseLighting { sector: 2, zones: [red, Effect::Off] },
        Command::SetKeyboardLighting { lighting: lighting.clone() },
        Command::PreviewKeyboardLighting { lighting },
        Command::PreviewMouseLighting { zones: [red, Effect::Off] },
        Command::EndPreview,
        Command::RootStatus,
        Command::Performance,
        Command::SetMode { mode: PerfMode::Balanced },
        Command::SetFan { mode: FanMode::Auto },
        Command::Vitals,
        Command::Gear,
        Command::Headset,
        Command::SetHeadsetAmbient { mode: AmbientMode::Transparency },
        Command::SetHeadsetVolume { pct: 40 },
        Command::SetHeadsetMute { muted: true },
        Command::Overclock,
        Command::SetGpuOverclock(GpuTuning::default()),
        Command::ResetGpuOverclock,
        Command::Settings,
        Command::SetNotifications { enabled: false },
        Command::Network,
        Command::SetCenter { enabled: true },
        Command::SetOtherApps { link: Link::Wifi },
        Command::SetAppRule { id: "zen".into(), rule: AppRule { link: Link::Auto, blocked: true } },
    ] {
        ask(&hub, command);
    }
    assert_eq!(*headset.0.lock().unwrap(), ["Transparency", "40%", "muted true"]);
    assert!(!keyboard.lock().unwrap().effects.is_empty());
    for file in ["keyboard.json", "network.json", "settings.json"] {
        assert!(dir.join("skysworthlabs").join(file).exists(), "{file} is saved");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn storage_jobs_run_and_restore() {
    let dir = temp_dir();
    let hub = Hub::new(setup(&dir));
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    fs::create_dir_all(path("source")).unwrap();
    fs::write(dir.join("source/save.dat"), "level 3").unwrap();

    ask(&hub, Command::Storage);
    let view = storage(
        &hub,
        Command::AddMirrorJob {
            name: "games".into(),
            source: path("source"),
            target: path("mirror"),
            delete_extra: false,
            auto_sync: false,
            interval_mins: 60,
        },
    );
    let id = view.mirrors[0].id.clone();
    ask(&hub, Command::RunMirrorJob { id: id.clone(), accept: None });
    assert_eq!(fs::read_to_string(dir.join("mirror/save.dat")).unwrap(), "level 3");
    assert!(storage(&hub, Command::RemoveMirrorJob { id }).mirrors.is_empty());

    let (source, target) = (path("source"), path("backups"));
    let schedule = BackupSchedule::Manual;
    let add = Command::AddBackupJob { name: "saves".into(), source, target, schedule, keep: Some(5) };
    let id = storage(&hub, add).backups[0].id.clone();
    let view = storage(&hub, Command::RunBackupJob { id: id.clone() });
    let snapshot_id = view.backups[0].snapshots[0].id.clone();
    let destination = Some(path("restored"));
    ask(&hub, Command::RestoreBackup { job_id: id.clone(), snapshot_id, destination, overwrite: false });
    assert_eq!(fs::read_to_string(dir.join("restored/save.dat")).unwrap(), "level 3");
    assert!(storage(&hub, Command::RemoveBackupJob { id }).backups.is_empty());

    ask(&hub, Command::MountPartition { dev_path: "/etc/passwd".into() });
    ask(&hub, Command::EjectDrive { name: "sdz".into() });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_part_that_is_busy_holds_up_no_other() {
    struct Slow(mpsc::Sender<()>, Mutex<mpsc::Receiver<()>>);
    impl Profiles for Slow {
        fn get(&mut self) -> Result<String, String> {
            self.0.send(()).unwrap();
            self.1.lock().unwrap().recv_timeout(Duration::from_secs(20)).expect("held up the others");
            Err("slow".into())
        }
        fn set(&mut self, _name: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let dir = temp_dir();
    let (started, is_started) = mpsc::channel();
    let (finish, finished) = mpsc::channel();
    let hub =
        Arc::new(Hub::new(Setup { profiles: Box::new(Slow(started, Mutex::new(finished))), ..setup(&dir) }));
    let busy = Arc::clone(&hub);
    let slow = thread::spawn(move || ask(&busy, Command::Performance));
    is_started.recv_timeout(Duration::from_secs(20)).unwrap();
    for command in [Command::State, Command::Storage, Command::Headset] {
        ask(&hub, command);
    }
    assert!(!slow.is_finished());
    finish.send(()).unwrap();
    slow.join().unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_part_works_again_after_a_panic() {
    struct Once(AtomicBool);
    impl Profiles for Once {
        fn get(&mut self) -> Result<String, String> {
            assert!(self.0.swap(true, Ordering::Relaxed), "the first request fails badly");
            Ok("balanced".into())
        }
        fn set(&mut self, name: &str) -> Result<(), String> {
            Absent.set(name)
        }
    }
    let dir = temp_dir();
    let profiles = Box::new(Once(AtomicBool::new(false)));
    let hub = Arc::new(Hub::new(Setup { profiles, ..setup(&dir) }));
    let first = Arc::clone(&hub);
    assert!(thread::spawn(move || ask(&first, Command::Performance)).join().is_err());
    ask(&hub, Command::Performance);
    fs::remove_dir_all(dir).unwrap();
}
