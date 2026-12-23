//! Universal Bluetooth headset discovery & audio control via BlueZ (`zbus`) + PipeWire/PulseAudio,
//! with Soundcore Space Q45 (A3040) RFCOMM ANC/state support layered on top.
use crate::dbus;
use skysworthlabs_common::{AmbientMode, HeadsetView};
use skysworthlabs_soundcore::rfcomm::TransportError;
use skysworthlabs_soundcore::{read_q45_snapshot, set_q45_ambient_mode, Error};
use std::process::Command;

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
    let reg = skysworthlabs_registry::Registry::shared();
    reg.lookup_bt_name(name).is_some_and(|d| d.device.protocol == "soundcore_rfcomm")
}

/// The headset controls, so that tests can do without a headset.
pub trait Headsets: Send + Sync {
    fn read(&self) -> HeadsetView;
    fn set_ambient(&self, mode: AmbientMode) -> Result<HeadsetView, String>;
    fn set_volume(&self, pct: u8) -> Result<HeadsetView, String>;
    fn set_mute(&self, muted: bool) -> Result<HeadsetView, String>;
}

/// The first paired Bluetooth headset.
pub struct Bluetooth;

impl Headsets for Bluetooth {
    fn read(&self) -> HeadsetView {
        read_headset()
    }
    fn set_ambient(&self, mode: AmbientMode) -> Result<HeadsetView, String> {
        set_ambient(mode)
    }
    fn set_volume(&self, pct: u8) -> Result<HeadsetView, String> {
        set_volume(pct)
    }
    fn set_mute(&self, muted: bool) -> Result<HeadsetView, String> {
        set_mute(muted)
    }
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
        .env("LC_ALL", "C")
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
        .env("LC_ALL", "C")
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
            "RFCOMM channel 15 is busy — close the Soundcore app on your phone to control from Skysworth Labs."
                .into()
        }
        other => other.to_string(),
    }
}

fn find_headset() -> Option<FoundHeadset> {
    let devices = dbus::list_bluez_devices();
    let mut fallback = None;
    for dev in devices {
        if !is_audio_headset_props(dev.icon.as_deref(), &dev.uuids, &dev.name) {
            continue;
        }
        let found = FoundHeadset {
            mac: dev.mac,
            name: dev.name,
            connected: dev.connected,
            battery_pct: dev.battery_pct,
        };
        if found.connected {
            return Some(found);
        }
        if fallback.is_none() {
            fallback = Some(found);
        }
    }
    fallback
}

fn is_audio_headset_props(icon: Option<&str>, uuids: &[String], name: &str) -> bool {
    if is_soundcore_q45(name) {
        return true;
    }
    if matches!(icon, Some("phone" | "computer" | "input-mouse" | "input-keyboard" | "input-gaming")) {
        return false;
    }
    if matches!(icon, Some("audio-headset" | "audio-headphones" | "audio-card")) {
        return true;
    }
    uuids.iter().any(|u| {
        let lower = u.to_ascii_lowercase();
        lower.contains("0000110b") || lower.contains("00001108") || lower.contains("0000111e")
    })
}

/// True if `bluetoothctl info` indicates an audio headset/headphones (kept for unit-test compatibility).
pub fn is_audio_headset(info: &str, name: &str) -> bool {
    if is_soundcore_q45(name) {
        return true;
    }
    let mut icon = None;
    let mut uuids = Vec::new();
    for line in info.lines() {
        let t = line.trim();
        if let Some(val) = t.strip_prefix("Icon:") {
            icon = Some(val.trim());
        } else if t.starts_with("UUID:") {
            uuids.push(t.to_string());
        }
    }
    is_audio_headset_props(icon, &uuids, name)
}

fn read_pactl_sink(mac: &str) -> Option<SinkInfo> {
    let out =
        Command::new("timeout").env("LC_ALL", "C").args(["3", "pactl", "list", "sinks"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_pactl_sink(&String::from_utf8_lossy(&out.stdout), mac)
}

pub fn parse_pactl_sink(output: &str, mac: &str) -> Option<SinkInfo> {
    let mac_lower = mac.to_ascii_lowercase();
    let mac_underscores_lower = mac_lower.replace(':', "_");
    for block in output.split("\nSink #") {
        let block_lower = block.to_ascii_lowercase();
        let matches_mac = block_lower.contains(&mac_underscores_lower) || block_lower.contains(&mac_lower);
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
            } else if let Some(val) = t.strip_prefix("bluetooth.protocol = ") {
                if info.profile.is_none() {
                    info.profile = Some(val.trim_matches('"').to_string());
                }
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
    fn identifies_headsets_and_excludes_phones() {
        assert!(!is_audio_headset("\tIcon: phone\n\tUUID: Audio Sink (0000110b)\n", "Test Phone"));
        assert!(is_audio_headset("\tIcon: audio-headphones\n\tUUID: Audio Sink (0000110b)\n", "WH-1000XM5"));
        assert!(is_audio_headset_props(
            Some("audio-headset"),
            &["0000110b-0000-1000-8000-00805f9b34fb".into()],
            "Headphones"
        ));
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

        let pa = "Sink #2\n\tName: bluez_sink.aa_bb_cc_dd_ee_02.a2dp_sink\n\tMute: yes\n\tVolume: front-left: 32768 /  50% / -18.06 dB\n\tProperties:\n\t\tbluetooth.codec = \"aac\"\n\t\tbluetooth.protocol = \"a2dp_sink\"\n";
        let pa_sink = parse_pactl_sink(pa, "AA:BB:CC:DD:EE:02").unwrap();
        assert_eq!(pa_sink.muted, Some(true));
        assert_eq!(pa_sink.volume_pct, Some(50));
        assert_eq!(pa_sink.codec.as_deref(), Some("AAC"));
        assert_eq!(pa_sink.profile.as_deref(), Some("a2dp_sink"));
    }
}
