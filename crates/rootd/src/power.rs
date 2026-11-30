//! Max fan and the cool power limit. What was there before is saved, so any later start can put it back.
use crate::restore_fans;
use serde::{Deserialize, Serialize};
use skysworthlabs_common::root::{FanMode, COOL_LONG_UW, COOL_SHORT_UW};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ZONE: &str = "class/powercap/intel-rapl:0";
const SAVED: &str = "power.json";
pub const FAN_CHIPS: &[&str] = &["hp", "asus-nb-wmi", "thinkpad", "dell_smm", "acer", "lenovo_legion"];

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Limits {
    long: u64,
    short: u64,
}

const COOL: Limits = Limits { long: COOL_LONG_UW, short: COOL_SHORT_UW };

pub struct Power {
    sys: PathBuf,
    run: PathBuf,
    cool: bool,
    max: bool,
}

fn context(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

impl Power {
    pub fn new(sys: PathBuf, run: PathBuf) -> Self {
        Self { sys, run, cool: false, max: false }
    }

    pub fn set_fan(&mut self, mode: FanMode) -> io::Result<()> {
        self.max = false;
        match mode {
            FanMode::Auto => restore_fans(&self.sys, false).and_then(|done| self.need_fan(!done.is_empty())),
            FanMode::Max => {
                self.write_max()?;
                self.max = true;
                Ok(())
            }
        }
    }

    pub fn set_cool(&mut self, on: bool) -> io::Result<()> {
        if !on {
            return self.restore_limits().map(drop);
        }
        let saved = self.run.join(SAVED);
        if !saved.exists() {
            // Written whole or not at all: a half file could not be restored from.
            let part = saved.with_extension("part");
            let originals = serde_json::to_vec(&self.limits()?)?;
            fs::write(&part, originals)
                .and_then(|()| fs::rename(&part, &saved))
                .map_err(|e| context(&saved, e))?;
        }
        if let Err(e) = self.write_limits(COOL) {
            let _ = self.restore_limits();
            return Err(e);
        }
        self.cool = true;
        Ok(())
    }

    /// Writes the chosen settings again where the firmware or another program changed them.
    pub fn reassert(&mut self) -> io::Result<()> {
        // Another run restored the limits and removed the originals: leave them so.
        self.cool = self.cool && self.has_saved_limits();
        let limits = if self.cool {
            self.limits().and_then(|now| {
                if (now.long, now.short) == (COOL.long, COOL.short) {
                    Ok(())
                } else {
                    self.write_limits(COOL)
                }
            })
        } else {
            Ok(())
        };
        let fan = if self.max { self.write_max() } else { Ok(()) };
        limits.and(fan)
    }

    /// Hands the fans back and restores the saved limits; both are always tried.
    pub fn restore(&mut self) -> io::Result<()> {
        self.max = false;
        let fans = restore_fans(&self.sys, false).map(drop);
        let limits = self.restore_limits().map(drop);
        fans.and(limits)
    }

    /// Puts saved limits back. Returns whether any were saved.
    pub fn restore_limits(&mut self) -> io::Result<bool> {
        self.cool = false;
        let saved = self.run.join(SAVED);
        let bytes = match fs::read(&saved) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(context(&saved, e)),
        };
        self.write_limits(serde_json::from_slice(&bytes)?)?;
        fs::remove_file(&saved).map_err(|e| context(&saved, e))?;
        Ok(true)
    }

    /// True while limits are saved and waiting to be restored.
    pub fn has_saved_limits(&self) -> bool {
        self.run.join(SAVED).exists()
    }

    fn limit_path(&self, constraint: u8) -> PathBuf {
        self.sys.join(ZONE).join(format!("constraint_{constraint}_power_limit_uw"))
    }

    fn limits(&self) -> io::Result<Limits> {
        let read = |constraint| {
            let path = self.limit_path(constraint);
            let text = fs::read_to_string(&path).map_err(|e| context(&path, e))?;
            text.trim()
                .parse::<u64>()
                .map_err(|e| context(&path, io::Error::new(io::ErrorKind::InvalidData, e)))
        };
        Ok(Limits { long: read(0)?, short: read(1)? })
    }

    fn write_limits(&self, limits: Limits) -> io::Result<()> {
        let write = |constraint, value: u64| {
            let path = self.limit_path(constraint);
            fs::write(&path, value.to_string()).map_err(|e| context(&path, e))
        };
        let long = write(0, limits.long);
        let short = write(1, limits.short);
        long.and(short)
    }

    fn need_fan(&self, found: bool) -> io::Result<()> {
        if found {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "the HP fan driver is not loaded"))
        }
    }

    fn write_max(&self) -> io::Result<()> {
        let mut found = false;
        for entry in fs::read_dir(self.sys.join("class/hwmon")).into_iter().flatten().flatten() {
            let name = fs::read_to_string(entry.path().join("name")).unwrap_or_default();
            if FAN_CHIPS.contains(&name.trim()) {
                let path = entry.path().join("pwm1_enable");
                if path.exists() {
                    fs::write(&path, "0").map_err(|e| context(&path, e))?;
                    found = true;
                }
            }
        }
        self.need_fan(found)
    }
}
