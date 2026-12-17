//! Linux hidraw discovery and I/O.
use crate::transport::Transport;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::Duration;

pub const LOGITECH: u16 = 0x046D;
pub const G502_HERO: u16 = 0xC08B;
pub const G512_CARBON: u16 = 0xC33C;

/// True if the descriptor declares report 0x11 on a vendor usage page.
pub fn supports_long_reports(descriptor: &[u8]) -> bool {
    let mut page = 0u32;
    let mut rest = descriptor;
    while let Some((&prefix, tail)) = rest.split_first() {
        let size = match prefix & 0x03 {
            3 => 4,
            n => usize::from(n),
        };
        let Some((data, next)) = tail.split_at_checked(size) else {
            return false;
        };
        let value = data.iter().rev().fold(0u32, |v, b| (v << 8) | u32::from(*b));
        match prefix & 0xFC {
            0x04 => page = value,
            0x84 if value == 0x11 && page >= 0xFF00 => return true,
            _ => {}
        }
        rest = next;
    }
    false
}

#[derive(Debug, Clone)]
pub struct DeviceNode {
    pub path: PathBuf,
    pub product_id: u16,
}

/// The HID++ interface of every connected Logitech HID++ device.
pub fn discover() -> io::Result<Vec<DeviceNode>> {
    let mut found = Vec::new();
    let entries = match fs::read_dir("/sys/class/hidraw") {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(found),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let sys = entry.path().join("device");
        // A device unplugged mid-scan is simply skipped.
        let (Ok(uevent), Ok(descriptor)) =
            (fs::read_to_string(sys.join("uevent")), fs::read(sys.join("report_descriptor")))
        else {
            continue;
        };
        let Some((vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        if vendor == LOGITECH && supports_long_reports(&descriptor) {
            found.push(DeviceNode {
                path: PathBuf::from("/dev").join(entry.file_name()),
                product_id: product,
            });
        }
    }
    found.sort_by(|a, b| a.product_id.cmp(&b.product_id).then_with(|| a.path.cmp(&b.path)));
    Ok(found)
}

/// Reads vendor and product from a `HID_ID=bus:vendor:product` line.
fn parse_hid_id(uevent: &str) -> Option<(u16, u16)> {
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':').skip(1).map(|p| u32::from_str_radix(p, 16).ok());
    Some((parts.next()??.try_into().ok()?, parts.next()??.try_into().ok()?))
}

pub struct Hidraw {
    file: File,
}

impl Hidraw {
    pub fn open(node: &DeviceNode) -> io::Result<Self> {
        let file =
            OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(&node.path)?;
        Ok(Self { file })
    }
}

impl Transport for Hidraw {
    fn send(&mut self, report: &[u8]) -> io::Result<()> {
        self.file.write_all(report)
    }

    fn recv(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let mut poll = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // Round up so a sub-millisecond remainder still waits.
        let millis = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
        // SAFETY: `poll` points to one valid pollfd for the duration of the call.
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            return if error.kind() == io::ErrorKind::Interrupted { Ok(None) } else { Err(error) };
        }
        if ready == 0 {
            return Ok(None);
        }
        let mut buffer = [0; 64];
        match self.file.read(&mut buffer) {
            Ok(0) => Err(io::ErrorKind::BrokenPipe.into()),
            Ok(n) => Ok(Some(buffer[..n].to_vec())),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_hid_id;

    #[test]
    fn reads_vendor_and_product() {
        let uevent = "DRIVER=hid-generic\nHID_ID=0003:0000046D:0000C08B\n";
        assert_eq!(parse_hid_id(uevent), Some((0x046D, 0xC08B)));
        assert_eq!(parse_hid_id("HID_ID=garbage"), None);
    }
}
