//! Universal Bluetooth headset discovery & audio control via BlueZ + PipeWire/PulseAudio,
//! with Soundcore Space Q45 (A3040) RFCOMM ANC/state support layered on top.
use std::process::Command;
use strikelabs_common::{AmbientMode, HeadsetView};
use strikelabs_soundcore::rfcomm::TransportError;
use strikelabs_soundcore::{read_q45_snapshot, set_q45_ambient_mode, Error};

#[derive(Debug, Clone, PartialEq, Eq)]
struct FoundHeadset {
    mac: String,
    name: String,
    connected: bool,
    battery_pct: Option<u8>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SinkInfo {
    pub name: String,
    pub volume_pct: Option<u8>,
    pub muted: Option<bool>,
    pub codec: Option<String>,
    pub profile: Option<String>,
}

pub fn is_soundcore_q45(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("space q45") || lower.contains("q45")
}

pub fn read_headset() -> HeadsetView {
    let Some(dev) = find_headset() else {
        return HeadsetView::default();
    };
    let soundcore_supported = is_soundcore_q45(&dev.name);
    let sink = if dev.connected { read_pactl_sink(&dev.mac) } else { None };
    let mut view = HeadsetView {
        connected: dev.connected,
        mac: Some(dev.mac.clone()),
        name: Some(dev.name.clone()),
        battery_pct: dev.battery_pct,
        volume_pct: sink.as_ref().and_then(|s| s.volume_pct),
        muted: sink.as_ref().and_then(|s| s.muted),
        codec: sink.as_ref().and_then(|s| s.codec.clone()),
        profile: sink.as_ref().and_then(|s| s.profile.clone()),
        soundcore_supported,
        busy_reason: None,
        state: None,
        paired_devices: Vec::new(),
    };
    if !dev.connected || !soundcore_supported {
        return view;
    }
    match read_q45_snapshot(&dev.mac) {
        Ok(snap) => {
            view.state = Some(snap.state);
            view.paired_devices = snap.paired_devices;
        }
        Err(e) => {
            view.busy_reason = Some(describe_error(&e));
        }
    }
    view
}

pub fn set_ambient(mode: AmbientMode) -> Result<HeadsetView, String> {
    let Some(dev) = find_headset() else {
        return Err("No Bluetooth headset is paired.".into());
    };
    if !is_soundcore_q45(&dev.name) {
        return Err(format!("{} does not support Soundcore ambient control.", dev.name));
    }
    if !dev.connected {
        return Err(format!("{} is not connected.", dev.name));
    }
    set_q45_ambient_mode(&dev.mac, mode).map_err(|e| describe_error(&e))?;
    Ok(read_headset())
}

pub fn set_volume(pct: u8) -> Result<HeadsetView, String> {
    let pct = pct.min(100);
    let Some(dev) = find_headset() else {
        return Err("No Bluetooth headset is paired.".into());
    };
    if !dev.connected {
        return Err(format!("{} is not connected.", dev.name));
    }
    let sink = read_pactl_sink(&dev.mac).ok_or("No active audio sink found for this headset.")?;
    let out = Command::new("timeout")
        .args(["3", "pactl", "set-sink-volume", &sink.name, &format!("{pct}%")])
        .output()
        .map_err(|e| format!("could not run pactl: {e}"))?;
    if !out.status.success() {
        return Err(format!("pactl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(read_headset())
}

pub fn set_mute(muted: bool) -> Result<HeadsetView, String> {
    let Some(dev) = find_headset() else {
        return Err("No Bluetooth headset is paired.".into());
    };
    if !dev.connected {
        return Err(format!("{} is not connected.", dev.name));
    }
    let sink = read_pactl_sink(&dev.mac).ok_or("No active audio sink found for this headset.")?;
    let flag = if muted { "1" } else { "0" };
    let out = Command::new("timeout")
        .args(["3", "pactl", "set-sink-mute", &sink.name, flag])
        .output()
        .map_err(|e| format!("could not run pactl: {e}"))?;
    if !out.status.success() {
        return Err(format!("pactl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(read_headset())
}

fn describe_error(err: &Error) -> String {
    match err {
        Error::Transport(TransportError::Busy) => {
            "RFCOMM channel 15 is busy — close the Soundcore app on your phone to control from Strike Labs."
                .into()
        }
        other => other.to_string(),
    }
}

fn find_headset() -> Option<FoundHeadset> {
    let all = Command::new("timeout").args(["3", "bluetoothctl", "devices"]).output().ok()?;
    if !all.status.success() {
        return None;
    }
    let connected_out = Command::new("timeout")
        .args(["3", "bluetoothctl", "devices", "Connected"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let all_text = String::from_utf8_lossy(&all.stdout);
    let candidates = parse_device_list(&all_text, &connected_out);
    // Prefer connected audio headsets; fall back to the first paired audio headset.
    let mut fallback = None;
    for (mac, name, connected) in candidates {
        let info = bluetoothctl_info(&mac).unwrap_or_default();
        if !is_audio_headset(&info, &name) {
            continue;
        }
        let found = FoundHeadset { mac, name, connected, battery_pct: parse_bluez_battery(&info) };
        if connected {
            return Some(found);
        }
        if fallback.is_none() {
            fallback = Some(found);
        }
    }
    fallback
}

fn bluetoothctl_info(mac: &str) -> Option<String> {
    let out = Command::new("timeout").args(["3", "bluetoothctl", "info", mac]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn parse_device_list(all: &str, connected: &str) -> Vec<(String, String, bool)> {
    let mut list = Vec::new();
    for line in all.lines() {
        let Some(rest) = line.strip_prefix("Device ") else { continue };
        let Some((mac, name)) = rest.split_once(' ') else { continue };
        let is_conn = connected.lines().any(|c| c.contains(mac));
        list.push((mac.to_string(), name.trim().to_string(), is_conn));
    }
    // Check connected devices before disconnected ones.
    list.sort_by_key(|(_, _, conn)| !*conn);
    list
}

/// True if `bluetoothctl info` indicates an audio headset/headphones (and not a phone/PC).
pub fn is_audio_headset(info: &str, name: &str) -> bool {
    if is_soundcore_q45(name) {
        return true;
    }
    let mut icon = "";
    let mut has_audio_uuid = false;
    for line in info.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("Icon:") {
            icon = val.trim();
        } else if t.starts_with("UUID:")
            && (t.contains("0000110b") || t.contains("00001108") || t.contains("0000111e"))
        {
            has_audio_uuid = true;
        }
    }
    if matches!(icon, "phone" | "computer" | "input-mouse" | "input-keyboard" | "input-gaming") {
        return false;
    }
    matches!(icon, "audio-headset" | "audio-headphones" | "audio-card") || has_audio_uuid
}

fn parse_bluez_battery(info: &str) -> Option<u8> {
    for line in info.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Battery Percentage:") {
            // Format: "0x46 (70)"
            if let (Some(l), Some(r)) = (rest.find('('), rest.find(')')) {
                if let Ok(pct) = rest[l + 1..r].parse::<u8>() {
                    return Some(pct);
                }
            }
        }
    }
    None
}

fn read_pactl_sink(mac: &str) -> Option<SinkInfo> {
    let out = Command::new("timeout").args(["3", "pactl", "list", "sinks"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_pactl_sink(&String::from_utf8_lossy(&out.stdout), mac)
}

pub fn parse_pactl_sink(output: &str, mac: &str) -> Option<SinkInfo> {
    let mac_underscores = mac.replace(':', "_");
    for block in output.split("\nSink #") {
        let matches_mac = block.contains(&mac_underscores) || block.contains(mac);
        if !matches_mac {
            continue;
        }
        let mut info = SinkInfo::default();
        for line in block.lines() {
            let t = line.trim();
            if let Some(name) = t.strip_prefix("Name:") {
                info.name = name.trim().to_string();
            } else if let Some(mute) = t.strip_prefix("Mute:") {
                info.muted = Some(mute.trim() == "yes");
            } else if t.starts_with("Volume:") && info.volume_pct.is_none() {
                if let Some(pct) = t
                    .split('%')
                    .next()
                    .and_then(|s| s.split_whitespace().last())
                    .and_then(|v| v.parse::<u8>().ok())
                {
                    info.volume_pct = Some(pct);
                }
            } else if let Some(val) = t.strip_prefix("api.bluez5.codec = ") {
                info.codec = Some(val.trim_matches('"').to_ascii_uppercase());
            } else if let Some(val) = t.strip_prefix("bluetooth.codec = ") {
                if info.codec.is_none() {
                    info.codec = Some(val.trim_matches('"').to_ascii_uppercase());
                }
            } else if let Some(val) = t.strip_prefix("api.bluez5.profile = ") {
                info.profile = Some(val.trim_matches('"').to_string());
            }
        }
        if !info.name.is_empty() {
            return Some(info);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_connected_device_and_identifies_headsets() {
        let all = "Device AA:BB:CC:DD:EE:01 Test Phone\nDevice AA:BB:CC:DD:EE:02 soundcore Space Q45\n";
        let conn = "Device AA:BB:CC:DD:EE:02 soundcore Space Q45\n";
        let list = parse_device_list(all, conn);
        assert_eq!(list[0].0, "AA:BB:CC:DD:EE:02");
        assert!(list[0].2);
        assert!(!is_audio_headset("\tIcon: phone\n\tUUID: Audio Sink (0000110b)\n", "Test Phone"));
        assert!(is_audio_headset("\tIcon: audio-headphones\n\tUUID: Audio Sink (0000110b)\n", "WH-1000XM5"));
    }

    #[test]
    fn parses_bluez_battery_percentage() {
        let info = "\tConnected: yes\n\tBattery Percentage: 0x46 (70)\n";
        assert_eq!(parse_bluez_battery(info), Some(70));
    }

    #[test]
    fn parses_pactl_bluetooth_sink() {
        let sample = "Sink #52\n\tName: bluez_output.AA_BB_CC_DD_EE_02.1\n\tMute: no\n\tVolume: front-left: 45875 /  70% / -9.31 dB\n\tProperties:\n\t\tapi.bluez5.codec = \"ldac\"\n\t\tapi.bluez5.profile = \"a2dp-sink\"\n";
        let sink = parse_pactl_sink(sample, "AA:BB:CC:DD:EE:02").unwrap();
        assert_eq!(sink.name, "bluez_output.AA_BB_CC_DD_EE_02.1");
        assert_eq!(sink.volume_pct, Some(70));
        assert_eq!(sink.muted, Some(false));
        assert_eq!(sink.codec.as_deref(), Some("LDAC"));
        assert_eq!(sink.profile.as_deref(), Some("a2dp-sink"));
    }
}
