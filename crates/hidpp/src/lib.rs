//! Minimal HID++ 2.0 client for the two devices Skysworth Labs supports.
pub mod backup;
pub mod battery;
pub mod crc;
pub mod device;
pub mod dpi;
#[cfg(feature = "fake")]
pub mod fake;
pub mod frame;
pub mod hidraw;
pub mod lighting;
pub mod onboard;
pub mod rate;
pub mod transport;
