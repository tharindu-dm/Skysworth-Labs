//! Battery level probing for wireless HID++ 2.0 devices (`0x1000` / `0x1004`).
use crate::device::{byte, Device, Error};
use crate::transport::Transport;

const BATTERY_LEVEL_STATUS: u16 = 0x1000;
const UNIFIED_BATTERY: u16 = 0x1004;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryStatus {
    pub percentage: u8,
    pub charging: bool,
}

pub fn read<T: Transport>(device: &mut Device<T>) -> Result<Option<BatteryStatus>, Error> {
    match device.call(UNIFIED_BATTERY, 1, &[]) {
        Ok(reply) => {
            let pct = byte(&reply, 0)?;
            let status = byte(&reply, 2).unwrap_or(0);
            // Unified Battery (0x1004): status 1..=3 indicates charging/slow/full.
            let charging = matches!(status, 1..=3);
            return Ok(Some(BatteryStatus { percentage: pct.min(100), charging }));
        }
        Err(Error::Unsupported(_)) => {}
        Err(e) => return Err(e),
    }

    match device.call(BATTERY_LEVEL_STATUS, 0, &[]) {
        Ok(reply) => {
            let pct = byte(&reply, 0)?;
            let status = byte(&reply, 2).unwrap_or(0);
            // 0x1000: 1 = recharging, 2 = charge in final stage, 3 = charge complete.
            let charging = matches!(status, 1..=3);
            Ok(Some(BatteryStatus { percentage: pct.min(100), charging }))
        }
        Err(Error::Unsupported(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::MockTransport;

    #[test]
    fn reads_unified_battery_0x1004() {
        let mut mock = MockTransport::new();
        // index_of(0x1004) -> index 5
        mock.respond(vec![vec![0x11, 0xFF, 0x00, 0x0B, 5, 0, 0]]);
        // fn 1 -> 84%, level=0, charging=1
        mock.respond(vec![vec![0x11, 0xFF, 5, 0x1B, 84, 0, 1]]);
        let mut dev = Device::new(mock);
        let bat = read(&mut dev).unwrap().unwrap();
        assert_eq!(bat, BatteryStatus { percentage: 84, charging: true });
    }
}
