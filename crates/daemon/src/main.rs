//! `skysworthlabsd`: async, event-driven user daemon with fine-grained subsystem locks.
use skysworthlabs_common::root::ROOT_SOCKET;
use skysworthlabs_common::{socket_path, Command, Request, Response, MAX_MESSAGE, PROTOCOL_VERSION};
use skysworthlabs_daemon::network::Center;
use skysworthlabs_daemon::overclock::OverclockReader;
use skysworthlabs_daemon::performance::{Laptop, PowerProfiles};
use skysworthlabs_daemon::settings::SettingsManager;
use skysworthlabs_daemon::storage::StorageManager;
use skysworthlabs_daemon::uevent::UeventMonitor;
use skysworthlabs_daemon::vitals::VitalsReader;
use skysworthlabs_daemon::{data_path, dbus, gear, headset, Service};
use skysworthlabs_hidpp::device::{Device, DeviceKind};
use skysworthlabs_hidpp::hidraw::{self, Hidraw};
use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

/// Independent subsystem locks so slow disk/D-Bus/RFCOMM ops never block HID++ or telemetry.
struct DaemonHub {
    hidpp: Arc<Mutex<Service<Hidraw>>>,
    laptop: Arc<Mutex<Laptop>>,
    network: Arc<Mutex<Center>>,
    vitals: Arc<Mutex<VitalsReader>>,
    gear: Arc<Mutex<gear::GearReader>>,
    overclock: Arc<Mutex<OverclockReader>>,
    settings: Arc<Mutex<SettingsManager>>,
    storage: Arc<Mutex<StorageManager>>,
}

impl DaemonHub {
    fn new(data: &std::path::Path, config: &std::path::Path) -> Self {
        let hidpp = Service::new(data_path(data, "backups"), opener_for(DeviceKind::Mouse))
            .with_keyboard(opener_for(DeviceKind::Keyboard), data_path(config, "keyboard.json"))
            .with_root(ROOT_SOCKET.into());
        Self {
            hidpp: Arc::new(Mutex::new(hidpp)),
            laptop: Arc::new(Mutex::new(Laptop::new(
                "/sys".into(),
                config.join("skysworthlabs/performance.json"),
                ROOT_SOCKET.into(),
                Box::new(PowerProfiles),
            ))),
            network: Arc::new(Mutex::new(Center::new(
                config.join("skysworthlabs/network.json"),
                ROOT_SOCKET.into(),
                data_folders(data),
            ))),
            vitals: Arc::new(Mutex::new(VitalsReader::default())),
            gear: Arc::new(Mutex::new(gear::GearReader::default())),
            overclock: Arc::new(Mutex::new(OverclockReader::new(
                "/sys".into(),
                "/proc".into(),
                Some(ROOT_SOCKET.into()),
            ))),
            settings: Arc::new(Mutex::new(SettingsManager::new(
                "/sys".into(),
                config.join("skysworthlabs/settings.json"),
                Some(ROOT_SOCKET.into()),
            ))),
            storage: Arc::new(Mutex::new(StorageManager::new(
                "/sys".into(),
                "/proc".into(),
                config.join("skysworthlabs/storage.json"),
            ))),
        }
    }

    async fn dispatch(&self, command: Command) -> Response {
        match command {
            Command::Vitals => {
                let vitals = Arc::clone(&self.vitals);
                run_blocking(move || {
                    Response::Vitals(vitals.lock().unwrap_or_else(PoisonError::into_inner).read())
                })
                .await
            }
            Command::Gear => {
                let gear = Arc::clone(&self.gear);
                run_blocking(move || {
                    Response::Gear(gear.lock().unwrap_or_else(PoisonError::into_inner).read())
                })
                .await
            }
            Command::Headset => run_blocking(|| Response::Headset(headset::read_headset())).await,
            Command::SetHeadsetAmbient { mode } => {
                run_blocking(move || match headset::set_ambient(mode) {
                    Ok(view) => Response::Headset(view),
                    Err(e) => Response::Error(e),
                })
                .await
            }
            Command::SetHeadsetVolume { pct } => {
                run_blocking(move || match headset::set_volume(pct) {
                    Ok(view) => Response::Headset(view),
                    Err(e) => Response::Error(e),
                })
                .await
            }
            Command::SetHeadsetMute { muted } => {
                run_blocking(move || match headset::set_mute(muted) {
                    Ok(view) => Response::Headset(view),
                    Err(e) => Response::Error(e),
                })
                .await
            }
            Command::Performance | Command::SetMode { .. } | Command::SetFan { .. } => {
                let laptop = Arc::clone(&self.laptop);
                run_blocking(move || {
                    let mut guard = laptop.lock().unwrap_or_else(PoisonError::into_inner);
                    let changed = match &command {
                        Command::SetMode { mode } => guard.set_mode(*mode),
                        Command::SetFan { mode } => guard.set_fan(*mode),
                        _ => Ok(()),
                    };
                    match changed {
                        Ok(()) => Response::Performance(guard.read()),
                        Err(e) => Response::Error(e),
                    }
                })
                .await
            }
            Command::Network
            | Command::SetCenter { .. }
            | Command::SetOtherApps { .. }
            | Command::SetAppRule { .. } => {
                let net = Arc::clone(&self.network);
                run_blocking(move || {
                    let mut guard = net.lock().unwrap_or_else(PoisonError::into_inner);
                    let changed = match &command {
                        Command::SetCenter { enabled } => guard.set_enabled(*enabled),
                        Command::SetOtherApps { link } => guard.set_other(*link),
                        Command::SetAppRule { id, rule } => guard.set_rule(id.clone(), *rule),
                        _ => Ok(()),
                    };
                    match changed {
                        Ok(()) => Response::Network(guard.view()),
                        Err(e) => Response::Error(e),
                    }
                })
                .await
            }
            Command::Overclock | Command::SetGpuOverclock(_) | Command::ResetGpuOverclock => {
                let oc = Arc::clone(&self.overclock);
                run_blocking(move || {
                    let guard = oc.lock().unwrap_or_else(PoisonError::into_inner);
                    let res = match command {
                        Command::Overclock => Ok(guard.read()),
                        Command::SetGpuOverclock(tuning) => guard.apply_gpu(tuning),
                        Command::ResetGpuOverclock => guard.reset_gpu(),
                        _ => unreachable!(),
                    };
                    match res {
                        Ok(view) => Response::Overclock(view),
                        Err(e) => Response::Error(e),
                    }
                })
                .await
            }
            Command::Settings | Command::SetNotifications { .. } => {
                let settings = Arc::clone(&self.settings);
                run_blocking(move || {
                    let mut guard = settings.lock().unwrap_or_else(PoisonError::into_inner);
                    let res = match command {
                        Command::Settings => Ok(guard.read()),
                        Command::SetNotifications { enabled } => guard.set_notifications(enabled),
                        _ => unreachable!(),
                    };
                    match res {
                        Ok(view) => Response::Settings(view),
                        Err(e) => Response::Error(e),
                    }
                })
                .await
            }
            Command::Storage
            | Command::MountPartition { .. }
            | Command::EjectDrive { .. }
            | Command::AddMirrorJob { .. }
            | Command::RemoveMirrorJob { .. }
            | Command::RunMirrorJob { .. }
            | Command::AddBackupJob { .. }
            | Command::RemoveBackupJob { .. }
            | Command::RunBackupJob { .. }
            | Command::RestoreBackup { .. } => {
                let storage = Arc::clone(&self.storage);
                run_blocking(move || {
                    let mut guard = storage.lock().unwrap_or_else(PoisonError::into_inner);
                    let res = match command {
                        Command::Storage => Ok(guard.read()),
                        Command::MountPartition { dev_path } => guard.mount_partition(&dev_path),
                        Command::EjectDrive { name } => guard.eject_drive(&name),
                        Command::AddMirrorJob {
                            name,
                            source,
                            target,
                            delete_extra,
                            auto_sync,
                            interval_mins,
                        } => guard.add_mirror(name, source, target, delete_extra, auto_sync, interval_mins),
                        Command::RemoveMirrorJob { id } => guard.remove_mirror(&id),
                        Command::RunMirrorJob { id, accept } => guard.run_mirror(&id, accept.as_ref()),
                        Command::AddBackupJob { name, source, target, schedule, keep } => {
                            guard.add_backup(name, source, target, schedule, keep)
                        }
                        Command::RemoveBackupJob { id } => guard.remove_backup(&id),
                        Command::RunBackupJob { id } => guard.run_backup(&id),
                        Command::RestoreBackup { job_id, snapshot_id, destination, overwrite } => {
                            guard.restore_backup(&job_id, &snapshot_id, destination.as_deref(), overwrite)
                        }
                        _ => unreachable!(),
                    };
                    match res {
                        Ok(view) => Response::Storage(view),
                        Err(e) => Response::Error(e),
                    }
                })
                .await
            }
            other => {
                let hidpp = Arc::clone(&self.hidpp);
                run_blocking(move || hidpp.lock().unwrap_or_else(PoisonError::into_inner).handle(other)).await
            }
        }
    }

    async fn reapply_keyboard(&self) {
        let hidpp = Arc::clone(&self.hidpp);
        let _ = tokio::task::spawn_blocking(move || {
            let mut svc = hidpp.lock().unwrap_or_else(PoisonError::into_inner);
            svc.invalidate_hidpp_cache();
            if let Err(e) = svc.reapply_keyboard() {
                eprintln!("could not restore keyboard lighting: {e}");
            }
        })
        .await;
    }

    async fn reapply_system(&self) {
        let laptop = Arc::clone(&self.laptop);
        let network = Arc::clone(&self.network);
        let _ = tokio::task::spawn_blocking(move || {
            if let Err(e) = laptop.lock().unwrap_or_else(PoisonError::into_inner).reapply() {
                eprintln!("could not reapply laptop mode: {e}");
            }
            if let Err(e) = network.lock().unwrap_or_else(PoisonError::into_inner).reapply() {
                eprintln!("could not reapply network center: {e}");
            }
        })
        .await;
    }
}

async fn run_blocking(f: impl FnOnce() -> Response + Send + 'static) -> Response {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| Response::Error(format!("worker task panicked: {e}")))
}

fn main() -> Result<(), Box<dyn Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    rt.block_on(async_main())
}

async fn async_main() -> Result<(), Box<dyn Error>> {
    let socket = socket_path().ok_or("XDG_RUNTIME_DIR is not set")?;
    if StdUnixStream::connect(&socket).is_ok() {
        return Err("skysworthlabsd is already running".into());
    }
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, Permissions::from_mode(0o600))?;

    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or("HOME is not set")?;
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("HOME is not set")?;

    let hub = Arc::new(DaemonHub::new(&data, &config));
    eprintln!("skysworthlabsd listening on {}", socket.display());

    // Apply saved state once at startup.
    hub.reapply_keyboard().await;
    hub.reapply_system().await;

    // Event-driven kernel uevent hotplug monitor (zero polling!).
    let uevent_hub = Arc::clone(&hub);
    tokio::spawn(async move {
        match UeventMonitor::open() {
            Ok(monitor) => loop {
                match monitor.next_event().await {
                    Ok(ev) => match ev.subsystem.as_str() {
                        "hidraw" | "usb" if ev.action == "add" || ev.action == "remove" => {
                            uevent_hub.reapply_keyboard().await;
                        }
                        "block" => {
                            dbus::invalidate_smart_cache(ev.devname.as_deref());
                        }
                        _ => {}
                    },
                    Err(e) => {
                        eprintln!("uevent monitor stopped: {e}");
                        break;
                    }
                }
            },
            Err(e) => eprintln!("uevent monitor unavailable: {e}"),
        }
    });

    // Event-driven system wake monitor via logind PrepareForSleep(false).
    let sleep_hub = Arc::clone(&hub);
    tokio::spawn(async move {
        let handle = tokio::runtime::Handle::current();
        let _ = tokio::task::spawn_blocking(move || watch_logind_sleep(handle, sleep_hub)).await;
    });

    // Quiet 30s background ticker for scheduled storage mirrors/backups and rootd recovery.
    let tick_hub = Arc::clone(&hub);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        interval.tick().await;
        loop {
            interval.tick().await;
            let st = Arc::clone(&tick_hub.storage);
            let _ = tokio::task::spawn_blocking(move || {
                st.lock().unwrap_or_else(PoisonError::into_inner).tick();
            })
            .await;
            tick_hub.reapply_system().await;
        }
    });

    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let hub = Arc::clone(&hub);
                tokio::spawn(async move {
                    if let Err(e) = serve_async(stream, &hub).await {
                        eprintln!("client error: {e}");
                    }
                });
            }
            Err(e) => eprintln!("accept failed: {e}"),
        }
    }
}

fn watch_logind_sleep(rt: tokio::runtime::Handle, hub: Arc<DaemonHub>) {
    let Ok(conn) = zbus::blocking::Connection::system() else {
        return;
    };
    let Ok(proxy) = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    ) else {
        return;
    };
    let Ok(signals) = proxy.receive_signal("PrepareForSleep") else {
        return;
    };
    for msg in signals {
        if let Ok(sleeping) = msg.body().deserialize::<bool>() {
            if !sleeping {
                let hub = Arc::clone(&hub);
                rt.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    hub.reapply_keyboard().await;
                    hub.reapply_system().await;
                });
            }
        }
    }
}

async fn serve_async(mut stream: UnixStream, hub: &DaemonHub) -> std::io::Result<()> {
    let (reader, mut writer) = stream.split();
    let mut line = String::new();
    let mut buf = BufReader::new(reader.take(MAX_MESSAGE));
    let n = tokio::time::timeout(Duration::from_secs(5), buf.read_line(&mut line))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "read timed out"))??;
    if n == 0 {
        return Ok(());
    }
    if !line.ends_with('\n') {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "message too long or cut off"));
    }

    let response = match serde_json::from_str::<Request>(&line) {
        Ok(r) if r.v == PROTOCOL_VERSION => hub.dispatch(r.command).await,
        Ok(r) => Response::Error(format!("unsupported protocol version {}", r.v)),
        Err(e) => Response::Error(format!("bad request: {e}")),
    };
    if let Response::Error(e) = &response {
        eprintln!("request failed: {e}");
    }
    let mut payload = serde_json::to_vec(&response)?;
    payload.push(b'\n');
    tokio::time::timeout(Duration::from_secs(5), writer.write_all(&payload))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "write timed out"))??;
    Ok(())
}

/// Where desktop files live: the user's own folder first.
fn data_folders(own: &std::path::Path) -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let extra = [
        own.join("flatpak/exports/share"),
        "/var/lib/flatpak/exports/share".into(),
        "/var/lib/snapd/desktop".into(),
    ];
    std::iter::once(own.to_path_buf())
        .chain(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .chain(extra)
        .collect()
}

fn opener_for(wanted: DeviceKind) -> skysworthlabs_daemon::Opener<Hidraw> {
    Box::new(move || {
        for node in hidraw::discover()? {
            let Ok(raw) = Hidraw::open(&node) else {
                continue;
            };
            let mut dev = Device::new(raw);
            if dev.kind().ok() == Some(wanted) {
                return Hidraw::open(&node).map(Some);
            }
        }
        Ok(None)
    })
}
