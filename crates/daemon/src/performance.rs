//! The laptop's readings and modes. Sensors are read here; changes that need root go to the root service.
use crate::root_client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use strikelabs_common::root::{FanMode, RootCommand, COOL_LONG_UW};
use strikelabs_common::{PerfMode, Performance};

/// The desktop's power profiles.
pub trait Profiles: Send {
    fn get(&mut self) -> Result<String, String>;
    fn set(&mut self, name: &str) -> Result<(), String>;
}

/// power-profiles-daemon, reached with its own tools and a time limit.
pub struct PowerProfiles;

fn run(arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("timeout")
        .arg("5")
        .args(arguments)
        .output()
        .map_err(|e| format!("could not run {}: {e}", arguments[0]))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{} failed: {}", arguments[0], said.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

impl Profiles for PowerProfiles {
    fn get(&mut self) -> Result<String, String> {
        // Polled while the page is open, so the quick native tool rather than powerprofilesctl.
        let reply = run(&[
            "busctl",
            "--system",
            "get-property",
            "net.hadess.PowerProfiles",
            "/net/hadess/PowerProfiles",
            "net.hadess.PowerProfiles",
            "ActiveProfile",
        ])?;
        // The reply reads: s "balanced"
        reply.split('"').nth(1).map(str::to_string).ok_or_else(|| format!("unexpected reply: {reply}"))
    }

    fn set(&mut self, name: &str) -> Result<(), String> {
        run(&["powerprofilesctl", "set", name]).map(drop)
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

    /// The folder of the sensor chip called `name`.
    fn hwmon(&self, name: &str) -> Option<PathBuf> {
        fs::read_dir(self.sys.join("class/hwmon"))
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| fs::read_to_string(path.join("name")).is_ok_and(|n| n.trim() == name))
    }

    fn limit_uw(&self) -> Option<u64> {
        number(self.sys.join("class/powercap/intel-rapl:0/constraint_0_power_limit_uw"))
    }

    pub fn read(&mut self) -> Performance {
        let fans = self.hwmon("hp");
        let fan_value = |file: &str| fans.as_ref().and_then(|dir| number(dir.join(file)));
        let limit = self.limit_uw();
        // Told from what the machine is doing, not from what was last asked.
        let mode = if limit.is_some_and(|l| l <= COOL_LONG_UW) {
            Some(PerfMode::Cool)
        } else {
            match self.profiles.get().as_deref() {
                Ok("performance") => Some(PerfMode::Performance),
                Ok("balanced") => Some(PerfMode::Balanced),
                _ => None,
            }
        };
        Performance {
            cpu_c: self
                .hwmon("coretemp")
                .and_then(|dir| number(dir.join("temp1_input")))
                .map(|millis| (millis / 1000) as u32),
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
            limit_w: limit.map(|l| (l / 1_000_000) as u32),
            root: root_client::status(&self.root).err(),
        }
    }

    pub fn set_mode(&mut self, mode: PerfMode) -> Result<(), String> {
        let profile = if mode == PerfMode::Performance { "performance" } else { "balanced" };
        self.profiles.set(profile)?;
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
            fs::write(&self.saved, serde_json::to_vec(&Saved { mode })?)
        };
        write().map_err(|e| format!("The mode is set but could not be saved: {e}"))
    }
}

fn number(path: PathBuf) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}
