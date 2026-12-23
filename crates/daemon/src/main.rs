//! `skysworthlabsd`: async, event-driven user daemon with fine-grained subsystem locks.
use skysworthlabs_common::root::ROOT_SOCKET;
use skysworthlabs_common::{socket_path, Response, MAX_MESSAGE};
use skysworthlabs_daemon::dbus;
use skysworthlabs_daemon::headset::Bluetooth;
use skysworthlabs_daemon::hub::{Hub, Setup, UNTIL_READY};
use skysworthlabs_daemon::performance::PowerProfiles;
use skysworthlabs_daemon::uevent::{UeventMonitor, Watch};
use skysworthlabs_hidpp::device::{Device, DeviceKind};
use skysworthlabs_hidpp::hidraw::{self, Hidraw};
use std::error::Error;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{signal, SignalKind};

type DaemonHub = Hub<Hidraw>;

const TICK: Duration = Duration::from_secs(30);

/// The hub does file, bus and device work, which would stall the other connections.
async fn on_worker<R: Send + 'static>(
    hub: &Arc<DaemonHub>,
    work: impl FnOnce(&DaemonHub) -> R + Send + 'static,
) -> Result<R, tokio::task::JoinError> {
    let hub = Arc::clone(hub);
    tokio::task::spawn_blocking(move || work(&hub)).await
}

/// After a start or wake-up, when devices and the root service may have forgotten everything.
async fn reapply_all(hub: &Arc<DaemonHub>, waits: &'static [Duration]) {
    let _ = on_worker(hub, |hub| hub.reapply_keyboard(waits)).await;
    let _ = on_worker(hub, Hub::reapply_system).await;
}

fn main() -> Result<(), Box<dyn Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let result = rt.block_on(async_main());
    // Cutting off a write to a mouse's memory could damage a profile. A copy may be cut off.
    rt.shutdown_timeout(Duration::from_secs(10));
    result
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

    let hub = Arc::new(Hub::new(Setup {
        sys: "/sys".into(),
        proc: "/proc".into(),
        apps: data_folders(&data),
        data,
        config,
        root: ROOT_SOCKET.into(),
        mouse: opener_for(DeviceKind::Mouse),
        keyboard: opener_for(DeviceKind::Keyboard),
        profiles: Box::new(PowerProfiles),
        headsets: Box::new(Bluetooth),
    }));
    eprintln!("skysworthlabsd listening on {}", socket.display());

    // Watching starts first, so that nothing plugged in meanwhile is missed.
    let mut watch = Watch::new(UeventMonitor::open);
    reapply_all(&hub, &[]).await;

    let uevent_hub = Arc::clone(&hub);
    tokio::spawn(async move {
        loop {
            let changes = watch.next().await;
            for drive in &changes.drives {
                dbus::invalidate_smart_cache(drive.as_deref());
            }
            if changes.added || changes.removed {
                let waits: &[Duration] = if changes.added { &UNTIL_READY } else { &[] };
                let _ = on_worker(&uevent_hub, |hub| hub.reapply_keyboard(waits)).await;
            }
        }
    });

    // A thread of its own, because it never ends and a stop waits for the workers.
    let sleep_hub = Arc::clone(&hub);
    let rt = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut told = None;
        loop {
            let why = watch_logind_sleep(&rt, &sleep_hub).err().map(|e| e.to_string());
            if why != told {
                eprintln!("cannot tell when the computer wakes up, trying again: {why:?}");
                told = why;
            }
            std::thread::sleep(TICK);
        }
    });

    // Apart from each other, so that a long backup does not hold up the power limit.
    tokio::spawn(repeat(Arc::clone(&hub), Hub::run_due_jobs));
    tokio::spawn(repeat(Arc::clone(&hub), Hub::reapply_system));

    tokio::spawn(accept(listener, hub));
    asked_to_stop().await?;
    let _ = fs::remove_file(&socket);
    Ok(())
}

/// Does `work` every half minute, never twice at once.
async fn repeat(hub: Arc<DaemonHub>, work: fn(&DaemonHub)) {
    loop {
        tokio::time::sleep(TICK).await;
        let _ = on_worker(&hub, work).await;
    }
}

async fn asked_to_stop() -> std::io::Result<()> {
    let (mut term, mut int) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?);
    std::future::poll_fn(|cx| match (term.poll_recv(cx), int.poll_recv(cx)) {
        (Poll::Pending, Poll::Pending) => Poll::Pending,
        _ => Poll::Ready(()),
    })
    .await;
    Ok(())
}

async fn accept(listener: UnixListener, hub: Arc<DaemonHub>) {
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
            Err(e) => {
                eprintln!("accept failed: {e}");
                // Most likely out of file handles, which takes a moment to pass.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// Returns only if the system bus fails.
fn watch_logind_sleep(rt: &tokio::runtime::Handle, hub: &Arc<DaemonHub>) -> zbus::Result<()> {
    let conn = zbus::blocking::Connection::system()?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )?;
    for msg in proxy.receive_signal("PrepareForSleep")? {
        if msg.body().deserialize::<bool>().is_ok_and(|sleeping| !sleeping) {
            let hub = Arc::clone(hub);
            rt.spawn(async move {
                tokio::time::sleep(Duration::from_millis(250)).await;
                reapply_all(&hub, &UNTIL_READY).await;
            });
        }
    }
    Err(zbus::Error::Failure("the system bus closed".into()))
}

async fn serve_async(mut stream: UnixStream, hub: &Arc<DaemonHub>) -> std::io::Result<()> {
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

    let response = on_worker(hub, move |hub| hub.handle_line(&line))
        .await
        .unwrap_or_else(|e| Response::Error(format!("worker task panicked: {e}")));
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
