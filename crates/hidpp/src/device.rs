use crate::frame::{self, Reply};
use crate::transport::Transport;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::time::{Duration, Instant};

/// The only features Skysworth Labs may call. Anything else (firmware update, reset,
/// hidden vendor features) is refused before a byte is sent.
pub const ALLOWED_FEATURES: &[u16] = &[
    0x0000, 0x0001, 0x0003, 0x0005, // root, feature set, firmware info, name
    0x1000, 0x1004, // battery level status, unified battery
    0x1300, 0x1B04, 0x2201, 0x40A2, 0x4522, // led control, keys, dpi, fn swap, key disable
    0x8060, 0x8070, 0x8080, 0x8100, 0x8110, // rate, effects, per-key, onboard, button spy
];

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Timeout,
    Unsupported(u16),
    Forbidden(u16),
    Device(u8),
    Protocol(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "device I/O failed: {e}"),
            Error::Timeout => write!(f, "device did not answer in time"),
            Error::Unsupported(id) => write!(f, "device has no feature {id:#06x}"),
            Error::Forbidden(id) => write!(f, "feature {id:#06x} is not allowed"),
            Error::Device(code) => write!(f, "device returned error {code:#04x}"),
            Error::Protocol(what) => write!(f, "unexpected device data: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Other,
}

#[derive(Debug, Clone)]
pub struct Firmware {
    pub unit_id: String,
    pub entities: Vec<String>,
}

pub struct Device<T> {
    transport: T,
    device_index: u8,
    indexes: HashMap<u16, u8>,
    timeout: Duration,
}

impl<T: Transport> Device<T> {
    pub fn new(transport: T) -> Self {
        Self::with_index(transport, frame::DEVICE_INDEX)
    }

    /// Creates a device handle targeting a wired (`0xFF`) or Unifying/Bolt wireless slot (`1..=6`).
    pub fn with_index(transport: T, device_index: u8) -> Self {
        Self { transport, device_index, indexes: HashMap::new(), timeout: Duration::from_millis(1000) }
    }

    pub fn device_index(&self) -> u8 {
        self.device_index
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Calls `function` of `feature` and returns the reply parameters.
    pub fn call(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        if !ALLOWED_FEATURES.contains(&feature) {
            return Err(Error::Forbidden(feature));
        }
        let index = self.index_of(feature)?;
        let report = frame::encode_for(self.device_index, index, function, params)
            .ok_or(Error::Protocol("request too long"))?;
        self.request(&report)
    }

    /// Like `call`, using the 64-byte report.
    pub fn call_very_long(&mut self, feature: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Error> {
        if !ALLOWED_FEATURES.contains(&feature) {
            return Err(Error::Forbidden(feature));
        }
        let index = self.index_of(feature)?;
        let report = frame::encode_very_long_for(self.device_index, index, function, params)
            .ok_or(Error::Protocol("request too long"))?;
        self.request(&report)
    }

    fn index_of(&mut self, feature: u16) -> Result<u8, Error> {
        if feature == 0 {
            return Ok(0);
        }
        if let Some(index) = self.indexes.get(&feature) {
            return Ok(*index);
        }
        let report = frame::encode_for(self.device_index, 0, 0, &feature.to_be_bytes())
            .ok_or(Error::Protocol("request too long"))?;
        let index = self.request(&report)?[0];
        if index == 0 {
            return Err(Error::Unsupported(feature));
        }
        self.indexes.insert(feature, index);
        Ok(index)
    }

    fn request(&mut self, report: &[u8]) -> Result<Vec<u8>, Error> {
        let (index, function) = (report[2], report[3] >> 4);
        // Drop stale input so a late reply cannot answer this request. Bounded
        // because a device in use produces reports continuously.
        for _ in 0..64 {
            if self.transport.recv(Duration::ZERO)?.is_none() {
                break;
            }
        }
        self.transport.send(report)?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(reply) = self.transport.recv(left)? else {
                return Err(Error::Timeout);
            };
            match frame::classify_for(&reply, self.device_index, index, function) {
                Reply::Data(data) => return Ok(data.to_vec()),
                Reply::DeviceError(code) => return Err(Error::Device(code)),
                Reply::Unrelated if left.is_zero() => return Err(Error::Timeout),
                Reply::Unrelated => {}
            }
        }
    }

    pub fn name(&mut self) -> Result<String, Error> {
        let length = usize::from(byte(&self.call(0x0005, 0, &[])?, 0)?);
        let mut name = Vec::with_capacity(length);
        while name.len() < length {
            let chunk = self.call(0x0005, 1, &[name.len() as u8])?;
            if chunk.is_empty() {
                return Err(Error::Protocol("empty name chunk"));
            }
            let take = chunk.len().min(length - name.len());
            name.extend_from_slice(&chunk[..take]);
        }
        Ok(String::from_utf8_lossy(&name).into_owned())
    }

    /// Identifies whether this HID++ device is a mouse, keyboard, or other peripheral.
    pub fn kind(&mut self) -> Result<DeviceKind, Error> {
        if let Ok(reply) = self.call(0x0005, 2, &[]) {
            if let Ok(kind) = byte(&reply, 0) {
                return Ok(match kind {
                    0 | 2 => DeviceKind::Keyboard,
                    3..=5 => DeviceKind::Mouse,
                    _ => DeviceKind::Other,
                });
            }
        }
        let features = self.features()?;
        if features.contains(&0x2201) {
            Ok(DeviceKind::Mouse)
        } else if features.contains(&0x8080) || features.contains(&0x4522) || features.contains(&0x40A2) {
            Ok(DeviceKind::Keyboard)
        } else {
            Ok(DeviceKind::Other)
        }
    }

    /// Every feature ID the device reports. Listing does not call them.
    pub fn features(&mut self) -> Result<Vec<u16>, Error> {
        let count = byte(&self.call(0x0001, 0, &[])?, 0)?;
        let mut features = vec![0x0000];
        for i in 1..=count {
            features.push(be16(&self.call(0x0001, 1, &[i])?, 0)?);
        }
        Ok(features)
    }

    pub fn firmware(&mut self) -> Result<Firmware, Error> {
        let info = self.call(0x0003, 0, &[])?;
        let count = byte(&info, 0)?;
        let unit = info.get(1..5).ok_or(Error::Protocol("short firmware info"))?;
        let unit_id = unit.iter().map(|b| format!("{b:02X}")).collect();
        let mut entities = Vec::new();
        for i in 0..count {
            let e = self.call(0x0003, 1, &[i])?;
            let e = e.get(1..8).ok_or(Error::Protocol("short firmware entity"))?;
            let prefix = String::from_utf8_lossy(&e[..3]);
            let build = u16::from_be_bytes([e[5], e[6]]);
            entities.push(format!("{} {:02X}.{:02X}.B{build:04X}", prefix.trim(), e[3], e[4]));
        }
        Ok(Firmware { unit_id, entities })
    }
}

pub(crate) fn byte(data: &[u8], at: usize) -> Result<u8, Error> {
    data.get(at).copied().ok_or(Error::Protocol("short reply"))
}

pub(crate) fn be16(data: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_be_bytes([byte(data, at)?, byte(data, at + 1)?]))
}
