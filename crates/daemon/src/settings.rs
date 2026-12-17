//! Unprivileged system settings: battery health, firmware updates, sched-ext, and preferences.
use crate::{dbus, root_client};
use serde::{Deserialize, Serialize};
use skysworthlabs_common::{BatteryHealth, FirmwareUpdate, SettingsView};
use std::fs;
use std::path::{Path, PathBuf};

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
        let tmp = self.file.with_extension("tmp");
        fs::write(&tmp, json).map_err(|e| format!("could not save settings: {e}"))?;
        fs::rename(&tmp, &self.file).map_err(|e| format!("could not save settings: {e}"))?;
        self.notifications = enabled;
        Ok(self.read())
    }

    pub fn read(&self) -> SettingsView {
        let battery = find_battery(&self.sys);
        let (firmware_updates, firmware_error) = dbus::get_fwupd_updates();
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

/// Discovers any system battery (`BAT0`, `BAT1`, `BATT`, etc.) via `/sys/class/power_supply/*`.
pub fn find_battery(sys: &Path) -> Option<BatteryHealth> {
    let ps = sys.join("class/power_supply");
    let mut candidates: Vec<PathBuf> = fs::read_dir(&ps)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let fname = p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            if fname.starts_with("ps-controller-") || fname.starts_with("hid-") || fname.starts_with("hidpp_")
            {
                return false;
            }
            let is_bat = fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery");
            let is_device_scope = fs::read_to_string(p.join("scope")).is_ok_and(|s| s.trim() == "Device");
            is_bat && !is_device_scope && p.join("capacity").exists()
        })
        .collect();
    candidates.sort();
    candidates.into_iter().find_map(|dir| read_battery(&dir))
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
    let charge_full_uah = read_u64(&bat_dir.join("charge_full"));
    let charge_design_uah = read_u64(&bat_dir.join("charge_full_design"));
    let voltage_uv =
        read_u64(&bat_dir.join("voltage_min_design")).or_else(|| read_u64(&bat_dir.join("voltage_now")));

    let health_pct = match (full_uwh, design_uwh) {
        (Some(f), Some(d)) if d > 0 => Some((f as f32 / d as f32) * 100.0),
        _ => match (charge_full_uah, charge_design_uah) {
            (Some(f), Some(d)) if d > 0 => Some((f as f32 / d as f32) * 100.0),
            _ => None,
        },
    };
    let to_wh = |uwh: Option<u64>, uah: Option<u64>| -> Option<f32> {
        uwh.map(|v| v as f32 / 1_000_000.0).or_else(|| {
            let (c, v) = (uah?, voltage_uv?);
            Some((c as f64 * v as f64 / 1_000_000_000_000.0) as f32)
        })
    };
    Some(BatteryHealth {
        status,
        capacity_pct,
        cycle_count,
        health_pct,
        energy_full_wh: to_wh(full_uwh, charge_full_uah),
        energy_design_wh: to_wh(design_uwh, charge_design_uah),
    })
}

fn read_scheduler(sys: &Path) -> Option<String> {
    let ops = fs::read_to_string(sys.join("kernel/sched_ext/root/ops")).ok()?;
    let ops = ops.trim();
    (!ops.is_empty()).then(|| ops.to_string())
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
    fn discovers_non_bat0_power_supply() {
        let dir = std::env::temp_dir().join(format!("sl-bat-disc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bat1 = dir.join("class/power_supply/BAT1");
        fs::create_dir_all(&bat1).unwrap();
        fs::write(bat1.join("type"), "Battery\n").unwrap();
        fs::write(bat1.join("status"), "Discharging\n").unwrap();
        fs::write(bat1.join("capacity"), "82\n").unwrap();

        let found = find_battery(&dir).unwrap();
        assert_eq!(found.status, "Discharging");
        assert_eq!(found.capacity_pct, 82);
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

    #[test]
    fn calculates_charge_full_health_and_ignores_peripheral_batteries() {
        let dir = std::env::temp_dir().join(format!("sl-bat-charge-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mouse = dir.join("class/power_supply/hidpp_battery_0");
        fs::create_dir_all(&mouse).unwrap();
        fs::write(mouse.join("type"), "Battery\n").unwrap();
        fs::write(mouse.join("scope"), "Device\n").unwrap();
        fs::write(mouse.join("status"), "Discharging\n").unwrap();
        fs::write(mouse.join("capacity"), "50\n").unwrap();
        // Desktop with only a peripheral battery returns None.
        assert!(find_battery(&dir).is_none());

        let bat1 = dir.join("class/power_supply/BAT1");
        fs::create_dir_all(&bat1).unwrap();
        fs::write(bat1.join("type"), "Battery\n").unwrap();
        fs::write(bat1.join("status"), "Not charging\n").unwrap();
        fs::write(bat1.join("capacity"), "80\n").unwrap();
        fs::write(bat1.join("charge_full"), "4200000\n").unwrap();
        fs::write(bat1.join("charge_full_design"), "4600000\n").unwrap();
        fs::write(bat1.join("voltage_min_design"), "11400000\n").unwrap();

        let bat = find_battery(&dir).unwrap();
        assert_eq!(bat.status, "Not charging");
        assert!((bat.health_pct.unwrap() - 91.304).abs() < 0.1);
        assert!((bat.energy_full_wh.unwrap() - 47.88).abs() < 0.1);
        assert!((bat.energy_design_wh.unwrap() - 52.44).abs() < 0.1);
        let _ = fs::remove_dir_all(&dir);
    }
}
