mod common;

use skysworthlabs_common::{Command, Effect, KeyboardLighting, ProfileSettings, Response, State};
use skysworthlabs_daemon::hub::{Hub, Setup};
use skysworthlabs_hidpp::fake::{FakeDevice, KeyboardLog};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn temp_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skysworthlabsd-test-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn service(dir: PathBuf) -> Hub<FakeDevice> {
    Hub::new(Setup { mouse: Box::new(|| Ok(Some(FakeDevice::new()))), ..common::setup(&dir) })
}

fn state(response: Response) -> State {
    match response {
        Response::Ok(state) => state,
        Response::Error(e) => panic!("{e}"),
        other => panic!("expected a state, got {other:?}"),
    }
}

const NEW: ProfileSettings = ProfileSettings {
    report_rate_ms: 2,
    dpi: [800, 1600, 3200, 0, 0],
    default_dpi_index: 1,
    shift_dpi_index: 0,
};

#[test]
fn reports_what_the_mouse_holds() {
    let s = state(service(temp_dir()).handle(Command::State));
    let m = s.mouse.unwrap();
    assert_eq!((m.dpi_min, m.dpi_max, m.dpi_step, m.current_dpi), (100, 25600, 50, 1600));
    assert_eq!((m.active_sector, m.onboard_mode, m.profiles.len()), (2, true, 5));
    assert_eq!(m.profiles[1].settings.dpi, [400, 800, 1600, 2400, 0]);
    assert!(m.profiles.iter().all(|p| p.valid));
    assert_eq!(m.profiles[1].buttons.len(), 11);
    assert_eq!(m.profiles[1].buttons[5], [0x90, 0x07, 0xFF, 0xFF]);
}

#[test]
fn reports_the_keyboard_when_one_is_connected() {
    let (with, _) = with_keyboard(temp_dir());
    let keyboard = state(with.handle(Command::State)).keyboard.unwrap();
    assert_eq!((keyboard.name.as_str(), keyboard.lighting), ("G512 RGB", KeyboardLighting::Default));
    assert_eq!(state(service(temp_dir()).handle(Command::State)).keyboard, None);
}

#[test]
fn backs_up_before_the_first_write_then_saves() {
    let dir = temp_dir();
    let service = service(dir.clone());
    let s = state(service.handle(Command::SaveProfile { sector: 2, settings: NEW }));
    assert_eq!(s.mouse.unwrap().profiles[1].settings, NEW);
    // the backup holds the original content
    let first = dir.join("skysworthlabs/backups/original-0A0B0C0D");
    let saved = std::fs::read(first.join("sector-0002.bin")).unwrap();
    assert_eq!(saved, FakeDevice::new().sector(2));
    assert!(first.join("manifest.json").exists());
    // a second save keeps that first backup
    state(service.handle(Command::SaveProfile { sector: 2, settings: NEW }));
    assert_eq!(std::fs::read(first.join("sector-0002.bin")).unwrap(), saved);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn writes_nothing_if_the_backup_cannot_be_made() {
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("skysworthlabs")).unwrap();
    std::fs::write(dir.join("skysworthlabs/backups"), "a file, not a directory").unwrap();
    let service = service(dir.clone());
    let reply = service.handle(Command::SaveProfile { sector: 2, settings: NEW });
    assert!(matches!(reply, Response::Error(_)));
    assert_eq!(service.devices().transport().unwrap().writes(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_listed_profiles_can_be_written_or_activated() {
    let service = service(temp_dir());
    for sector in [0, 9, 0x0101] {
        for command in [Command::SaveProfile { sector, settings: NEW }, Command::ActivateProfile { sector }] {
            assert!(matches!(service.handle(command), Response::Error(_)), "sector {sector}");
        }
    }
    assert_eq!(service.devices().transport().unwrap().writes(), 0);
}

#[test]
fn activates_a_profile() {
    let service = service(temp_dir());
    let s = state(service.handle(Command::ActivateProfile { sector: 4 }));
    assert_eq!(s.mouse.unwrap().active_sector, 4);
}

#[test]
fn a_missing_mouse_is_a_normal_state() {
    let service = Hub::new(common::setup(&temp_dir()));
    let current = state(service.handle(Command::State));
    assert_eq!((current.mouse, current.keyboard), (None, None));
    assert!(!current.laptop_name.is_empty());
    assert!(matches!(service.handle(Command::ActivateProfile { sector: 1 }), Response::Error(_)));
}

#[test]
fn reconnects_after_an_unplug() {
    let service = service(temp_dir());
    state(service.handle(Command::State));
    service.devices().transport_mut().unwrap().unplug();
    // the dead handle is dropped and a fresh one opened within the same request
    assert!(state(service.handle(Command::State)).mouse.is_some());
}

#[test]
fn rejects_bad_messages() {
    let service = service(temp_dir());
    for line in ["not json", r#"{"v":1,"cmd":"state"}"#, r#"{"v":2,"cmd":"format_disk"}"#] {
        assert!(matches!(service.handle_line(line), Response::Error(_)), "{line}");
    }
    assert!(matches!(service.handle_line(r#"{"v":2,"cmd":"state"}"#), Response::Ok(_)));
}

fn with_keyboard(dir: PathBuf) -> (Hub<FakeDevice>, Arc<Mutex<KeyboardLog>>) {
    let log: Arc<Mutex<KeyboardLog>> = Arc::default();
    let shared = Arc::clone(&log);
    let service = Hub::new(Setup {
        mouse: Box::new(|| Ok(Some(FakeDevice::new()))),
        keyboard: Box::new(move || Ok(Some(FakeDevice::keyboard_logging_to(Arc::clone(&shared))))),
        ..common::setup(&dir)
    });
    (service, log)
}

const RED: Effect = Effect::Static { color: [255, 0, 0] };

#[test]
fn saves_mouse_lighting_into_the_profile() {
    let dir = temp_dir();
    let service = service(dir.clone());
    let zones = [RED, Effect::Off];
    let s = state(service.handle(Command::SaveMouseLighting { sector: 2, zones }));
    assert_eq!(s.mouse.unwrap().profiles[1].lighting, zones.map(Some));
    assert!(dir.join("skysworthlabs/backups/original-0A0B0C0D/manifest.json").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn refuses_bad_mouse_lighting_without_writing() {
    let service = service(temp_dir());
    let zones = [Effect::Cycle { period_ms: 1, brightness: 100 }, Effect::Off];
    assert!(matches!(service.handle(Command::SaveMouseLighting { sector: 2, zones }), Response::Error(_)));
    assert_eq!(service.devices().transport().unwrap().writes(), 0);
}

#[test]
fn applies_and_remembers_keyboard_lighting() {
    let dir = temp_dir();
    let lighting = KeyboardLighting::Keys { keys: vec![(4, [1, 2, 3]), (5, [0, 0, 0])] };
    let (first, log) = with_keyboard(dir.clone());
    let s = state(first.handle(Command::SetKeyboardLighting { lighting: lighting.clone() }));
    assert_eq!(s.keyboard.unwrap().lighting, lighting);
    assert_eq!(log.lock().unwrap().keys[&4], [1, 2, 3]);

    // a restarted service puts it back on the keyboard
    let (second, log) = with_keyboard(dir.clone());
    assert!(second.devices().reapply_keyboard().unwrap());
    assert_eq!(log.lock().unwrap().commits, 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Right after it is plugged in, the system may not let this user open it yet.
#[test]
fn a_keyboard_that_is_not_ready_yet_is_tried_again() {
    let dir = temp_dir();
    let (first, _) = with_keyboard(dir.clone());
    let lighting = KeyboardLighting::Effect { effect: RED };
    state(first.handle(Command::SetKeyboardLighting { lighting }));

    let log: Arc<Mutex<KeyboardLog>> = Arc::default();
    let (shared, tries) = (Arc::clone(&log), Arc::new(AtomicU32::new(0)));
    let counted = Arc::clone(&tries);
    let keyboard = move || match counted.fetch_add(1, Ordering::Relaxed) {
        0 => Ok(None),
        1 => Err(std::io::ErrorKind::PermissionDenied.into()),
        _ => Ok(Some(FakeDevice::keyboard_logging_to(Arc::clone(&shared)))),
    };
    let hub = Hub::new(Setup { keyboard: Box::new(keyboard), ..common::setup(&dir) });
    hub.reapply_keyboard(&[Duration::from_millis(1); 5]);
    assert_eq!(tries.load(Ordering::Relaxed), 3, "it stops once it worked");
    assert_eq!(log.lock().unwrap().effects.len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn without_saved_lighting_nothing_waits_for_a_keyboard() {
    let hub = Hub::new(common::setup(&temp_dir()));
    let start = std::time::Instant::now();
    hub.reapply_keyboard(&[Duration::from_secs(60)]);
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn leaves_the_keyboard_alone_by_default() {
    let (service, log) = with_keyboard(temp_dir());
    assert!(!service.devices().reapply_keyboard().unwrap());
    assert!(log.lock().unwrap().effects.is_empty());
}

#[test]
fn does_not_remember_lighting_it_could_not_apply() {
    let dir = temp_dir();
    let service = service(dir.clone());
    let lighting = KeyboardLighting::Effect { effect: RED };
    assert!(matches!(service.handle(Command::SetKeyboardLighting { lighting }), Response::Error(_)));
    assert!(!dir.join("skysworthlabs/keyboard.json").exists());
}

#[test]
fn a_damaged_keyboard_file_is_ignored_not_fatal() {
    let dir = temp_dir();
    std::fs::create_dir_all(dir.join("skysworthlabs")).unwrap();
    std::fs::write(dir.join("skysworthlabs/keyboard.json"), "{nonsense").unwrap();
    let (service, _) = with_keyboard(dir.clone());
    let s = state(service.handle(Command::State));
    assert_eq!(s.keyboard.unwrap().lighting, KeyboardLighting::Default);
    let mut files = std::fs::read_dir(dir.join("skysworthlabs")).unwrap().flatten();
    let kept = files.find(|f| f.file_name().to_string_lossy().starts_with("keyboard.json.bad-"));
    assert_eq!(std::fs::read_to_string(kept.unwrap().path()).unwrap(), "{nonsense");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn lighting_messages_decode_from_json() {
    let line = r#"{"v":2,"cmd":"set_keyboard_lighting","lighting":{"mode":"keys","keys":[[4,[1,2,3]]]}}"#;
    let (service, log) = with_keyboard(temp_dir());
    assert!(matches!(service.handle_line(line), Response::Ok(_)));
    assert_eq!(log.lock().unwrap().keys[&4], [1, 2, 3]);
}

mod watcher {
    use skysworthlabs_daemon::Watcher;
    use std::time::Duration;

    const TICK: Duration = Duration::from_secs(2);

    #[test]
    fn fires_for_a_new_device_a_replug_and_a_wake_from_sleep() {
        let mut w = Watcher::default();
        assert!(w.due(Some(1), TICK, TICK), "first sight");
        w.done();
        assert!(!w.due(Some(1), TICK, TICK), "nothing changed");
        assert!(!w.due(None, TICK, TICK), "unplugged");
        assert!(w.due(Some(1), TICK, TICK), "plugged in again");
        w.done();
        assert!(w.due(Some(2), TICK, TICK), "replaced between ticks");
        w.done();
        assert!(w.due(Some(2), TICK, Duration::from_secs(600)), "woke from sleep");
    }

    #[test]
    fn keeps_trying_until_it_succeeds() {
        let mut w = Watcher::default();
        assert!(w.due(Some(1), TICK, TICK));
        assert!(w.due(Some(1), TICK, TICK));
        w.done();
        assert!(!w.due(Some(1), TICK, TICK));
    }
}

fn done(response: Response) {
    assert_eq!(response, Response::Done);
}

#[test]
fn previewing_keyboard_lighting_saves_nothing() {
    let dir = temp_dir();
    let (service, log) = with_keyboard(dir.clone());
    let lighting = KeyboardLighting::Effect { effect: RED };
    done(service.handle(Command::PreviewKeyboardLighting { lighting }));
    assert_eq!(log.lock().unwrap().effects.len(), 1);
    assert!(!dir.join("skysworthlabs/keyboard.json").exists());
}

#[test]
fn ending_a_preview_puts_the_saved_keyboard_lighting_back() {
    let dir = temp_dir();
    let (service, log) = with_keyboard(dir.clone());
    let saved = KeyboardLighting::Keys { keys: vec![(4, [1, 2, 3])] };
    state(service.handle(Command::SetKeyboardLighting { lighting: saved }));
    let trial = KeyboardLighting::Keys { keys: vec![(4, [9, 9, 9])] };
    done(service.handle(Command::PreviewKeyboardLighting { lighting: trial }));
    done(service.handle(Command::EndPreview));
    assert_eq!(log.lock().unwrap().keys[&4], [1, 2, 3]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn previewing_mouse_lighting_never_writes_its_memory() {
    let service = service(temp_dir());
    done(service.handle(Command::PreviewMouseLighting { zones: [RED, Effect::Off] }));
    let devices = service.devices();
    let mouse = devices.transport().unwrap();
    assert!(mouse.software_lights());
    assert_eq!(mouse.live_effects(), vec![(0, 1), (1, 0)]);
    assert_eq!(mouse.writes(), 0);
}

#[test]
fn ending_a_preview_returns_the_mouse_lights_to_its_profile() {
    let service = service(temp_dir());
    done(service.handle(Command::PreviewMouseLighting { zones: [RED, RED] }));
    done(service.handle(Command::EndPreview));
    let devices = service.devices();
    let mouse = devices.transport().unwrap();
    assert!(!mouse.software_lights());
    assert_eq!(mouse.activations(), vec![2]);
}

#[test]
fn ending_a_preview_that_never_started_leaves_the_mouse_alone() {
    let service = service(temp_dir());
    done(service.handle(Command::EndPreview));
    assert!(service.devices().transport().is_none_or(|m| m.activations().is_empty()));
}
