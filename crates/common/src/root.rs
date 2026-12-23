//! Messages between the user service and the root service: one JSON object per line.
use crate::{read_message, write_message};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ROOT_PROTOCOL_VERSION: u32 = 1;
/// Created by systemd; see `packaging/skysworthlabs-rootd.socket`.
pub const ROOT_SOCKET: &str = "/run/skysworthlabs/rootd.sock";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootRequest {
    pub v: u32,
    #[serde(flatten)]
    pub command: RootCommand,
}

/// Everything the root service can be asked to do. Nothing else is accepted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum RootCommand {
    Status,
    SetFan {
        mode: FanMode,
    },
    /// Limit the processor's power so that it runs cooler.
    SetCool {
        on: bool,
    },
    /// Network Center's state and the apps it can see.
    Network,
    /// Turn Network Center on or off and say how each app should connect.
    SetNetwork {
        config: NetConfig,
    },
    /// Apply GPU clock offsets, locked clocks, power limit, and persistence mode.
    SetGpuOverclock(crate::GpuTuning),
    /// Restore GPU clocks, offsets, and power limit to defaults.
    ResetGpuOverclock,
}

/// Which connection an app uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// No choice: an app follows the setting for other apps, which follow the system.
    #[default]
    Auto,
    Ethernet,
    Wifi,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppRule {
    pub link: Link,
    pub blocked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetConfig {
    pub enabled: bool,
    /// For apps without a rule of their own.
    pub other: Link,
    /// By app id.
    pub apps: BTreeMap<String, AppRule>,
}

pub const MAX_RULES: usize = 200;
const MAX_ID: usize = 128;

impl NetConfig {
    /// Refuses more, or stranger, rules than any desktop has apps.
    pub fn check(&self) -> Result<(), String> {
        if self.apps.len() > MAX_RULES {
            return Err(format!("more than {MAX_RULES} app rules"));
        }
        let usable = |id: &str| !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control);
        match self.apps.keys().find(|id| !usable(id)) {
            Some(id) => Err(format!("not an app id: {id:?}")),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetState {
    pub enabled: bool,
    /// The interface each choice would use now, if it is connected.
    pub ethernet: Option<String>,
    pub wifi: Option<String>,
    /// Why link choices are not being applied.
    pub paused: Option<String>,
    pub error: Option<String>,
    pub apps: Vec<AppUsage>,
}

/// Bytes since Network Center was turned on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUsage {
    pub id: String,
    pub running: bool,
    pub up: u64,
    pub down: u64,
}

/// The only fan settings there are: left to the firmware, or full speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanMode {
    Auto,
    Max,
}

/// A laptop fan driver, by its hwmon name, and what its `pwm1_enable` takes for each mode.
#[derive(Debug, PartialEq, Eq)]
pub struct FanChip {
    pub name: &'static str,
    pub auto: &'static str,
    /// Not every driver can switch to full speed.
    pub max: Option<&'static str>,
}

/// Values from the kernel drivers: hp-wmi, asus-wmi, thinkpad_acpi, acer-wmi and dell-smm-hwmon.
pub const FAN_CHIPS: &[FanChip] = &[
    FanChip { name: "hp", auto: "2", max: Some("0") },
    FanChip { name: "asus", auto: "2", max: Some("0") },
    FanChip { name: "thinkpad", auto: "2", max: Some("0") },
    FanChip { name: "acer", auto: "2", max: Some("0") },
    // Refuses "0"; its "1" stops the automatic control at whatever speed the fan has.
    FanChip { name: "dell_smm", auto: "2", max: None },
];

/// The fan drivers below `sys` that can be switched: each one's `pwm1_enable` and its entry.
pub fn fan_switches(sys: &Path) -> Vec<(PathBuf, &'static FanChip)> {
    let folders = std::fs::read_dir(sys.join("class/hwmon")).into_iter().flatten().flatten();
    folders
        .filter_map(|folder| {
            let name = std::fs::read_to_string(folder.path().join("name")).ok()?;
            let chip = FAN_CHIPS.iter().find(|chip| chip.name == name.trim())?;
            let switch = folder.path().join("pwm1_enable");
            switch.exists().then_some((switch, chip))
        })
        .collect()
}

/// The cool setting's long and short power limits, in microwatts.
pub const COOL_LONG_UW: u64 = 25_000_000;
pub const COOL_SHORT_UW: u64 = 60_000_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootResponse {
    Status(RootStatus),
    /// The change was made.
    Done,
    Network(NetState),
    Error(String),
    /// The request used another protocol version; this is the one spoken here.
    Unsupported {
        protocol: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootStatus {
    pub version: String,
    pub protocol: u32,
    /// Whether the cool limit is on. Older services do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cool: Option<bool>,
}

/// Sends one request to the root service listening on `socket`.
pub fn call_root(socket: &Path, command: RootCommand) -> io::Result<RootResponse> {
    let stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    write_message(&stream, &RootRequest { v: ROOT_PROTOCOL_VERSION, command })?;
    let line = read_message(&stream)?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::UnexpectedEof, "the root service closed the connection")
    })?;
    Ok(serde_json::from_str(&line)?)
}
