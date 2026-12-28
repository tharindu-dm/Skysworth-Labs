//! Network choices kept by the user service and handed to a pretend root service.
mod common;

use skysworthlabs_common::root::{
    AppRule, AppUsage, Link, NetConfig, NetState, RootCommand, RootRequest, RootResponse,
};
use skysworthlabs_common::{Command, NetworkView, Response};
use skysworthlabs_daemon::hub::{Hub, Setup};
use skysworthlabs_hidpp::fake::FakeDevice;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Default)]
struct Root {
    sent: Mutex<Vec<NetConfig>>,
    on: AtomicBool,
    refuse: AtomicBool,
}

struct Machine {
    dir: PathBuf,
    root: Arc<Root>,
}

impl Machine {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sl-center-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("share/applications")).unwrap();
        fs::write(
            dir.join("share/applications/zen.desktop"),
            "[Desktop Entry]\nName[de]=Falsch\nName=Zen Browser\n[Desktop Action new]\nName=New Window\n",
        )
        .unwrap();
        Self { dir, root: Arc::default() }
    }

    /// Starts the pretend root service.
    fn serve(&self) -> PathBuf {
        let socket = self.dir.join("rootd.sock");
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let root = Arc::clone(&self.root);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(&stream).read_line(&mut line).unwrap();
                let request: RootRequest = serde_json::from_str(&line).unwrap();
                let reply = match request.command {
                    RootCommand::SetNetwork { config } => {
                        if root.refuse.load(Ordering::SeqCst) && config.enabled {
                            RootResponse::Error("rule taken".into())
                        } else {
                            root.on.store(config.enabled, Ordering::SeqCst);
                            root.sent.lock().unwrap().push(config);
                            RootResponse::Done
                        }
                    }
                    _ => RootResponse::Network(NetState {
                        enabled: root.on.load(Ordering::SeqCst),
                        apps: vec![
                            AppUsage { id: "zen".into(), running: true, up: 1, down: 2 },
                            AppUsage { id: "../zen".into(), running: true, up: 0, down: 0 },
                        ],
                        ..NetState::default()
                    }),
                };
                let mut text = serde_json::to_string(&reply).unwrap();
                text.push('\n');
                (&stream).write_all(text.as_bytes()).unwrap();
            }
        });
        socket
    }

    fn service(&self, socket: PathBuf) -> Hub<FakeDevice> {
        Hub::new(Setup { root: socket, ..common::setup(&self.dir) })
    }

    fn sent(&self) -> Vec<NetConfig> {
        std::mem::take(&mut *self.root.sent.lock().unwrap())
    }
}

fn view(service: &Hub<FakeDevice>, command: Command) -> NetworkView {
    match service.handle(command) {
        Response::Network(view) => view,
        other => panic!("{other:?}"),
    }
}

fn rule(link: Link, blocked: bool) -> AppRule {
    AppRule { link, blocked }
}

fn set(id: &str, link: Link, blocked: bool) -> Command {
    Command::SetAppRule { id: id.into(), rule: rule(link, blocked) }
}

#[test]
fn choices_are_sent_and_kept() {
    let machine = Machine::new();
    let socket = machine.serve();
    let service = machine.service(socket.clone());
    view(&service, Command::SetCenter { enabled: true });
    view(&service, Command::SetOtherApps { link: Link::Wifi });
    view(&service, set("zen", Link::Ethernet, false));
    let expected = NetConfig {
        enabled: true,
        other: Link::Wifi,
        apps: BTreeMap::from([("zen".into(), rule(Link::Ethernet, false))]),
    };
    assert_eq!(machine.sent().last(), Some(&expected));
    let restarted = machine.service(socket);
    assert_eq!(view(&restarted, Command::Network).config, expected);
}

#[test]
fn damaged_choices_are_set_aside_and_said_to_be_lost() {
    let machine = Machine::new();
    let socket = machine.serve();
    let first = machine.service(socket.clone());
    view(&first, Command::SetCenter { enabled: true });
    view(&first, set("zen", Link::Auto, true));
    let folder = machine.dir.join("skysworthlabs");
    let half = fs::read_to_string(folder.join("network.json")).unwrap()[..30].to_string();
    fs::write(folder.join("network.json"), &half).unwrap();

    // The root service is away at first, and the daemon restarts before it is back.
    let early = machine.service(machine.dir.join("nobody.sock"));
    let lost = view(&early, Command::Network).root.unwrap();
    assert!(lost.contains("could not be read") && lost.contains("network.json.bad-"), "{lost}");
    assert!(early.reapply_network().is_err());

    let second = machine.service(socket.clone());
    let lost = view(&second, Command::Network).state.unwrap().error.unwrap();
    assert!(lost.contains("were lost") && lost.contains("network.json.bad-"), "{lost}");
    // The page shows it as off, so it must not go on running unseen.
    second.reapply_network().unwrap();
    assert!(!machine.sent().last().unwrap().enabled);

    // Choosing again does not replace the damaged file.
    let now = view(&second, set("zen", Link::Wifi, false));
    assert_eq!(now.state.unwrap().error, None);
    let kept = fs::read_dir(&folder).unwrap().flatten().map(|e| e.path());
    let kept = kept.filter(|p| p.to_string_lossy().contains("network.json.bad-")).collect::<Vec<_>>();
    assert_eq!(kept.len(), 1);
    assert_eq!(fs::read_to_string(&kept[0]).unwrap(), half);
    assert_eq!(view(&machine.service(socket), Command::Network).state.unwrap().error, None);
}

#[test]
fn a_rule_that_says_nothing_is_dropped() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    view(&service, set("zen", Link::Auto, true));
    assert_eq!(view(&service, Command::Network).config.apps.len(), 1);
    let after = view(&service, set("zen", Link::Auto, false));
    assert!(after.config.apps.is_empty());
}

#[test]
fn bad_and_too_many_rules_are_refused() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    assert!(matches!(service.handle(set("", Link::Wifi, false)), Response::Error(_)));
    for i in 0..200 {
        view(&service, set(&format!("app{i}"), Link::Wifi, false));
    }
    assert!(matches!(service.handle(set("one-more", Link::Wifi, false)), Response::Error(_)));
}

#[test]
fn a_refused_change_is_not_kept() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    machine.root.refuse.store(true, Ordering::SeqCst);
    let reply = service.handle(Command::SetCenter { enabled: true });
    assert_eq!(reply, Response::Error("The root service reported: rule taken".into()));
    assert!(!view(&service, Command::Network).config.enabled);
}

#[test]
fn choices_can_be_made_without_the_root_service_while_off() {
    let machine = Machine::new();
    let service = machine.service(machine.dir.join("absent.sock"));
    let seen = view(&service, set("zen", Link::Wifi, false));
    assert!(seen.state.is_none() && seen.root.is_some());
    assert_eq!(seen.config.apps.len(), 1);
    assert!(matches!(service.handle(Command::SetCenter { enabled: true }), Response::Error(_)));
}

#[test]
fn a_restarted_root_service_gets_the_choices_again() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    view(&service, Command::SetCenter { enabled: true });
    machine.sent();
    service.reapply_network().unwrap();
    assert!(machine.sent().is_empty());
    machine.root.on.store(false, Ordering::SeqCst);
    service.reapply_network().unwrap();
    assert!(machine.sent()[0].enabled);
}

#[test]
fn nothing_is_sent_while_network_center_was_never_on() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    service.reapply_network().unwrap();
    assert!(machine.sent().is_empty());
}

#[test]
fn apps_are_named_from_their_desktop_files() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    let seen = view(&service, Command::Network);
    assert_eq!(seen.names, BTreeMap::from([("zen".into(), "Zen Browser".into())]));
}

#[test]
fn a_failed_switch_on_is_switched_off_again() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    machine.root.refuse.store(true, Ordering::SeqCst);
    service.handle(Command::SetCenter { enabled: true });
    // The root service may have got part of the way.
    assert_eq!(machine.sent(), [NetConfig::default()]);
}

#[test]
fn network_center_that_is_not_running_says_why() {
    let machine = Machine::new();
    let service = machine.service(machine.serve());
    view(&service, Command::SetCenter { enabled: true });
    machine.root.on.store(false, Ordering::SeqCst);
    let waiting = view(&service, Command::Network).state.unwrap().error.unwrap();
    assert!(waiting.contains("not running yet"), "{waiting}");
    machine.root.refuse.store(true, Ordering::SeqCst);
    assert!(service.reapply_network().is_err());
    let why = view(&service, Command::Network).state.unwrap().error.unwrap();
    assert!(why.contains("rule taken"), "{why}");
}
