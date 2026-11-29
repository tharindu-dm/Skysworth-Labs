//! Unprivileged system settings: battery health, firmware updates, sched-ext, and preferences.
use crate::root_client;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use strikelabs_common::{BatteryHealth, FirmwareUpdate, SettingsView};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoredSettings {
    notifications: bool,
}

pub struct SettingsManager {
    sys: PathBuf,
    file: PathBuf,
    root: Option<PathBuf>,
    notifications: bool,
}

impl SettingsManager {
    pub fn new(sys: PathBuf, file: PathBuf, root: Option<PathBuf>) -> Self {
        let notifications = fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<StoredSettings>(&t).ok())
            .map(|s| s.notifications)
            .unwrap_or(true);
        Self { sys, file, root, notifications }
    }

    pub fn set_notifications(&mut self, enabled: bool) -> Result<SettingsView, String> {
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("could not create settings dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&StoredSettings { notifications: enabled })
            .map_err(|e| format!("could not encode settings: {e}"))?;
        fs::write(&self.file, json).map_err(|e| format!("could not save settings: {e}"))?;
        self.notifications = enabled;
        Ok(self.read())
    }

    pub fn read(&self) -> SettingsView {
        let battery = read_battery(&self.sys.join("class/power_supply/BAT0"));
        let (firmware_updates, firmware_error) = read_fwupd();
        let scheduler = read_scheduler(&self.sys);
        let (root_version, root_error) = match &self.root {
            Some(sock) => match root_client::status(sock) {
                Ok(s) => (Some(format!("{} (v{})", s.version, s.protocol)), None),
                Err(e) => (None, Some(e)),
            },
            None => (None, Some(root_client::NOT_INSTALLED.into())),
        };
        SettingsView {
            battery,
            firmware_updates,
            firmware_error,
            scheduler,
            notifications: self.notifications,
            root_version,
            root_error,
        }
    }
}

pub fn read_battery(bat_dir: &Path) -> Option<BatteryHealth> {
    if !bat_dir.exists() {
        return None;
    }
    let status = fs::read_to_string(bat_dir.join("status")).ok()?.trim().to_string();
    let capacity_pct = read_u32(&bat_dir.join("capacity"))?;
    let cycle_count = read_u32(&bat_dir.join("cycle_count"));
    let full_uwh = read_u64(&bat_dir.join("energy_full"));
    let design_uwh = read_u64(&bat_dir.join("energy_full_design"));
    let health_pct = match (full_uwh, design_uwh) {
        (Some(f), Some(d)) if d > 0 => Some((f as f32 / d as f32) * 100.0),
        _ => None,
    };
    Some(BatteryHealth {
        status,
        capacity_pct,
        cycle_count,
        health_pct,
        energy_full_wh: full_uwh.map(|v| v as f32 / 1_000_000.0),
        energy_design_wh: design_uwh.map(|v| v as f32 / 1_000_000.0),
    })
}

fn read_scheduler(sys: &Path) -> Option<String> {
    if let Ok(ops) = fs::read_to_string(sys.join("kernel/sched_ext/root/ops")) {
        let ops = ops.trim();
        if !ops.is_empty() {
            return Some(ops.to_string());
        }
    }
    let out = Command::new("timeout").args(["2", "scxctl", "get"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

fn read_fwupd() -> (Vec<FirmwareUpdate>, Option<String>) {
    let Ok(out) = Command::new("timeout").args(["5", "fwupdmgr", "get-updates", "--json"]).output() else {
        return (Vec::new(), Some("fwupdmgr is not available".into()));
    };
    // fwupdmgr exits 2 when there are simply no updates available.
    if !out.status.success() && out.status.code() != Some(2) {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return (Vec::new(), Some(if err.is_empty() { "fwupdmgr failed".into() } else { err }));
    }
    (parse_fwupd_json(&String::from_utf8_lossy(&out.stdout)), None)
}

pub fn parse_fwupd_json(text: &str) -> Vec<FirmwareUpdate> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text) else {
        return Vec::new();
    };
    let Some(devices) = val.get("Devices").and_then(|d| d.as_array()) else {
        return Vec::new();
    };
    let mut updates = Vec::new();
    for dev in devices {
        let dev_name = dev.get("Name").and_then(|v| v.as_str()).unwrap_or("Device").to_string();
        let current = dev.get("Version").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let Some(releases) = dev.get("Releases").and_then(|r| r.as_array()) else {
            continue;
        };
        if let Some(rel) = releases.first() {
            let latest = rel.get("Version").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let rel_name = rel.get("Name").and_then(|v| v.as_str()).unwrap_or(&dev_name).to_string();
            if !latest.is_empty() && latest != current {
                updates.push(FirmwareUpdate {
                    device: dev_name,
                    name: rel_name,
                    current_version: current,
                    latest_version: latest,
                });
            }
        }
    }
    updates
}

fn read_u32(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_battery_health() {
        let dir = std::env::temp_dir().join(format!("sl-bat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("status"), "Full\n").unwrap();
        fs::write(dir.join("capacity"), "100\n").unwrap();
        fs::write(dir.join("cycle_count"), "37\n").unwrap();
        fs::write(dir.join("energy_full"), "67159000\n").unwrap();
        fs::write(dir.join("energy_full_design"), "70070000\n").unwrap();

        let bat = read_battery(&dir).unwrap();
        assert_eq!(bat.status, "Full");
        assert_eq!(bat.capacity_pct, 100);
        assert_eq!(bat.cycle_count, Some(37));
        assert!((bat.health_pct.unwrap() - 95.845).abs() < 0.1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_fwupd_updates_json() {
        let json = r#"{
            "Devices": [{
                "Name": "System Firmware",
                "Version": "F.20",
                "Releases": [{ "Name": "HP BIOS Update", "Version": "F.22" }]
            }]
        }"#;
        let list = parse_fwupd_json(json);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].device, "System Firmware");
        assert_eq!(list[0].current_version, "F.20");
        assert_eq!(list[0].latest_version, "F.22");
    }
}
