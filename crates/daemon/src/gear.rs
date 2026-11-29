//! Unprivileged hardware inventory for the My Gear page.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use strikelabs_common::{BluetoothDevice, DisplayInfo, DriveInfo, Gear, InputDevice, UsbNode};

pub struct GearReader {
    sys: PathBuf,
    proc: PathBuf,
}

impl Default for GearReader {
    fn default() -> Self {
        Self::new("/sys".into(), "/proc".into())
    }
}

impl GearReader {
    pub fn new(sys: PathBuf, proc: PathBuf) -> Self {
        Self { sys, proc }
    }

    pub fn read(&self) -> Gear {
        Gear {
            usb: self.read_usb_tree(),
            displays: self.read_displays(),
            drives: self.read_drives(),
            bluetooth: read_bluetooth(),
            inputs: self.read_inputs(),
        }
    }

    pub fn read_usb_tree(&self) -> Vec<UsbNode> {
        let Ok(entries) = fs::read_dir(self.sys.join("bus/usb/devices")) else {
            return Vec::new();
        };
        let mut flat = BTreeMap::new();
        for entry in entries.flatten() {
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            // Skip interface entries like "3-4:1.0"; keep device entries ("usb1", "3-4", "3-4.3").
            if dir_name.contains(':') {
                continue;
            }
            let p = entry.path();
            let Some(bus) = read_num::<u8>(&p.join("busnum")) else { continue };
            let Some(dev) = read_num::<u8>(&p.join("devnum")) else { continue };
            let vendor_id = read_trimmed(&p.join("idVendor")).unwrap_or_default();
            let product_id = read_trimmed(&p.join("idProduct")).unwrap_or_default();
            let product = read_trimmed(&p.join("product"));
            let manufacturer = read_trimmed(&p.join("manufacturer"));
            let name = match (manufacturer, product) {
                (_, Some(prod)) if !prod.is_empty() => prod,
                (Some(mfg), _) if !mfg.is_empty() => mfg,
                _ => format!("{vendor_id}:{product_id}"),
            };
            let b_class = read_trimmed(&p.join("bDeviceClass")).unwrap_or_default();
            let is_hub = b_class == "09";
            let speed_mbps = read_num::<u32>(&p.join("speed"));
            let page = known_page(&vendor_id, &product_id, &name);
            let port = dir_name.clone();
            flat.insert(
                dir_name,
                UsbNode {
                    bus,
                    dev,
                    port,
                    vendor_id,
                    product_id,
                    name,
                    is_hub,
                    speed_mbps,
                    page,
                    children: Vec::new(),
                },
            );
        }
        build_usb_forest(flat)
    }

    pub fn read_displays(&self) -> Vec<DisplayInfo> {
        let Ok(entries) = fs::read_dir(self.sys.join("class/drm")) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let raw_name = entry.file_name().to_string_lossy().into_owned();
            let Some((_, connector)) = raw_name.split_once('-') else {
                continue;
            };
            let p = entry.path();
            if read_trimmed(&p.join("status")).as_deref() != Some("connected") {
                continue;
            }
            let enabled = read_trimmed(&p.join("enabled")).as_deref() == Some("enabled");
            let name = fs::read(p.join("edid")).ok().and_then(|bytes| parse_edid_name(&bytes));
            out.push(DisplayInfo { connector: connector.to_string(), name, enabled });
        }
        out.sort_by(|a, b| a.connector.cmp(&b.connector));
        out
    }

    pub fn read_drives(&self) -> Vec<DriveInfo> {
        let Ok(entries) = fs::read_dir(self.sys.join("block")) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("nvme") && !name.starts_with("sd") {
                continue;
            }
            let p = entry.path();
            let sectors = read_num::<u64>(&p.join("size")).unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let size_gb = (sectors * 512) / 1_000_000_000;
            let model = read_trimmed(&p.join("device/model")).unwrap_or_else(|| name.clone());
            let removable = read_num::<u8>(&p.join("removable")).unwrap_or(0) == 1;
            let transport = if name.starts_with("nvme") {
                "NVMe".to_string()
            } else if fs::canonicalize(p.join("device"))
                .ok()
                .is_some_and(|c| c.to_string_lossy().contains("/usb"))
            {
                "USB".to_string()
            } else {
                "SATA".to_string()
            };
            out.push(DriveInfo { name, model, transport, size_gb, removable });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn read_inputs(&self) -> Vec<InputDevice> {
        fs::read_to_string(self.proc.join("bus/input/devices"))
            .map(|t| parse_input_devices(&t))
            .unwrap_or_default()
    }
}

fn known_page(vid: &str, pid: &str, name: &str) -> Option<String> {
    if !vid.eq_ignore_ascii_case("046d") {
        return None;
    }
    let pid = pid.to_ascii_lowercase();
    let lower = name.to_ascii_lowercase();
    if pid == "c08b" || lower.contains("mouse") {
        Some("#/mouse".to_string())
    } else if pid == "c33c" || lower.contains("keyboard") {
        Some("#/keyboard".to_string())
    } else {
        None
    }
}

pub fn build_usb_forest(mut nodes: BTreeMap<String, UsbNode>) -> Vec<UsbNode> {
    let mut keys: Vec<String> = nodes.keys().cloned().collect();
    // Process deepest paths first so children attach to their parent before the parent attaches up.
    keys.sort_by(|a, b| usb_depth(b).cmp(&usb_depth(a)).then_with(|| a.cmp(b)));

    let mut roots = Vec::new();
    for key in keys {
        let Some(node) = nodes.remove(&key) else { continue };
        if let Some(parent_key) = usb_parent_key(&key, node.bus) {
            if let Some(parent) = nodes.get_mut(&parent_key) {
                parent.children.push(node);
                continue;
            }
        }
        roots.push(node);
    }
    sort_usb_children(&mut roots);
    roots
}

fn sort_usb_children(nodes: &mut [UsbNode]) {
    nodes.sort_by(|a, b| a.bus.cmp(&b.bus).then_with(|| a.port.cmp(&b.port)));
    for n in nodes {
        sort_usb_children(&mut n.children);
    }
}

fn usb_depth(key: &str) -> usize {
    if key.starts_with("usb") {
        0
    } else {
        1 + key.matches('.').count()
    }
}

fn usb_parent_key(key: &str, bus: u8) -> Option<String> {
    if key.starts_with("usb") {
        return None;
    }
    if let Some((parent, _)) = key.rsplit_once('.') {
        Some(parent.to_string())
    } else {
        Some(format!("usb{bus}"))
    }
}

/// Extracts the 13-byte Monitor Name descriptor (tag 0xFC) from raw EDID bytes.
pub fn parse_edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    for i in 0..4 {
        let off = 54 + i * 18;
        if edid[off..off + 4] == [0x00, 0x00, 0x00, 0xFC] {
            let raw = &edid[off + 5..off + 18];
            let s = String::from_utf8_lossy(raw).trim_end_matches(['\n', '\r', ' ', '\0']).to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

pub fn parse_input_devices(text: &str) -> Vec<InputDevice> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut name = None;
        let mut handlers = "";
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("N: Name=\"") {
                name = rest.strip_suffix('"').map(str::to_string);
            } else if let Some(rest) = line.strip_prefix("H: Handlers=") {
                handlers = rest;
            }
        }
        let Some(name) = name else { continue };
        if name.contains("Video Bus")
            || name.contains("Power Button")
            || name.contains("Lid Switch")
            || name.contains("PC Speaker")
            || name.starts_with("HDA ")
        {
            continue;
        }
        let kind = if handlers.contains("js") {
            "Controller"
        } else if handlers.contains("mouse") && name.to_ascii_lowercase().contains("touchpad") {
            "Touchpad"
        } else if handlers.contains("mouse") {
            "Mouse"
        } else if handlers.contains("kbd") && !name.ends_with(" Keyboard") {
            "Keyboard"
        } else {
            continue;
        };
        if seen.insert((name.clone(), kind)) {
            out.push(InputDevice { name, kind: kind.to_string() });
        }
    }
    out
}

fn read_bluetooth() -> Vec<BluetoothDevice> {
    let Ok(all) = Command::new("timeout").args(["3", "bluetoothctl", "devices"]).output() else {
        return Vec::new();
    };
    if !all.status.success() {
        return Vec::new();
    }
    let connected_out = Command::new("timeout")
        .args(["3", "bluetoothctl", "devices", "Connected"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    parse_bluetoothctl(&String::from_utf8_lossy(&all.stdout), &connected_out)
}

pub fn parse_bluetoothctl(all: &str, connected: &str) -> Vec<BluetoothDevice> {
    let conn_macs: BTreeSet<&str> = connected
        .lines()
        .filter_map(|l| l.strip_prefix("Device ").and_then(|r| r.split_whitespace().next()))
        .collect();
    all.lines()
        .filter_map(|l| {
            let rest = l.strip_prefix("Device ")?;
            let (mac, name) = rest.split_once(' ')?;
            Some(BluetoothDevice {
                mac: mac.to_string(),
                name: name.trim().to_string(),
                connected: conn_macs.contains(mac),
            })
        })
        .collect()
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_num<T: std::str::FromStr>(path: &Path) -> Option<T> {
    read_trimmed(path)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_usb_hierarchy_with_pages() {
        let mut map = BTreeMap::new();
        map.insert(
            "usb3".into(),
            UsbNode {
                bus: 3,
                dev: 1,
                port: "usb3".into(),
                vendor_id: "1d6b".into(),
                product_id: "0002".into(),
                name: "xHCI Host".into(),
                is_hub: true,
                speed_mbps: Some(480),
                page: None,
                children: vec![],
            },
        );
        map.insert(
            "3-4".into(),
            UsbNode {
                bus: 3,
                dev: 2,
                port: "3-4".into(),
                vendor_id: "05e3".into(),
                product_id: "0610".into(),
                name: "Genesys Hub".into(),
                is_hub: true,
                speed_mbps: Some(480),
                page: None,
                children: vec![],
            },
        );
        map.insert(
            "3-4.4".into(),
            UsbNode {
                bus: 3,
                dev: 5,
                port: "3-4.4".into(),
                vendor_id: "046d".into(),
                product_id: "c08b".into(),
                name: "G502 HERO".into(),
                is_hub: false,
                speed_mbps: Some(12),
                page: Some("#/mouse".into()),
                children: vec![],
            },
        );
        let forest = build_usb_forest(map);
        assert_eq!(forest.len(), 1);
        assert_eq!(forest[0].children.len(), 1);
        assert_eq!(forest[0].children[0].children.len(), 1);
        assert_eq!(forest[0].children[0].children[0].page.as_deref(), Some("#/mouse"));
    }

    #[test]
    fn parses_edid_monitor_name() {
        let mut edid = vec![0u8; 128];
        edid[54..58].copy_from_slice(&[0x00, 0x00, 0x00, 0xFC]);
        edid[59..70].copy_from_slice(b"LG ULTRAGEA");
        edid[70] = b'\n';
        assert_eq!(parse_edid_name(&edid).as_deref(), Some("LG ULTRAGEA"));
    }

    #[test]
    fn parses_bluetoothctl_lists() {
        let all = "Device AA:BB:CC:DD:EE:01 Test Speaker\nDevice AA:BB:CC:DD:EE:02 soundcore Space Q45\n";
        let conn = "Device AA:BB:CC:DD:EE:02 soundcore Space Q45\n";
        let list = parse_bluetoothctl(all, conn);
        assert_eq!(list.len(), 2);
        assert!(!list[0].connected);
        assert!(list[1].connected);
    }

    #[test]
    fn parses_input_devices_and_dedups() {
        let sample = "I: Bus=0003\nN: Name=\"Logitech G502 HERO Gaming Mouse\"\nH: Handlers=mouse1 event6\n\nI: Bus=0003\nN: Name=\"Logitech G502 HERO Gaming Mouse Keyboard\"\nH: Handlers=sysrq kbd event7\n\nI: Bus=0019\nN: Name=\"Power Button\"\nH: Handlers=kbd event0\n";
        let list = parse_input_devices(sample);
        assert_eq!(
            list,
            vec![InputDevice { name: "Logitech G502 HERO Gaming Mouse".into(), kind: "Mouse".into() }]
        );
    }
}
