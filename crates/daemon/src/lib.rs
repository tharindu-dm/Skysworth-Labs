//! The device owner and fine-grained subsystem hub.
pub mod dbus;
pub mod gear;
pub mod headset;
pub mod hub;
mod keyboard;
pub mod network;
pub mod nvml;
pub mod overclock;
pub mod performance;
pub mod root_client;
pub mod settings;
pub mod storage;
pub mod system;
pub mod uevent;
pub mod vitals;
mod watch;

/// `base/skysworthlabs/rel`, or while that does not exist, the same file under the
/// newest earlier project name that has it, so earlier backups are still found.
pub fn data_path(base: &std::path::Path, rel: &str) -> std::path::PathBuf {
    let new = base.join("skysworthlabs").join(rel);
    if new.exists() {
        return new;
    }
    ["strikelabs", "victuslabs", "localhub"]
        .iter()
        .map(|name| base.join(name).join(rel))
        .find(|old| old.exists())
        .unwrap_or(new)
}

use skysworthlabs_common::{
    Command, Keyboard, KeyboardLighting, Mouse, Profile, Request, Response, State, PROTOCOL_VERSION,
};
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::transport::Transport;
use skysworthlabs_hidpp::{backup, dpi, lighting, onboard, rate};
use std::io;
use std::path::PathBuf;
pub use watch::Watcher;

/// Opens the mouse; `Ok(None)` when it is not plugged in.
pub type Opener<T> = Box<dyn FnMut() -> io::Result<Option<T>> + Send>;

pub struct Service<T> {
    backups: PathBuf,
    open: Opener<T>,
    mouse: Option<Device<T>>,
    cached_mouse: Option<Mouse>,
    open_keyboard: Option<Opener<T>>,
    /// Where the keyboard lighting is kept, and what it holds.
    lighting_file: PathBuf,
    lighting: KeyboardLighting,
    /// Which devices show unsaved lighting.
    keyboard_previewed: bool,
    mouse_previewed: bool,
    /// The root service's socket; without one it counts as not installed.
    root: Option<std::path::PathBuf>,
    laptop: Option<performance::Laptop>,
    center: Option<network::Center>,
    vitals: vitals::VitalsReader,
    gear: gear::GearReader,
    overclock: Option<overclock::OverclockReader>,
    settings: Option<settings::SettingsManager>,
    storage: Option<storage::StorageManager>,
}

type Failure = Box<dyn std::error::Error>;

impl<T: Transport> Service<T> {
    pub fn new(backups: PathBuf, open: Opener<T>) -> Self {
        Self {
            backups,
            open,
            mouse: None,
            cached_mouse: None,
            open_keyboard: None,
            lighting_file: PathBuf::new(),
            lighting: KeyboardLighting::Default,
            keyboard_previewed: false,
            mouse_previewed: false,
            root: None,
            laptop: None,
            center: None,
            vitals: vitals::VitalsReader::default(),
            gear: gear::GearReader::default(),
            overclock: None,
            settings: None,
            storage: None,
        }
    }

    pub fn with_keyboard(mut self, open: Opener<T>, lighting_file: PathBuf) -> Self {
        self.lighting = keyboard::load(&lighting_file);
        self.lighting_file = lighting_file;
        self.open_keyboard = Some(open);
        self
    }

    fn keyboard_device(&mut self) -> Result<Option<Device<T>>, Failure> {
        let Some(open) = self.open_keyboard.as_mut() else {
            return Ok(None);
        };
        Ok(open()?.map(Device::new))
    }

    /// A keyboard that cannot be read is shown as absent, not as a failure.
    fn read_keyboard(&mut self) -> Option<Keyboard> {
        let mut dev = self.keyboard_device().ok()??;
        let name = dev.name().ok()?;
        let features = dev.features().unwrap_or_default();
        Some(Keyboard {
            name,
            lighting: self.lighting.clone(),
            has_effects: features.contains(&0x8070),
            has_per_key: features.contains(&0x8080),
        })
    }

    /// Puts the remembered lighting back. False if there is nothing to do.
    pub fn reapply_keyboard(&mut self) -> Result<bool, Box<dyn std::error::Error>> {
        if self.lighting == KeyboardLighting::Default {
            return Ok(false);
        }
        let Some(mut device) = self.keyboard_device()? else {
            return Ok(false);
        };
        keyboard::apply(&mut device, &self.lighting)?;
        Ok(true)
    }

    fn set_keyboard(&mut self, wanted: &KeyboardLighting) -> Result<State, Failure> {
        let mut device = self.keyboard_device()?.ok_or("the keyboard is not connected")?;
        keyboard::apply(&mut device, wanted)?;
        keyboard::save(&self.lighting_file, wanted)
            .map_err(|e| format!("the lights changed but could not be saved: {e}"))?;
        self.lighting = wanted.clone();
        self.keyboard_previewed = false;
        // A missing mouse must not turn a successful change into an error.
        Ok(self.run(&Command::State).unwrap_or_default())
    }

    pub fn transport(&self) -> Option<&T> {
        self.mouse.as_ref().map(Device::transport)
    }

    pub fn transport_mut(&mut self) -> Option<&mut T> {
        self.mouse.as_mut().map(Device::transport_mut)
    }

    pub fn invalidate_hidpp_cache(&mut self) {
        self.mouse = None;
        self.cached_mouse = None;
    }

    /// Live lighting. Nothing is saved and the devices are not read back.
    fn preview(&mut self, command: &Command) -> Result<(), Failure> {
        match command {
            Command::PreviewKeyboardLighting { lighting } => {
                let mut device = self.keyboard_device()?.ok_or("the keyboard is not connected")?;
                self.keyboard_previewed = true;
                keyboard::apply(&mut device, lighting)?;
            }
            Command::PreviewMouseLighting { zones } => {
                let mouse = self.mouse()?.ok_or("the mouse is not connected")?;
                lighting::take_control(mouse, true)?;
                for (zone, effect) in zones.iter().enumerate() {
                    lighting::set_effect(mouse, zone as u8, effect)?;
                }
                self.mouse_previewed = true;
            }
            _ => {
                if std::mem::take(&mut self.keyboard_previewed) {
                    self.reapply_keyboard()?;
                }
                if std::mem::take(&mut self.mouse_previewed) {
                    if let Some(mouse) = self.mouse()? {
                        lighting::take_control(mouse, false)?;
                        // Selecting the profile again reloads its lighting.
                        if let Ok(active) = onboard::active_sector(mouse) {
                            let _ = onboard::activate(mouse, active);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn mouse(&mut self) -> Result<Option<&mut Device<T>>, Failure> {
        if self.mouse.is_none() {
            self.mouse = (self.open)()?.map(Device::new);
        }
        Ok(self.mouse.as_mut())
    }

    pub fn with_root(mut self, socket: std::path::PathBuf) -> Self {
        self.root = Some(socket);
        self
    }

    pub fn with_overclock(mut self, overclock: overclock::OverclockReader) -> Self {
        self.overclock = Some(overclock);
        self
    }

    pub fn with_settings(mut self, settings: settings::SettingsManager) -> Self {
        self.settings = Some(settings);
        self
    }

    pub fn with_storage(mut self, storage: storage::StorageManager) -> Self {
        self.storage = Some(storage);
        self
    }

    pub fn tick_storage(&mut self) {
        if let Some(storage) = self.storage.as_mut() {
            storage.tick();
        }
    }

    pub fn with_laptop(mut self, laptop: performance::Laptop) -> Self {
        self.laptop = Some(laptop);
        self
    }

    /// Puts saved laptop settings back if they are no longer in force.
    pub fn reapply_laptop(&mut self) -> Result<(), String> {
        self.laptop.as_mut().map_or(Ok(()), performance::Laptop::reapply)
    }

    /// Laptop requests; `None` for every other command.
    fn laptop(&mut self, command: &Command) -> Option<Response> {
        if !matches!(command, Command::Performance | Command::SetMode { .. } | Command::SetFan { .. }) {
            return None;
        }
        let Some(laptop) = self.laptop.as_mut() else {
            return Some(Response::Unavailable { reason: "Laptop controls are not set up.".into() });
        };
        let changed = match command {
            Command::SetMode { mode } => laptop.set_mode(*mode),
            Command::SetFan { mode } => laptop.set_fan(*mode),
            _ => Ok(()),
        };
        Some(match changed {
            Ok(()) => Response::Performance(laptop.read()),
            Err(e) => Response::Error(e),
        })
    }

    pub fn with_network(mut self, center: network::Center) -> Self {
        self.center = Some(center);
        self
    }

    /// Sends the saved network choices again if the root service lost them.
    pub fn reapply_network(&mut self) -> Result<(), String> {
        self.center.as_mut().map_or(Ok(()), network::Center::reapply)
    }

    /// Storage & external drive requests; `None` for every other command.
    fn storage_cmd(&mut self, command: &Command) -> Option<Response> {
        let wanted = matches!(
            command,
            Command::Storage
                | Command::MountPartition { .. }
                | Command::EjectDrive { .. }
                | Command::AddMirrorJob { .. }
                | Command::RemoveMirrorJob { .. }
                | Command::RunMirrorJob { .. }
                | Command::AddBackupJob { .. }
                | Command::RemoveBackupJob { .. }
                | Command::RunBackupJob { .. }
                | Command::RestoreBackup { .. }
        );
        if !wanted {
            return None;
        }
        let storage = self.storage.get_or_insert_with(|| {
            storage::StorageManager::new("/sys".into(), "/proc".into(), PathBuf::new())
        });
        let res = match command {
            Command::Storage => Ok(storage.read()),
            Command::MountPartition { dev_path } => storage.mount_partition(dev_path),
            Command::EjectDrive { name } => storage.eject_drive(name),
            Command::AddMirrorJob { name, source, target, delete_extra, auto_sync, interval_mins } => storage
                .add_mirror(
                    name.clone(),
                    source.clone(),
                    target.clone(),
                    *delete_extra,
                    *auto_sync,
                    *interval_mins,
                ),
            Command::RemoveMirrorJob { id } => storage.remove_mirror(id),
            Command::RunMirrorJob { id, accept } => storage.run_mirror(id, accept.as_ref()),
            Command::AddBackupJob { name, source, target, schedule, keep } => {
                storage.add_backup(name.clone(), source.clone(), target.clone(), *schedule, *keep)
            }
            Command::RemoveBackupJob { id } => storage.remove_backup(id),
            Command::RunBackupJob { id } => storage.run_backup(id),
            Command::RestoreBackup { job_id, snapshot_id, destination, overwrite } => {
                storage.restore_backup(job_id, snapshot_id, destination.as_deref(), *overwrite)
            }
            _ => unreachable!(),
        };
        Some(match res {
            Ok(view) => Response::Storage(view),
            Err(e) => Response::Error(e),
        })
    }

    /// Network requests; `None` for every other command.
    fn network(&mut self, command: &Command) -> Option<Response> {
        let wanted = matches!(
            command,
            Command::Network
                | Command::SetCenter { .. }
                | Command::SetOtherApps { .. }
                | Command::SetAppRule { .. }
        );
        if !wanted {
            return None;
        }
        let Some(center) = self.center.as_mut() else {
            return Some(Response::Unavailable { reason: "Network Center is not set up.".into() });
        };
        let changed = match command {
            Command::SetCenter { enabled } => center.set_enabled(*enabled),
            Command::SetOtherApps { link } => center.set_other(*link),
            Command::SetAppRule { id, rule } => center.set_rule(id.clone(), *rule),
            _ => Ok(()),
        };
        Some(match changed {
            Ok(()) => Response::Network(center.view()),
            Err(e) => Response::Error(e),
        })
    }

    /// Never touches the devices; waits at most the root call's timeouts.
    fn root_status(&self) -> Response {
        let status = match &self.root {
            Some(socket) => root_client::status(socket),
            None => Err(root_client::NOT_INSTALLED.into()),
        };
        match status {
            Ok(status) => Response::Root(status),
            Err(reason) => Response::Unavailable { reason },
        }
    }

    pub fn handle(&mut self, command: Command) -> Response {
        if command == Command::RootStatus {
            return self.root_status();
        }
        if command == Command::Vitals {
            return Response::Vitals(self.vitals.read());
        }
        if command == Command::Gear {
            return Response::Gear(self.gear.read());
        }
        if command == Command::Headset {
            return Response::Headset(headset::read_headset());
        }
        if let Command::SetHeadsetAmbient { mode } = command {
            return match headset::set_ambient(mode) {
                Ok(view) => Response::Headset(view),
                Err(e) => Response::Error(e),
            };
        }
        if let Command::SetHeadsetVolume { pct } = command {
            return match headset::set_volume(pct) {
                Ok(view) => Response::Headset(view),
                Err(e) => Response::Error(e),
            };
        }
        if let Command::SetHeadsetMute { muted } = command {
            return match headset::set_mute(muted) {
                Ok(view) => Response::Headset(view),
                Err(e) => Response::Error(e),
            };
        }
        if command == Command::Overclock {
            let reader = self.overclock.get_or_insert_with(|| {
                overclock::OverclockReader::new("/sys".into(), "/proc".into(), self.root.clone())
            });
            return Response::Overclock(reader.read());
        }
        if let Command::SetGpuOverclock(tuning) = command {
            let reader = self.overclock.get_or_insert_with(|| {
                overclock::OverclockReader::new("/sys".into(), "/proc".into(), self.root.clone())
            });
            return match reader.apply_gpu(tuning) {
                Ok(view) => Response::Overclock(view),
                Err(e) => Response::Error(e),
            };
        }
        if command == Command::ResetGpuOverclock {
            let reader = self.overclock.get_or_insert_with(|| {
                overclock::OverclockReader::new("/sys".into(), "/proc".into(), self.root.clone())
            });
            return match reader.reset_gpu() {
                Ok(view) => Response::Overclock(view),
                Err(e) => Response::Error(e),
            };
        }
        if command == Command::Settings {
            return match &self.settings {
                Some(s) => Response::Settings(s.read()),
                None => Response::Settings(
                    settings::SettingsManager::new("/sys".into(), PathBuf::new(), self.root.clone()).read(),
                ),
            };
        }
        if let Command::SetNotifications { enabled } = command {
            let Some(s) = self.settings.as_mut() else {
                return Response::Unavailable { reason: "Settings storage is not set up.".into() };
            };
            return match s.set_notifications(enabled) {
                Ok(view) => Response::Settings(view),
                Err(e) => Response::Error(e),
            };
        }
        if let Some(response) = self.storage_cmd(&command) {
            return response;
        }
        if let Some(response) = self.laptop(&command).or_else(|| self.network(&command)) {
            return response;
        }
        if matches!(
            command,
            Command::PreviewKeyboardLighting { .. }
                | Command::PreviewMouseLighting { .. }
                | Command::EndPreview
        ) {
            return match self.preview(&command) {
                Ok(()) => Response::Done,
                Err(e) => {
                    // A failed handle may be dead; the next request reopens it.
                    self.mouse = None;
                    Response::Error(e.to_string())
                }
            };
        }
        let had_device = self.mouse.is_some();
        let mut outcome = self.run(&command);
        // An I/O failure means the handle is dead (unplugged or replugged).
        // Every command is safe to repeat, so retry once on a fresh handle.
        if had_device && is_io(&outcome) {
            self.invalidate_hidpp_cache();
            outcome = self.run(&command);
        }
        if is_io(&outcome) {
            self.invalidate_hidpp_cache();
        }
        let sys = system_info();
        match outcome {
            Ok(state) => Response::Ok(State {
                laptop_name: sys.name,
                chassis: sys.chassis,
                keyboard: self.read_keyboard(),
                ..state
            }),
            Err(e) => Response::Error(e.to_string()),
        }
    }

    fn run(&mut self, command: &Command) -> Result<State, Failure> {
        if let Command::SetKeyboardLighting { lighting } = command {
            return self.set_keyboard(lighting);
        }
        if self.mouse.is_none() {
            self.mouse = (self.open)()?.map(Device::new);
            self.cached_mouse = None;
        }
        let Some(mouse) = self.mouse.as_mut() else {
            self.cached_mouse = None;
            let sys = system_info();
            return match command {
                Command::State => {
                    Ok(State { laptop_name: sys.name, chassis: sys.chassis, ..State::default() })
                }
                _ => Err("the mouse is not connected".into()),
            };
        };
        let mut mutated = false;
        match command {
            Command::State => {}
            Command::SaveProfile { sector, settings } => {
                mutated = true;
                let rates = rate::supported(mouse)?;
                let values = dpi::supported(mouse)?;
                let settings = onboard::ProfileSettings {
                    report_rate_ms: settings.report_rate_ms,
                    dpi: settings.dpi,
                    default_dpi_index: settings.default_dpi_index,
                    shift_dpi_index: settings.shift_dpi_index,
                };
                edit_profile(&self.backups, mouse, *sector, |old| {
                    onboard::apply_settings(old, &settings, &rates, &values)
                })?;
            }
            Command::SaveMouseLighting { sector, zones } => {
                mutated = true;
                edit_profile(&self.backups, mouse, *sector, |old| onboard::apply_lighting(old, zones))?;
            }
            // Handled above, before the mouse is needed.
            Command::SetKeyboardLighting { .. }
            | Command::PreviewKeyboardLighting { .. }
            | Command::PreviewMouseLighting { .. }
            | Command::EndPreview
            | Command::RootStatus
            | Command::Vitals
            | Command::Gear
            | Command::Performance
            | Command::SetMode { .. }
            | Command::SetFan { .. }
            | Command::Network
            | Command::SetCenter { .. }
            | Command::SetOtherApps { .. }
            | Command::SetAppRule { .. }
            | Command::Headset
            | Command::SetHeadsetAmbient { .. }
            | Command::SetHeadsetVolume { .. }
            | Command::SetHeadsetMute { .. }
            | Command::Overclock
            | Command::SetGpuOverclock(_)
            | Command::ResetGpuOverclock
            | Command::Settings
            | Command::SetNotifications { .. }
            | Command::Storage
            | Command::MountPartition { .. }
            | Command::EjectDrive { .. }
            | Command::AddMirrorJob { .. }
            | Command::RemoveMirrorJob { .. }
            | Command::RunMirrorJob { .. }
            | Command::AddBackupJob { .. }
            | Command::RemoveBackupJob { .. }
            | Command::RunBackupJob { .. }
            | Command::RestoreBackup { .. } => {}
            Command::ActivateProfile { sector } => {
                mutated = true;
                require_profile(mouse, *sector)?;
                onboard::activate(mouse, *sector)?;
            }
        }
        let mouse_state = if !mutated {
            if let Some(mut cached) = self.cached_mouse.clone() {
                // Fast liveness + live DPI/sector refresh (avoids re-reading 96+ 16B flash chunks).
                if cached.dpi_max > 0 {
                    cached.current_dpi = dpi::current(mouse)?;
                } else {
                    let _ = mouse.name()?;
                }
                if cached.has_onboard {
                    let active = onboard::active_sector(mouse)?;
                    let onboard_mode = onboard::is_onboard_mode(mouse)?;
                    if active != cached.active_sector || onboard_mode != cached.onboard_mode {
                        let fresh = read_mouse(mouse)?;
                        self.cached_mouse = Some(fresh.clone());
                        fresh
                    } else {
                        self.cached_mouse = Some(cached.clone());
                        cached
                    }
                } else {
                    self.cached_mouse = Some(cached.clone());
                    cached
                }
            } else {
                let fresh = read_mouse(mouse)?;
                self.cached_mouse = Some(fresh.clone());
                fresh
            }
        } else {
            let fresh = read_mouse(mouse)?;
            self.cached_mouse = Some(fresh.clone());
            fresh
        };
        let sys = system_info();
        Ok(State {
            laptop_name: sys.name,
            chassis: sys.chassis,
            mouse: Some(mouse_state),
            ..State::default()
        })
    }
}

fn is_io(outcome: &Result<State, Failure>) -> bool {
    matches!(outcome, Err(e) if matches!(e.downcast_ref::<Error>(), Some(Error::Io(_))))
}

fn directory<T: Transport>(mouse: &mut Device<T>) -> Result<Vec<(u16, bool)>, Error> {
    let description = onboard::description(mouse)?;
    let data = onboard::read_sector(mouse, 0, description.sector_size)?;
    if !onboard::crc_ok(&data) {
        return Err(Error::Protocol("the profile directory is damaged"));
    }
    Ok(onboard::parse_directory(&data))
}

/// Clients may only name sectors the mouse lists as profiles.
fn require_profile<T: Transport>(mouse: &mut Device<T>, sector: u16) -> Result<(), Failure> {
    if directory(mouse)?.iter().any(|(s, _)| *s == sector) {
        Ok(())
    } else {
        Err(format!("sector {sector} is not a profile").into())
    }
}

/// Rewrites one profile: backup first, verified write, then reload if in use.
fn edit_profile<T: Transport>(
    backups: &std::path::Path,
    mouse: &mut Device<T>,
    sector: u16,
    edit: impl FnOnce(&[u8]) -> Result<Vec<u8>, &'static str>,
) -> Result<(), Failure> {
    require_profile(mouse, sector)?;
    let description = onboard::description(mouse)?;
    let old = onboard::read_sector(mouse, sector, description.sector_size)?;
    let new = edit(&old)?;
    ensure_backup(backups, mouse, &description)?;
    let written = onboard::write_sector(mouse, &description, sector, &new)?;
    // The mouse only reloads a profile when it is selected again.
    if written && onboard::active_sector(mouse)? == sector {
        onboard::activate(mouse, sector)?;
    }
    Ok(())
}

/// Keeps one copy of the memory as it was before Skysworth Labs first changed it.
fn ensure_backup<T: Transport>(
    root: &std::path::Path,
    mouse: &mut Device<T>,
    description: &onboard::Description,
) -> Result<(), Failure> {
    let unit_id = mouse.firmware()?.unit_id;
    let target = root.join(format!("original-{unit_id}"));
    if target.join("manifest.json").exists() {
        return Ok(());
    }
    let sectors = backup::read_all_sectors(mouse, description)?;
    let manifest = serde_json::json!({
        "unit_id": unit_id,
        "sectors": sectors.iter()
            .map(|s| serde_json::json!({"number": s.number, "crc_ok": s.crc_ok}))
            .collect::<Vec<_>>(),
    });
    // A directory without a manifest is an interrupted attempt.
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    backup::write_to_dir(&target, &sectors, &manifest.to_string())
        .map_err(|e| format!("backup failed, nothing was written: {e}"))?;
    Ok(())
}

fn system_info() -> system::SystemIdentity {
    system::detect_system(std::path::Path::new("/sys"), std::path::Path::new("/proc"))
}

fn read_mouse<T: Transport>(mouse: &mut Device<T>) -> Result<Mouse, Error> {
    let features = mouse.features().unwrap_or_default();
    let has_onboard = features.contains(&0x8100);
    let has_lighting = features.contains(&0x8070);
    let values = if features.contains(&0x2201) { dpi::supported(mouse)? } else { Vec::new() };
    let supported_rates_ms = if features.contains(&0x8060) { rate::supported(mouse)? } else { Vec::new() };
    let current_dpi = if features.contains(&0x2201) { dpi::current(mouse)? } else { 0 };
    let (onboard_mode, active_sector, profiles) = if has_onboard {
        let description = onboard::description(mouse)?;
        let mut profiles = Vec::new();
        for (sector, enabled) in directory(mouse)? {
            let data = onboard::read_sector(mouse, sector, description.sector_size)?;
            let p = onboard::Profile::parse(&data, description.button_count)
                .ok_or(Error::Protocol("profile too short"))?;
            profiles.push(Profile {
                lighting: lighting::profile_zones(&data).ok_or(Error::Protocol("profile too short"))?,
                buttons: p.buttons.clone(),
                sector,
                enabled,
                valid: onboard::crc_ok(&data),
                settings: skysworthlabs_common::ProfileSettings {
                    report_rate_ms: p.report_rate_ms,
                    // Unused stages are 0 or 0xFFFF on the device, 0 for clients.
                    dpi: p.dpi.map(|d| if d == u16::MAX { 0 } else { d }),
                    default_dpi_index: p.default_dpi_index,
                    shift_dpi_index: p.shift_dpi_index,
                },
            });
        }
        (onboard::is_onboard_mode(mouse)?, onboard::active_sector(mouse)?, profiles)
    } else {
        (false, 0, Vec::new())
    };
    Ok(Mouse {
        name: mouse.name()?,
        unit_id: mouse.firmware()?.unit_id,
        has_onboard,
        has_lighting,
        supported_rates_ms,
        dpi_min: values.first().copied().unwrap_or(0),
        dpi_max: values.last().copied().unwrap_or(0),
        dpi_step: values.get(1).zip(values.first()).map_or(0, |(b, a)| b.saturating_sub(*a)),
        current_dpi,
        onboard_mode,
        active_sector,
        profiles,
    })
}

/// Decodes one request line and handles it.
pub fn handle_line<T: Transport>(service: &mut Service<T>, line: &str) -> Response {
    match serde_json::from_str::<Request>(line) {
        Ok(r) if r.v == PROTOCOL_VERSION => service.handle(r.command),
        Ok(r) => Response::Error(format!("unsupported protocol version {}", r.v)),
        Err(e) => Response::Error(format!("bad request: {e}")),
    }
}
