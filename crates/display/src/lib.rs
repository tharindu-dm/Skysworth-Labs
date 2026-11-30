//! Direct Linux DRM + `/dev/i2c-*` DDC/CI control and eDP `/sys/class/backlight` support.
//! Eliminates `ddcutil` subprocess startup latency (500ms-2s per probe).
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub const DDC_ADDR: u16 = 0x37;
pub const DDC_HOST_ADDR: u8 = 0x51;
pub const VCP_BRIGHTNESS: u8 = 0x10;
pub const VCP_CONTRAST: u8 = 0x12;
pub const VCP_INPUT_SOURCE: u8 = 0x60;
pub const VCP_POWER_MODE: u8 = 0xD6;

const I2C_RDWR: libc::Ioctl = 0x0707;
const I2C_M_RD: u16 = 0x0001;

#[repr(C)]
struct I2cMsg {
    addr: u16,
    flags: u16,
    len: u16,
    buf: *mut u8,
}

#[repr(C)]
struct I2cRdwrIoctlData {
    msgs: *mut I2cMsg,
    nmsgs: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayTarget {
    pub connector: String,
    pub name: Option<String>,
    pub internal: bool,
    pub i2c_dev: Option<PathBuf>,
    pub backlight_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcpValue {
    pub current: u16,
    pub max: u16,
}

pub fn ddc_checksum(initial: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(initial, |acc, &b| acc ^ b)
}

pub fn encode_get_vcp(vcp_code: u8) -> [u8; 5] {
    let mut pkt = [DDC_HOST_ADDR, 0x82, 0x01, vcp_code, 0];
    pkt[4] = ddc_checksum((DDC_ADDR as u8) << 1, &pkt[..4]);
    pkt
}

pub fn encode_set_vcp(vcp_code: u8, value: u16) -> [u8; 7] {
    let [hi, lo] = value.to_be_bytes();
    let mut pkt = [DDC_HOST_ADDR, 0x84, 0x03, vcp_code, hi, lo, 0];
    pkt[6] = ddc_checksum((DDC_ADDR as u8) << 1, &pkt[..6]);
    pkt
}

pub fn decode_vcp_reply(buf: &[u8], expected_vcp: u8) -> Option<VcpValue> {
    if buf.len() < 11 {
        return None;
    }
    let expected_chk = ddc_checksum(0x50, &buf[..10]);
    if buf[10] != expected_chk {
        return None;
    }
    // Reply format: [0x6E, 0x88, 0x02, rc, vcp, type, max_hi, max_lo, cur_hi, cur_lo, chk]
    if buf[2] != 0x02 || buf[3] != 0x00 || buf[4] != expected_vcp {
        return None;
    }
    Some(VcpValue {
        max: u16::from_be_bytes([buf[6], buf[7]]),
        current: u16::from_be_bytes([buf[8], buf[9]]),
    })
}

pub fn discover_displays(sys: &Path, dev_root: &Path) -> Vec<DisplayTarget> {
    let Ok(entries) = fs::read_dir(sys.join("class/drm")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let raw = entry.file_name().to_string_lossy().into_owned();
        let Some((_, connector)) = raw.split_once('-') else {
            continue;
        };
        let path = entry.path();
        if fs::read_to_string(path.join("status")).ok().as_deref().map(str::trim) != Some("connected") {
            continue;
        }
        let internal =
            connector.starts_with("eDP") || connector.starts_with("LVDS") || connector.starts_with("DSI");
        let name = fs::read(path.join("edid")).ok().and_then(|b| parse_edid_name(&b));
        let i2c_dev = if internal { None } else { find_connector_i2c(&path, dev_root) };
        let backlight_dir = if internal { find_backlight(sys) } else { None };
        out.push(DisplayTarget { connector: connector.to_string(), name, internal, i2c_dev, backlight_dir });
    }
    out.sort_by(|a, b| a.connector.cmp(&b.connector));
    out
}

fn find_connector_i2c(connector_dir: &Path, dev_root: &Path) -> Option<PathBuf> {
    let ddc_i2c = connector_dir.join("ddc/i2c-dev");
    if let Ok(entries) = fs::read_dir(&ddc_i2c) {
        if let Some(entry) = entries.flatten().next() {
            return Some(dev_root.join(entry.file_name()));
        }
    }
    if let Ok(entries) = fs::read_dir(connector_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("i2c-") {
                return Some(dev_root.join(name));
            }
        }
    }
    None
}

fn find_backlight(sys: &Path) -> Option<PathBuf> {
    let bl = sys.join("class/backlight");
    let entry = fs::read_dir(bl).ok()?.flatten().next()?;
    let path = entry.path();
    (path.join("brightness").exists() && path.join("max_brightness").exists()).then_some(path)
}

pub fn get_vcp(i2c_dev: &Path, vcp_code: u8) -> io::Result<VcpValue> {
    let file = OpenOptions::new().read(true).write(true).open(i2c_dev)?;
    let mut write_buf = encode_get_vcp(vcp_code);
    let mut msg =
        I2cMsg { addr: DDC_ADDR, flags: 0, len: write_buf.len() as u16, buf: write_buf.as_mut_ptr() };
    let mut data = I2cRdwrIoctlData { msgs: &mut msg, nmsgs: 1 };
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), I2C_RDWR, &mut data) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    thread::sleep(Duration::from_millis(45));

    let mut read_buf = [0u8; 12];
    let mut rmsg =
        I2cMsg { addr: DDC_ADDR, flags: I2C_M_RD, len: read_buf.len() as u16, buf: read_buf.as_mut_ptr() };
    let mut rdata = I2cRdwrIoctlData { msgs: &mut rmsg, nmsgs: 1 };
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), I2C_RDWR, &mut rdata) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    decode_vcp_reply(&read_buf, vcp_code)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid DDC/CI VCP reply"))
}

pub fn set_vcp(i2c_dev: &Path, vcp_code: u8, value: u16) -> io::Result<()> {
    let file = OpenOptions::new().read(true).write(true).open(i2c_dev)?;
    let mut write_buf = encode_set_vcp(vcp_code, value);
    let mut msg =
        I2cMsg { addr: DDC_ADDR, flags: 0, len: write_buf.len() as u16, buf: write_buf.as_mut_ptr() };
    let mut data = I2cRdwrIoctlData { msgs: &mut msg, nmsgs: 1 };
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), I2C_RDWR, &mut data) };
    if rc < 0 {
        return Err(io::Error::last_os_error());
    }
    thread::sleep(Duration::from_millis(45));
    Ok(())
}

fn parse_edid_name(edid: &[u8]) -> Option<String> {
    if edid.len() < 128 {
        return None;
    }
    for i in 0..4 {
        let off = 54 + i * 18;
        if edid[off..off + 4] == [0x00, 0x00, 0x00, 0xFC] {
            let s = String::from_utf8_lossy(&edid[off + 5..off + 18])
                .trim_end_matches(['\n', '\r', ' ', '\0'])
                .to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_verifies_ddc_packets() {
        let get = encode_get_vcp(VCP_BRIGHTNESS);
        assert_eq!(get[..4], [0x51, 0x82, 0x01, 0x10]);
        assert_eq!(get[4], ddc_checksum(0x6E, &get[..4]));

        let set = encode_set_vcp(VCP_BRIGHTNESS, 75);
        assert_eq!(set[..6], [0x51, 0x84, 0x03, 0x10, 0x00, 75]);
        assert_eq!(set[6], ddc_checksum(0x6E, &set[..6]));
    }

    #[test]
    fn decodes_valid_vcp_reply_and_rejects_bad_checksum() {
        let mut reply = [0x6E, 0x88, 0x02, 0x00, 0x10, 0x00, 0x00, 100, 0x00, 65, 0x00];
        reply[10] = ddc_checksum(0x50, &reply[..10]);
        let val = decode_vcp_reply(&reply, VCP_BRIGHTNESS).unwrap();
        assert_eq!(val, VcpValue { current: 65, max: 100 });

        reply[10] ^= 0xFF;
        assert!(decode_vcp_reply(&reply, VCP_BRIGHTNESS).is_none());
    }

    #[test]
    fn discovers_external_i2c_and_internal_backlight() {
        let dir = std::env::temp_dir().join(format!("sl-disp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let sys = dir.join("sys");
        let dev = dir.join("dev");

        let edp = sys.join("class/drm/card0-eDP-1");
        fs::create_dir_all(&edp).unwrap();
        fs::write(edp.join("status"), "connected\n").unwrap();
        let bl = sys.join("class/backlight/intel_backlight");
        fs::create_dir_all(&bl).unwrap();
        fs::write(bl.join("brightness"), "500\n").unwrap();
        fs::write(bl.join("max_brightness"), "1000\n").unwrap();

        let dp = sys.join("class/drm/card0-DP-1");
        fs::create_dir_all(dp.join("ddc/i2c-dev/i2c-4")).unwrap();
        fs::write(dp.join("status"), "connected\n").unwrap();

        let found = discover_displays(&sys, &dev);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].connector, "DP-1");
        assert_eq!(found[0].i2c_dev.as_deref(), Some(dev.join("i2c-4").as_path()));
        assert!(!found[0].internal);

        assert_eq!(found[1].connector, "eDP-1");
        assert!(found[1].internal);
        assert!(found[1].backlight_dir.is_some());
        let _ = fs::remove_dir_all(&dir);
    }
}
