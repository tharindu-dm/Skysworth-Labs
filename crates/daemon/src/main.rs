//! `strikelabsd`: serves the devices to the UI over a private Unix socket.
use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use strikelabs_common::root::ROOT_SOCKET;
use strikelabs_common::{read_message, socket_path, write_message, Response};
use strikelabs_daemon::network::Booster;
use strikelabs_daemon::overclock::OverclockReader;
use strikelabs_daemon::performance::{Laptop, PowerProfiles};
use strikelabs_daemon::settings::SettingsManager;
use strikelabs_daemon::storage::StorageManager;
use strikelabs_daemon::{data_path, handle_line, Opener, Service, Watcher};
use strikelabs_hidpp::device::{Device, DeviceKind};
use strikelabs_hidpp::hidraw::{self, Hidraw};

fn main() -> Result<(), Box<dyn Error>> {
    let socket = socket_path().ok_or("XDG_RUNTIME_DIR is not set")?;
    // A socket nobody answers on is left over from a crash.
    if UnixStream::connect(&socket).is_ok() {
        return Err("strikelabsd is already running".into());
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
    let service = Service::new(data_path(&data, "backups"), opener_for(DeviceKind::Mouse))
        .with_keyboard(opener_for(DeviceKind::Keyboard), data_path(&config, "keyboard.json"))
        .with_root(ROOT_SOCKET.into())
        .with_laptop(Laptop::new(
            "/sys".into(),
            config.join("strikelabs/performance.json"),
            ROOT_SOCKET.into(),
            Box::new(PowerProfiles),
        ))
        .with_network(Booster::new(
            config.join("strikelabs/network.json"),
            ROOT_SOCKET.into(),
            data_folders(&data),
        ))
        .with_overclock(OverclockReader::new("/sys".into(), "/proc".into(), Some(ROOT_SOCKET.into())))
        .with_settings(SettingsManager::new(
            "/sys".into(),
            config.join("strikelabs/settings.json"),
            Some(ROOT_SOCKET.into()),
        ))
        .with_storage(StorageManager::new(
            "/sys".into(),
            "/proc".into(),
            config.join("strikelabs/storage.json"),
        ));
    let service = Arc::new(Mutex::new(service));
    eprintln!("strikelabsd listening on {}", socket.display());
    let watched = Arc::clone(&service);
    thread::spawn(move || watch_keyboard(&watched));
    let kept = Arc::clone(&service);
    thread::spawn(move || keep_settings(&kept));

    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                eprintln!("accept failed: {e}");
                continue;
            }
        };
        let service = Arc::clone(&service);
        thread::spawn(move || {
            if let Err(e) = serve(&stream, &service) {
                eprintln!("client error: {e}");
            }
        });
    }
    Ok(())
}

/// Changes whenever a HID++ keyboard is plugged in again.
fn keyboard_connection() -> Option<u64> {
    let node = find_node_for(DeviceKind::Keyboard).ok()??;
    let meta = fs::metadata(node.path).ok()?;
    // devtmpfs gives every new node a fresh inode.
    Some(meta.ino())
}

/// Reapplies the keyboard lighting at start, after a replug and after sleep.
fn watch_keyboard(service: &Mutex<Service<Hidraw>>) {
    let mut watcher = Watcher::default();
    let (mut awake, mut wall) = (Instant::now(), SystemTime::now());
    loop {
        let (slept_awake, slept_wall) = (awake.elapsed(), wall.elapsed().unwrap_or_default());
        (awake, wall) = (Instant::now(), SystemTime::now());
        if watcher.due(keyboard_connection(), slept_awake, slept_wall) {
            match service.lock().unwrap_or_else(PoisonError::into_inner).reapply_keyboard() {
                Ok(_) => watcher.done(),
                Err(e) => eprintln!("could not restore keyboard lighting: {e}"),
            }
        }
        thread::sleep(Duration::from_secs(2));
    }
}

/// Applies saved settings at start and after the root service restarts.
fn keep_settings(service: &Mutex<Service<Hidraw>>) {
    let mut last = [None, None];
    loop {
        let results = {
            let mut service = service.lock().unwrap_or_else(PoisonError::into_inner);
            service.tick_storage();
            [service.reapply_laptop().err(), service.reapply_network().err()]
        };
        for (now, before) in results.iter().zip(&last) {
            // Said when it changes, not every ten seconds.
            if let (Some(e), true) = (now, now != before) {
                eprintln!("could not apply a saved setting: {e}");
            }
        }
        last = results;
        thread::sleep(Duration::from_secs(10));
    }
}

/// Where desktop files live: the user's own folder first.
fn data_folders(own: &std::path::Path) -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let flatpak = [own.join("flatpak/exports/share"), "/var/lib/flatpak/exports/share".into()];
    std::iter::once(own.to_path_buf())
        .chain(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .chain(flatpak)
        .collect()
}

fn find_node_for(wanted: DeviceKind) -> std::io::Result<Option<hidraw::DeviceNode>> {
    for node in hidraw::discover()? {
        let Ok(raw) = Hidraw::open(&node) else {
            continue;
        };
        if Device::new(raw).kind().ok() == Some(wanted) {
            return Ok(Some(node));
        }
    }
    Ok(None)
}

fn opener_for(wanted: DeviceKind) -> Opener<Hidraw> {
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

/// One request and one reply per connection.
fn serve(stream: &UnixStream, service: &Mutex<Service<Hidraw>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let Some(line) = read_message(stream)? else {
        return Ok(());
    };
    // A panic in an earlier request must not stop the service.
    let response = handle_line(&mut service.lock().unwrap_or_else(PoisonError::into_inner), &line);
    if let Response::Error(e) = &response {
        eprintln!("request failed: {e}");
    }
    write_message(stream, &response)
}
