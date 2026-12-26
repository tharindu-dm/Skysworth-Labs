//! Laptop readings and mode changes, against a pretend /sys, profile tool and root service.
use skysworthlabs_common::root::FanMode;
use skysworthlabs_common::{Command, PerfMode, Performance, Response};
use skysworthlabs_daemon::performance::{Laptop, Profiles};
use skysworthlabs_daemon::Service;
use skysworthlabs_hidpp::fake::FakeDevice;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const NOT_INSTALLED: &str = "Root service not installed. Run sudo skysworthlabs-root-setup (package install) or sudo ./install-root (source checkout).";

/// Everything the service did, in order.
type Log = Arc<Mutex<Vec<String>>>;

struct FakeProfiles {
    current: Arc<Mutex<String>>,
    log: Log,
}

impl Profiles for FakeProfiles {
    fn get(&mut self) -> Result<String, String> {
        Ok(self.current.lock().unwrap().clone())
    }
    fn set(&mut self, name: &str) -> Result<(), String> {
        self.log.lock().unwrap().push(format!("profile {name}"));
        *self.current.lock().unwrap() = name.into();
        Ok(())
    }
}

struct Machine {
    dir: PathBuf,
    profile: Arc<Mutex<String>>,
    log: Log,
}

impl Machine {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sl-perf-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { dir, profile: Arc::new(Mutex::new("balanced".into())), log: Log::default() }
    }

    fn put(&self, path: &str, value: &str) {
        let path = self.dir.join("sys").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, value).unwrap();
    }

    fn sensors(&self, limit_uw: &str) {
        self.put("class/hwmon/hwmon4/name", "hp\n");
        self.put("class/hwmon/hwmon4/fan1_input", "3199\n");
        self.put("class/hwmon/hwmon4/fan2_input", "2722\n");
        self.put("class/hwmon/hwmon4/pwm1_enable", "2\n");
        self.put("class/hwmon/hwmon5/name", "coretemp\n");
        self.put("class/hwmon/hwmon5/temp1_input", "71000\n");
        self.put("class/powercap/intel-rapl:0/constraint_0_power_limit_uw", limit_uw);
    }

    /// A root service answering every request with `reply`.
    fn root(&self, reply: &'static str) -> PathBuf {
        self.root_with_status("{\"status\":{\"version\":\"1\",\"protocol\":1}}\n", reply)
    }

    fn root_with_status(&self, status: &'static str, reply: &'static str) -> PathBuf {
        let socket = self.dir.join("rootd.sock");
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let log = Arc::clone(&self.log);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let reply = if request.contains("\"status\"") {
                    status
                } else {
                    log.lock().unwrap().push(request.trim().to_string());
                    reply
                };
                (&stream).write_all(reply.as_bytes()).unwrap();
            }
        });
        socket
    }

    fn service(&self, root: PathBuf) -> Service<FakeDevice> {
        let profiles = FakeProfiles { current: Arc::clone(&self.profile), log: Arc::clone(&self.log) };
        let laptop =
            Laptop::new(self.dir.join("sys"), self.dir.join("performance.json"), root, Box::new(profiles));
        Service::new(self.dir.join("backups"), Box::new(|| Ok(None))).with_laptop(laptop)
    }

    fn did(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.lock().unwrap())
    }
}

fn read(service: &mut Service<FakeDevice>) -> Performance {
    match service.handle(Command::Performance) {
        Response::Performance(p) => p,
        other => panic!("{other:?}"),
    }
}

const COOL_ON: &str = "{\"v\":1,\"cmd\":\"set_cool\",\"on\":true}";
const COOL_OFF: &str = "{\"v\":1,\"cmd\":\"set_cool\",\"on\":false}";

#[test]
fn readings_come_from_the_machine() {
    let machine = Machine::new();
    machine.sensors("45000000\n");
    let mut service = machine.service(machine.root("\"done\"\n"));
    assert_eq!(
        read(&mut service),
        Performance {
            cpu_c: Some(71),
            fans_rpm: vec![3199, 2722],
            fan: Some(FanMode::Auto),
            fan_control: true,
            fan_max: true,
            mode: Some(PerfMode::Balanced),
            power_profile: Some("balanced".into()),
            limit_w: Some(45),
            cool_blocked: None,
            root: None,
        }
    );
}

#[test]
fn absent_sensors_and_root_are_reported_not_invented() {
    let machine = Machine::new();
    let mut service = machine.service(machine.dir.join("absent.sock"));
    let seen = read(&mut service);
    assert_eq!((seen.cpu_c, seen.fan, seen.limit_w), (None, None, None));
    assert!(seen.fans_rpm.is_empty());
    assert_eq!(seen.root.as_deref(), Some(NOT_INSTALLED));
}

#[test]
fn fan_controls_match_what_the_driver_can_do() {
    // Name, value of pwm1_enable, then what is offered and shown.
    for (chip, value, control, max, fan) in [
        ("hp", "0", true, true, Some(FanMode::Max)),
        ("asus", "2", true, true, Some(FanMode::Auto)),
        ("dell_smm", "2", true, false, Some(FanMode::Auto)),
        // Desktop boards: speeds only. Their "0" and "2" mean something else.
        ("nct6798", "0", false, false, None),
        ("it8689", "2", false, false, None),
        ("asusec", "2", false, false, None),
        ("legion_hwmon", "2", false, false, None),
    ] {
        let machine = Machine::new();
        machine.sensors("45000000");
        machine.put("class/hwmon/hwmon4/name", chip);
        machine.put("class/hwmon/hwmon4/pwm1_enable", value);
        let seen = read(&mut machine.service(machine.root("\"done\"\n")));
        assert_eq!(seen.fans_rpm, [3199, 2722], "{chip}");
        assert_eq!((seen.fan_control, seen.fan_max, seen.fan), (control, max, fan), "{chip}");
    }
    // Some HP models show speeds without the switch.
    let machine = Machine::new();
    machine.sensors("45000000");
    fs::remove_file(machine.dir.join("sys/class/hwmon/hwmon4/pwm1_enable")).unwrap();
    let seen = read(&mut machine.service(machine.root("\"done\"\n")));
    assert_eq!((seen.fans_rpm.len(), seen.fan_control, seen.fan_max), (2, false, false));
}

#[test]
fn the_mode_is_what_the_machine_is_doing() {
    let machine = Machine::new();
    let mut service = machine.service(machine.root("\"done\"\n"));
    for (limit, profile, mode) in [
        ("25000000", "performance", Some(PerfMode::Cool)),
        ("45000000", "performance", Some(PerfMode::Performance)),
        ("45000000", "balanced", Some(PerfMode::Balanced)),
        ("45000000", "power-saver", Some(PerfMode::Powersave)),
    ] {
        machine.sensors(limit);
        *machine.profile.lock().unwrap() = profile.into();
        assert_eq!(read(&mut service).mode, mode, "{limit} {profile}");
    }
}

const NOT_COOL: &str = "{\"status\":{\"version\":\"1\",\"protocol\":1,\"cool\":false}}\n";

#[test]
fn a_low_power_laptop_is_not_taken_for_a_cool_one() {
    for root_answers in [true, false] {
        let machine = Machine::new();
        machine.sensors("15000000");
        let root = match root_answers {
            true => machine.root_with_status(NOT_COOL, "\"done\"\n"),
            false => machine.dir.join("absent.sock"),
        };
        let mut service = machine.service(root);
        let seen = read(&mut service);
        assert_eq!(seen.mode, Some(PerfMode::Balanced));
        assert!(seen.cool_blocked.unwrap().contains("already 15 W"));

        // Refused before the profile is touched, and other modes work.
        machine.did();
        let reply = service.handle(Command::SetMode { mode: PerfMode::Cool });
        assert!(matches!(&reply, Response::Error(e) if e.contains("already 15 W")), "{reply:?}");
        assert!(machine.did().is_empty());
        let reply = service.handle(Command::SetMode { mode: PerfMode::Performance });
        assert!(matches!(reply, Response::Performance(_)), "{reply:?}");

        // Chosen in an earlier version: not asked for again and again.
        fs::write(machine.dir.join("performance.json"), "{\"mode\":\"cool\"}").unwrap();
        machine.did();
        service.reapply_laptop().unwrap();
        assert!(machine.did().is_empty());
    }
}

#[test]
fn cool_is_explained_where_there_is_no_limit_to_lower() {
    let machine = Machine::new();
    let mut service = machine.service(machine.root_with_status(NOT_COOL, "\"done\"\n"));
    assert!(read(&mut service).cool_blocked.unwrap().contains("no power limit"));
    machine.sensors("45000000");
    assert_eq!(read(&mut service).cool_blocked, None);
}

#[test]
fn a_mode_sets_the_profile_then_the_limit() {
    let machine = Machine::new();
    machine.sensors("45000000");
    let mut service = machine.service(machine.root("\"done\"\n"));
    let reply = service.handle(Command::SetMode { mode: PerfMode::Cool });
    assert!(matches!(reply, Response::Performance(_)), "{reply:?}");
    assert_eq!(machine.did(), ["profile balanced", COOL_ON]);
    service.handle(Command::SetMode { mode: PerfMode::Performance });
    assert_eq!(machine.did(), ["profile performance", COOL_OFF]);
}

#[test]
fn a_refused_limit_gives_the_reason() {
    let machine = Machine::new();
    machine.sensors("45000000");
    let mut service = machine.service(machine.root("{\"error\":\"no limit here\"}\n"));
    let reply = service.handle(Command::SetMode { mode: PerfMode::Cool });
    assert_eq!(reply, Response::Error("The root service reported: no limit here".into()));
}

#[test]
fn a_limit_that_stays_is_reported_on_every_try() {
    let machine = Machine::new();
    machine.sensors("25000000");
    // The root service gave Cool up, but could not put the limit back.
    let root = machine.root_with_status(NOT_COOL, "{\"error\":\"limit stuck\"}\n");
    let mut service = machine.service(root);
    for _ in 0..2 {
        let reply = service.handle(Command::SetMode { mode: PerfMode::Balanced });
        assert_eq!(reply, Response::Error("The root service reported: limit stuck".into()));
    }
}

#[test]
fn profiles_still_change_without_the_root_service_when_not_cool() {
    let machine = Machine::new();
    machine.sensors("45000000");
    let mut service = machine.service(machine.dir.join("absent.sock"));
    let reply = service.handle(Command::SetMode { mode: PerfMode::Performance });
    assert!(matches!(reply, Response::Performance(_)), "{reply:?}");
    // While Cool limits it, failing to lift the limit is an error.
    machine.sensors("25000000");
    fs::write(machine.dir.join("performance.json"), "{\"mode\":\"cool\"}").unwrap();
    let reply = service.handle(Command::SetMode { mode: PerfMode::Balanced });
    assert_eq!(reply, Response::Error(NOT_INSTALLED.into()));
}

#[test]
fn the_fan_choice_goes_to_the_root_service() {
    let machine = Machine::new();
    let mut service = machine.service(machine.root("\"done\"\n"));
    service.handle(Command::SetFan { mode: FanMode::Max });
    assert_eq!(machine.did(), ["{\"v\":1,\"cmd\":\"set_fan\",\"mode\":\"max\"}"]);
}

#[test]
fn cool_is_applied_again_after_a_restart_but_max_fan_is_not() {
    let machine = Machine::new();
    machine.sensors("45000000");
    let root = machine.root("\"done\"\n");
    let mut first = machine.service(root.clone());
    first.handle(Command::SetMode { mode: PerfMode::Cool });
    first.handle(Command::SetFan { mode: FanMode::Max });
    machine.did();
    // Only the limit: the profile is left as the person has it now.
    let mut second = machine.service(root.clone());
    second.reapply_laptop().unwrap();
    assert_eq!(machine.did(), [COOL_ON]);
    machine.sensors("25000000");
    second.reapply_laptop().unwrap();
    assert!(machine.did().is_empty());
    machine.sensors("45000000");
    second.handle(Command::SetMode { mode: PerfMode::Balanced });
    machine.did();
    machine.service(root).reapply_laptop().unwrap();
    assert!(machine.did().is_empty());
}

#[test]
fn cool_mode_succeeds_even_when_power_profiles_daemon_fails() {
    struct BrokenProfiles;
    impl Profiles for BrokenProfiles {
        fn get(&mut self) -> Result<String, String> {
            Err("no PPD".into())
        }
        fn set(&mut self, _name: &str) -> Result<(), String> {
            Err("no PPD".into())
        }
    }
    let machine = Machine::new();
    machine.sensors("45000000");
    let root = machine.root("\"done\"\n");
    let laptop = Laptop::new(
        machine.dir.join("sys"),
        machine.dir.join("performance.json"),
        root,
        Box::new(BrokenProfiles),
    );
    let mut service: Service<FakeDevice> =
        Service::new(machine.dir.join("backups"), Box::new(|| Ok(None))).with_laptop(laptop);
    let reply = service.handle(Command::SetMode { mode: PerfMode::Cool });
    assert!(matches!(reply, Response::Performance(_)), "{reply:?}");
    assert_eq!(machine.did(), [COOL_ON]);
}
