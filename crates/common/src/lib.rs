//! Messages between the service and its clients: one JSON object per line.
pub mod root;

use serde::{Deserialize, Serialize};
pub use skysworthlabs_hidpp::lighting::{Effect, Rgb};
pub use skysworthlabs_soundcore::protocol::{A3040State, AmbientMode, AmbientState, PairedDevice};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

pub const PROTOCOL_VERSION: u32 = 2;
/// Longest accepted message, in bytes (4 MiB for large Gear/Storage/Network payloads).
pub const MAX_MESSAGE: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub v: u32,
    #[serde(flatten)]
    pub command: Command,
}

impl Request {
    pub fn new(command: Command) -> Self {
        Self { v: PROTOCOL_VERSION, command }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// What the devices currently hold.
    State,
    /// Store settings in an onboard profile.
    SaveProfile {
        sector: u16,
        settings: ProfileSettings,
    },
    /// Make the mouse use an onboard profile.
    ActivateProfile {
        sector: u16,
    },
    /// Store the effects of the two light zones in an onboard profile.
    SaveMouseLighting {
        sector: u16,
        zones: [Effect; 2],
    },
    /// Light the keyboard and keep it that way.
    SetKeyboardLighting {
        lighting: KeyboardLighting,
    },
    /// Show lighting on the keyboard without saving it.
    PreviewKeyboardLighting {
        lighting: KeyboardLighting,
    },
    /// Show zone effects on the mouse without writing its memory.
    PreviewMouseLighting {
        zones: [Effect; 2],
    },
    /// Put back the saved lighting after previews.
    EndPreview,
    /// Whether the root service can be used.
    RootStatus,
    /// The laptop's readings and modes.
    Performance,
    SetMode {
        mode: PerfMode,
    },
    SetFan {
        mode: root::FanMode,
    },
    /// Network Center's choices and what it sees.
    Network,
    SetCenter {
        enabled: bool,
    },
    /// The link for apps without a choice of their own.
    SetOtherApps {
        link: root::Link,
    },
    SetAppRule {
        id: String,
        rule: root::AppRule,
    },
    /// Live system telemetry: CPU, GPU, RAM, drive health, and top processes.
    Vitals,
    /// Everything connected to the laptop: USB tree, displays, storage, Bluetooth, input.
    Gear,
    /// Connected Bluetooth headset state.
    Headset,
    SetHeadsetAmbient {
        mode: AmbientMode,
    },
    SetHeadsetVolume {
        pct: u8,
    },
    SetHeadsetMute {
        muted: bool,
    },
    /// GPU/CPU overclocking & power limits view.
    Overclock,
    /// Apply GPU tuning through the root service.
    SetGpuOverclock(GpuTuning),
    /// Restore GPU clocks, offsets, and power limit to defaults.
    ResetGpuOverclock,
    /// Battery health, firmware updates, scheduler, and app settings.
    Settings,
    /// Toggle desktop notifications.
    SetNotifications {
        enabled: bool,
    },
    /// External & internal storage management, folder mirroring, and scheduled backups.
    Storage,
    MountPartition {
        dev_path: String,
    },
    EjectDrive {
        name: String,
    },
    AddMirrorJob {
        name: String,
        source: String,
        target: String,
        delete_extra: bool,
        auto_sync: bool,
        interval_mins: u32,
    },
    RemoveMirrorJob {
        id: String,
    },
    RunMirrorJob {
        id: String,
        /// The job's review, sent back once the person has agreed to it.
        #[serde(default)]
        accept: Option<MirrorReview>,
    },
    AddBackupJob {
        name: String,
        source: String,
        target: String,
        schedule: BackupSchedule,
        /// How many snapshots to keep; all of them without it.
        #[serde(default)]
        keep: Option<u32>,
    },
    RemoveBackupJob {
        id: String,
    },
    RunBackupJob {
        id: String,
    },
    /// Without a destination this makes a new folder near the source, or restores into the
    /// source with `overwrite`. Replaced files are kept in a folder of their own.
    ///
    /// Earlier services keep nothing. They only know the earlier name, so they refuse this one.
    #[serde(rename = "restore_snapshot", alias = "restore_backup")]
    RestoreBackup {
        job_id: String,
        snapshot_id: String,
        destination: Option<String>,
        overwrite: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuTuning {
    pub core_offset_mhz: i32,
    pub mem_offset_mhz: i32,
    pub power_w: u32,
    pub locked_core_min_mhz: Option<u32>,
    pub locked_core_max_mhz: Option<u32>,
    pub locked_mem_min_mhz: Option<u32>,
    pub locked_mem_max_mhz: Option<u32>,
    pub persistence: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuOverclock {
    pub name: String,
    pub core_mhz: Option<u32>,
    pub core_max_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    pub mem_max_mhz: Option<u32>,
    pub power_draw_w: Option<f32>,
    pub power_w: Option<u32>,
    pub power_default_w: Option<u32>,
    pub power_min_w: Option<u32>,
    pub power_max_w: Option<u32>,
    pub core_offset_mhz: Option<i32>,
    pub core_offset_min: Option<i32>,
    pub core_offset_max: Option<i32>,
    pub mem_offset_mhz: Option<i32>,
    pub persistence: Option<bool>,
    pub pstate: Option<String>,
    pub pcie_gen: Option<u32>,
    pub pcie_width: Option<u32>,
    pub throttle_reasons: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuOverclock {
    pub model: String,
    pub pl1_w: Option<u32>,
    pub pl1_max_w: Option<u32>,
    pub pl2_w: Option<u32>,
    pub supported: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OverclockView {
    pub gpu: Option<GpuOverclock>,
    pub cpu: CpuOverclock,
    pub root: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BatteryHealth {
    pub status: String,
    pub capacity_pct: u32,
    pub cycle_count: Option<u32>,
    pub health_pct: Option<f32>,
    pub energy_full_wh: Option<f32>,
    pub energy_design_wh: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirmwareUpdate {
    pub device: String,
    pub name: String,
    pub current_version: String,
    pub latest_version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsView {
    pub battery: Option<BatteryHealth>,
    pub firmware_updates: Vec<FirmwareUpdate>,
    pub firmware_error: Option<String>,
    pub scheduler: Option<String>,
    pub notifications: bool,
    pub root_version: Option<String>,
    pub root_error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuVitals {
    pub usage_pct: Option<f32>,
    pub temp_c: Option<u32>,
    pub freq_mhz: Option<u32>,
    pub cores: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuVitals {
    pub name: String,
    pub usage_pct: Option<u32>,
    pub mem_used_mb: Option<u32>,
    pub mem_total_mb: Option<u32>,
    pub temp_c: Option<u32>,
    pub power_w: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryVitals {
    pub used_mb: u64,
    pub total_mb: u64,
    pub swap_used_mb: u64,
    pub swap_total_mb: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveHealth {
    pub name: String,
    pub model: String,
    pub kind: String,
    pub size_gb: u64,
    pub temp_c: Option<u32>,
    pub health: Option<String>,
    pub wear_pct: Option<u8>,
    pub power_on_hours: Option<u64>,
    pub power_cycles: Option<u64>,
    pub data_written_gb: Option<u64>,
    pub unsafe_shutdowns: Option<u64>,
    pub media_errors: Option<u64>,
    pub trim_supported: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_pct: f32,
    pub mem_mb: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Vitals {
    pub cpu: CpuVitals,
    pub gpu: Option<GpuVitals>,
    pub memory: MemoryVitals,
    pub drives: Vec<DriveHealth>,
    pub processes: Vec<ProcessInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbNode {
    pub bus: u8,
    pub dev: u8,
    pub port: String,
    pub vendor_id: String,
    pub product_id: String,
    pub name: String,
    pub is_hub: bool,
    pub speed_mbps: Option<u32>,
    /// Route hash if Skysworth Labs has a dedicated page for this device (e.g. `#/mouse`).
    pub page: Option<String>,
    pub children: Vec<UsbNode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub connector: String,
    pub name: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveInfo {
    pub name: String,
    pub model: String,
    pub transport: String,
    pub size_gb: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BluetoothDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDevice {
    pub name: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gear {
    pub usb: Vec<UsbNode>,
    pub displays: Vec<DisplayInfo>,
    pub drives: Vec<DriveInfo>,
    pub bluetooth: Vec<BluetoothDevice>,
    pub inputs: Vec<InputDevice>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetworkView {
    pub config: root::NetConfig,
    pub state: Option<root::NetState>,
    /// App names by id, where one is known.
    pub names: std::collections::BTreeMap<String, String>,
    /// Why the root service cannot be used.
    pub root: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerfMode {
    /// A processor power limit.
    Cool,
    Balanced,
    Performance,
    Powersave,
}

/// What the laptop reports. A value it does not offer is absent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Performance {
    pub cpu_c: Option<u32>,
    pub fans_rpm: Vec<u32>,
    pub fan: Option<root::FanMode>,
    pub fan_control: bool,
    /// Whether the fans can also be set to full speed.
    #[serde(default)]
    pub fan_max: bool,
    pub mode: Option<PerfMode>,
    /// Raw active profile reported by `power-profiles-daemon` (`performance`, `balanced`, `power-saver`).
    #[serde(default)]
    pub power_profile: Option<String>,
    /// The processor's long-term power limit.
    pub limit_w: Option<u32>,
    /// Why Cool has nothing to lower here.
    #[serde(default)]
    pub cool_blocked: Option<String>,
    /// Why changes that need the root service cannot be made.
    pub root: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Response {
    Ok(State),
    /// Succeeded, with nothing to report. Previews skip reading the devices.
    Done,
    Error(String),
    /// The root service is running.
    Root(root::RootStatus),
    Performance(Performance),
    Network(NetworkView),
    Vitals(Vitals),
    Gear(Gear),
    Headset(HeadsetView),
    Overclock(OverclockView),
    Settings(SettingsView),
    Storage(StorageView),
    /// A feature that cannot be used now, and what to do about it.
    Unavailable {
        reason: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoragePartition {
    pub name: String,
    pub dev_path: String,
    pub mount_point: Option<String>,
    pub fs_type: Option<String>,
    pub total_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageDrive {
    pub name: String,
    pub dev_path: String,
    pub model: String,
    pub vendor: String,
    pub serial: Option<String>,
    pub kind: String,
    pub transport: String,
    pub external: bool,
    pub usb_id: Option<String>,
    pub size_gb: u64,
    pub temp_c: Option<u32>,
    pub health: Option<String>,
    pub power_cycles: Option<u64>,
    pub power_on_hours: Option<u64>,
    pub partitions: Vec<StoragePartition>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorJob {
    pub id: String,
    pub name: String,
    pub source: String,
    pub target: String,
    pub delete_extra: bool,
    pub auto_sync: bool,
    pub interval_mins: u32,
    pub last_run_epoch: Option<u64>,
    pub last_status: String,
    pub files_copied: u64,
    pub files_deleted: u64,
    /// Set while the job waits for the person to agree to this.
    #[serde(default)]
    pub review: Option<MirrorReview>,
    #[serde(default)]
    pub backoff: Backoff,
}

/// Holds back the automatic runs of a job that keeps failing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backoff {
    /// Failures in a row.
    pub failures: u32,
    pub until_epoch: u64,
}

/// What a mirror would do to files that are in its target now. Nothing is changed before it is accepted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MirrorReview {
    pub remove: u64,
    pub replace: u64,
    /// A few of the files, relative to the target.
    pub examples: Vec<String>,
    /// Stands for the exact files, all of them. Agreeing covers no others.
    #[serde(default)]
    pub plan: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupSchedule {
    #[default]
    Manual,
    Hourly,
    Daily,
    Weekly,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSnapshot {
    pub id: String,
    pub created_epoch: u64,
    pub file_count: u64,
    pub total_bytes: u64,
    /// Files and folders that could not be read.
    #[serde(default)]
    pub left_out: u64,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupJob {
    pub id: String,
    pub name: String,
    pub source: String,
    pub target: String,
    pub schedule: BackupSchedule,
    /// How many snapshots to keep; all of them without it.
    #[serde(default)]
    pub keep: Option<u32>,
    pub last_run_epoch: Option<u64>,
    pub last_status: String,
    #[serde(default)]
    pub backoff: Backoff,
    pub snapshots: Vec<BackupSnapshot>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageView {
    pub drives: Vec<StorageDrive>,
    pub mirrors: Vec<MirrorJob>,
    pub backups: Vec<BackupJob>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeadsetView {
    pub connected: bool,
    pub mac: Option<String>,
    pub name: Option<String>,
    pub battery_pct: Option<u8>,
    pub volume_pct: Option<u8>,
    pub muted: Option<bool>,
    pub codec: Option<String>,
    pub profile: Option<String>,
    pub soundcore_supported: bool,
    pub busy_reason: Option<String>,
    pub state: Option<A3040State>,
    pub paired_devices: Vec<PairedDevice>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChassisKind {
    Laptop,
    Desktop,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub laptop_name: String,
    #[serde(default)]
    pub chassis: ChassisKind,
    pub mouse: Option<Mouse>,
    pub keyboard: Option<Keyboard>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyboard {
    pub name: String,
    pub lighting: KeyboardLighting,
    pub has_effects: bool,
    pub has_per_key: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum KeyboardLighting {
    /// Skysworth Labs leaves the lights to the keyboard's own firmware.
    #[default]
    Default,
    Effect {
        effect: Effect,
    },
    /// Colours by USB HID key code.
    Keys {
        keys: Vec<(u8, Rgb)>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mouse {
    pub name: String,
    pub unit_id: String,
    pub has_onboard: bool,
    pub has_lighting: bool,
    pub supported_rates_ms: Vec<u8>,
    pub dpi_min: u16,
    pub dpi_max: u16,
    pub dpi_step: u16,
    pub current_dpi: u16,
    pub onboard_mode: bool,
    pub active_sector: u16,
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub sector: u16,
    pub enabled: bool,
    /// False when the stored data fails its checksum.
    pub valid: bool,
    pub settings: ProfileSettings,
    /// Primary and logo zone effects; `None` if Skysworth Labs does not know them.
    pub lighting: [Option<Effect>; 2],
    /// Raw 4-byte button assignments, in the mouse's button order.
    pub buttons: Vec<[u8; 4]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSettings {
    pub report_rate_ms: u8,
    pub dpi: [u16; 5],
    pub default_dpi_index: u8,
    pub shift_dpi_index: u8,
}

/// `$XDG_RUNTIME_DIR/skysworthlabs.sock`. The directory is private to the user.
pub fn socket_path() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("skysworthlabs.sock"))
}

/// Reads one newline-terminated message, refusing oversized ones.
pub fn read_message(reader: impl Read) -> io::Result<Option<String>> {
    let mut line = String::new();
    BufReader::new(reader.take(MAX_MESSAGE)).read_line(&mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if !line.ends_with('\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too long or cut off"));
    }
    Ok(Some(line))
}

pub fn write_message(mut writer: impl Write, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    writer.write_all(&line)
}

/// Sends one request to the running service.
pub fn call(command: Command) -> io::Result<Response> {
    let path = socket_path().ok_or_else(|| io::Error::other("XDG_RUNTIME_DIR is not set"))?;
    let stream = UnixStream::connect(path)?;
    // A save reads and writes several sectors, so allow for a slow device.
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    write_message(&stream, &Request::new(command))?;
    let line = read_message(&stream)?.ok_or_else(|| io::Error::other("the service closed the connection"))?;
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_has_a_name_that_earlier_services_refuse() {
        let restore = Command::RestoreBackup {
            job_id: "backup-1".into(),
            snapshot_id: "1".into(),
            destination: None,
            overwrite: false,
        };
        let sent = serde_json::to_string(&Request::new(restore.clone())).unwrap();
        assert!(sent.contains(r#""cmd":"restore_snapshot""#), "{sent}");
        // An earlier app is still understood; what it asks for is done the safe way.
        let earlier = sent.replace("restore_snapshot", "restore_backup");
        assert_eq!(serde_json::from_str::<Request>(&earlier).unwrap().command, restore);
    }
}
