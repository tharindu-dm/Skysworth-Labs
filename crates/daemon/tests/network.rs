//! Network choices kept by the user service and handed to a pretend root service.
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use strikelabs_common::root::{
    AppRule, AppUsage, Link, NetConfig, NetState, RootCommand, RootRequest, RootResponse,
};
use strikelabs_common::{Command, NetworkView, Response};
use strikelabs_daemon::network::Booster;
use strikelabs_daemon::Service;
use strikelabs_hidpp::fake::FakeDevice;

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
        let dir = std::env::temp_dir().join(format!("sl-booster-{}-{n}", std::process::id()));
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

    fn service(&self, socket: PathBuf) -> Service<FakeDevice> {
        let booster =
            Booster::new(self.dir.join("config/network.json"), socket, vec![self.dir.join("share")]);
        Service::new(self.dir.join("backups"), Box::new(|| Ok(None))).with_network(booster)
    }

    fn sent(&self) -> Vec<NetConfig> {
        std::mem::take(&mut *self.root.sent.lock().unwrap())
    }
}

fn view(service: &mut Service<FakeDevice>, command: Command) -> NetworkView {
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
    let mut service = machine.service(socket.clone());
    view(&mut service, Command::SetBooster { enabled: true });
    view(&mut service, Command::SetOtherApps { link: Link::Wifi });
    view(&mut service, set("zen", Link::Ethernet, false));
    let expected = NetConfig {
        enabled: true,
        other: Link::Wifi,
        apps: BTreeMap::from([("zen".into(), rule(Link::Ethernet, false))]),
    };
    assert_eq!(machine.sent().last(), Some(&expected));
    let mut restarted = machine.service(socket);
    assert_eq!(view(&mut restarted, Command::Network).config, expected);
}

#[test]
fn a_rule_that_says_nothing_is_dropped() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    view(&mut service, set("zen", Link::Auto, true));
    assert_eq!(view(&mut service, Command::Network).config.apps.len(), 1);
    let after = view(&mut service, set("zen", Link::Auto, false));
    assert!(after.config.apps.is_empty());
}

#[test]
fn bad_and_too_many_rules_are_refused() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    assert!(matches!(service.handle(set("", Link::Wifi, false)), Response::Error(_)));
    for i in 0..200 {
        view(&mut service, set(&format!("app{i}"), Link::Wifi, false));
    }
    assert!(matches!(service.handle(set("one-more", Link::Wifi, false)), Response::Error(_)));
}

#[test]
fn a_refused_change_is_not_kept() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    machine.root.refuse.store(true, Ordering::SeqCst);
    let reply = service.handle(Command::SetBooster { enabled: true });
    assert_eq!(reply, Response::Error("The root service reported: rule taken".into()));
    assert!(!view(&mut service, Command::Network).config.enabled);
}

#[test]
fn choices_can_be_made_without_the_root_service_while_off() {
    let machine = Machine::new();
    let mut service = machine.service(machine.dir.join("absent.sock"));
    let seen = view(&mut service, set("zen", Link::Wifi, false));
    assert!(seen.state.is_none() && seen.root.is_some());
    assert_eq!(seen.config.apps.len(), 1);
    assert!(matches!(service.handle(Command::SetBooster { enabled: true }), Response::Error(_)));
}

#[test]
fn a_restarted_root_service_gets_the_choices_again() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    view(&mut service, Command::SetBooster { enabled: true });
    machine.sent();
    service.reapply_network().unwrap();
    assert!(machine.sent().is_empty());
    machine.root.on.store(false, Ordering::SeqCst);
    service.reapply_network().unwrap();
    assert!(machine.sent()[0].enabled);
}

#[test]
fn nothing_is_sent_for_a_booster_that_was_never_on() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    service.reapply_network().unwrap();
    assert!(machine.sent().is_empty());
}

#[test]
fn apps_are_named_from_their_desktop_files() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    let seen = view(&mut service, Command::Network);
    assert_eq!(seen.names, BTreeMap::from([("zen".into(), "Zen Browser".into())]));
}

#[test]
fn a_failed_switch_on_is_switched_off_again() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    machine.root.refuse.store(true, Ordering::SeqCst);
    service.handle(Command::SetBooster { enabled: true });
    // The root service may have got part of the way.
    assert_eq!(machine.sent(), [NetConfig::default()]);
}

#[test]
fn a_booster_that_is_not_running_says_why() {
    let machine = Machine::new();
    let mut service = machine.service(machine.serve());
    view(&mut service, Command::SetBooster { enabled: true });
    machine.root.on.store(false, Ordering::SeqCst);
    let waiting = view(&mut service, Command::Network).state.unwrap().error.unwrap();
    assert!(waiting.contains("not running yet"), "{waiting}");
    machine.root.refuse.store(true, Ordering::SeqCst);
    assert!(service.reapply_network().is_err());
    let why = view(&mut service, Command::Network).state.unwrap().error.unwrap();
    assert!(why.contains("rule taken"), "{why}");
}
