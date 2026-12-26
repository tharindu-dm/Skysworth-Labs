//! Changes to the graphics card: checked first, read back afterwards, and taken back if one fails.
use serde::{Deserialize, Serialize};
use skysworthlabs_common::GpuTuning;
use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};

/// Conservative caps, applied on top of what the driver allows.
const CORE_OFFSET: (i32, i32) = (-250, 250);
const MEM_OFFSET: (i32, i32) = (-500, 1000);
const MIN_POWER_W: u32 = 25;
const MAX_POWER_W: u32 = 350;
const MIN_CORE_MHZ: u32 = 210;
const MIN_MEM_MHZ: u32 = 200;
/// Only for a driver that does not tell the card's highest clock.
const MAX_MHZ: u32 = 10_000;
const STATE_FILE: &str = "gpu.json";

/// One thing to set. A lock of `None` lets that clock run freely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Persistence(bool),
    PowerMw(u32),
    CoreOffset(i32),
    MemOffset(i32),
    CoreLock(Option<(u32, u32)>),
    MemLock(Option<(u32, u32)>),
}

/// What the card is set to. `None` where the driver does not say; it never does for locks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values {
    pub persistence: Option<bool>,
    pub power_mw: Option<u32>,
    pub core_offset: Option<i32>,
    pub mem_offset: Option<i32>,
}

/// What the driver allows, where it says.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ranges {
    pub power_mw: Option<(u32, u32)>,
    pub default_power_mw: Option<u32>,
    pub core_offset: Option<(i32, i32)>,
    pub mem_offset: Option<(i32, i32)>,
    pub core_max_mhz: Option<u32>,
    pub mem_max_mhz: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The card or driver has no such setting.
    Unsupported,
    Failed(String),
}

pub trait Card {
    fn values(&self) -> Values;
    fn ranges(&self) -> Ranges;
    fn set(&mut self, setting: Setting) -> Result<(), Refused>;
}

/// Kept while the card is changed, so that any later start can put it back.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Record {
    /// From before the first change. Missing in files of earlier versions.
    #[serde(default)]
    before: Option<Values>,
    #[serde(default)]
    core_lock: Lock,
    #[serde(default)]
    mem_lock: Lock,
    /// A change or an undo has begun and did not end well, so what the card has is uncertain.
    #[serde(default)]
    unfinished: bool,
}

/// A clock lock made here. The card cannot be asked for its locks.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Lock {
    /// There may be one. Noted before it is made, and until it is gone.
    ours: bool,
    /// The one that was made for certain.
    range: Option<(u32, u32)>,
}

type Open = dyn Fn() -> Result<Box<dyn Card>, String> + Send;

pub struct Tuner {
    state: PathBuf,
    open: Box<Open>,
}

impl Tuner {
    pub fn new(run: &Path, open: Box<Open>) -> Self {
        Self { state: run.join(STATE_FILE), open }
    }

    /// Sets the card as asked, or leaves it as it was.
    pub fn apply(&self, tuning: &GpuTuning) -> Result<(), String> {
        let known = self.record();
        if known.as_ref().is_some_and(|record| record.unfinished) {
            return Err("an earlier GPU change could not be finished; undo it first".into());
        }
        let mut card = (self.open)()?;
        let now = card.values();
        let mut record = known.clone().unwrap_or(Record { before: Some(now), ..Record::default() });
        let ranges = card.ranges();
        let wanted = plan(tuning, &ranges, &now, &record)?;
        if wanted.is_empty() {
            return Ok(());
        }
        // Without a record there would be no way back.
        let mut ahead = Record { unfinished: true, ..record.clone() };
        ahead.core_lock.ours |= wanted.iter().any(|s| matches!(s, Setting::CoreLock(_)));
        ahead.mem_lock.ours |= wanted.iter().any(|s| matches!(s, Setting::MemLock(_)));
        self.save(&ahead)?;

        let first = record.clone();
        let mut undo = Vec::new();
        for setting in wanted {
            let back = earlier(setting, &now, &ranges, &record);
            // A refused lock leaves the one there was, which may be another program's.
            let lock = matches!(setting, Setting::CoreLock(_) | Setting::MemLock(_));
            undo.extend(back.filter(|_| !lock));
            if let Err(why) = set_checked(card.as_mut(), setting) {
                let mut stuck = Vec::new();
                for setting in undo.into_iter().rev() {
                    match (set_checked(card.as_mut(), setting), setting) {
                        (Err(why), _) => stuck.push(why),
                        (Ok(()), Setting::CoreLock(_)) => record.core_lock = first.core_lock,
                        (Ok(()), Setting::MemLock(_)) => record.mem_lock = first.mem_lock,
                        _ => {}
                    }
                }
                if !stuck.is_empty() {
                    // Only the locks that are still there are ours. If this fails, the record names
                    // those that were planned too.
                    record.unfinished = true;
                    let _ = self.save(&record);
                    return Err(format!("{why}; putting it back failed: {}", stuck.join(", ")));
                }
                // If this fails, the record names too much, and a reset only does more than it must.
                let _ = match &known {
                    Some(known) => self.save(known),
                    None => fs::remove_file(&self.state).map_err(|e| e.to_string()),
                };
                return Err(format!(
                    "{why}; the earlier settings were put back, as far as the driver tells them"
                ));
            }
            undo.extend(back.filter(|_| lock));
            match setting {
                Setting::CoreLock(range) => record.core_lock = Lock { ours: range.is_some(), range },
                Setting::MemLock(range) => record.mem_lock = Lock { ours: range.is_some(), range },
                _ => {}
            }
        }
        self.save(&record).map_err(|e| format!("the tuning is on and can be undone, but {e}"))
    }

    /// Puts the card back to before the first change, or to the driver's defaults if that is not
    /// known. Without a change made here the driver is not even opened. Every setting is tried; the
    /// record stays until all of them worked.
    pub fn reset(&self) -> Result<(), String> {
        if !self.state.exists() {
            return Ok(());
        }
        let mut card = (self.open)()?;
        let record = Record { unfinished: true, ..self.record().unwrap_or_default() };
        // Not worth giving up the undo for.
        let _ = self.save(&record);
        let unknown = record.before.is_none();
        let before = record.before.unwrap_or_default();
        let power = before.power_mw.or(card.ranges().default_power_mw);
        let now = card.values();
        let settings = [
            (unknown || record.core_lock.ours).then_some(Setting::CoreLock(None)),
            (unknown || record.mem_lock.ours).then_some(Setting::MemLock(None)),
            Some(Setting::CoreOffset(before.core_offset.unwrap_or(0))),
            Some(Setting::MemOffset(before.mem_offset.unwrap_or(0))),
            power.map(Setting::PowerMw),
            before.persistence.map(Setting::Persistence),
        ];
        let failed: Vec<_> = settings
            .into_iter()
            .flatten()
            .filter(|setting| !is_set(*setting, &now, 0))
            .filter_map(|setting| set_checked(card.as_mut(), setting).err())
            .collect();
        if !failed.is_empty() {
            return Err(failed.join(", "));
        }
        match fs::remove_file(&self.state) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", self.state.display()))
            }
            _ => Ok(()),
        }
    }

    /// An unreadable record still tells that something was changed.
    fn record(&self) -> Option<Record> {
        let bytes = fs::read(&self.state).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap_or_default())
    }

    fn save(&self, record: &Record) -> Result<(), String> {
        let part = self.state.with_extension("part");
        serde_json::to_vec(record)
            .map_err(std::io::Error::from)
            .and_then(|bytes| fs::write(&part, bytes))
            .and_then(|()| fs::rename(&part, &self.state))
            .map_err(|e| format!("could not note the earlier settings in {}: {e}", self.state.display()))
    }
}

/// The settings that have to change, in order. Values out of range are refused, not adjusted.
fn plan(tuning: &GpuTuning, ranges: &Ranges, now: &Values, record: &Record) -> Result<Vec<Setting>, String> {
    let core = overlap(CORE_OFFSET, ranges.core_offset);
    let mem = overlap(MEM_OFFSET, ranges.mem_offset);
    within("core offset", tuning.core_offset_mhz, core, "MHz")?;
    within("memory offset", tuning.mem_offset_mhz, mem, "MHz")?;
    let core_range = (MIN_CORE_MHZ, ranges.core_max_mhz.unwrap_or(MAX_MHZ));
    let mem_range = (MIN_MEM_MHZ, ranges.mem_max_mhz.unwrap_or(MAX_MHZ));
    let core_lock = lock("core", tuning.locked_core_min_mhz, tuning.locked_core_max_mhz, core_range)?;
    let mem_lock = lock("memory", tuning.locked_mem_min_mhz, tuning.locked_mem_max_mhz, mem_range)?;

    let mut wanted = vec![Setting::Persistence(tuning.persistence)];
    wanted.extend(power(tuning.power_w, ranges, now)?.map(Setting::PowerMw));
    wanted.push(Setting::CoreOffset(tuning.core_offset_mhz));
    wanted.push(Setting::MemOffset(tuning.mem_offset_mhz));
    wanted.retain(|setting| !is_set(*setting, now, 0));
    // Nobody can see a lock another program made, so it is only taken away if it was made here.
    if core_lock.is_some() || record.core_lock.ours {
        wanted.push(Setting::CoreLock(core_lock));
    }
    if mem_lock.is_some() || record.mem_lock.ours {
        wanted.push(Setting::MemLock(mem_lock));
    }
    Ok(wanted)
}

/// The power limit to set in milliwatts, if it has to change.
fn power(watts: u32, ranges: &Ranges, now: &Values) -> Result<Option<u32>, String> {
    let is = |mw: Option<u32>| mw.is_some_and(|mw| mw / 1000 == watts);
    if is(now.power_mw) {
        return Ok(None);
    }
    let range = match ranges.power_mw {
        Some((lo, hi)) if lo >= hi => {
            // Shown as fixed, so whatever is asked for along with other settings is that value.
            return if is(Some(lo)) || is(ranges.default_power_mw) {
                Ok(None)
            } else {
                Err(format!("the power limit is locked at {} W on this GPU", lo / 1000))
            };
        }
        Some((lo, hi)) => ((lo / 1000).max(MIN_POWER_W.min(hi / 1000)), hi / 1000),
        // Nothing is known about power here, so nothing could be chosen either.
        None if now.power_mw.is_none() => return Ok(None),
        None => (MIN_POWER_W, MAX_POWER_W),
    };
    within("power limit", watts, range, "W")?;
    Ok(Some(watts * 1000))
}

fn lock(
    what: &str,
    min: Option<u32>,
    max: Option<u32>,
    range: (u32, u32),
) -> Result<Option<(u32, u32)>, String> {
    match (min, max) {
        (None, None) => Ok(None),
        (Some(lo), Some(hi)) if 0 < lo && lo <= hi => {
            within(&format!("locked {what} clock"), lo, range, "MHz")?;
            within(&format!("locked {what} clock"), hi, range, "MHz")?;
            Ok(Some((lo, hi)))
        }
        _ => Err(format!("locked {what} clocks need a positive min and a max that is not lower")),
    }
}

/// The part of `cap` the driver allows too. No offset at all if there is none.
fn overlap(cap: (i32, i32), driver: Option<(i32, i32)>) -> (i32, i32) {
    let (lo, hi) = driver.map_or(cap, |(lo, hi)| (lo.max(cap.0), hi.min(cap.1)));
    if lo <= hi {
        (lo, hi)
    } else {
        (0, 0)
    }
}

fn within<T: PartialOrd + Display>(what: &str, value: T, (lo, hi): (T, T), unit: &str) -> Result<(), String> {
    if lo <= value && value <= hi {
        Ok(())
    } else {
        Err(format!("{what} of {value} {unit} is outside {lo} to {hi} {unit}"))
    }
}

/// What `setting` was before, or the driver's default where it does not say.
fn earlier(setting: Setting, now: &Values, ranges: &Ranges, record: &Record) -> Option<Setting> {
    Some(match setting {
        Setting::Persistence(_) => Setting::Persistence(now.persistence.unwrap_or(false)),
        Setting::PowerMw(_) => Setting::PowerMw(now.power_mw.or(ranges.default_power_mw)?),
        Setting::CoreOffset(_) => Setting::CoreOffset(now.core_offset.unwrap_or(0)),
        Setting::MemOffset(_) => Setting::MemOffset(now.mem_offset.unwrap_or(0)),
        Setting::CoreLock(_) => Setting::CoreLock(record.core_lock.range),
        Setting::MemLock(_) => Setting::MemLock(record.mem_lock.range),
    })
}

/// Whether the card reports `setting`, give or take `slack` MHz or mW.
fn is_set(setting: Setting, now: &Values, slack: u32) -> bool {
    match setting {
        Setting::Persistence(on) => now.persistence == Some(on),
        Setting::PowerMw(mw) => now.power_mw.is_some_and(|is| is.abs_diff(mw) <= slack),
        Setting::CoreOffset(mhz) => now.core_offset.is_some_and(|is| is.abs_diff(mhz) <= slack),
        Setting::MemOffset(mhz) => now.mem_offset.is_some_and(|is| is.abs_diff(mhz) <= slack),
        Setting::CoreLock(_) | Setting::MemLock(_) => false,
    }
}

/// Sets one thing and reads it back, where it can be read.
fn set_checked(card: &mut dyn Card, setting: Setting) -> Result<(), String> {
    let (what, neutral) = match setting {
        Setting::Persistence(on) => ("persistence mode", !on),
        // A limit that cannot be changed is at its default.
        Setting::PowerMw(mw) => ("power limit", card.ranges().default_power_mw == Some(mw)),
        Setting::CoreOffset(mhz) => ("core offset", mhz == 0),
        Setting::MemOffset(mhz) => ("memory offset", mhz == 0),
        Setting::CoreLock(lock) => ("locked core clocks", lock.is_none()),
        Setting::MemLock(lock) => ("locked memory clocks", lock.is_none()),
    };
    match card.set(setting) {
        Ok(()) => {}
        // Nothing to switch off, so it is as asked.
        Err(Refused::Unsupported) if neutral => return Ok(()),
        Err(Refused::Unsupported) => return Err(format!("{what}: not supported by this GPU")),
        Err(Refused::Failed(why)) => return Err(format!("{what}: {why}")),
    }
    // Drivers round to their own steps.
    let slack = if matches!(setting, Setting::PowerMw(_)) { 1000 } else { 15 };
    let now = card.values();
    let readable = match setting {
        Setting::Persistence(_) => now.persistence.is_some(),
        Setting::PowerMw(_) => now.power_mw.is_some(),
        Setting::CoreOffset(_) => now.core_offset.is_some(),
        Setting::MemOffset(_) => now.mem_offset.is_some(),
        Setting::CoreLock(_) | Setting::MemLock(_) => false,
    };
    if readable && !is_set(setting, &now, slack) {
        return Err(format!("{what}: the driver accepted it but did not change it"));
    }
    Ok(())
}
