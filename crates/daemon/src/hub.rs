//! Where every request ends up. Each part has its own lock, so that a slow drive or headset
//! never holds up the mouse, the keyboard or the readings.
use crate::gear::GearReader;
use crate::headset::Headsets;
use crate::network::Center;
use crate::overclock::OverclockReader;
use crate::performance::{Laptop, Profiles};
use crate::settings::SettingsManager;
use crate::storage::StorageManager;
use crate::vitals::VitalsReader;
use crate::{data_path, root_client, Opener, Service};
use skysworthlabs_common::{Command, Request, Response, PROTOCOL_VERSION};
use skysworthlabs_hidpp::transport::Transport;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

/// Everything outside the daemon that it works with.
pub struct Setup<T> {
    pub sys: PathBuf,
    pub proc: PathBuf,
    /// The person's own data and configuration folders.
    pub data: PathBuf,
    pub config: PathBuf,
    /// Folders holding desktop files, nearest first.
    pub apps: Vec<PathBuf>,
    /// The root service's socket.
    pub root: PathBuf,
    pub mouse: Opener<T>,
    pub keyboard: Opener<T>,
    pub profiles: Box<dyn Profiles>,
    pub headsets: Box<dyn Headsets>,
}

/// For [`Hub::reapply_keyboard`] after a device was plugged in or the computer woke up.
pub const UNTIL_READY: [Duration; 3] =
    [Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(2)];

pub struct Hub<T> {
    devices: Mutex<Service<T>>,
    laptop: Mutex<Laptop>,
    network: Mutex<Center>,
    vitals: Mutex<VitalsReader>,
    gear: Mutex<GearReader>,
    overclock: Mutex<OverclockReader>,
    settings: Mutex<SettingsManager>,
    storage: Mutex<StorageManager>,
    headsets: Box<dyn Headsets>,
    root: PathBuf,
}

/// A request that panicked must not take the part it used down with it.
fn lock<P>(part: &Mutex<P>) -> MutexGuard<'_, P> {
    part.lock().unwrap_or_else(PoisonError::into_inner)
}

fn reply<V>(shown: fn(V) -> Response, result: Result<V, String>) -> Response {
    result.map_or_else(Response::Error, shown)
}

impl<T: Transport> Hub<T> {
    pub fn new(setup: Setup<T>) -> Self {
        let Setup { sys, proc, data, config, apps, root, mouse, keyboard, profiles, headsets } = setup;
        let own = config.join("skysworthlabs");
        let devices = Service::new(data_path(&data, "backups"), mouse)
            .with_keyboard(keyboard, data_path(&config, "keyboard.json"));
        let laptop = Laptop::new(sys.clone(), own.join("performance.json"), root.clone(), profiles);
        let overclock = OverclockReader::new(sys.clone(), proc.clone(), Some(root.clone()));
        let settings = SettingsManager::new(sys.clone(), own.join("settings.json"), Some(root.clone()));
        Self {
            devices: Mutex::new(devices),
            laptop: Mutex::new(laptop),
            network: Mutex::new(Center::new(own.join("network.json"), root.clone(), apps)),
            vitals: Mutex::new(VitalsReader::new(proc.clone(), sys.clone())),
            gear: Mutex::new(GearReader::new(sys.clone(), proc.clone())),
            overclock: Mutex::new(overclock),
            settings: Mutex::new(settings),
            storage: Mutex::new(StorageManager::new(sys, proc, own.join("storage.json"))),
            headsets,
            root,
        }
    }

    /// Answers one line of the socket protocol.
    pub fn handle_line(&self, line: &str) -> Response {
        match serde_json::from_str::<Request>(line) {
            Ok(r) if r.v == PROTOCOL_VERSION => self.handle(r.command),
            Ok(r) => Response::Error(format!("unsupported protocol version {}", r.v)),
            Err(e) => Response::Error(format!("bad request: {e}")),
        }
    }

    /// Blocks until the part concerned is free and done. There is no catch-all here, so a new
    /// command does not compile until it has a place.
    pub fn handle(&self, command: Command) -> Response {
        match command {
            Command::State
            | Command::SaveProfile { .. }
            | Command::ActivateProfile { .. }
            | Command::SaveMouseLighting { .. }
            | Command::SetKeyboardLighting { .. }
            | Command::PreviewKeyboardLighting { .. }
            | Command::PreviewMouseLighting { .. }
            | Command::EndPreview => self.devices().handle(command),

            Command::RootStatus => match root_client::status(&self.root) {
                Ok(status) => Response::Root(status),
                Err(reason) => Response::Unavailable { reason },
            },

            Command::Performance => self.laptop(|_| Ok(())),
            Command::SetMode { mode } => self.laptop(|laptop| laptop.set_mode(mode)),
            Command::SetFan { mode } => self.laptop(|laptop| laptop.set_fan(mode)),

            Command::Network => self.network(|_| Ok(())),
            Command::SetCenter { enabled } => self.network(|center| center.set_enabled(enabled)),
            Command::SetOtherApps { link } => self.network(|center| center.set_other(link)),
            Command::SetAppRule { id, rule } => self.network(|center| center.set_rule(id, rule)),

            Command::Vitals => Response::Vitals(lock(&self.vitals).read()),
            Command::Gear => Response::Gear(lock(&self.gear).read()),

            Command::Headset => Response::Headset(self.headsets.read()),
            Command::SetHeadsetAmbient { mode } => reply(Response::Headset, self.headsets.set_ambient(mode)),
            Command::SetHeadsetVolume { pct } => reply(Response::Headset, self.headsets.set_volume(pct)),
            Command::SetHeadsetMute { muted } => reply(Response::Headset, self.headsets.set_mute(muted)),

            Command::Overclock => Response::Overclock(lock(&self.overclock).read()),
            Command::SetGpuOverclock(tuning) => {
                reply(Response::Overclock, lock(&self.overclock).apply_gpu(tuning))
            }
            Command::ResetGpuOverclock => reply(Response::Overclock, lock(&self.overclock).reset_gpu()),

            Command::Settings => Response::Settings(lock(&self.settings).read()),
            Command::SetNotifications { enabled } => {
                reply(Response::Settings, lock(&self.settings).set_notifications(enabled))
            }

            Command::Storage => Response::Storage(self.storage().read()),
            Command::MountPartition { dev_path } => {
                reply(Response::Storage, self.storage().mount_partition(&dev_path))
            }
            Command::EjectDrive { name } => reply(Response::Storage, self.storage().eject_drive(&name)),
            Command::AddMirrorJob { name, source, target, delete_extra, auto_sync, interval_mins } => reply(
                Response::Storage,
                self.storage().add_mirror(name, source, target, delete_extra, auto_sync, interval_mins),
            ),
            Command::RemoveMirrorJob { id } => reply(Response::Storage, self.storage().remove_mirror(&id)),
            Command::RunMirrorJob { id, accept } => {
                reply(Response::Storage, self.storage().run_mirror(&id, accept.as_ref()))
            }
            Command::AddBackupJob { name, source, target, schedule, keep } => {
                reply(Response::Storage, self.storage().add_backup(name, source, target, schedule, keep))
            }
            Command::RemoveBackupJob { id } => reply(Response::Storage, self.storage().remove_backup(&id)),
            Command::RunBackupJob { id } => reply(Response::Storage, self.storage().run_backup(&id)),
            Command::RestoreBackup { job_id, snapshot_id, destination, overwrite } => reply(
                Response::Storage,
                self.storage().restore_backup(&job_id, &snapshot_id, destination.as_deref(), overwrite),
            ),
        }
    }

    /// The mouse and keyboard.
    pub fn devices(&self) -> MutexGuard<'_, Service<T>> {
        lock(&self.devices)
    }

    fn storage(&self) -> MutexGuard<'_, StorageManager> {
        lock(&self.storage)
    }

    fn laptop(&self, change: impl FnOnce(&mut Laptop) -> Result<(), String>) -> Response {
        let mut laptop = lock(&self.laptop);
        let changed = change(&mut laptop);
        reply(Response::Performance, changed.map(|()| laptop.read()))
    }

    fn network(&self, change: impl FnOnce(&mut Center) -> Result<(), String>) -> Response {
        let mut center = lock(&self.network);
        let changed = change(&mut center);
        reply(Response::Network, changed.map(|()| center.view()))
    }

    /// Opens the devices again and puts the saved lighting back. A keyboard may need a moment
    /// before it answers, or before the system lets this user open it, so `waits` says how
    /// long to wait before each further try.
    pub fn reapply_keyboard(&self, waits: &[Duration]) {
        let mut waits = waits.iter();
        loop {
            let mut devices = self.devices();
            devices.invalidate_hidpp_cache();
            let result = devices.reapply_keyboard();
            if matches!(result, Ok(true)) || !devices.has_saved_lighting() {
                return;
            }
            // Others may use the devices meanwhile.
            drop(devices);
            let Some(wait) = waits.next() else {
                if let Err(e) = result {
                    eprintln!("could not restore keyboard lighting: {e}");
                }
                return;
            };
            thread::sleep(*wait);
        }
    }

    /// Puts the saved laptop mode back if it is no longer in force.
    pub fn reapply_laptop(&self) -> Result<(), String> {
        lock(&self.laptop).reapply()
    }

    /// Sends the saved network choices again if the root service lost them.
    pub fn reapply_network(&self) -> Result<(), String> {
        lock(&self.network).reapply()
    }

    pub fn reapply_system(&self) {
        if let Err(e) = self.reapply_laptop() {
            eprintln!("could not reapply laptop mode: {e}");
        }
        if let Err(e) = self.reapply_network() {
            eprintln!("could not reapply network center: {e}");
        }
    }

    /// Runs the mirrors and backups that are due.
    pub fn run_due_jobs(&self) {
        self.storage().tick();
    }
}
