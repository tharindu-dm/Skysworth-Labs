//! Event-driven Linux kernel uevent (`NETLINK_KOBJECT_UEVENT`) monitor.
//! Replaces periodic `/sys` & `hidraw` polling loops with zero-CPU `epoll` wakeups.
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use tokio::io::unix::AsyncFd;
use tokio::io::Interest;

const NETLINK_KOBJECT_UEVENT: i32 = 15;
const UEVENT_GROUPS_KERNEL: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uevent {
    pub action: String,
    pub subsystem: String,
    pub devname: Option<String>,
}

pub struct UeventMonitor {
    fd: AsyncFd<OwnedFd>,
}

impl UeventMonitor {
    pub fn open() -> io::Result<Self> {
        let raw = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                NETLINK_KOBJECT_UEVENT,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = UEVENT_GROUPS_KERNEL;
        let rc = unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_nl).cast(),
                std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a live `OwnedFd` created in this function and remains owned by `AsyncFd`.
        let async_fd = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) }
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self { fd: async_fd })
    }

    pub async fn next_event(&self) -> io::Result<Uevent> {
        let mut buf = [0u8; 4096];
        loop {
            let mut guard = self.fd.readable().await?;
            let n =
                unsafe { libc::recv(self.fd.get_ref().as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    guard.clear_ready();
                    continue;
                }
                return Err(err);
            }
            if let Some(ev) = parse_uevent(&buf[..n as usize]) {
                return Ok(ev);
            }
        }
    }
}

pub fn parse_uevent(raw: &[u8]) -> Option<Uevent> {
    let mut action = None;
    let mut subsystem = None;
    let mut devname = None;
    for part in raw.split(|&b| b == 0) {
        let Ok(s) = std::str::from_utf8(part) else {
            continue;
        };
        if let Some(v) = s.strip_prefix("ACTION=") {
            action = Some(v.to_string());
        } else if let Some(v) = s.strip_prefix("SUBSYSTEM=") {
            subsystem = Some(v.to_string());
        } else if let Some(v) = s.strip_prefix("DEVNAME=") {
            devname = Some(v.to_string());
        }
    }
    Some(Uevent { action: action?, subsystem: subsystem?, devname })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_uevent_fields() {
        let raw = b"add@/devices/pci0/usb3/hidraw/hidraw2\0ACTION=add\0SUBSYSTEM=hidraw\0DEVNAME=hidraw2\0";
        let ev = parse_uevent(raw).unwrap();
        assert_eq!(ev.action, "add");
        assert_eq!(ev.subsystem, "hidraw");
        assert_eq!(ev.devname.as_deref(), Some("hidraw2"));
    }
}
