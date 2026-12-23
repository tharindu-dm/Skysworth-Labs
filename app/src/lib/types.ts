// Mirrors crates/common.
export interface ProfileSettings {
  report_rate_ms: number;
  /** Five stages; unused ones are 0 and come last. */
  dpi: number[];
  default_dpi_index: number;
  shift_dpi_index: number;
}

export type Rgb = number[];

export type Effect =
  | { effect: "off" }
  | { effect: "static"; color: Rgb }
  | { effect: "breathe"; color: Rgb; period_ms: number; brightness: number }
  | { effect: "cycle"; period_ms: number; brightness: number };

export type KeyboardLighting =
  | { mode: "default" }
  | { mode: "effect"; effect: Effect }
  | { mode: "keys"; keys: [number, Rgb][] };

export interface Profile {
  sector: number;
  enabled: boolean;
  valid: boolean;
  settings: ProfileSettings;
  /** Primary and logo zones; null for an effect Skysworth Labs does not know. */
  lighting: (Effect | null)[];
  /** Raw 4-byte assignments in the mouse's button order. */
  buttons: number[][];
}

export interface Mouse {
  name: string;
  unit_id: string;
  has_onboard: boolean;
  has_lighting: boolean;
  supported_rates_ms: number[];
  dpi_min: number;
  dpi_max: number;
  dpi_step: number;
  current_dpi: number;
  onboard_mode: boolean;
  active_sector: number;
  profiles: Profile[];
}

export type ChassisKind = "laptop" | "desktop" | "unknown";

export interface State {
  laptop_name: string;
  chassis?: ChassisKind;
  mouse: Mouse | null;
  keyboard: { name: string; lighting: KeyboardLighting; has_effects: boolean; has_per_key: boolean } | null;
}

export type Command =
  | { cmd: "state" }
  | { cmd: "save_profile"; sector: number; settings: ProfileSettings }
  | { cmd: "activate_profile"; sector: number }
  | { cmd: "save_mouse_lighting"; sector: number; zones: Effect[] }
  | { cmd: "set_keyboard_lighting"; lighting: KeyboardLighting }
  | Preview;

export type FanMode = "auto" | "max";
export type PerfMode = "cool" | "balanced" | "performance" | "powersave";

export interface Performance {
  cpu_c: number | null;
  fans_rpm: readonly number[];
  fan: FanMode | null;
  fan_control: boolean;
  /** Whether the fans can also be set to full speed. */
  fan_max: boolean;
  mode: PerfMode | null;
  power_profile?: string | null;
  limit_w: number | null;
  /** Why Cool has nothing to lower here. */
  cool_blocked: string | null;
  /** Why changes that need the root service cannot be made. */
  root: string | null;
}

export type LaptopCommand =
  | { cmd: "performance" }
  | { cmd: "set_mode"; mode: PerfMode }
  | { cmd: "set_fan"; mode: FanMode };

export type Link = "auto" | "ethernet" | "wifi";

export interface AppRule {
  link: Link;
  blocked: boolean;
}

export interface NetworkView {
  config: { enabled: boolean; other: Link; apps: Record<string, AppRule> };
  state: {
    enabled: boolean;
    ethernet: string | null;
    wifi: string | null;
    paused: string | null;
    error: string | null;
    apps: { id: string; running: boolean; up: number; down: number }[];
  } | null;
  names: Record<string, string>;
  root: string | null;
}

export type NetworkCommand =
  | { cmd: "network" }
  | { cmd: "set_center"; enabled: boolean }
  | { cmd: "set_other_apps"; link: Link }
  | { cmd: "set_app_rule"; id: string; rule: AppRule };

export interface CpuVitals {
  usage_pct: number | null;
  temp_c: number | null;
  freq_mhz: number | null;
  cores: number;
}

export interface GpuVitals {
  name: string;
  usage_pct: number | null;
  mem_used_mb: number | null;
  mem_total_mb: number | null;
  temp_c: number | null;
  power_w: number | null;
}

export interface MemoryVitals {
  used_mb: number;
  total_mb: number;
  swap_used_mb: number;
  swap_total_mb: number;
}

export interface DriveHealth {
  name: string;
  model: string;
  kind: string;
  size_gb: number;
  temp_c: number | null;
  health: string | null;
  wear_pct: number | null;
  power_on_hours: number | null;
  power_cycles: number | null;
  data_written_gb: number | null;
  unsafe_shutdowns: number | null;
  media_errors: number | null;
  trim_supported: boolean;
}

export interface ProcessInfo {
  pid: number;
  name: string;
  cpu_pct: number;
  mem_mb: number;
}

export interface Vitals {
  cpu: CpuVitals;
  gpu: GpuVitals | null;
  memory: MemoryVitals;
  drives: DriveHealth[];
  processes: ProcessInfo[];
}

export type VitalsCommand = { cmd: "vitals" };

export interface UsbNode {
  bus: number;
  dev: number;
  port: string;
  vendor_id: string;
  product_id: string;
  name: string;
  is_hub: boolean;
  speed_mbps: number | null;
  page: string | null;
  children: UsbNode[];
}

export interface DisplayInfo {
  connector: string;
  name: string | null;
  enabled: boolean;
}

export interface DriveInfo {
  name: string;
  model: string;
  transport: string;
  size_gb: number;
  removable: boolean;
}

export interface BluetoothDevice {
  mac: string;
  name: string;
  connected: boolean;
}

export interface InputDevice {
  name: string;
  kind: string;
}

export interface Gear {
  usb: UsbNode[];
  displays: DisplayInfo[];
  drives: DriveInfo[];
  bluetooth: BluetoothDevice[];
  inputs: InputDevice[];
}

export type GearCommand = { cmd: "gear" };

/** Shows lighting on a device without saving it. */
export type AmbientMode = "noise_cancelling" | "transparency" | "normal";

export interface AmbientState {
  mode: AmbientMode;
  anc_submode: number;
  transparency_mode: number;
  custom_anc: number;
  custom_transparency: number;
  wind_noise: boolean;
}

export interface A3040State {
  battery_level: number;
  charging: boolean;
  firmware: string;
  serial: string;
  eq_preset: number;
  eq_bands_db: number[];
  controls_raw: number[];
  ambient: AmbientState;
  safe_volume_db: number;
}

export interface PairedDevice {
  connected: boolean;
  mac: string;
  name: string;
}

export interface HeadsetView {
  connected: boolean;
  mac: string | null;
  name: string | null;
  battery_pct: number | null;
  volume_pct: number | null;
  muted: boolean | null;
  codec: string | null;
  profile: string | null;
  soundcore_supported: boolean;
  busy_reason: string | null;
  state: A3040State | null;
  paired_devices: PairedDevice[];
}

export type HeadsetCommand =
  | { cmd: "headset" }
  | { cmd: "set_headset_ambient"; mode: AmbientMode }
  | { cmd: "set_headset_volume"; pct: number }
  | { cmd: "set_headset_mute"; muted: boolean };

export interface GpuTuning {
  core_offset_mhz: number;
  mem_offset_mhz: number;
  power_w: number;
  locked_core_min_mhz: number | null;
  locked_core_max_mhz: number | null;
  locked_mem_min_mhz: number | null;
  locked_mem_max_mhz: number | null;
  persistence: boolean;
}

export interface GpuOverclock {
  name: string;
  core_mhz: number | null;
  core_max_mhz: number | null;
  mem_mhz: number | null;
  mem_max_mhz: number | null;
  power_draw_w: number | null;
  power_w: number | null;
  power_default_w: number | null;
  power_min_w: number | null;
  power_max_w: number | null;
  core_offset_mhz: number | null;
  core_offset_min: number | null;
  core_offset_max: number | null;
  mem_offset_mhz: number | null;
  persistence: boolean | null;
  pstate: string | null;
  pcie_gen: number | null;
  pcie_width: number | null;
  throttle_reasons: string[];
}

export interface CpuOverclock {
  model: string;
  pl1_w: number | null;
  pl1_max_w: number | null;
  pl2_w: number | null;
  supported: boolean;
  reason: string;
}

export interface OverclockView {
  gpu: GpuOverclock | null;
  cpu: CpuOverclock;
  root: string | null;
}

export type OverclockCommand =
  | { cmd: "overclock" }
  | ({ cmd: "set_gpu_overclock" } & GpuTuning)
  | { cmd: "reset_gpu_overclock" };

export interface BatteryHealth {
  status: string;
  capacity_pct: number;
  cycle_count: number | null;
  health_pct: number | null;
  energy_full_wh: number | null;
  energy_design_wh: number | null;
}

export interface FirmwareUpdate {
  device: string;
  name: string;
  current_version: string;
  latest_version: string;
}

export interface SettingsView {
  battery: BatteryHealth | null;
  firmware_updates: FirmwareUpdate[];
  firmware_error: string | null;
  scheduler: string | null;
  notifications: boolean;
  root_version: string | null;
  root_error: string | null;
}

export type SettingsCommand =
  | { cmd: "settings" }
  | { cmd: "set_notifications"; enabled: boolean };

export interface StoragePartition {
  name: string;
  dev_path: string;
  mount_point: string | null;
  fs_type: string | null;
  total_bytes: number;
  used_bytes: number;
}

export interface StorageDrive {
  name: string;
  dev_path: string;
  model: string;
  vendor: string;
  serial: string | null;
  kind: string;
  transport: string;
  external: boolean;
  usb_id: string | null;
  size_gb: number;
  temp_c: number | null;
  health: string | null;
  power_cycles: number | null;
  power_on_hours: number | null;
  partitions: StoragePartition[];
}

export interface MirrorJob {
  id: string;
  name: string;
  source: string;
  target: string;
  delete_extra: boolean;
  auto_sync: boolean;
  interval_mins: number;
  last_run_epoch: number | null;
  last_status: string;
  files_copied: number;
  files_deleted: number;
  /** Set while the job waits for the person to agree to this. */
  review: MirrorReview | null;
  backoff: Backoff;
}

/** Holds back the automatic runs of a job that keeps failing. */
export interface Backoff {
  /** Failures in a row. */
  failures: number;
  until_epoch: number;
}

/** What a mirror would do to files that are in its target now. */
export interface MirrorReview {
  remove: number;
  replace: number;
  examples: string[];
  /** Stands for the exact files; sent back unchanged. */
  plan: string;
}

export type BackupSchedule = "manual" | "hourly" | "daily" | "weekly";

export interface BackupSnapshot {
  id: string;
  created_epoch: number;
  file_count: number;
  total_bytes: number;
  /** Files and folders that could not be read. */
  left_out: number;
  path: string;
}

export interface BackupJob {
  id: string;
  name: string;
  source: string;
  target: string;
  schedule: BackupSchedule;
  /** How many snapshots to keep; all of them without it. */
  keep: number | null;
  last_run_epoch: number | null;
  last_status: string;
  backoff: Backoff;
  snapshots: BackupSnapshot[];
}

export interface StorageView {
  drives: StorageDrive[];
  mirrors: MirrorJob[];
  backups: BackupJob[];
}

export type StorageCommand =
  | { cmd: "storage" }
  | { cmd: "mount_partition"; dev_path: string }
  | { cmd: "eject_drive"; name: string }
  | {
      cmd: "add_mirror_job";
      name: string;
      source: string;
      target: string;
      delete_extra: boolean;
      auto_sync: boolean;
      interval_mins: number;
    }
  | { cmd: "remove_mirror_job"; id: string }
  | { cmd: "run_mirror_job"; id: string; accept?: MirrorReview | null }
  | { cmd: "add_backup_job"; name: string; source: string; target: string; schedule: BackupSchedule; keep?: number | null }
  | { cmd: "remove_backup_job"; id: string }
  | { cmd: "run_backup_job"; id: string }
  | { cmd: "restore_snapshot"; job_id: string; snapshot_id: string; destination: string | null; overwrite: boolean };

export type Preview =
  | { cmd: "preview_keyboard_lighting"; lighting: KeyboardLighting }
  | { cmd: "preview_mouse_lighting"; zones: Effect[] }
  | { cmd: "end_preview" };
