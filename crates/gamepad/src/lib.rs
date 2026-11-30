//! Non-invasive controller discovery (DualSense / DualShock / generic evdev).
//! Reads kernel `power_supply` and `leds` sysfs nodes so Steam Input / Proton never lose device access.
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamepadInfo {
    pub name: String,
    pub vendor_id: String,
    pub product_id: String,
    pub is_dualsense: bool,
    pub battery_pct: Option<u8>,
    pub battery_status: Option<String>,
    pub has_lightbar: bool,
}

pub fn discover_gamepads(sys: &Path, proc: &Path) -> Vec<GamepadInfo> {
    let mut out = Vec::new();
    let Ok(input_text) = fs::read_to_string(proc.join("bus/input/devices")) else {
        return out;
    };
    let (bat_pct, bat_status) = read_playstation_battery(sys);
    let has_lightbar = has_playstation_leds(sys);

    for block in input_text.split("\n\n") {
        let mut name = None;
        let mut handlers = "";
        let mut vid = String::new();
        let mut pid = String::new();
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("I: ") {
                for tok in rest.split_whitespace() {
                    if let Some(v) = tok.strip_prefix("Vendor=") {
                        vid = v.to_ascii_lowercase();
                    } else if let Some(p) = tok.strip_prefix("Product=") {
                        pid = p.to_ascii_lowercase();
                    }
                }
            } else if let Some(rest) = line.strip_prefix("N: Name=\"") {
                name = rest.strip_suffix('"').map(str::to_string);
            } else if let Some(rest) = line.strip_prefix("H: Handlers=") {
                handlers = rest;
            }
        }
        let Some(name) = name else { continue };
        if !handlers.split_whitespace().any(|h| h.starts_with("js")) {
            continue;
        }
        // Ignore motion-sensor / touchpad companion nodes of DualSense so each controller appears once.
        let lower = name.to_ascii_lowercase();
        if lower.contains("motion sensors") || lower.contains("touchpad") {
            continue;
        }
        let is_dualsense = vid == "054c" && (pid == "0ce6" || pid == "0df2");
        out.push(GamepadInfo {
            name,
            vendor_id: vid,
            product_id: pid,
            is_dualsense,
            battery_pct: if is_dualsense { bat_pct } else { None },
            battery_status: if is_dualsense { bat_status.clone() } else { None },
            has_lightbar: is_dualsense && has_lightbar,
        });
    }
    out
}

fn read_playstation_battery(sys: &Path) -> (Option<u8>, Option<String>) {
    let Ok(entries) = fs::read_dir(sys.join("class/power_supply")) else {
        return (None, None);
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if !fname.starts_with("ps-controller-battery-") {
            continue;
        }
        let p = entry.path();
        let pct = fs::read_to_string(p.join("capacity")).ok().and_then(|s| s.trim().parse::<u8>().ok());
        let status = fs::read_to_string(p.join("status")).ok().map(|s| s.trim().to_string());
        return (pct, status);
    }
    (None, None)
}

fn has_playstation_leds(sys: &Path) -> bool {
    let Ok(entries) = fs::read_dir(sys.join("class/leds")) else {
        return false;
    };
    entries.flatten().any(|e| e.file_name().to_string_lossy().contains("rgb:indicator"))
}

/// Encodes a DualSense USB Output Report (`0x02`, 48 bytes) for lightbar RGB and player LEDs.
pub fn encode_dualsense_usb_leds(rgb: [u8; 3], player_leds: u8) -> [u8; 48] {
    let mut report = [0u8; 48];
    report[0] = 0x02; // USB output report ID
    report[2] = 0x04 | 0x10; // valid_flag1: lightbar_control | player_leds_control
    report[44] = player_leds & 0x1F;
    report[45] = rgb[0];
    report[46] = rgb[1];
    report[47] = rgb[2];
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_dualsense_and_filters_subnodes() {
        let dir = std::env::temp_dir().join(format!("sl-pad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sys = dir.join("sys");
        let proc = dir.join("proc");
        fs::create_dir_all(sys.join("class/power_supply/ps-controller-battery-aa:bb")).unwrap();
        fs::write(sys.join("class/power_supply/ps-controller-battery-aa:bb/capacity"), "85\n").unwrap();
        fs::write(sys.join("class/power_supply/ps-controller-battery-aa:bb/status"), "Discharging\n")
            .unwrap();
        fs::create_dir_all(sys.join("class/leds/input5:rgb:indicator")).unwrap();

        fs::create_dir_all(proc.join("bus/input")).unwrap();
        fs::write(
            proc.join("bus/input/devices"),
            "I: Bus=0003 Vendor=054c Product=0ce6 Version=8111\nN: Name=\"Sony Interactive Entertainment DualSense Wireless Controller\"\nH: Handlers=event12 js0\n\nI: Bus=0003 Vendor=054c Product=0ce6 Version=8111\nN: Name=\"Sony Interactive Entertainment DualSense Wireless Controller Motion Sensors\"\nH: Handlers=event13 js1\n\n",
        )
        .unwrap();

        let pads = discover_gamepads(&sys, &proc);
        assert_eq!(pads.len(), 1);
        assert!(pads[0].is_dualsense);
        assert_eq!(pads[0].battery_pct, Some(85));
        assert!(pads[0].has_lightbar);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn encodes_dualsense_usb_led_report() {
        let r = encode_dualsense_usb_leds([10, 20, 30], 0x04);
        assert_eq!(r[0], 0x02);
        assert_eq!(r[44], 0x04);
        assert_eq!(&r[45..48], &[10, 20, 30]);
    }
}
