//! The fan switch and the cool power limit, against a pretend /sys.
use skysworthlabs_common::root::{FanMode, RootResponse};
use skysworthlabs_rootd::{handle_line, power::Power, Controls};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

struct Machine {
    sys: PathBuf,
    run: PathBuf,
}

impl Machine {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("skysworthlabs-power-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let machine = Self { sys: root.join("sys"), run: root.join("run") };
        for dir in ["class/hwmon/hwmon4", "class/powercap/intel-rapl:0"] {
            fs::create_dir_all(machine.sys.join(dir)).unwrap();
        }
        fs::create_dir_all(&machine.run).unwrap();
        machine.put("class/hwmon/hwmon4/name", "hp\n");
        machine.put("class/hwmon/hwmon4/pwm1_enable", "2\n");
        machine.put(LONG, "45000000\n");
        machine.put(SHORT, "115000000\n");
        machine
    }
    fn power(&self) -> Power {
        Power::new(self.sys.clone(), self.run.clone())
    }
    fn put(&self, path: &str, value: &str) {
        fs::write(self.sys.join(path), value).unwrap();
    }
    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.sys.join(path)).unwrap().trim().to_string()
    }
    fn limits(&self) -> (String, String) {
        (self.get(LONG), self.get(SHORT))
    }
}

const LONG: &str = "class/powercap/intel-rapl:0/constraint_0_power_limit_uw";
const SHORT: &str = "class/powercap/intel-rapl:0/constraint_1_power_limit_uw";
const PWM: &str = "class/hwmon/hwmon4/pwm1_enable";

fn cool() -> (String, String) {
    ("25000000".into(), "60000000".into())
}
fn original() -> (String, String) {
    ("45000000".into(), "115000000".into())
}

#[test]
fn cool_limits_power_and_off_puts_it_back() {
    let machine = Machine::new();
    let mut power = machine.power();
    power.set_cool(true).unwrap();
    assert_eq!(machine.limits(), cool());
    // Asking again must not save the cool values as the originals.
    power.set_cool(true).unwrap();
    power.set_cool(false).unwrap();
    assert_eq!(machine.limits(), original());
    assert_eq!(fs::read_dir(&machine.run).unwrap().count(), 0);
}

#[test]
fn cool_never_raises_a_limit() {
    // A 15 W laptop: 25 W would make it hotter.
    let machine = Machine::new();
    machine.put(LONG, "15000000\n");
    machine.put(SHORT, "30000000\n");
    let mut power = machine.power();
    let refused = power.set_cool(true).unwrap_err().to_string();
    assert!(refused.contains("already 15 W"), "{refused}");
    assert_eq!(machine.limits(), ("15000000".into(), "30000000".into()));
    assert!(!power.is_cool() && fs::read_dir(&machine.run).unwrap().count() == 0);

    // Only the long limit is above Cool's.
    machine.put(LONG, "28000000\n");
    machine.put(SHORT, "40000000\n");
    power.set_cool(true).unwrap();
    assert_eq!(machine.limits(), ("25000000".into(), "40000000".into()));
    assert!(power.is_cool());
    // Something else went lower still, then higher.
    machine.put(LONG, "12000000\n");
    power.reassert().unwrap();
    assert_eq!(machine.get(LONG), "12000000");
    machine.put(SHORT, "90000000\n");
    power.reassert().unwrap();
    assert_eq!(machine.get(SHORT), "40000000");
    power.set_cool(false).unwrap();
    assert_eq!(machine.limits(), ("28000000".into(), "40000000".into()));
    assert!(!power.is_cool());
}

#[test]
fn the_status_tells_whether_cool_is_on() {
    let machine = Machine::new();
    let controls = Controls::new(machine.power());
    let cool = || match handle_line("{\"v\":1,\"cmd\":\"status\"}\n", &controls) {
        RootResponse::Status(status) => status.cool,
        other => panic!("{other:?}"),
    };
    assert_eq!(cool(), Some(false));
    controls.power().set_cool(true).unwrap();
    assert_eq!(cool(), Some(true));
}

#[test]
fn cool_is_only_reported_while_the_limit_holds() {
    let machine = Machine::new();
    let mut power = machine.power();
    power.set_cool(true).unwrap();
    // Raised by the firmware: lowered again before answering.
    machine.put(LONG, "45000000\n");
    assert!(power.is_cool());
    assert_eq!(machine.limits(), cool());
    // A limit that can no longer be read or set.
    fs::remove_file(machine.sys.join(LONG)).unwrap();
    assert!(!power.is_cool());
    machine.put(LONG, "45000000\n");
    assert!(power.is_cool(), "it is tried again");
}

#[test]
fn off_without_cool_changes_nothing() {
    let machine = Machine::new();
    machine.put(LONG, "30000000\n");
    machine.power().set_cool(false).unwrap();
    assert_eq!(machine.get(LONG), "30000000");
}

#[test]
fn a_limit_changed_by_something_else_is_set_again_only_while_cool() {
    let machine = Machine::new();
    let mut power = machine.power();
    power.set_cool(true).unwrap();
    machine.put(LONG, "45000000\n");
    power.reassert().unwrap();
    assert_eq!(machine.limits(), cool());
    power.set_cool(false).unwrap();
    machine.put(LONG, "33000000\n");
    power.reassert().unwrap();
    assert_eq!(machine.get(LONG), "33000000");
}

#[test]
fn max_fan_is_kept_until_auto() {
    let machine = Machine::new();
    let mut power = machine.power();
    power.set_fan(FanMode::Max).unwrap();
    assert_eq!(machine.get(PWM), "0");
    machine.put(PWM, "2\n");
    power.reassert().unwrap();
    assert_eq!(machine.get(PWM), "0");
    power.set_fan(FanMode::Auto).unwrap();
    assert_eq!(machine.get(PWM), "2");
    machine.put(PWM, "1\n");
    power.reassert().unwrap();
    assert_eq!(machine.get(PWM), "1");
}

#[test]
fn each_driver_gets_only_values_it_accepts() {
    // `asus` and `dell_smm` are the names the kernel gives these drivers.
    for (chip, max) in [("asus", Some("0")), ("thinkpad", Some("0")), ("acer", Some("0")), ("dell_smm", None)]
    {
        let machine = Machine::new();
        machine.put("class/hwmon/hwmon4/name", chip);
        let mut power = machine.power();
        let asked = power.set_fan(FanMode::Max);
        match max {
            Some(value) => assert_eq!(machine.get(PWM), value, "{chip}"),
            None => {
                assert!(asked.unwrap_err().to_string().contains("full speed"), "{chip}");
                assert_eq!(machine.get(PWM), "2", "{chip}: nothing was written");
            }
        }
        machine.put(PWM, "1\n");
        power.set_fan(FanMode::Auto).unwrap();
        assert_eq!(machine.get(PWM), "2", "{chip}");
    }
    // A desktop board's sensor chip is read, never switched.
    let machine = Machine::new();
    machine.put("class/hwmon/hwmon4/name", "nct6798");
    machine.put(PWM, "5\n");
    assert!(machine.power().set_fan(FanMode::Max).is_err());
    assert!(machine.power().set_fan(FanMode::Auto).is_err());
    assert_eq!(machine.get(PWM), "5");
}

#[test]
fn a_missing_fan_driver_is_named() {
    let machine = Machine::new();
    fs::remove_dir_all(machine.sys.join("class/hwmon/hwmon4")).unwrap();
    let error = machine.power().set_fan(FanMode::Max).unwrap_err().to_string();
    assert!(error.contains("fan driver"), "{error}");
}

#[test]
fn a_new_start_restores_what_a_crash_left() {
    let machine = Machine::new();
    let mut crashed = machine.power();
    crashed.set_cool(true).unwrap();
    crashed.set_fan(FanMode::Max).unwrap();
    drop(crashed);
    machine.power().restore().unwrap();
    assert_eq!(machine.limits(), original());
    assert_eq!(machine.get(PWM), "2");
}

#[test]
fn fans_another_program_set_are_left_alone() {
    let machine = Machine::new();
    machine.put(PWM, "1\n");
    // What starting and stopping the service does.
    assert!(machine.power().release_fans(false).unwrap().is_empty());
    machine.power().restore().unwrap();
    assert_eq!(machine.get(PWM), "1");

    // Ours, until they are handed back once.
    machine.power().set_fan(FanMode::Max).unwrap();
    assert_eq!(machine.power().release_fans(true).unwrap().len(), 1, "a dry run only tells");
    assert_eq!(machine.get(PWM), "0");
    assert_eq!(machine.power().release_fans(false).unwrap().len(), 1);
    assert_eq!(machine.get(PWM), "2");
    machine.put(PWM, "1\n");
    machine.power().restore().unwrap();
    assert_eq!(machine.get(PWM), "1");
    assert_eq!(fs::read_dir(&machine.run).unwrap().count(), 0);
}

#[test]
fn a_max_that_was_released_from_outside_is_not_set_again() {
    let machine = Machine::new();
    let mut running = machine.power();
    running.set_fan(FanMode::Max).unwrap();
    machine.power().restore().unwrap();
    running.reassert().unwrap();
    assert_eq!(machine.get(PWM), "2");
}

#[test]
fn a_failed_max_hands_the_fans_back() {
    let machine = Machine::new();
    // Two drivers, of which the second refuses.
    fs::create_dir_all(machine.sys.join("class/hwmon/hwmon5/pwm1_enable")).unwrap();
    machine.put("class/hwmon/hwmon5/name", "asus\n");
    let mut power = machine.power();
    assert!(power.set_fan(FanMode::Max).is_err());
    assert_eq!(machine.get(PWM), "2");
}

#[test]
fn a_failed_fan_restore_still_restores_power() {
    let machine = Machine::new();
    machine.power().set_fan(FanMode::Max).unwrap();
    machine.power().set_cool(true).unwrap();
    fs::remove_file(machine.sys.join(PWM)).unwrap();
    fs::create_dir(machine.sys.join(PWM)).unwrap();
    assert!(machine.power().restore().is_err());
    assert_eq!(machine.limits(), original());
}

#[test]
fn a_machine_without_a_power_limit_reports_it() {
    let machine = Machine::new();
    fs::remove_dir_all(machine.sys.join("class/powercap")).unwrap();
    assert!(machine.power().set_cool(true).is_err());
    assert_eq!(fs::read_dir(&machine.run).unwrap().count(), 0);
}

#[test]
fn requests_reach_the_controls() {
    let machine = Machine::new();
    let controls = Controls::new(machine.power());
    let reply = handle_line("{\"v\":1,\"cmd\":\"set_cool\",\"on\":true}\n", &controls);
    assert_eq!(reply, RootResponse::Done);
    assert_eq!(machine.limits(), cool());
    let reply = handle_line("{\"v\":1,\"cmd\":\"set_fan\",\"mode\":\"max\"}\n", &controls);
    assert_eq!(reply, RootResponse::Done);
    assert_eq!(machine.get(PWM), "0");
    // Anything but the two named modes is refused.
    let reply = handle_line("{\"v\":1,\"cmd\":\"set_fan\",\"mode\":\"1\"}\n", &controls);
    assert!(matches!(reply, RootResponse::Error(_)), "{reply:?}");
}

#[test]
fn a_restore_from_outside_is_not_undone() {
    let machine = Machine::new();
    let mut running = machine.power();
    running.set_cool(true).unwrap();
    // As the uninstall script does while the service still runs.
    machine.power().restore().unwrap();
    running.reassert().unwrap();
    assert_eq!(machine.limits(), original());
}

#[test]
fn cool_works_without_constraint_1_and_with_mmio_zone() {
    let machine = Machine::new();
    fs::remove_file(machine.sys.join(SHORT)).unwrap();
    let mut power = machine.power();
    power.set_cool(true).unwrap();
    assert_eq!(machine.get(LONG), "25000000");
    power.set_cool(false).unwrap();
    assert_eq!(machine.get(LONG), "45000000");

    // Fallback to intel-rapl-mmio:0 when intel-rapl:0 is absent.
    fs::remove_dir_all(machine.sys.join("class/powercap/intel-rapl:0")).unwrap();
    let mmio_long = "class/powercap/intel-rapl-mmio:0/constraint_0_power_limit_uw";
    fs::create_dir_all(machine.sys.join("class/powercap/intel-rapl-mmio:0")).unwrap();
    machine.put(mmio_long, "35000000\n");
    let mut power = machine.power();
    power.set_cool(true).unwrap();
    assert_eq!(machine.get(mmio_long), "25000000");
    power.restore().unwrap();
    assert_eq!(machine.get(mmio_long), "35000000");
}

#[test]
fn a_refused_max_leaves_the_fans_of_another_program_alone() {
    let machine = Machine::new();
    machine.put("class/hwmon/hwmon4/name", "dell_smm\n");
    machine.put(PWM, "1\n");
    let mut power = machine.power();
    assert!(power.set_fan(FanMode::Max).is_err());
    assert_eq!(machine.get(PWM), "1");
    assert_eq!(fs::read_dir(&machine.run).unwrap().count(), 0);
}
