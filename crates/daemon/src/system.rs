//! Rootless system form-factor (`Desktop` vs `Laptop`) and friendly name detection.
use skysworthlabs_common::ChassisKind;
use std::fs;
use std::path::Path;

const GENERIC_DMI_NAMES: &[&str] = &[
    "system product name",
    "to be filled by o.e.m.",
    "default string",
    "not specified",
    "not applicable",
    "sku",
    "none",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemIdentity {
    pub name: String,
    pub chassis: ChassisKind,
}

pub fn detect_system(sys: &Path, proc: &Path) -> SystemIdentity {
    let chassis = detect_chassis(sys, proc);
    let name = detect_name(sys, chassis);
    SystemIdentity { name, chassis }
}

pub fn detect_chassis(sys: &Path, proc: &Path) -> ChassisKind {
    let dmi = sys.join("class/dmi/id");
    if let Some(code) = read_trimmed(&dmi.join("chassis_type")).and_then(|s| s.parse::<u16>().ok()) {
        match code {
            // Portable, Laptop, Notebook, Hand Held, Sub Notebook, Tablet, Convertible, Detachable
            8 | 9 | 10 | 11 | 14 | 30 | 31 | 32 => return ChassisKind::Laptop,
            // Desktop, Low Profile, Pizza Box, Mini Tower, Tower, All-in-One, Space-saving, Lunch Box, Server, Rack, Sealed-case, Mini PC, Stick PC
            3 | 4 | 5 | 6 | 7 | 13 | 15 | 16 | 17 | 23 | 24 | 35 | 36 => return ChassisKind::Desktop,
            _ => {}
        }
    }

    if has_system_battery(sys) || has_lid_switch(sys, proc) || has_internal_panel(sys) {
        return ChassisKind::Laptop;
    }

    if dmi.join("board_name").exists() || dmi.join("product_name").exists() {
        return ChassisKind::Desktop;
    }

    ChassisKind::Unknown
}

fn has_system_battery(sys: &Path) -> bool {
    let Ok(entries) = fs::read_dir(sys.join("class/power_supply")) else {
        return false;
    };
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.starts_with("ps-controller-") || fname.starts_with("hid-") || fname.starts_with("hidpp_") {
            continue;
        }
        let path = entry.path();
        let is_bat = read_trimmed(&path.join("type")).as_deref() == Some("Battery");
        let is_device_scope = read_trimmed(&path.join("scope")).as_deref() == Some("Device");
        if is_bat && !is_device_scope {
            return true;
        }
    }
    false
}

fn has_lid_switch(_sys: &Path, proc: &Path) -> bool {
    if proc.join("acpi/button/lid").is_dir() {
        return true;
    }
    fs::read_to_string(proc.join("bus/input/devices"))
        .map(|text| text.contains("Lid Switch"))
        .unwrap_or(false)
}

fn has_internal_panel(sys: &Path) -> bool {
    if fs::read_dir(sys.join("class/backlight")).ok().is_some_and(|mut d| d.next().is_some()) {
        return true;
    }
    fs::read_dir(sys.join("class/drm")).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((_, conn)) = name.split_once('-') else {
                return false;
            };
            (conn.starts_with("eDP") || conn.starts_with("LVDS") || conn.starts_with("DSI"))
                && read_trimmed(&e.path().join("status")).as_deref() == Some("connected")
        })
    })
}

fn detect_name(sys: &Path, chassis: ChassisKind) -> String {
    let dmi = sys.join("class/dmi/id");
    if let Some(prod) = read_trimmed(&dmi.join("product_name")).filter(|s| !is_generic_dmi(s)) {
        return prod;
    }
    let board = read_trimmed(&dmi.join("board_name")).filter(|s| !is_generic_dmi(s));
    let vendor = read_trimmed(&dmi.join("board_vendor"))
        .or_else(|| read_trimmed(&dmi.join("sys_vendor")))
        .filter(|s| !is_generic_dmi(s));
    match (vendor, board) {
        (Some(v), Some(b)) if !b.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) => {
            format!("{v} {b}")
        }
        (_, Some(b)) => b,
        (Some(v), None) => v,
        (None, None) => match chassis {
            ChassisKind::Desktop => "Desktop PC".to_string(),
            ChassisKind::Laptop | ChassisKind::Unknown => "Laptop".to_string(),
        },
    }
}

fn is_generic_dmi(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.is_empty() || GENERIC_DMI_NAMES.iter().any(|g| lower == *g)
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_sys(tag: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("sl-sys-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let sys = root.join("sys");
        let proc = root.join("proc");
        fs::create_dir_all(sys.join("class/dmi/id")).unwrap();
        fs::create_dir_all(&proc).unwrap();
        (root, sys, proc)
    }

    #[test]
    fn detects_desktop_from_dmi_and_uses_board_name_fallback() {
        let (root, sys, proc) = tmp_sys("desktop");
        fs::write(sys.join("class/dmi/id/chassis_type"), "3\n").unwrap();
        fs::write(sys.join("class/dmi/id/product_name"), "System Product Name\n").unwrap();
        fs::write(sys.join("class/dmi/id/board_vendor"), "ASUSTeK\n").unwrap();
        fs::write(sys.join("class/dmi/id/board_name"), "ROG STRIX B650E-F\n").unwrap();
        // Plugged-in DualSense battery must NOT make a desktop look like a laptop.
        let ps = sys.join("class/power_supply/ps-controller-battery-aa");
        fs::create_dir_all(&ps).unwrap();
        fs::write(ps.join("type"), "Battery\n").unwrap();

        let info = detect_system(&sys, &proc);
        assert_eq!(info.chassis, ChassisKind::Desktop);
        assert_eq!(info.name, "ASUSTeK ROG STRIX B650E-F");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn detects_laptop_from_dmi_or_system_battery() {
        let (root, sys, proc) = tmp_sys("laptop");
        fs::write(sys.join("class/dmi/id/chassis_type"), "10\n").unwrap();
        fs::write(sys.join("class/dmi/id/product_name"), "Victus by HP Gaming Laptop\n").unwrap();

        let info = detect_system(&sys, &proc);
        assert_eq!(info.chassis, ChassisKind::Laptop);
        assert_eq!(info.name, "Victus by HP Gaming Laptop");

        // Test fallback when chassis_type is "Other" (1) but BAT0 exists.
        fs::write(sys.join("class/dmi/id/chassis_type"), "1\n").unwrap();
        let bat = sys.join("class/power_supply/BAT0");
        fs::create_dir_all(&bat).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        assert_eq!(detect_chassis(&sys, &proc), ChassisKind::Laptop);
        let _ = fs::remove_dir_all(&root);
    }
}
