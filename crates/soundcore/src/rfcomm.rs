//! Linux Bluetooth RFCOMM (SPP) transport using libc sockets.
use std::fmt;
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;

const AF_BLUETOOTH: i32 = 31;
const BTPROTO_RFCOMM: i32 = 3;

#[repr(C)]
struct SockAddrRc {
    rc_family: u16,
    rc_bdaddr: [u8; 6],
    rc_channel: u8,
}

#[derive(Debug)]
pub enum TransportError {
    InvalidMac(String),
    Busy,
    Disconnected,
    Io(io::Error),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMac(m) => write!(f, "invalid Bluetooth MAC address: {m}"),
            Self::Busy => write!(f, "control channel busy (another app may be connected)"),
            Self::Disconnected => write!(f, "headset is not reachable over Bluetooth"),
            Self::Io(e) => write!(f, "Bluetooth I/O error: {e}"),
        }
    }
}

impl std::error::Error for TransportError {}

pub struct RfcommStream {
    fd: OwnedFd,
}

impl RfcommStream {
    pub fn connect(mac: &str, channel: u8, timeout: Duration) -> Result<Self, TransportError> {
        let bdaddr = parse_mac_reversed(mac)?;
        let raw = unsafe { libc::socket(AF_BLUETOOTH, libc::SOCK_STREAM, BTPROTO_RFCOMM) };
        if raw < 0 {
            return Err(TransportError::Io(io::Error::last_os_error()));
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        set_timeout(fd.as_raw_fd(), libc::SO_RCVTIMEO, timeout)?;
        set_timeout(fd.as_raw_fd(), libc::SO_SNDTIMEO, timeout)?;

        let addr = SockAddrRc { rc_family: AF_BLUETOOTH as u16, rc_bdaddr: bdaddr, rc_channel: channel };
        let rc = unsafe {
            libc::connect(
                fd.as_raw_fd(),
                (&addr as *const SockAddrRc).cast(),
                mem::size_of::<SockAddrRc>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            let err = io::Error::last_os_error();
            return Err(match err.raw_os_error() {
                Some(libc::ECONNREFUSED | libc::EBUSY) => TransportError::Busy,
                Some(libc::EHOSTDOWN | libc::EHOSTUNREACH | libc::ENETUNREACH | libc::ETIMEDOUT) => {
                    TransportError::Disconnected
                }
                _ => TransportError::Io(err),
            });
        }
        Ok(Self { fd })
    }

    pub fn send_all(&self, buf: &[u8]) -> Result<(), TransportError> {
        let mut sent = 0;
        while sent < buf.len() {
            let n =
                unsafe { libc::send(self.fd.as_raw_fd(), buf[sent..].as_ptr().cast(), buf.len() - sent, 0) };
            if n < 0 {
                return Err(TransportError::Io(io::Error::last_os_error()));
            }
            sent += n as usize;
        }
        Ok(())
    }

    pub fn recv_some(&self, buf: &mut [u8]) -> Result<usize, TransportError> {
        let n = unsafe { libc::recv(self.fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n < 0 {
            return Err(TransportError::Io(io::Error::last_os_error()));
        }
        Ok(n as usize)
    }
}

fn set_timeout(fd: i32, opt: i32, dur: Duration) -> Result<(), TransportError> {
    let tv = libc::timeval {
        tv_sec: dur.as_secs() as libc::time_t,
        tv_usec: dur.subsec_micros() as libc::suseconds_t,
    };
    let rc = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            opt,
            (&tv as *const libc::timeval).cast(),
            mem::size_of::<libc::timeval>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(TransportError::Io(io::Error::last_os_error()));
    }
    Ok(())
}

/// BlueZ `sockaddr_rc.rc_bdaddr` stores MAC bytes in reverse order.
fn parse_mac_reversed(mac: &str) -> Result<[u8; 6], TransportError> {
    let parts: Vec<&str> = mac.split(':').collect();
    if parts.len() != 6 {
        return Err(TransportError::InvalidMac(mac.to_string()));
    }
    let mut out = [0u8; 6];
    for (i, part) in parts.iter().enumerate() {
        out[5 - i] = u8::from_str_radix(part, 16).map_err(|_| TransportError::InvalidMac(mac.to_string()))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverses_mac_bytes() {
        assert_eq!(parse_mac_reversed("00:11:22:33:44:55").unwrap(), [0x55, 0x44, 0x33, 0x22, 0x11, 0x00]);
    }
}
