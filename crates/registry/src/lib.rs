//! Declarative TOML device descriptor registry.
//! Built-in descriptors are compiled in and can be extended by user TOML files
//! in `$XDG_CONFIG_HOME/skysworthlabs/devices/*.toml`.
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceDescriptor {
    pub device: DeviceMeta,
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceMeta {
    pub id: String,
    pub name: String,
    pub category: String,
    pub protocol: String,
    #[serde(default)]
    pub vendor_id: Option<String>,
    #[serde(default)]
    pub product_ids: Vec<String>,
    #[serde(default)]
    pub bt_name_patterns: Vec<String>,
    #[serde(default)]
    pub rfcomm_channel: Option<u8>,
    #[serde(default)]
    pub route: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub onboard_profiles: bool,
    #[serde(default)]
    pub per_key_rgb: bool,
    #[serde(default)]
    pub effect_rgb: bool,
    #[serde(default)]
    pub battery_sysfs: bool,
    #[serde(default)]
    pub led_sysfs: bool,
    #[serde(default)]
    pub adaptive_triggers: bool,
    #[serde(default)]
    pub zones: Vec<String>,
    #[serde(default)]
    pub button_labels: Vec<String>,
    #[serde(default)]
    pub anc_modes: Vec<String>,
    #[serde(default)]
    pub eq_bands: Option<u8>,
}

const BUILTIN_TOMLS: &[&str] = &[
    include_str!("../../../registry/devices/logitech-g502-hero.toml"),
    include_str!("../../../registry/devices/logitech-g512-carbon.toml"),
    include_str!("../../../registry/devices/soundcore-space-q45.toml"),
    include_str!("../../../registry/devices/sony-dualsense.toml"),
];

#[derive(Debug, Clone, Default)]
pub struct Registry {
    entries: Vec<DeviceDescriptor>,
}

impl Registry {
    pub fn load(user_dir: Option<&Path>) -> Self {
        let mut entries = Vec::new();
        for raw in BUILTIN_TOMLS {
            if let Ok(desc) = toml::from_str::<DeviceDescriptor>(raw) {
                entries.push(desc);
            }
        }
        if let Some(dir) = user_dir {
            if let Ok(read_dir) = fs::read_dir(dir) {
                let mut paths: Vec<_> = read_dir.flatten().map(|e| e.path()).collect();
                paths.sort();
                for path in paths {
                    if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                        continue;
                    }
                    if let Ok(raw) = fs::read_to_string(&path) {
                        match toml::from_str::<DeviceDescriptor>(&raw) {
                            Ok(desc) => {
                                entries.retain(|e| e.device.id != desc.device.id);
                                entries.push(desc);
                            }
                            Err(e) => eprintln!("ignoring invalid device descriptor {}: {e}", path.display()),
                        }
                    }
                }
            }
        }
        Self { entries }
    }

    pub fn entries(&self) -> &[DeviceDescriptor] {
        &self.entries
    }

    pub fn lookup_usb(&self, vid: &str, pid: &str) -> Option<&DeviceDescriptor> {
        let vid = vid.trim_start_matches("0x").to_ascii_lowercase();
        let pid = pid.trim_start_matches("0x").to_ascii_lowercase();
        self.entries.iter().find(|d| {
            d.device
                .vendor_id
                .as_deref()
                .is_some_and(|v| v.trim_start_matches("0x").eq_ignore_ascii_case(&vid))
                && d.device.product_ids.iter().any(|p| p.trim_start_matches("0x").eq_ignore_ascii_case(&pid))
        })
    }

    pub fn lookup_bt_name(&self, name: &str) -> Option<&DeviceDescriptor> {
        let lower = name.to_ascii_lowercase();
        self.entries
            .iter()
            .find(|d| d.device.bt_name_patterns.iter().any(|pat| lower.contains(&pat.to_ascii_lowercase())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_builtin_descriptors_and_matches_usb_and_bt() {
        let reg = Registry::load(None);
        assert!(reg.entries().len() >= 4);
        let mouse = reg.lookup_usb("046D", "C08B").unwrap();
        assert_eq!(mouse.device.route.as_deref(), Some("#/mouse"));
        assert_eq!(mouse.capabilities.button_labels.len(), 11);

        let hs = reg.lookup_bt_name("soundcore Space Q45").unwrap();
        assert_eq!(hs.device.rfcomm_channel, Some(15));
    }

    #[test]
    fn user_override_replaces_builtin_descriptor() {
        let dir = std::env::temp_dir().join(format!("sl-reg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("custom-mouse.toml"),
            r##"
[device]
id = "custom-logi-mouse"
name = "Logitech G Pro X Superlight"
category = "mouse"
protocol = "hidpp20"
vendor_id = "046d"
product_ids = ["c094"]
route = "#/mouse"
"##,
        )
        .unwrap();
        let reg = Registry::load(Some(&dir));
        assert_eq!(reg.lookup_usb("046d", "c094").unwrap().device.name, "Logitech G Pro X Superlight");
        let _ = fs::remove_dir_all(&dir);
    }
}
