//! The user daemon: the mouse and keyboard here, everything else in its own module, and the
//! [`hub`] that sends each request to the right one.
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
mod saved;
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

use skysworthlabs_common::{Command, Keyboard, KeyboardLighting, Mouse, Profile, Response, State};
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::transport::Transport;
use skysworthlabs_hidpp::{backup, dpi, lighting, onboard, rate};
use std::io;
use std::path::PathBuf;
pub use watch::Watcher;

/// Opens the mouse; `Ok(None)` when it is not plugged in.
pub type Opener<T> = Box<dyn FnMut() -> io::Result<Option<T>> + Send>;

/// The Logitech mouse and keyboard.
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

    pub fn has_saved_lighting(&self) -> bool {
        self.lighting != KeyboardLighting::Default
    }

    /// Puts the remembered lighting back. False if there is none, or no keyboard.
    pub fn reapply_keyboard(&mut self) -> Result<bool, Box<dyn std::error::Error>> {
        if !self.has_saved_lighting() {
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

    pub fn handle(&mut self, command: Command) -> Response {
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
            Command::ActivateProfile { sector } => {
                mutated = true;
                require_profile(mouse, *sector)?;
                onboard::activate(mouse, *sector)?;
            }
            _ => return Err("this request is not for the mouse or keyboard".into()),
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
