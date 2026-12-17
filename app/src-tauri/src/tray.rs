//! The tray icon, spoken over D-Bus (StatusNotifierItem) so no extra library is needed.
use crate::instance::Request;
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::MenuItem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

include!(concat!(env!("OUT_DIR"), "/tray_icon.rs"));

/// What a click on the tray asks for.
pub enum Event {
    Window(Request),
    Quit,
}

struct Hub {
    send: Box<dyn Fn(Event) + Send>,
    /// True while a tray host shows the icon. Without one the window must not hide.
    shown: Arc<AtomicBool>,
}

/// The desktop's permission for the window to come forward after this click.
fn token() -> Option<String> {
    // It can arrive a moment after the click.
    for _ in 0..5 {
        if let Some(token) = ksni::current_xdg_activation_token() {
            return Some(token);
        }
        thread::sleep(Duration::from_millis(1));
    }
    None
}

impl ksni::Tray for Hub {
    fn id(&self) -> String {
        "skysworthlabs".into()
    }

    fn title(&self) -> String {
        "Skysworth Labs".into()
    }

    fn icon_name(&self) -> String {
        "skysworthlabs".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon { width: ICON_WIDTH, height: ICON_HEIGHT, data: ICON_ARGB.to_vec() }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        (self.send)(Event::Window(Request::Toggle(token())));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Open Skysworth Labs".into(),
                activate: Box::new(|hub: &mut Self| (hub.send)(Event::Window(Request::Show(token())))),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|hub: &mut Self| (hub.send)(Event::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }

    fn watcher_online(&self) {
        self.shown.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        self.shown.store(false, Ordering::Relaxed);
        // A hidden window would now be unreachable.
        (self.send)(Event::Window(Request::Show(None)));
        true
    }
}

/// Starts the tray and returns whether it is showing, kept up to date.
pub fn start(send: impl Fn(Event) + Send + 'static) -> Arc<AtomicBool> {
    let shown = Arc::new(AtomicBool::new(false));
    let hub = Hub { send: Box::new(send), shown: Arc::clone(&shown) };
    match hub.spawn() {
        Ok(handle) => {
            // The handle must live as long as the program; `shown` is set by `watcher_online`.
            std::mem::forget(handle);
        }
        Err(e) => eprintln!("no tray icon: {e}"),
    }
    shown
}
