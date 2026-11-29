//! Adjustable DPI, feature 0x2201 (sensor 0).
use crate::device::{be16, Device, Error};
use crate::transport::Transport;

const FEATURE: u16 = 0x2201;
/// A list word with the top three bits set is a range step, not a DPI value.
const RANGE_MARK: u16 = 0xE000;

/// Parses the big-endian DPI list: values, `0xE000 | step, last` ranges, 0 ends.
pub fn parse_dpi_list(data: &[u8]) -> Option<Vec<u16>> {
    let mut words = data.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c));
    let mut list: Vec<u16> = Vec::new();
    loop {
        let word = words.next()?;
        if word == 0 {
            return Some(list);
        }
        if word & RANGE_MARK != RANGE_MARK {
            list.push(word);
            continue;
        }
        let step = word & !RANGE_MARK;
        let last = words.next()?;
        let mut value = *list.last()?;
        if step == 0 || last <= value {
            return None;
        }
        while let Some(next) = value.checked_add(step).filter(|v| *v <= last) {
            list.push(next);
            value = next;
        }
    }
}

/// DPI values the sensor accepts.
pub fn supported<T: Transport>(device: &mut Device<T>) -> Result<Vec<u16>, Error> {
    let mut data = Vec::new();
    for page in 0..=u8::MAX {
        let reply = device.call(FEATURE, 1, &[0, 0, page])?;
        data.extend_from_slice(reply.get(1..).unwrap_or_default());
        // Values are 2 bytes; the list ends with a zero word.
        if data.as_chunks::<2>().0.contains(&[0, 0]) {
            break;
        }
    }
    parse_dpi_list(&data).ok_or(Error::Protocol("bad DPI list"))
}

/// DPI currently in use.
pub fn current<T: Transport>(device: &mut Device<T>) -> Result<u16, Error> {
    let reply = device.call(FEATURE, 2, &[0])?;
    match be16(&reply, 1)? {
        0 => be16(&reply, 3), // 0 means "the default"
        dpi => Ok(dpi),
    }
}
