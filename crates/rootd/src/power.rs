//! Max fan and the cool power limit. What was there before is saved, so any later start can put it back.
use crate::restore_fans;
use serde::{Deserialize, Serialize};
use skysworthlabs_common::root::{fan_switches, FanMode, COOL_LONG_UW, COOL_SHORT_UW};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const ZONES: &[&str] = &["class/powercap/intel-rapl:0", "class/powercap/intel-rapl-mmio:0"];
const SAVED: &str = "power.json";
/// Present while the fans are not as the firmware or another program left them, but as set here.
const FANS_SET: &str = "fans-set";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Limits {
    long: u64,
    #[serde(default)]
    short: Option<u64>,
}

/// The cool limits for a processor that had `original`: lower where that is lower, never higher.
fn cooler(original: Limits) -> Limits {
    Limits {
        long: original.long.min(COOL_LONG_UW),
        short: original.short.map(|short| short.min(COOL_SHORT_UW)),
    }
}

pub struct Power {
    sys: PathBuf,
    run: PathBuf,
    /// The limits to keep while Cool is on.
    cool: Option<Limits>,
    max: bool,
}

fn context(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

impl Power {
    pub fn new(sys: PathBuf, run: PathBuf) -> Self {
        Self { sys, run, cool: None, max: false }
    }

    pub fn set_fan(&mut self, mode: FanMode) -> io::Result<()> {
        self.max = false;
        match mode {
            // Asked for by the person, so whoever set the fans before.
            FanMode::Auto => {
                let done = restore_fans(&self.sys, false)?;
                self.forget_fans()?;
                self.need_fan(!done.is_empty())
            }
            FanMode::Max => {
                // Refused before anything is marked as ours, or the fans would be reset for nothing.
                let switches = fan_switches(&self.sys);
                self.need_fan(!switches.is_empty())?;
                if switches.iter().all(|(_, chip)| chip.max.is_none()) {
                    let why = "this fan driver has no full speed setting";
                    return Err(io::Error::new(io::ErrorKind::Unsupported, why));
                }
                let mark = self.run.join(FANS_SET);
                fs::write(&mark, "").map_err(|e| context(&mark, e))?;
                if let Err(e) = self.write_max() {
                    let _ = self.release_fans(false);
                    return Err(e);
                }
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
        let original = if saved.exists() {
            serde_json::from_slice(&fs::read(&saved).map_err(|e| context(&saved, e))?)?
        } else {
            let now = self.limits()?;
            if now.long <= COOL_LONG_UW {
                let why = format!(
                    "the lasting power limit is already {} W, and Cool only lowers it to {} W",
                    now.long / 1_000_000,
                    COOL_LONG_UW / 1_000_000
                );
                return Err(io::Error::new(io::ErrorKind::Unsupported, why));
            }
            // Written whole or not at all: a half file could not be restored from.
            let part = saved.with_extension("part");
            let originals = serde_json::to_vec(&now)?;
            fs::write(&part, originals)
                .and_then(|()| fs::rename(&part, &saved))
                .map_err(|e| context(&saved, e))?;
            now
        };
        let target = cooler(original);
        if let Err(e) = self.lower_to(target) {
            let _ = self.restore_limits();
            return Err(e);
        }
        self.cool = Some(target);
        Ok(())
    }

    /// Whether Cool is on and its limits hold. Lowers them first if something raised them.
    pub fn is_cool(&self) -> bool {
        self.has_saved_limits() && self.cool.is_some_and(|target| self.lower_to(target).is_ok())
    }

    /// Lowers what is above `target`, and checks that the processor took it.
    fn lower_to(&self, target: Limits) -> io::Result<()> {
        let above = |now: Limits| {
            now.long > target.long || now.short.zip(target.short).is_some_and(|(now, want)| now > want)
        };
        let now = self.limits()?;
        if !above(now) {
            return Ok(());
        }
        self.write_limits(Limits {
            long: now.long.min(target.long),
            short: now.short.zip(target.short).map(|(now, want)| now.min(want)),
        })?;
        if above(self.limits()?) {
            return Err(io::Error::other("the processor did not accept the lower power limit"));
        }
        Ok(())
    }

    /// Writes the chosen settings again where the firmware or another program changed them.
    pub fn reassert(&mut self) -> io::Result<()> {
        // Another run restored the limits and removed the originals: leave them so.
        self.cool = self.cool.filter(|_| self.has_saved_limits());
        let limits = self.cool.map_or(Ok(()), |target| self.lower_to(target));
        // The same goes for fans that were handed back.
        self.max = self.max && self.run.join(FANS_SET).exists();
        let fan = if self.max { self.write_max() } else { Ok(()) };
        limits.and(fan)
    }

    /// Hands the fans back to the firmware if they were set here. Returns what was (or would be) written.
    pub fn release_fans(&mut self, dry_run: bool) -> io::Result<Vec<String>> {
        if !self.run.join(FANS_SET).exists() {
            return Ok(Vec::new());
        }
        let done = restore_fans(&self.sys, dry_run)?;
        if !dry_run {
            self.max = false;
            self.forget_fans()?;
        }
        Ok(done)
    }

    fn forget_fans(&self) -> io::Result<()> {
        let mark = self.run.join(FANS_SET);
        match fs::remove_file(&mark) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(context(&mark, e)),
            _ => Ok(()),
        }
    }

    /// Hands back the fans and restores the saved limits; both are always tried.
    pub fn restore(&mut self) -> io::Result<()> {
        let fans = self.release_fans(false).map(drop);
        let limits = self.restore_limits().map(drop);
        fans.and(limits)
    }

    /// Puts saved limits back. Returns whether any were saved.
    pub fn restore_limits(&mut self) -> io::Result<bool> {
        self.cool = None;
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

    fn rapl_zone(&self) -> PathBuf {
        ZONES
            .iter()
            .map(|zone| self.sys.join(zone))
            .find(|dir| dir.join("constraint_0_power_limit_uw").exists())
            .unwrap_or_else(|| self.sys.join(ZONES[0]))
    }

    fn limit_path(&self, zone: &Path, constraint: u8) -> PathBuf {
        zone.join(format!("constraint_{constraint}_power_limit_uw"))
    }

    fn limits(&self) -> io::Result<Limits> {
        let zone = self.rapl_zone();
        let read_opt = |constraint| -> io::Result<Option<u64>> {
            let path = self.limit_path(&zone, constraint);
            match fs::read_to_string(&path) {
                Ok(text) => text
                    .trim()
                    .parse::<u64>()
                    .map(Some)
                    .map_err(|e| context(&path, io::Error::new(io::ErrorKind::InvalidData, e))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(context(&path, e)),
            }
        };
        let long_path = self.limit_path(&zone, 0);
        let long = read_opt(0)?.ok_or_else(|| {
            context(&long_path, io::Error::new(io::ErrorKind::NotFound, "power limit missing"))
        })?;
        Ok(Limits { long, short: read_opt(1)? })
    }

    fn write_limits(&self, limits: Limits) -> io::Result<()> {
        let zone = self.rapl_zone();
        let write = |constraint, value: u64| {
            let path = self.limit_path(&zone, constraint);
            fs::write(&path, value.to_string()).map_err(|e| context(&path, e))
        };
        write(0, limits.long)?;
        if let Some(short) = limits.short {
            let short_path = self.limit_path(&zone, 1);
            if short_path.exists() {
                write(1, short)?;
            }
        }
        Ok(())
    }

    fn need_fan(&self, found: bool) -> io::Result<()> {
        if found {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::NotFound, "no supported fan driver is loaded"))
        }
    }

    fn write_max(&self) -> io::Result<()> {
        let switches = fan_switches(&self.sys);
        self.need_fan(!switches.is_empty())?;
        for (path, chip) in switches {
            if let Some(max) = chip.max {
                fs::write(&path, max).map_err(|e| context(&path, e))?;
            }
        }
        Ok(())
    }
}
