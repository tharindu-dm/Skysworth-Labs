//! Network Center against a pretend machine: sensors, app groups, `nft` and `ip`.
use skysworthlabs_common::root::{AppRule, Link, NetConfig, NetState};
use skysworthlabs_rootd::apps::{app_id, scan};
use skysworthlabs_rootd::network::{Network, Runner};
use skysworthlabs_rootd::ruleset::{render, Group, Lane, Links};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The pretend kernel state that `nft` and `ip` act on.
#[derive(Default)]
struct Kernel {
    changes: Vec<String>,
    default4: String,
    default6: String,
    internet_via: String,
    /// Empty without IPv6.
    internet6_via: String,
    /// `ip` cannot tell which way traffic goes.
    way_unknown: bool,
    rules: Vec<u32>,
    rules6: Vec<u32>,
    table: Option<String>,
    counters: Vec<(String, u64)>,
    nft_broken: bool,
}

impl Kernel {
    fn family(&mut self, flag: &str) -> &mut Vec<u32> {
        if flag == "-4" {
            &mut self.rules
        } else {
            &mut self.rules6
        }
    }
}

struct Fake(Arc<Mutex<Kernel>>);

impl Runner for Fake {
    fn run(&mut self, program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let mut k = self.0.lock().unwrap();
        let line = format!("{program} {}", args.join(" "));
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["ip", "-j", "-4", "route", "show", "default"] => Ok(k.default4.clone()),
            ["ip", "-j", "-6", "route", "show", "default"] => Ok(k.default6.clone()),
            ["ip", "-j", family, "route", "get", _] => {
                let via = if *family == "-4" { &k.internet_via } else { &k.internet6_via };
                if k.way_unknown || via.is_empty() {
                    return Err("RTNETLINK answers: Network is unreachable".into());
                }
                Ok(format!("[{{\"dev\":\"{via}\"}}]"))
            }
            ["ip", "-j", family, "rule", "show"] => {
                let list: Vec<String> =
                    k.family(family).iter().map(|p| format!("{{\"priority\":{p}}}")).collect();
                Ok(format!("[{}]", list.join(",")))
            }
            ["ip", "-j", _, "route", "show", "table", _] => Ok("[]".into()),
            ["nft", "-j", "list", "counters", ..] => {
                if k.table.is_none() {
                    return Err("No such file or directory".into());
                }
                let list: Vec<String> = k
                    .counters
                    .iter()
                    .map(|(n, b)| format!("{{\"counter\":{{\"name\":\"{n}\",\"bytes\":{b}}}}}"))
                    .collect();
                Ok(format!("{{\"nftables\":[{{\"metainfo\":{{}}}},{}]}}", list.join(",")).replace(",]", "]"))
            }
            ["nft", "list", "table", ..] => k.table.clone().ok_or_else(|| "no table".into()),
            ["nft", "-f", "-"] => {
                if k.nft_broken {
                    return Err("Error: syntax".into());
                }
                k.table = input.map(str::to_string);
                k.counters.clear();
                k.changes.push("load".into());
                Ok(String::new())
            }
            ["nft", "delete", "table", ..] => {
                k.changes.push(line.clone());
                k.table.take().map(|_| String::new()).ok_or_else(|| "No such file or directory".into())
            }
            ["ip", family, "rule", "add", "priority", p, ..] => {
                let priority = p.parse().unwrap();
                k.family(family).push(priority);
                k.changes.push(line.clone());
                Ok(String::new())
            }
            ["ip", family, "rule", "del", "priority", p] => {
                let priority: u32 = p.parse().unwrap();
                let rules = k.family(family);
                let at = rules.iter().position(|r| *r == priority).ok_or("No such file or directory")?;
                rules.remove(at);
                k.changes.push(line.clone());
                Ok(String::new())
            }
            _ => {
                k.changes.push(line.clone());
                Ok(String::new())
            }
        }
    }
}

struct Machine {
    root: PathBuf,
    kernel: Arc<Mutex<Kernel>>,
}

const USER: &str = "sys/fs/cgroup/user.slice/user-1000.slice/user@1000.service";
const SYSCTLS: [&str; 4] = ["rp_filter", "src_valid_mark", "arp_ignore", "arp_announce"];

impl Machine {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("sl-net-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let machine = Self { root, kernel: Arc::default() };
        machine.dir("sys/class/net/eno1/device");
        machine.dir("sys/class/net/wlan0/wireless");
        machine.dir("sys/class/net/tun0");
        machine.dir("run");
        for link in ["eno1", "wlan0"] {
            machine.dir(&format!("proc/sys/net/ipv4/conf/{link}"));
            for setting in SYSCTLS {
                fs::write(machine.sysctl(link, setting), "0\n").unwrap();
            }
        }
        machine.app("app.slice/app-zen@1.service");
        machine.app("app.slice/app-discord-22.scope");
        let mut k = machine.kernel.lock().unwrap();
        k.default4 = r#"[{"dev":"wlan0","gateway":"192.168.1.1","metric":600},{"dev":"eno1","gateway":"192.168.1.1","metric":100}]"#.into();
        k.default6 = r#"[{"dev":"wlan0","gateway":"fe80::1","metric":600}]"#.into();
        k.internet_via = "eno1".into();
        k.internet6_via = "wlan0".into();
        drop(k);
        machine
    }
    fn dir(&self, path: &str) {
        fs::create_dir_all(self.root.join(path)).unwrap();
    }
    fn app(&self, group: &str) {
        self.dir(&format!("{USER}/{group}"));
    }
    fn sysctl(&self, link: &str, setting: &str) -> PathBuf {
        self.root.join(format!("proc/sys/net/ipv4/conf/{link}/{setting}"))
    }
    fn read_sysctl(&self, link: &str, setting: &str) -> String {
        fs::read_to_string(self.sysctl(link, setting)).unwrap().trim().into()
    }
    fn network(&self) -> Network {
        Network::new(
            self.root.join("sys"),
            self.root.join("proc"),
            self.root.join("run"),
            1000,
            Box::new(Fake(Arc::clone(&self.kernel))),
        )
    }
    fn changes(&self) -> Vec<String> {
        std::mem::take(&mut self.kernel.lock().unwrap().changes)
    }
    fn table(&self) -> String {
        self.kernel.lock().unwrap().table.clone().unwrap_or_default()
    }
}

fn config(rules: &[(&str, Link, bool)]) -> NetConfig {
    NetConfig {
        enabled: true,
        other: Link::Auto,
        apps: rules
            .iter()
            .map(|(id, link, blocked)| (id.to_string(), AppRule { link: *link, blocked: *blocked }))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn usage(state: &NetState, id: &str) -> (u64, u64) {
    let app = state.apps.iter().find(|a| a.id == id).unwrap();
    (app.up, app.down)
}

#[test]
fn app_ids_come_from_group_names() {
    for (group, id) in [
        ("app-zen@4bc99.service", Some("zen")),
        ("app-org.kde.konsole-22570.scope", Some("org.kde.konsole")),
        ("app-org.kde.konsole@9e7d.service", Some("org.kde.konsole")),
        (r"app-org.kde.kclockd\x2dautostart@autostart.service", Some("org.kde.kclockd-autostart")),
        (r"app-skysworthlabs\x2dtoggle@229.service", Some("skysworthlabs-toggle")),
        ("app-flatpak-org.x.Y-12.scope", Some("org.x.Y")),
        ("app-gnome-c0de1.scope", Some("c0de1")),
        ("snap.firefox.firefox-1a2b3c4d-5e6f-4a1b-8c9d-0123456789ab.scope", Some("firefox")),
        ("snap.libreoffice.writer-12345.scope", Some("libreoffice_writer")),
        ("snap.code.code.a1b2c3d4.scope", Some("code")),
        ("dbus.service", None),
        ("app.slice", None),
        ("app-@1.service", None),
    ] {
        assert_eq!(app_id(group).as_deref(), id, "{group}");
    }
}

#[test]
fn groups_that_could_break_a_rule_are_skipped() {
    let machine = Machine::new();
    for bad in ["app-a\"b@1.service", "app-a b@1.service", "app-a;drop@1.service", "app-a}{@1.service"] {
        machine.app(&format!("app.slice/{bad}"));
    }
    machine.app("app.slice/app-dbus.slice/app-nested@0.service");
    let found = scan(&machine.root.join("sys/fs/cgroup"), 1000);
    assert_eq!(found.keys().collect::<Vec<_>>(), ["discord", "nested", "zen"]);
    assert_eq!(found["zen"], ["user.slice/user-1000.slice/user@1000.service/app.slice/app-zen@1.service"]);
}

#[test]
fn the_ruleset_marks_counts_and_blocks() {
    let groups = [
        Group { index: 1, paths: vec!["a/app-x@1.service".into()], lane: Some(Lane::Wifi), blocked: false },
        Group { index: 2, paths: vec!["a/app-y@1.service".into()], lane: None, blocked: true },
    ];
    let links = Links { ethernet: None, wifi: Some("wlan0".into()) };
    let text = render(&groups, &links);
    assert!(text.starts_with("table inet skysworthlabs\ndelete table inet skysworthlabs\n"), "{text}");
    assert!(text.contains("counter up_1 {") && text.contains("counter down_2 {"));
    assert!(text.contains(r#"socket cgroupv2 level 2 "a/app-x@1.service" ct mark set 0x53000012"#));
    assert!(text.contains(r#"socket cgroupv2 level 2 "a/app-y@1.service" ct mark set 0x53000020"#));
    assert!(text.contains(r#"socket cgroupv2 level 2 "a/app-y@1.service" reject"#));
    assert!(text.contains(r#"meta mark & 0xff00000f == 0x53000002 oifname "wlan0" masquerade"#));
    assert!(!text.contains("0x53000001 oifname"));
    assert!(text.contains(r#"ct mark & 0xff00fff0 == 0x53000010 counter name "down_1""#));
}

#[test]
fn turning_on_saves_the_settings_then_adds_routes_and_rules() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[("zen", Link::Wifi, false)])).unwrap();
    for link in ["eno1", "wlan0"] {
        assert_eq!(machine.read_sysctl(link, "rp_filter"), "2");
        assert_eq!(machine.read_sysctl(link, "arp_announce"), "2");
        assert_eq!(machine.read_sysctl(link, "arp_ignore"), "1");
        assert_eq!(machine.read_sysctl(link, "src_valid_mark"), "1");
    }
    let changes = machine.changes();
    for expected in [
        "ip -4 route replace default via 192.168.1.1 dev eno1 table 1101",
        "ip -4 route replace default via 192.168.1.1 dev wlan0 table 1102",
        "ip -6 route replace default via fe80::1 dev wlan0 table 1102",
        // Ethernet has no IPv6 gateway: its apps must not slip out another way.
        "ip -6 route replace unreachable default table 1101",
        "ip -4 rule add priority 31000 lookup main suppress_prefixlength 0",
        "ip -4 rule add priority 31001 fwmark 0x53000001/0xff00000f lookup 1101",
        "ip -6 rule add priority 31002 fwmark 0x53000002/0xff00000f lookup 1102",
        "load",
    ] {
        assert!(changes.iter().any(|c| c == expected), "missing {expected}: {changes:#?}");
    }
    let state = network.status();
    assert!(state.enabled);
    assert_eq!((state.ethernet.as_deref(), state.wifi.as_deref()), (Some("eno1"), Some("wlan0")));
    assert_eq!((state.paused, state.error), (None, None));
}

#[test]
fn nothing_changes_while_nothing_changes() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[])).unwrap();
    machine.changes();
    for _ in 0..5 {
        network.tick();
    }
    assert!(machine.changes().is_empty());
}

#[test]
fn a_new_app_is_picked_up_and_usage_survives_the_reload() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[])).unwrap();
    // discord sorts first, so zen is the second app.
    machine.kernel.lock().unwrap().counters = vec![("up_2".into(), 500), ("down_2".into(), 900)];
    network.tick();
    assert_eq!(usage(&network.status(), "zen"), (500, 900));
    machine.app("app.slice/app-steam@1.service");
    network.tick();
    machine.kernel.lock().unwrap().counters = vec![("up_2".into(), 10)];
    network.tick();
    assert_eq!(usage(&network.status(), "zen"), (510, 900));
    assert!(machine.table().contains("app-steam@1.service"));
}

#[test]
fn a_flushed_firewall_is_loaded_again() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[])).unwrap();
    machine.kernel.lock().unwrap().table = None;
    machine.changes();
    network.tick();
    assert_eq!(machine.changes(), ["load"]);
}

#[test]
fn a_vpn_pauses_link_choices_but_keeps_counting_and_blocking() {
    let machine = Machine::new();
    let mut network = machine.network();
    machine.kernel.lock().unwrap().internet_via = "tun0".into();
    network.set(config(&[("zen", Link::Wifi, false), ("discord", Link::Auto, true)])).unwrap();
    assert!(network.status().paused.unwrap().contains("tun0"));
    let table = machine.table();
    assert!(!table.contains("masquerade") && table.contains("reject") && table.contains("counter up_1"));
    assert!(machine.changes().iter().all(|c| !c.contains("rule add")));
}

#[test]
fn a_vpn_for_ipv6_alone_pauses_link_choices_too() {
    let machine = Machine::new();
    let mut network = machine.network();
    machine.kernel.lock().unwrap().internet6_via = "tun0".into();
    network.set(config(&[("zen", Link::Wifi, false)])).unwrap();
    assert!(network.status().paused.unwrap().contains("tun0"));
    assert!(machine.changes().iter().all(|c| !c.contains("rule add")));
}

/// Sending an app past a VPN is worse than not honouring its link choice for a while.
#[test]
fn link_choices_pause_while_a_vpn_cannot_be_ruled_out() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[("zen", Link::Wifi, false)])).unwrap();
    assert_eq!(network.status().paused, None);
    machine.kernel.lock().unwrap().way_unknown = true;
    network.tick();
    assert!(network.status().paused.unwrap().contains("cannot tell"));
    assert!(machine.kernel.lock().unwrap().rules.is_empty(), "rules left in place");
    machine.kernel.lock().unwrap().way_unknown = false;
    network.tick();
    assert_eq!(network.status().paused, None);
}

#[test]
fn no_connection_at_all_is_not_taken_for_a_vpn() {
    let machine = Machine::new();
    let mut network = machine.network();
    let mut kernel = machine.kernel.lock().unwrap();
    (kernel.default4, kernel.default6, kernel.way_unknown) = ("[]".into(), "[]".into(), true);
    drop(kernel);
    network.set(config(&[])).unwrap();
    assert_eq!(network.status().paused, None);
}

#[test]
fn ipv6_switched_off_with_a_route_is_not_taken_for_a_vpn() {
    let machine = Machine::new();
    let mut network = machine.network();
    let mut kernel = machine.kernel.lock().unwrap();
    kernel.default6 = r#"[{"type":"blackhole","dst":"default","dev":"lo","metric":1024,"flags":[]}]"#.into();
    kernel.internet6_via = String::new();
    drop(kernel);
    network.set(config(&[])).unwrap();
    assert_eq!(network.status().paused, None);
}

#[test]
fn an_unplugged_link_loses_its_rules() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[("zen", Link::Ethernet, false)])).unwrap();
    machine.changes();
    machine.kernel.lock().unwrap().default4 =
        r#"[{"dev":"wlan0","gateway":"192.168.1.1","metric":600}]"#.into();
    machine.kernel.lock().unwrap().internet_via = "wlan0".into();
    network.tick();
    let changes = machine.changes();
    assert!(changes.iter().any(|c| c == "ip -4 rule del priority 31001"), "{changes:#?}");
    assert!(!machine.table().contains("0x53000001"));
    assert_eq!(network.status().ethernet, None);
}

#[test]
fn another_programs_rule_is_never_taken_over() {
    let machine = Machine::new();
    machine.kernel.lock().unwrap().rules.push(31001);
    let mut network = machine.network();
    let error = network.set(config(&[])).unwrap_err();
    assert!(error.contains("31001"), "{error}");
    network.teardown().unwrap();
    assert!(machine.changes().is_empty());
    assert_eq!(machine.kernel.lock().unwrap().rules, [31001]);
    assert!(!network.status().enabled);
}

#[test]
fn turning_off_puts_everything_back_once() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[])).unwrap();
    // A different service instance, as after a crash.
    let mut later = machine.network();
    later.teardown().unwrap();
    assert!(machine.table().is_empty());
    let left = machine.kernel.lock().unwrap();
    assert!(left.rules.is_empty() && left.rules6.is_empty(), "rules left behind");
    drop(left);
    for link in ["eno1", "wlan0"] {
        for setting in SYSCTLS {
            assert_eq!(machine.read_sysctl(link, setting), "0", "{link} {setting}");
        }
    }
    machine.changes();
    later.teardown().unwrap();
    assert!(machine.changes().is_empty());
}

/// A service that cannot clean up does not start either, and stays down until a reboot.
#[test]
fn a_damaged_note_of_the_old_settings_does_not_block_the_cleanup() {
    for damaged in ["", "{\"sysctls\":{\"eno1/rp_f", "[]"] {
        let machine = Machine::new();
        machine.dir("proc/sys/net/ipv4/conf/default");
        for setting in SYSCTLS {
            fs::write(machine.sysctl("default", setting), "0\n").unwrap();
        }
        machine.network().set(config(&[])).unwrap();
        assert_eq!(machine.read_sysctl("eno1", "rp_filter"), "2");
        // Someone chose another value since; that one is not ours to change.
        fs::write(machine.sysctl("wlan0", "arp_announce"), "1\n").unwrap();
        fs::write(machine.root.join("run/network.json"), damaged).unwrap();
        // Nor is a link that was never used, though someone chose a value that we use too.
        machine.dir("sys/class/net/eno2/device");
        machine.dir("proc/sys/net/ipv4/conf/eno2");
        for (setting, value) in SYSCTLS.into_iter().zip(["2\n", "0\n", "0\n", "0\n"]) {
            fs::write(machine.sysctl("eno2", setting), value).unwrap();
        }

        machine.network().teardown().unwrap();
        assert_eq!(machine.read_sysctl("eno2", "rp_filter"), "2");
        assert!(machine.table().is_empty());
        for link in ["eno1", "wlan0"] {
            for setting in &SYSCTLS[..3] {
                assert_eq!(machine.read_sysctl(link, setting), "0", "{link} {setting}");
            }
        }
        assert_eq!(machine.read_sysctl("wlan0", "arp_announce"), "1");
        machine.network().set(config(&[])).unwrap();
    }
}

#[test]
fn a_cleanup_that_fails_half_way_is_finished_after_a_damaged_note() {
    let machine = Machine::new();
    machine.dir("proc/sys/net/ipv4/conf/default");
    for setting in SYSCTLS {
        fs::write(machine.sysctl("default", setting), "0\n").unwrap();
    }
    machine.network().set(config(&[])).unwrap();
    fs::write(machine.root.join("run/network.json"), "").unwrap();
    let stuck = machine.sysctl("eno1", "rp_filter");
    let writable = fs::metadata(&stuck).unwrap().permissions();
    fs::set_permissions(&stuck, fs::Permissions::from_mode(0o444)).unwrap();
    machine.network().teardown().unwrap_err();
    fs::set_permissions(&stuck, writable).unwrap();
    machine.network().teardown().unwrap();
    assert_eq!(machine.read_sysctl("eno1", "rp_filter"), "0");
}

#[test]
fn a_disabled_config_turns_it_off() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[])).unwrap();
    network.set(NetConfig::default()).unwrap();
    assert!(machine.table().is_empty() && !network.status().enabled);
    machine.changes();
    network.tick();
    assert!(machine.changes().is_empty());
}

#[test]
fn a_failing_firewall_is_reported_and_tried_again() {
    let machine = Machine::new();
    machine.kernel.lock().unwrap().nft_broken = true;
    let mut network = machine.network();
    assert!(network.set(config(&[])).unwrap_err().contains("syntax"));
    assert!(network.status().error.unwrap().contains("syntax"));
    machine.kernel.lock().unwrap().nft_broken = false;
    network.tick();
    assert_eq!(network.status().error, None);
}

#[test]
fn apps_are_listed_while_off() {
    let machine = Machine::new();
    let state = machine.network().status();
    assert_eq!(state.apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["discord", "zen"]);
    assert!(!state.enabled && machine.changes().is_empty());
}

#[test]
fn bad_choices_are_refused() {
    let machine = Machine::new();
    let mut network = machine.network();
    for id in ["", "a\nb", &"x".repeat(200)] {
        assert!(network.set(config(&[(id, Link::Wifi, false)])).is_err(), "{id:?}");
    }
    let many: Vec<String> = (0..201).map(|i| format!("app{i}")).collect();
    let rules: Vec<(&str, Link, bool)> = many.iter().map(|id| (id.as_str(), Link::Wifi, false)).collect();
    assert!(network.set(config(&rules)).is_err());
    assert!(machine.changes().is_empty());
}

#[test]
fn a_teardown_from_outside_is_not_undone() {
    let machine = Machine::new();
    let mut running = machine.network();
    running.set(config(&[("zen", Link::Wifi, false)])).unwrap();
    // As the uninstall script does while the service still runs.
    machine.network().teardown().unwrap();
    machine.changes();
    for _ in 0..25 {
        running.tick();
    }
    assert!(machine.changes().is_empty());
    assert!(machine.table().is_empty() && !running.status().enabled);
}

#[test]
fn an_app_restarted_under_the_same_name_is_matched_again() {
    let machine = Machine::new();
    let mut network = machine.network();
    network.set(config(&[("zen", Link::Auto, true)])).unwrap();
    machine.changes();
    // The rule in the kernel still means the old group. Make the new one first so it differs.
    let apps = machine.root.join(USER).join("app.slice");
    fs::create_dir(apps.join("next")).unwrap();
    fs::remove_dir(apps.join("app-zen@1.service")).unwrap();
    fs::rename(apps.join("next"), apps.join("app-zen@1.service")).unwrap();
    network.tick();
    assert_eq!(machine.changes(), ["load"]);
}
