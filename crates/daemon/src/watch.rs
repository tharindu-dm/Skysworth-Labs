//! Decides when the keyboard has lost its lighting and needs it again.
use std::time::Duration;

/// Wall time running this far ahead of the monotonic clock means the computer slept.
const SLEPT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Watcher {
    seen: Option<u64>,
    pending: bool,
}

impl Watcher {
    /// `device` identifies the current connection, `None` when unplugged.
    /// `awake` and `wall` are the time since the last call on the monotonic
    /// and wall clocks. True until `done` is called or the device goes away.
    pub fn due(&mut self, device: Option<u64>, awake: Duration, wall: Duration) -> bool {
        let slept = wall.saturating_sub(awake) > SLEPT;
        if device != self.seen || slept {
            self.pending = true;
        }
        self.seen = device;
        self.pending && device.is_some()
    }

    pub fn done(&mut self) {
        self.pending = false;
    }
}
