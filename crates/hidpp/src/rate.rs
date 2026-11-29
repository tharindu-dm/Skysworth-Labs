//! USB report rate, feature 0x8060.
use crate::device::{byte, Device, Error};
use crate::transport::Transport;

const FEATURE: u16 = 0x8060;

/// Bit n set means an interval of n+1 milliseconds is supported.
pub fn parse_rates(mask: u8) -> Vec<u8> {
    (0..8).filter(|bit| mask & (1 << bit) != 0).map(|bit| bit + 1).collect()
}

pub fn supported<T: Transport>(device: &mut Device<T>) -> Result<Vec<u8>, Error> {
    Ok(parse_rates(byte(&device.call(FEATURE, 0, &[])?, 0)?))
}

/// Current report interval in milliseconds.
pub fn current<T: Transport>(device: &mut Device<T>) -> Result<u8, Error> {
    byte(&device.call(FEATURE, 1, &[])?, 0)
}
