//! The window. All device access goes through skysworthlabsd.
mod instance;
mod tray;

use gtk::prelude::GtkWindowExt;
use instance::{Action, Claim, Request};
use skysworthlabs_common::{call, Command, Response, State};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager, WindowEvent};

#[tauri::command(async)]
fn daemon(command: Command) -> Result<Option<State>, String> {
    match call(command) {
        Ok(Response::Ok(state)) => Ok(Some(state)),
        Ok(Response::Done) => Ok(None),
        Ok(Response::Error(e)) => Err(e),
        Ok(Response::Unavailable { reason }) => Err(reason),
        // The window does not ask for this yet.
        Ok(
            Response::Root(_)
            | Response::Performance(_)
            | Response::Network(_)
            | Response::Vitals(_)
            | Response::Gear(_)
            | Response::Headset(_)
            | Response::Overclock(_)
            | Response::Settings(_)
            | Response::Storage(_),
        ) => Err("unexpected reply".into()),
        Err(e) => Err(unreachable_service(&e)),
    }
}

/// The laptop pages: the reply as it is, or the reason there is none.
#[tauri::command(async)]
fn hub(command: Command) -> Result<Response, String> {
    match call(command) {
        Ok(Response::Error(reason) | Response::Unavailable { reason }) => Err(reason),
        Ok(response) => Ok(response),
        Err(e) => Err(unreachable_service(&e)),
    }
}

fn unreachable_service(e: &std::io::Error) -> String {
    if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) {
        "The Skysworth Labs service is not running. Start it with: systemctl --user enable --now skysworthlabsd.service".into()
    } else {
        format!("Could not talk to the Skysworth Labs service: {e}")
    }
}

/// Shows or hides the window. Must run on the main thread.
fn apply(app: &AppHandle, request: &Request) {
    let Some(window) = app.get_webview_window("main") else { return };
    let visible = window.is_visible().unwrap_or(false);
    let focused = window.is_focused().unwrap_or(false);
    let done = match instance::decide(request, visible, focused) {
        Action::Hide => window.hide(),
        Action::Show => {
            let (Request::Show(token) | Request::Toggle(token)) = request;
            if let (Some(token), Ok(gtk)) = (token, window.gtk_window()) {
                gtk.set_startup_id(token);
            }
            window.show().and_then(|()| window.unminimize()).and_then(|()| window.set_focus())
        }
    };
    if let Err(e) = done {
        eprintln!("could not change the window: {e}");
    }
}

fn later(app: &AppHandle, request: Request) {
    let handle = app.clone();
    if let Err(e) = app.run_on_main_thread(move || apply(&handle, &request)) {
        eprintln!("could not reach the window: {e}");
    }
}

fn external_tray_running() -> bool {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") else {
        return false;
    };
    let path = PathBuf::from(dir).join("skysworthlabs-tray.lock");
    let Ok(file) = std::fs::OpenOptions::new().read(true).open(path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock))
}

fn main() {
    // Work around WebKitGTK 2.42+ DMA-BUF GBM failures on NVIDIA + Wayland.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::path::Path::new("/proc/driver/nvidia/version").exists()
    {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }

    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let request =
        if std::env::args().any(|a| a == "--toggle") { Request::Toggle(token) } else { Request::Show(token) };
    let socket = std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("skysworthlabs-ui.sock"));
    let listener = match socket.map(|path| instance::claim(&path, &request)) {
        Some(Ok(Claim::Handed)) => return,
        Some(Ok(Claim::Ours(listener))) => Some(listener),
        // Without the socket the window still works, only not as the single one.
        Some(Err(e)) => {
            eprintln!("could not check for a running window: {e}");
            None
        }
        None => None,
    };

    let tray_managed = std::env::var_os("SKY_TRAY_MANAGED").is_some()
        || std::env::args().any(|a| a == "--no-tray")
        || external_tray_running();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![daemon, hub])
        .setup(move |app| {
            if let Some(listener) = listener {
                let handle = app.handle().clone();
                instance::serve(listener, move |request| later(&handle, request));
            }
            if !tray_managed {
                let handle = app.handle().clone();
                let shown = tray::start(move |event| match event {
                    tray::Event::Window(request) => later(&handle, request),
                    tray::Event::Quit => handle.exit(0),
                });
                if let Some(window) = app.get_webview_window("main") {
                    let hider = window.clone();
                    window.on_window_event(move |event| {
                        // Close to the tray, but only while there is a tray to come back from.
                        if let WindowEvent::CloseRequested { api, .. } = event {
                            if shown.load(Ordering::Relaxed) {
                                api.prevent_close();
                                if let Err(e) = hider.hide() {
                                    eprintln!("could not hide the window: {e}");
                                }
                            }
                        }
                    });
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start Skysworth Labs");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_service_says_how_to_start_it() {
        for kind in [ErrorKind::NotFound, ErrorKind::ConnectionRefused] {
            let text = unreachable_service(&std::io::Error::from(kind));
            assert!(text.contains("systemctl --user enable --now skysworthlabsd.service"), "{text}");
        }
    }

    #[test]
    fn other_failures_keep_their_cause() {
        let text = unreachable_service(&std::io::Error::new(ErrorKind::PermissionDenied, "denied"));
        assert!(text.contains("denied"), "{text}");
    }
}
