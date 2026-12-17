//! The laptop's readings and modes. Sensors are read here; changes that need root go to the root service.
use crate::{dbus, root_client, vitals};
use serde::{Deserialize, Serialize};
use skysworthlabs_common::root::{FanMode, RootCommand, COOL_LONG_UW};
use skysworthlabs_common::{PerfMode, Performance};
use std::fs;
use std::path::PathBuf;

const FAN_HWMON_CHIPS: &[&str] = &[
    "hp",
    "asus-nb-wmi",
    "thinkpad",
    "dell_smm",
    "acer",
    "lenovo_legion",
    "nct6775",
    "it87",
    "asus-ec-sensors",
];

/// The desktop's power profiles.
pub trait Profiles: Send {
    fn get(&mut self) -> Result<String, String>;
    fn set(&mut self, name: &str) -> Result<(), String>;
}

/// `power-profiles-daemon` / `tuned-ppd` reached natively over D-Bus (`zbus`),
/// with direct ACPI `platform_profile` fallback when PPD is absent.
pub struct PowerProfiles;

impl Profiles for PowerProfiles {
    fn get(&mut self) -> Result<String, String> {
        if let Ok(profile) = dbus::get_power_profile() {
            return Ok(profile);
        }
        fs::read_to_string("/sys/firmware/acpi/platform_profile")
            .map(|s| s.trim().to_string())
            .map_err(|e| format!("PowerProfiles D-Bus and ACPI platform_profile unavailable: {e}"))
    }

    fn set(&mut self, name: &str) -> Result<(), String> {
        dbus::set_power_profile(name)
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    mode: PerfMode,
}

pub struct Laptop {
    sys: PathBuf,
    saved: PathBuf,
    root: PathBuf,
    profiles: Box<dyn Profiles>,
}

impl Laptop {
    pub fn new(sys: PathBuf, saved: PathBuf, root: PathBuf, profiles: Box<dyn Profiles>) -> Self {
        Self { sys, saved, root, profiles }
    }

    /// The folder of the first matching sensor chip in `names`.
    fn hwmon_any(&self, names: &[&str]) -> Option<PathBuf> {
        let entries: Vec<PathBuf> =
            fs::read_dir(self.sys.join("class/hwmon")).ok()?.flatten().map(|e| e.path()).collect();
        for chip in names {
            if let Some(dir) = entries
                .iter()
                .find(|path| fs::read_to_string(path.join("name")).is_ok_and(|n| n.trim() == *chip))
            {
                return Some(dir.clone());
            }
        }
        None
    }

    fn limit_uw(&self) -> Option<u64> {
        number(self.sys.join("class/powercap/intel-rapl:0/constraint_0_power_limit_uw"))
            .or_else(|| number(self.sys.join("class/powercap/intel-rapl-mmio:0/constraint_0_power_limit_uw")))
    }

    pub fn read(&mut self) -> Performance {
        let fans = self.hwmon_any(FAN_HWMON_CHIPS);
        let fan_value = |file: &str| fans.as_ref().and_then(|dir| number(dir.join(file)));
        let limit = self.limit_uw();
        let power_profile = self.profiles.get().ok();
        // Told from what the machine is doing, not from what was last asked.
        let mode = if limit.is_some_and(|l| l <= COOL_LONG_UW) {
            Some(PerfMode::Cool)
        } else {
            match power_profile.as_deref() {
                Some("performance") => Some(PerfMode::Performance),
                Some("balanced") => Some(PerfMode::Balanced),
                Some("power-saver") => Some(PerfMode::Powersave),
                _ => None,
            }
        };
        Performance {
            cpu_c: vitals::find_cpu_temp_c(&self.sys),
            fans_rpm: ["fan1_input", "fan2_input"]
                .iter()
                .filter_map(|file| fan_value(file))
                .map(|rpm| rpm as u32)
                .collect(),
            fan: match fan_value("pwm1_enable") {
                Some(0) => Some(FanMode::Max),
                Some(2) => Some(FanMode::Auto),
                _ => None,
            },
            fan_control: fans.as_ref().is_some_and(|dir| dir.join("pwm1_enable").exists()),
            mode,
            power_profile,
            limit_w: limit.map(|l| (l / 1_000_000) as u32),
            root: root_client::status(&self.root).err(),
        }
    }

    pub fn set_mode(&mut self, mode: PerfMode) -> Result<(), String> {
        let profile = match mode {
            PerfMode::Performance => "performance",
            PerfMode::Powersave => "power-saver",
            PerfMode::Cool | PerfMode::Balanced => "balanced",
        };
        if mode == PerfMode::Cool {
            // Cool enforces RAPL limits via rootd; power-profiles-daemon is best-effort.
            let _ = self.profiles.set(profile);
        } else {
            self.profiles.set(profile)?;
        }
        let cool = mode == PerfMode::Cool;
        if let Err(e) = root_client::send(&self.root, RootCommand::SetCool { on: cool }) {
            // Without a limit in force there was nothing for the root service to lift.
            if cool || self.limit_uw().is_some_and(|l| l <= COOL_LONG_UW) {
                return Err(e);
            }
        }
        self.save(mode)
    }

    pub fn set_fan(&mut self, mode: FanMode) -> Result<(), String> {
        root_client::send(&self.root, RootCommand::SetFan { mode })
    }

    /// Limits the power again if Cool was chosen and the root service has since restarted.
    pub fn reapply(&mut self) -> Result<(), String> {
        let chosen = fs::read(&self.saved).ok().and_then(|b| serde_json::from_slice::<Saved>(&b).ok());
        let limited = self.limit_uw().is_some_and(|l| l <= COOL_LONG_UW);
        if chosen.is_some_and(|s| s.mode == PerfMode::Cool) && !limited {
            root_client::send(&self.root, RootCommand::SetCool { on: true })?;
        }
        Ok(())
    }

    fn save(&self, mode: PerfMode) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.saved.parent() {
                fs::create_dir_all(dir)?;
            }
            let part = self.saved.with_extension("part");
            fs::write(&part, serde_json::to_vec(&Saved { mode })?)?;
            fs::rename(&part, &self.saved)
        };
        write().map_err(|e| format!("The mode is set but could not be saved: {e}"))
    }
}

fn number(path: PathBuf) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}
