//! The hub as the daemon ships it, with everything outside of it replaced.
use skysworthlabs_common::{AmbientMode, HeadsetView};
use skysworthlabs_daemon::headset::Headsets;
use skysworthlabs_daemon::hub::Setup;
use skysworthlabs_daemon::performance::Profiles;
use skysworthlabs_hidpp::fake::FakeDevice;
use std::path::Path;

/// Nothing connected or installed, and every file below `dir`. Only the readings of drives, NVIDIA
/// cards, Bluetooth devices and firmware updates still ask this computer, so tests must not expect any.
pub fn setup(dir: &Path) -> Setup<FakeDevice> {
    Setup {
        sys: dir.join("sys"),
        proc: dir.join("proc"),
        data: dir.into(),
        config: dir.into(),
        apps: vec![dir.join("share")],
        root: dir.join("absent.sock"),
        mouse: Box::new(|| Ok(None)),
        keyboard: Box::new(|| Ok(None)),
        profiles: Box::new(Absent),
        headsets: Box::new(Absent),
    }
}

pub struct Absent;

impl Profiles for Absent {
    fn get(&mut self) -> Result<String, String> {
        Err("no profiles".into())
    }
    fn set(&mut self, _name: &str) -> Result<(), String> {
        Err("no profiles".into())
    }
}

impl Headsets for Absent {
    fn read(&self) -> HeadsetView {
        HeadsetView::default()
    }
    fn set_ambient(&self, _mode: AmbientMode) -> Result<HeadsetView, String> {
        Err("no headset".into())
    }
    fn set_volume(&self, _pct: u8) -> Result<HeadsetView, String> {
        Err("no headset".into())
    }
    fn set_mute(&self, _muted: bool) -> Result<HeadsetView, String> {
        Err("no headset".into())
    }
}
