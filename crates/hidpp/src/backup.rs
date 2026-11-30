//! Copies the mouse's onboard memory to disk before anything may change it.
use crate::device::{Device, Error};
use crate::onboard::{self, Description, ROM_BASE};
use crate::transport::Transport;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Sector {
    pub number: u16,
    pub data: Vec<u8>,
    /// False is normal for never-used sectors.
    pub crc_ok: bool,
}

/// Every writable sector and factory profile, each read twice and compared.
pub fn read_all_sectors<T: Transport>(
    device: &mut Device<T>,
    description: &Description,
) -> Result<Vec<Sector>, Error> {
    let writable = 0..u16::from(description.sector_count);
    let rom = (1..=u16::from(description.rom_profile_count)).map(|n| ROM_BASE + n);
    writable
        .chain(rom)
        .map(|number| {
            let data = onboard::read_sector(device, number, description.sector_size)?;
            if data != onboard::read_sector(device, number, description.sector_size)? {
                return Err(Error::Protocol("two reads of a sector disagree"));
            }
            Ok(Sector { number, crc_ok: onboard::crc_ok(&data), data })
        })
        .collect()
}

/// Writes a new backup directory. Fails if it already exists.
pub fn write_to_dir(dir: &Path, sectors: &[Sector], manifest: &str) -> io::Result<()> {
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(dir)?;
    for sector in sectors {
        write_synced(&dir.join(format!("sector-{:04x}.bin", sector.number)), &sector.data)?;
    }
    // The manifest comes last, so its presence marks a complete backup.
    write_synced(&dir.join("manifest.json"), manifest.as_bytes())
}

fn write_synced(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// Writes back every backed-up writable sector that has a valid checksum and
/// differs from the device. Returns the sectors written.
///
/// All files are read and checked before the first write.
pub fn restore<T: Transport>(
    device: &mut Device<T>,
    description: &Description,
    dir: &Path,
) -> Result<Vec<u16>, Error> {
    let mut sectors = Vec::new();
    for number in 0..u16::from(description.sector_count) {
        let data = fs::read(dir.join(format!("sector-{number:04x}.bin")))?;
        if data.len() != usize::from(description.sector_size) {
            return Err(Error::Protocol("a backup file has the wrong size"));
        }
        // Never-used sectors fail the checksum; Skysworth Labs never writes them.
        if onboard::crc_ok(&data) {
            sectors.push((number, data));
        }
    }
    let mut written = Vec::new();
    // The directory (sector 0) goes last, once the profiles it names are back.
    for (number, data) in sectors.iter().rev() {
        if onboard::write_sector(device, description, *number, data)? {
            written.push(*number);
        }
    }
    Ok(written)
}
