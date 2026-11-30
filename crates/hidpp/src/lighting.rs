//! Lighting: effects (feature 0x8070, also stored in onboard profiles) and
//! per-key colours (feature 0x8080).
use crate::device::{byte, Device, Error};
use crate::transport::Transport;
use serde::{Deserialize, Serialize};

const EFFECTS: u16 = 0x8070;
const PER_KEY: u16 = 0x8080;
/// Key colours that fit in one very long report.
const KEYS_PER_REPORT: usize = 14;
/// Per-key address group of the ordinary keys; key IDs are USB HID usages.
const KEY_GROUP: u8 = 0x01;
/// Where a profile stores its two zone effects, 11 bytes each.
pub(crate) const PROFILE_OFFSET: usize = 208;
pub const BLOCK: usize = 11;

pub type Rgb = [u8; 3];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum Effect {
    Off,
    Static { color: Rgb },
    Breathe { color: Rgb, period_ms: u16, brightness: u8 },
    Cycle { period_ms: u16, brightness: u8 },
}

impl Effect {
    fn id(&self) -> u8 {
        match self {
            Effect::Off => 0x00,
            Effect::Static { .. } => 0x01,
            Effect::Cycle { .. } => 0x03,
            Effect::Breathe { .. } => 0x0A,
        }
    }

    /// The effect ID followed by its ten parameter bytes.
    pub fn block(&self) -> [u8; BLOCK] {
        let mut b = [0; BLOCK];
        b[0] = self.id();
        match *self {
            Effect::Off => {}
            Effect::Static { color } => b[1..4].copy_from_slice(&color),
            Effect::Breathe { color, period_ms, brightness } => {
                b[1..4].copy_from_slice(&color);
                b[4..6].copy_from_slice(&period_ms.to_be_bytes());
                b[7] = brightness;
            }
            Effect::Cycle { period_ms, brightness } => {
                b[6..8].copy_from_slice(&period_ms.to_be_bytes());
                b[8] = brightness;
            }
        }
        b
    }

    /// `None` for effects Skysworth Labs does not know.
    pub fn decode(b: &[u8; BLOCK]) -> Option<Self> {
        let color = [b[1], b[2], b[3]];
        // A stored brightness of 0 means full brightness.
        let full = |v: u8| if v == 0 { 100 } else { v.min(100) };
        Some(match b[0] {
            0x00 => Effect::Off,
            0x01 => Effect::Static { color },
            0x03 => Effect::Cycle { period_ms: u16::from_be_bytes([b[6], b[7]]), brightness: full(b[8]) },
            0x0A => {
                Effect::Breathe { color, period_ms: u16::from_be_bytes([b[4], b[5]]), brightness: full(b[7]) }
            }
            _ => return None,
        })
    }

    pub fn check(&self) -> Result<(), &'static str> {
        match *self {
            Effect::Breathe { period_ms, brightness, .. } | Effect::Cycle { period_ms, brightness } => {
                if !(1000..=20000).contains(&period_ms) {
                    Err("the effect period must be 1 to 20 seconds")
                } else if !(1..=100).contains(&brightness) {
                    Err("brightness must be 1 to 100 percent")
                } else {
                    Ok(())
                }
            }
            Effect::Off | Effect::Static { .. } => Ok(()),
        }
    }
}

/// The two zone effects stored in a profile sector.
pub fn profile_zones(sector: &[u8]) -> Option<[Option<Effect>; 2]> {
    let zone = |i: usize| {
        let at = PROFILE_OFFSET + i * BLOCK;
        sector.get(at..at + BLOCK)?.try_into().ok().map(Effect::decode)
    };
    Some([zone(0)?, zone(1)?])
}

/// Runs an effect on a zone now. It is not stored on the device.
pub fn set_effect<T: Transport>(device: &mut Device<T>, zone: u8, effect: &Effect) -> Result<(), Error> {
    effect.check().map_err(Error::Protocol)?;
    let count = byte(&device.call(EFFECTS, 1, &[zone, 0xFF, 0])?, 3)?;
    let block = effect.block();
    // Effects are selected by their position in the zone's own list.
    for index in 0..count {
        let info = device.call(EFFECTS, 2, &[zone, index, 0])?;
        if u16::from_be_bytes([byte(&info, 2)?, byte(&info, 3)?]) == u16::from(effect.id()) {
            let mut params = [0; 16];
            params[0] = zone;
            params[1] = index;
            params[2..12].copy_from_slice(&block[1..]);
            device.call(EFFECTS, 3, &params)?;
            return Ok(());
        }
    }
    Err(Error::Protocol("the device does not offer this effect"))
}

/// Lets software drive the mouse lights, or hands them back to the mouse.
pub fn take_control<T: Transport>(device: &mut Device<T>, software: bool) -> Result<(), Error> {
    device.call(EFFECTS, 8, &[u8::from(software)])?;
    Ok(())
}

/// Colours individual keys and shows the result. Not stored on the device.
pub fn set_keys<T: Transport>(device: &mut Device<T>, keys: &[(u8, Rgb)]) -> Result<(), Error> {
    for batch in keys.chunks(KEYS_PER_REPORT) {
        let mut params = vec![0, KEY_GROUP, 0, batch.len() as u8];
        for (id, color) in batch {
            params.push(*id);
            params.extend_from_slice(color);
        }
        device.call_very_long(PER_KEY, 3, &params)?;
    }
    device.call(PER_KEY, 5, &[])?;
    Ok(())
}
