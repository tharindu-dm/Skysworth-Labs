//! Soundcore Space Q45 (A3040) RFCOMM protocol framing, parsing, and allowlisted commands.
use serde::{Deserialize, Serialize};
use std::fmt;

pub const OUT_HEADER: [u8; 5] = [0x08, 0xee, 0x00, 0x00, 0x00];
pub const IN_HEADER: [u8; 5] = [0x09, 0xff, 0x00, 0x00, 0x01];
pub const DEFAULT_RFCOMM_CHANNEL: u8 = 15;
pub const Q45_PRODUCT_CODE: &str = "A3040";

pub const CMD_GET_STATE: (u8, u8) = (0x01, 0x01);
pub const CMD_GET_EQ: (u8, u8) = (0x02, 0x01);
pub const CMD_GET_STATS: (u8, u8) = (0x05, 0x01);
pub const CMD_GET_AMBIENT: (u8, u8) = (0x06, 0x01);
pub const CMD_SET_AMBIENT: (u8, u8) = (0x06, 0x81);
pub const CMD_GET_PAIRED_DEVICES: (u8, u8) = (0x0f, 0x01);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    TooShort(usize),
    BadHeader,
    BadLength { declared: usize, actual: usize },
    BadChecksum { expected: u8, actual: u8 },
    UnsupportedPayload(&'static str),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort(n) => write!(f, "packet too short ({n} bytes)"),
            Self::BadHeader => write!(f, "unexpected Soundcore packet header"),
            Self::BadLength { declared, actual } => {
                write!(f, "packet length mismatch: declared {declared}, got {actual}")
            }
            Self::BadChecksum { expected, actual } => {
                write!(f, "checksum mismatch: expected 0x{expected:02x}, got 0x{actual:02x}")
            }
            Self::UnsupportedPayload(msg) => write!(f, "unsupported payload: {msg}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub group: u8,
    pub cmd: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientMode {
    NoiseCancelling,
    Transparency,
    Normal,
}

impl AmbientMode {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            0x00 => Some(Self::NoiseCancelling),
            0x01 => Some(Self::Transparency),
            0x02 => Some(Self::Normal),
            _ => None,
        }
    }

    pub fn to_byte(self) -> u8 {
        match self {
            Self::NoiseCancelling => 0x00,
            Self::Transparency => 0x01,
            Self::Normal => 0x02,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmbientState {
    pub mode: AmbientMode,
    pub anc_submode: u8,
    pub transparency_mode: u8,
    pub custom_anc: u8,
    pub custom_transparency: u8,
    pub wind_noise: bool,
}

impl AmbientState {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.len() < 6 {
            return Err(ProtocolError::UnsupportedPayload("ambient state requires 6 bytes"));
        }
        let mode = AmbientMode::from_byte(bytes[0])
            .ok_or(ProtocolError::UnsupportedPayload("unknown ambient mode byte"))?;
        Ok(Self {
            mode,
            anc_submode: bytes[1],
            transparency_mode: bytes[2],
            custom_anc: bytes[3],
            custom_transparency: bytes[4],
            wind_noise: bytes[5] != 0,
        })
    }

    pub fn to_bytes(self) -> [u8; 6] {
        [
            self.mode.to_byte(),
            self.anc_submode,
            self.transparency_mode,
            self.custom_anc,
            self.custom_transparency,
            u8::from(self.wind_noise),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    pub connected: bool,
    pub mac: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A3040State {
    pub battery_level: u8,
    pub charging: bool,
    pub firmware: String,
    pub serial: String,
    pub eq_preset: u16,
    pub eq_bands_db: [f32; 8],
    pub controls_raw: [u8; 4],
    pub ambient: AmbientState,
    pub safe_volume_db: u8,
}

/// 8-bit sum checksum over all preceding bytes.
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

/// Builds an outgoing Soundcore packet (`08 ee 00 00 00 <group> <cmd> <len_lo> <len_hi> [payload] <chk>`).
pub fn build_packet(group: u8, cmd: u8, payload: &[u8]) -> Vec<u8> {
    let total_len = (9 + payload.len() + 1) as u16;
    let [len_lo, len_hi] = total_len.to_le_bytes();
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&OUT_HEADER);
    out.push(group);
    out.push(cmd);
    out.push(len_lo);
    out.push(len_hi);
    out.extend_from_slice(payload);
    out.push(checksum(&out));
    out
}

/// Validates and parses an incoming Soundcore packet (`09 ff 00 00 01 ...`).
pub fn parse_packet(data: &[u8]) -> Result<Packet, ProtocolError> {
    if data.len() < 10 {
        return Err(ProtocolError::TooShort(data.len()));
    }
    if data[..5] != IN_HEADER {
        return Err(ProtocolError::BadHeader);
    }
    let declared = u16::from_le_bytes([data[7], data[8]]) as usize;
    if declared != data.len() {
        return Err(ProtocolError::BadLength { declared, actual: data.len() });
    }
    let expected = checksum(&data[..data.len() - 1]);
    let actual = data[data.len() - 1];
    if expected != actual {
        return Err(ProtocolError::BadChecksum { expected, actual });
    }
    Ok(Packet { group: data[5], cmd: data[6], payload: data[9..data.len() - 1].to_vec() })
}

/// Parses the `01 01` full-state response from a Soundcore Space Q45 (A3040).
pub fn parse_a3040_state(payload: &[u8]) -> Result<A3040State, ProtocolError> {
    // Payload starts at original packet byte 9, so indices are shifted by -9.
    if payload.len() < 70 {
        return Err(ProtocolError::UnsupportedPayload("01 01 state payload too short"));
    }
    let battery_level = payload[0];
    let charging = payload[1] != 0xff && payload[1] != 0x00;
    let firmware = String::from_utf8_lossy(&payload[2..7]).trim_end_matches('\0').to_string();
    let serial = String::from_utf8_lossy(&payload[7..23]).trim_end_matches('\0').to_string();
    let eq_preset = u16::from_le_bytes([payload[23], payload[24]]);
    let mut eq_bands_db = [0.0f32; 8];
    for (i, slot) in eq_bands_db.iter_mut().enumerate() {
        *slot = (payload[25 + i] as i16 - 120) as f32 / 10.0;
    }
    let controls_raw = [payload[45], payload[46], payload[47], payload[48]];
    let ambient = AmbientState::from_bytes(&payload[49..55])?;
    let safe_volume_db = payload[68];
    Ok(A3040State {
        battery_level,
        charging,
        firmware,
        serial,
        eq_preset,
        eq_bands_db,
        controls_raw,
        ambient,
        safe_volume_db,
    })
}

/// Parses the `0b 01` paired-device list response.
pub fn parse_paired_devices(payload: &[u8]) -> Vec<PairedDevice> {
    if payload.len() < 3 {
        return Vec::new();
    }
    let mut pos = 2;
    let mut out = Vec::new();
    while pos < payload.len() {
        let rec_len = payload[pos] as usize;
        if rec_len < 8 || pos + rec_len > payload.len() {
            break;
        }
        let rec = &payload[pos + 1..pos + rec_len];
        pos += rec_len;
        let connected = rec[0] != 0;
        let mac = format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            rec[6], rec[5], rec[4], rec[3], rec[2], rec[1]
        );
        let name = String::from_utf8_lossy(&rec[7..]).trim_end_matches('\0').to_string();
        out.push(PairedDevice { connected, mac, name });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_AMBIENT_NORMAL: &str = "09ff0000010601100002400000000163";

    fn decode_hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn make_in_packet(group: u8, cmd: u8, payload: &[u8]) -> Vec<u8> {
        let total_len = (9 + payload.len() + 1) as u16;
        let [len_lo, len_hi] = total_len.to_le_bytes();
        let mut out = Vec::with_capacity(total_len as usize);
        out.extend_from_slice(&IN_HEADER);
        out.push(group);
        out.push(cmd);
        out.push(len_lo);
        out.push(len_hi);
        out.extend_from_slice(payload);
        out.push(checksum(&out));
        out
    }

    fn paired_record(connected: bool, mac_le: [u8; 6], name: &str) -> Vec<u8> {
        let mut rec = vec![0x28, u8::from(connected)];
        rec.extend_from_slice(&mac_le);
        let mut name_buf = [0u8; 32];
        let bytes = name.as_bytes();
        name_buf[..bytes.len()].copy_from_slice(bytes);
        rec.extend_from_slice(&name_buf);
        rec
    }

    #[test]
    fn builds_valid_get_state_packet() {
        let pkt = build_packet(0x01, 0x01, &[]);
        assert_eq!(pkt, vec![0x08, 0xee, 0x00, 0x00, 0x00, 0x01, 0x01, 0x0a, 0x00, 0x02]);
    }

    #[test]
    fn parses_live_a3040_state() {
        let mut payload = vec![0u8; 70];
        payload[0] = 4; // battery_level
        payload[1] = 0xff; // not charging
        payload[2..7].copy_from_slice(b"05.35");
        payload[7..23].copy_from_slice(b"3040TEST00000001");
        payload[23..25].copy_from_slice(&0u16.to_le_bytes());
        payload[25..33].fill(120); // 0.0 dB across 8 bands
        payload[45..49].copy_from_slice(&[0x04, 0x04, 0x07, 0x07]);
        payload[49..55].copy_from_slice(&[0x00, 0x40, 0x00, 0x00, 0x00, 0x01]); // ANC + wind noise
        payload[68] = 90; // safe_volume_db

        let raw = make_in_packet(0x01, 0x01, &payload);
        let pkt = parse_packet(&raw).unwrap();
        assert_eq!((pkt.group, pkt.cmd), (0x01, 0x01));
        let state = parse_a3040_state(&pkt.payload).unwrap();
        assert_eq!(state.battery_level, 4);
        assert!(!state.charging);
        assert_eq!(state.firmware, "05.35");
        assert_eq!(state.serial, "3040TEST00000001");
        assert_eq!(state.eq_preset, 0);
        assert_eq!(state.eq_bands_db, [0.0; 8]);
        assert_eq!(state.controls_raw, [0x04, 0x04, 0x07, 0x07]);
        assert_eq!(state.ambient.mode, AmbientMode::NoiseCancelling);
        assert_eq!(state.ambient.anc_submode, 0x40);
        assert!(state.ambient.wind_noise);
        assert_eq!(state.safe_volume_db, 90);
    }

    #[test]
    fn parses_live_ambient_packet() {
        let raw = decode_hex(TEST_AMBIENT_NORMAL);
        let pkt = parse_packet(&raw).unwrap();
        let ambient = AmbientState::from_bytes(&pkt.payload).unwrap();
        assert_eq!(ambient.mode, AmbientMode::Normal);
    }

    #[test]
    fn parses_live_paired_devices() {
        let mut payload = vec![0x01, 0x01];
        payload.extend_from_slice(&paired_record(true, [0x01, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA], "Laptop"));
        payload.extend_from_slice(&paired_record(false, [0x02, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA], "Phone"));
        payload.extend_from_slice(&paired_record(false, [0x03, 0xEE, 0xDD, 0xCC, 0xBB, 0xAA], "Desktop"));

        let raw = make_in_packet(0x0b, 0x01, &payload);
        let pkt = parse_packet(&raw).unwrap();
        let devices = parse_paired_devices(&pkt.payload);
        assert_eq!(devices.len(), 3);
        assert!(devices[0].connected);
        assert_eq!(devices[0].mac, "AA:BB:CC:DD:EE:01");
        assert_eq!(devices[0].name, "Laptop");
        assert!(!devices[1].connected);
        assert_eq!(devices[1].mac, "AA:BB:CC:DD:EE:02");
        assert_eq!(devices[1].name, "Phone");
        assert_eq!(devices[2].mac, "AA:BB:CC:DD:EE:03");
        assert_eq!(devices[2].name, "Desktop");
    }
}
