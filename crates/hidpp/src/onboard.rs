//! Onboard profiles, feature 0x8100.
use crate::crc::crc16;
use crate::device::{be16, byte, Device, Error};
use crate::lighting::{self, Effect};
use crate::transport::Transport;

const FEATURE: u16 = 0x8100;
const CHUNK: u16 = 16;
/// Bytes a profile occupies, plus its CRC.
const PROFILE_LEN: usize = 254;
/// Sectors with this bit set are the read-only factory profiles.
pub const ROM_BASE: u16 = 0x0100;

#[derive(Debug, Clone, PartialEq)]
pub struct Description {
    pub memory_model: u8,
    pub profile_format: u8,
    pub profile_count: u8,
    pub rom_profile_count: u8,
    pub button_count: u8,
    pub sector_count: u8,
    pub sector_size: u16,
    pub shift: u8,
}

impl Description {
    pub fn parse(data: &[u8]) -> Option<Self> {
        let d = data.get(..10)?;
        let sector_size = u16::from_be_bytes([d[7], d[8]]);
        // A profile needs 252 bytes; anything far outside is a misread.
        if !(64..=1024).contains(&sector_size) {
            return None;
        }
        Some(Self {
            memory_model: d[0],
            profile_format: d[1],
            profile_count: d[3],
            rom_profile_count: d[4],
            button_count: d[5],
            sector_count: d[6],
            sector_size,
            shift: d[9],
        })
    }

    pub fn has_gshift(&self) -> bool {
        self.shift & 0x3 == 0x2
    }
}

pub fn description<T: Transport>(device: &mut Device<T>) -> Result<Description, Error> {
    Description::parse(&device.call(FEATURE, 0, &[])?).ok_or(Error::Protocol("bad profile description"))
}

/// True when the mouse runs from its onboard profiles rather than host control.
pub fn is_onboard_mode<T: Transport>(device: &mut Device<T>) -> Result<bool, Error> {
    Ok(byte(&device.call(FEATURE, 2, &[])?, 0)? == 1)
}

/// Sector of the active profile.
pub fn active_sector<T: Transport>(device: &mut Device<T>) -> Result<u16, Error> {
    be16(&device.call(FEATURE, 4, &[])?, 0)
}

/// Reads a whole sector. The device only serves 16 bytes that fit inside it,
/// so the tail is read from `size - 16` and the overlap dropped.
pub fn read_sector<T: Transport>(device: &mut Device<T>, sector: u16, size: u16) -> Result<Vec<u8>, Error> {
    if size < CHUNK {
        return Err(Error::Protocol("sector smaller than one chunk"));
    }
    let mut data = Vec::with_capacity(usize::from(size));
    while data.len() < usize::from(size) {
        let done = data.len() as u16;
        let offset = done.min(size - CHUNK);
        let [s0, s1] = sector.to_be_bytes();
        let [o0, o1] = offset.to_be_bytes();
        let reply = device.call(FEATURE, 5, &[s0, s1, o0, o1])?;
        let fresh = reply
            .get(usize::from(done - offset)..usize::from(CHUNK))
            .ok_or(Error::Protocol("short memory read"))?;
        data.extend_from_slice(fresh);
    }
    Ok(data)
}

/// The last two bytes of a sector are the big-endian CRC of the rest.
pub fn crc_ok(sector: &[u8]) -> bool {
    match sector.split_last_chunk::<2>() {
        Some((body, crc)) => crc16(body) == u16::from_be_bytes(*crc),
        None => false,
    }
}

/// Profile directory (sector 0): `(sector, enabled)` until sector 0xFFFF.
pub fn parse_directory(data: &[u8]) -> Vec<(u16, bool)> {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|e| (u16::from_be_bytes([e[0], e[1]]), e[2] != 0))
        .take_while(|(sector, _)| *sector != 0xFFFF && *sector != 0)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub report_rate_ms: u8,
    pub default_dpi_index: u8,
    pub shift_dpi_index: u8,
    /// Up to five DPI stages; unused ones are 0 or 0xFFFF.
    pub dpi: [u16; 5],
    /// Raw 4-byte button assignments.
    pub buttons: Vec<[u8; 4]>,
}

impl Profile {
    pub fn parse(data: &[u8], button_count: u8) -> Option<Self> {
        let buttons = usize::from(button_count.min(16));
        let mut dpi = [0; 5];
        for (i, value) in dpi.iter_mut().enumerate() {
            *value = u16::from_le_bytes([*data.get(3 + i * 2)?, *data.get(4 + i * 2)?]);
        }
        Some(Self {
            report_rate_ms: *data.first()?,
            default_dpi_index: *data.get(1)?,
            shift_dpi_index: *data.get(2)?,
            dpi,
            buttons: data.get(32..32 + buttons * 4)?.as_chunks::<4>().0.to_vec(),
        })
    }
}

/// The profile fields Skysworth Labs edits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfileSettings {
    pub report_rate_ms: u8,
    /// Used stages first; unused ones are 0.
    pub dpi: [u16; 5],
    pub default_dpi_index: u8,
    pub shift_dpi_index: u8,
}

/// A copy of `sector` with new settings and a fresh CRC. Every other byte is kept.
pub fn apply_settings(
    sector: &[u8],
    settings: &ProfileSettings,
    supported_rates: &[u8],
    supported_dpi: &[u16],
) -> Result<Vec<u8>, &'static str> {
    if !crc_ok(sector) || sector.len() < PROFILE_LEN {
        return Err("the stored profile is damaged");
    }
    if !supported_rates.contains(&settings.report_rate_ms) {
        return Err("unsupported polling rate");
    }
    let used = settings.dpi.iter().take_while(|d| **d != 0).count();
    if used == 0 {
        return Err("at least one DPI stage is needed");
    }
    if settings.dpi[used..].iter().any(|d| *d != 0) {
        return Err("unused DPI stages must come last");
    }
    if !settings.dpi[..used].iter().all(|d| supported_dpi.contains(d)) {
        return Err("unsupported DPI value");
    }
    if usize::from(settings.default_dpi_index) >= used || usize::from(settings.shift_dpi_index) >= used {
        return Err("default and shift DPI must be used stages");
    }
    let mut new = sector.to_vec();
    new[0] = settings.report_rate_ms;
    new[1] = settings.default_dpi_index;
    new[2] = settings.shift_dpi_index;
    for (i, value) in settings.dpi.iter().enumerate() {
        new[3 + i * 2..5 + i * 2].copy_from_slice(&value.to_le_bytes());
    }
    reseal(&mut new);
    Ok(new)
}

fn reseal(sector: &mut [u8]) {
    let body = sector.len() - 2;
    let crc = crc16(&sector[..body]);
    sector[body..].copy_from_slice(&crc.to_be_bytes());
}

/// A copy of `sector` with new zone effects and a fresh CRC.
pub fn apply_lighting(sector: &[u8], zones: &[Effect; 2]) -> Result<Vec<u8>, &'static str> {
    if !crc_ok(sector) || sector.len() < PROFILE_LEN {
        return Err("the stored profile is damaged");
    }
    let mut new = sector.to_vec();
    for (i, effect) in zones.iter().enumerate() {
        effect.check()?;
        let at = lighting::PROFILE_OFFSET + i * lighting::BLOCK;
        new[at..at + lighting::BLOCK].copy_from_slice(&effect.block());
    }
    reseal(&mut new);
    Ok(new)
}

/// Writes one writable sector and reads it back. Returns false if the sector
/// already held this data, in which case nothing is written.
pub fn write_sector<T: Transport>(
    device: &mut Device<T>,
    description: &Description,
    sector: u16,
    data: &[u8],
) -> Result<bool, Error> {
    let size = description.sector_size;
    if sector >= u16::from(description.sector_count) {
        return Err(Error::Protocol("sector is not writable"));
    }
    if data.len() != usize::from(size) || !crc_ok(data) {
        return Err(Error::Protocol("refusing to write data with a bad size or CRC"));
    }
    if read_sector(device, sector, size)? == data {
        return Ok(false);
    }
    let [s0, s1] = sector.to_be_bytes();
    let [n0, n1] = size.to_be_bytes();
    device.call(FEATURE, 6, &[s0, s1, 0, 0, n0, n1])?;
    for chunk in data.chunks(usize::from(CHUNK)) {
        device.call(FEATURE, 7, chunk)?;
    }
    device.call(FEATURE, 8, &[])?;
    if read_sector(device, sector, size)? != data {
        return Err(Error::Protocol("the sector read back differently after writing"));
    }
    Ok(true)
}

/// Switches the mouse to onboard mode and makes it load the profile in `sector`.
pub fn activate<T: Transport>(device: &mut Device<T>, sector: u16) -> Result<(), Error> {
    device.call(FEATURE, 1, &[1])?;
    let [s0, s1] = sector.to_be_bytes();
    device.call(FEATURE, 3, &[s0, s1])?;
    Ok(())
}
