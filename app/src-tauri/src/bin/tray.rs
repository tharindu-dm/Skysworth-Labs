//! `skysworthlabs-tray`: zero-GTK, zero-WebKitGTK StatusNotifierItem tray (~2 MB RSS)
//! that spawns `skysworthlabs-app` on demand so WebKitGTK consumes 0 MB while closed.
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::MenuItem;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

enum Action {
    Toggle(Option<String>),
    Show(Option<String>),
    Quit,
}

struct TrayApp {
    tx: mpsc::Sender<Action>,
}

fn activation_token() -> Option<String> {
    for _ in 0..5 {
        if let Some(token) = ksni::current_xdg_activation_token() {
            return Some(token);
        }
        thread::sleep(Duration::from_millis(1));
    }
    None
}

impl ksni::Tray for TrayApp {
    fn id(&self) -> String {
        "skysworthlabs".into()
    }

    fn title(&self) -> String {
        "Skysworth Labs".into()
    }

    fn icon_name(&self) -> String {
        "skysworthlabs".into()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(Action::Toggle(activation_token()));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Open Skysworth Labs".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(Action::Show(activation_token()));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit Tray".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(Action::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn find_app_binary() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("skysworthlabs-app");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    PathBuf::from("skysworthlabs-app")
}

fn launch_ui(toggle: bool, token: Option<String>) {
    let bin = find_app_binary();
    let mut cmd = Command::new(bin);
    cmd.env("SKY_TRAY_MANAGED", "1");
    if toggle {
        cmd.arg("--toggle");
    }
    if let Some(tok) = token {
        cmd.env("XDG_ACTIVATION_TOKEN", tok);
    }
    if let Err(e) = cmd.spawn() {
        eprintln!("could not launch skysworthlabs-app: {e}");
    }
}

fn main() {
    let (tx, rx) = mpsc::channel();
    let handle = TrayApp { tx }.spawn().expect("failed to register StatusNotifierItem tray");
    while let Ok(action) = rx.recv() {
        match action {
            Action::Toggle(tok) => launch_ui(true, tok),
            Action::Show(tok) => launch_ui(false, tok),
            Action::Quit => break,
        }
    }
    drop(handle);
}
