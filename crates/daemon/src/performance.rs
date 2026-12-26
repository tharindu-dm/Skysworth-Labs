//! The laptop's readings and modes. Sensors are read here; changes that need root go to the root service.
use crate::{dbus, root_client, vitals};
use serde::{Deserialize, Serialize};
use skysworthlabs_common::root::{fan_switches, FanMode, RootCommand, RootStatus, COOL_LONG_UW, FAN_CHIPS};
use skysworthlabs_common::{PerfMode, Performance};
use std::fs;
use std::path::PathBuf;

/// Chips whose fan speeds are only shown, by the start of their name: desktop boards (each model of
/// nct6775 and it87 has its own name) and Legion laptops.
const READ_ONLY_FANS: &[&str] = &["nct6", "it8", "asusec", "legion_hwmon"];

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

    /// The folder of the first chip that shows fan speeds but has no switch.
    fn read_only_fans(&self) -> Option<PathBuf> {
        let folders = fs::read_dir(self.sys.join("class/hwmon")).ok()?.flatten().map(|e| e.path());
        folders.filter(|dir| dir.join("fan1_input").exists() || dir.join("fan2_input").exists()).find(|dir| {
            let name = fs::read_to_string(dir.join("name")).unwrap_or_default();
            READ_ONLY_FANS.iter().any(|start| name.starts_with(start))
                || FAN_CHIPS.iter().any(|chip| chip.name == name.trim())
        })
    }

    fn limit_uw(&self) -> Option<u64> {
        number(self.sys.join("class/powercap/intel-rapl:0/constraint_0_power_limit_uw"))
            .or_else(|| number(self.sys.join("class/powercap/intel-rapl-mmio:0/constraint_0_power_limit_uw")))
    }

    fn chosen(&self) -> Option<PerfMode> {
        let saved = serde_json::from_slice::<Saved>(&fs::read(&self.saved).ok()?).ok()?;
        Some(saved.mode)
    }

    /// Whether the root service holds the processor at Cool's limit.
    fn is_cool(&self, root: &Result<RootStatus, String>) -> bool {
        let low = self.limit_uw().is_some_and(|l| l <= COOL_LONG_UW);
        match root {
            Ok(RootStatus { cool: Some(on), .. }) => *on,
            // An older service does not say, so go by the limit.
            Ok(_) => low,
            // Nobody to ask. Many laptops are this low by themselves.
            Err(_) => low && self.chosen() == Some(PerfMode::Cool),
        }
    }

    /// Why Cool has nothing to lower.
    fn cool_blocked(&self, is_cool: bool) -> Option<String> {
        match self.limit_uw() {
            _ if is_cool => None,
            None => Some("This computer has no power limit that can be lowered.".into()),
            Some(limit) if limit <= COOL_LONG_UW => Some(format!(
                "The lasting power limit is already {} W, and Cool only lowers it to {} W.",
                limit / 1_000_000,
                COOL_LONG_UW / 1_000_000
            )),
            Some(_) => None,
        }
    }

    pub fn read(&mut self) -> Performance {
        let switch = fan_switches(&self.sys).into_iter().next();
        let chip = switch.as_ref().map(|(_, chip)| *chip);
        let fans =
            switch.and_then(|(path, _)| path.parent().map(Into::into)).or_else(|| self.read_only_fans());
        let fan_value = |file: &str| fans.as_ref().and_then(|dir| number(dir.join(file)));
        let limit = self.limit_uw();
        let root = root_client::status(&self.root);
        let is_cool = self.is_cool(&root);
        let power_profile = self.profiles.get().ok();
        // Told from what the machine is doing, not from what was last asked.
        let mode = if is_cool {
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
            fan: chip.zip(fan_value("pwm1_enable")).and_then(|(chip, now)| {
                let now = Some(now.to_string());
                if now.as_deref() == chip.max {
                    Some(FanMode::Max)
                } else {
                    (now.as_deref() == Some(chip.auto)).then_some(FanMode::Auto)
                }
            }),
            fan_control: chip.is_some(),
            fan_max: chip.is_some_and(|chip| chip.max.is_some()),
            mode,
            power_profile,
            limit_w: limit.map(|l| (l / 1_000_000) as u32),
            cool_blocked: self.cool_blocked(is_cool),
            root: root.err(),
        }
    }

    pub fn set_mode(&mut self, mode: PerfMode) -> Result<(), String> {
        let profile = match mode {
            PerfMode::Performance => "performance",
            PerfMode::Powersave => "power-saver",
            PerfMode::Cool | PerfMode::Balanced => "balanced",
        };
        let root = root_client::status(&self.root);
        let was_cool = self.is_cool(&root);
        let cool = mode == PerfMode::Cool;
        if let Some(reason) = self.cool_blocked(was_cool).filter(|_| cool) {
            return Err(reason);
        }
        if cool {
            // Cool enforces RAPL limits via rootd; power-profiles-daemon is best-effort.
            let _ = self.profiles.set(profile);
        } else {
            self.profiles.set(profile)?;
        }
        if let Err(e) = root_client::send(&self.root, RootCommand::SetCool { on: cool }) {
            // Without a root service or a limit in force there was nothing to lift. One that
            // answers and still fails has a limit left over from Cool.
            if cool || was_cool || root.is_ok() {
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
        if self.chosen() != Some(PerfMode::Cool) {
            return Ok(());
        }
        let is_cool = self.is_cool(&root_client::status(&self.root));
        if is_cool || self.cool_blocked(is_cool).is_some() {
            return Ok(());
        }
        root_client::send(&self.root, RootCommand::SetCool { on: true })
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
