//! Network Center: per-app link choice by connection marks and policy routing, with
//! counting and blocking. Everything it changes is noted first, so any start can undo it.
use crate::apps::scan;
use crate::ruleset::{render, Group, Lane, Links, LINK_MASK, MARK, MAX_APPS, TABLE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use skysworthlabs_common::root::{AppUsage, Link, NetConfig, NetState};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Exists while anything may have been changed; holds the settings to put back.
const SAVED: &str = "network.json";
/// Matches every specific route first, so local, container and virtual-machine networks stay as they are.
const LOCAL_RULE: u32 = 31000;
/// Lane, rule priority and route table.
const LANES: [(Lane, u32, u32); 2] = [(Lane::Ethernet, 31001, 1101), (Lane::Wifi, 31002, 1102)];
const FAMILIES: [&str; 2] = ["-4", "-6"];
/// Both links reach the same router, so each must answer only for its own address.
const SETTINGS: [(&str, &str); 4] =
    [("rp_filter", "2"), ("src_valid_mark", "1"), ("arp_ignore", "1"), ("arp_announce", "2")];
/// Routes and rules are written again after this many ticks, in case something removed them.
const REFRESH: u32 = 10;
/// Most apps listed in one reply.
const LISTED: usize = 200;

/// Runs `nft` and `ip`.
pub trait Runner: Send {
    fn run(&mut self, program: &str, args: &[&str], input: Option<&str>) -> Result<String, String>;
}

/// Trusted system directories searched when resolving helper binaries.
const TRUSTED_DIRS: &[&str] = &["/usr/sbin", "/usr/bin", "/sbin", "/bin"];

/// Finds a bare program name in `dirs` in order, without consulting `PATH`.
pub fn find_program(name: &str, dirs: &[&Path]) -> Result<PathBuf, String> {
    if name.is_empty() || name.contains('/') {
        return Err(format!("invalid program name: {name}"));
    }
    dirs.iter()
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| format!("could not find {name} in system paths"))
}

/// The installed programs, by full path and with a time limit.
pub struct Programs;

impl Runner for Programs {
    fn run(&mut self, program: &str, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let dirs: Vec<&Path> = TRUSTED_DIRS.iter().map(Path::new).collect();
        let timeout_bin = find_program("timeout", &dirs)?;
        let target_bin = find_program(program, &dirs)?;
        let failed = |e: std::io::Error| format!("could not run {program}: {e}");
        let mut child = Command::new(timeout_bin)
            .arg("5")
            .arg(target_bin)
            .args(args)
            .env_clear()
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(failed)?;
        if let (Some(text), Some(mut pipe)) = (input, child.stdin.take()) {
            // A program that exits early reports why on its own.
            let _ = pipe.write_all(text.as_bytes());
        }
        let output = child.wait_with_output().map_err(failed)?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            return Err(format!("{program} {}: {} ({})", args.join(" "), said.trim(), output.status));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// `interface/setting` and what it held before.
    sysctls: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Uplink {
    name: String,
    gateway: IpAddr,
    gateway6: Option<IpAddr>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Found {
    ethernet: Option<Uplink>,
    wifi: Option<Uplink>,
    paused: Option<String>,
}

impl Found {
    fn link(&self, lane: Lane) -> Option<&Uplink> {
        match lane {
            Lane::Ethernet => self.ethernet.as_ref(),
            Lane::Wifi => self.wifi.as_ref(),
        }
    }
    /// The link a choice may use now.
    fn usable(&self, lane: Lane) -> Option<&Uplink> {
        self.link(lane).filter(|_| self.paused.is_none())
    }
}

type Bytes = HashMap<u16, (u64, u64)>;

pub struct Network {
    sys: PathBuf,
    proc: PathBuf,
    run: PathBuf,
    uid: u32,
    runner: Box<dyn Runner>,
    config: NetConfig,
    active: bool,
    applied: Option<Found>,
    /// The loaded table's text, and which groups its paths meant at the time.
    loaded: Option<(String, Vec<u64>)>,
    /// App numbers, kept while on so that counters and marks keep their meaning.
    numbers: BTreeMap<String, u16>,
    /// Bytes from earlier loads of the table, and from the current one.
    before: Bytes,
    live: Bytes,
    ticks: u32,
    error: Option<String>,
}

impl Network {
    pub fn new(sys: PathBuf, proc: PathBuf, run: PathBuf, uid: u32, runner: Box<dyn Runner>) -> Self {
        Self {
            sys,
            proc,
            run,
            uid,
            runner,
            config: NetConfig::default(),
            active: false,
            applied: None,
            loaded: None,
            numbers: BTreeMap::new(),
            before: Bytes::new(),
            live: Bytes::new(),
            ticks: 0,
            error: None,
        }
    }

    /// True if there may be something to undo.
    pub fn has_changes(&self) -> bool {
        self.run.join(SAVED).exists()
    }

    pub fn set(&mut self, config: NetConfig) -> Result<(), String> {
        config.check()?;
        if !config.enabled {
            self.config = config;
            return self.teardown();
        }
        if !self.has_changes() {
            self.refuse_conflicts()?;
            self.save(&Saved::default())?;
        }
        self.config = config;
        self.active = true;
        self.apply(true)
    }

    /// Follows apps starting and links coming and going.
    pub fn tick(&mut self) {
        if !self.active {
            return;
        }
        // Another run removed everything, as uninstalling does: leave it so.
        if !self.has_changes() {
            self.forget();
            return;
        }
        self.ticks = self.ticks.wrapping_add(1);
        let refresh = self.ticks.is_multiple_of(REFRESH);
        // The failure is kept for `status`.
        let _ = self.apply(refresh);
    }

    pub fn status(&mut self) -> NetState {
        let found = match &self.applied {
            Some(found) if self.active => found.clone(),
            _ => self.discover(),
        };
        let running = scan(&self.sys.join("fs/cgroup"), self.uid);
        let mut apps: BTreeMap<&str, AppUsage> = BTreeMap::new();
        let entry = |id: &str, running| AppUsage { id: id.into(), running, up: 0, down: 0 };
        for id in running.keys() {
            apps.insert(id, entry(id, true));
        }
        for (id, number) in &self.numbers {
            let sum = |bytes: &Bytes| bytes.get(number).copied().unwrap_or_default();
            let ((up, down), (live_up, live_down)) = (sum(&self.before), sum(&self.live));
            let (up, down) = (up + live_up, down + live_down);
            if up + down > 0 || running.contains_key(id) {
                let app = apps.entry(id).or_insert_with(|| entry(id, false));
                (app.up, app.down) = (up, down);
            }
        }
        let mut apps: Vec<AppUsage> = apps.into_values().collect();
        // Keep the busiest if there are too many to send.
        if apps.len() > LISTED {
            apps.sort_by_key(|a| std::cmp::Reverse((a.running, a.up + a.down)));
            apps.truncate(LISTED);
            apps.sort_by(|a, b| a.id.cmp(&b.id));
        }
        NetState {
            enabled: self.active,
            ethernet: found.ethernet.map(|l| l.name),
            wifi: found.wifi.map(|l| l.name),
            paused: found.paused,
            error: self.error.clone(),
            apps,
        }
    }

    /// Removes the table, rules and routes, and puts the settings back. Does nothing
    /// unless this service (or an earlier run of it) made changes.
    pub fn teardown(&mut self) -> Result<(), String> {
        self.forget();
        if !self.has_changes() {
            return Ok(());
        }
        let mut failure = None;
        if let Err(e) = self.runner.run("nft", &["delete", "table", "inet", TABLE], None) {
            if self.runner.run("nft", &["list", "table", "inet", TABLE], None).is_ok() {
                failure = Some(e);
            }
        }
        for family in FAMILIES {
            match self.priorities(family) {
                Ok(present) => {
                    for priority in present.into_iter().filter(|p| (LOCAL_RULE..=LANES[1].1).contains(p)) {
                        let priority = priority.to_string();
                        if let Err(e) = self.ip(family, &["rule", "del", "priority", &priority]) {
                            failure.get_or_insert(e);
                        }
                    }
                }
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
            for (_, _, table) in LANES {
                // A table that was never filled cannot be flushed; that is fine.
                let _ = self.ip(family, &["route", "flush", "table", &table.to_string()]);
            }
        }
        for (key, value) in self.load()?.sysctls {
            let path = self.sysctl(&key);
            // An interface that has gone took its settings with it.
            if path.exists() {
                if let Err(e) = fs::write(&path, value) {
                    failure.get_or_insert(format!("{}: {e}", path.display()));
                }
            }
        }
        match failure {
            Some(e) => {
                self.error = Some(e.clone());
                Err(e)
            }
            None => fs::remove_file(self.run.join(SAVED)).map_err(|e| e.to_string()),
        }
    }

    /// Off, with nothing remembered about the table or what it counted.
    fn forget(&mut self) {
        self.active = false;
        self.applied = None;
        self.loaded = None;
        self.numbers.clear();
        self.before.clear();
        self.live.clear();
        self.error = None;
    }

    fn apply(&mut self, refresh: bool) -> Result<(), String> {
        let result = self.try_apply(refresh);
        let error = result.clone().err();
        // Logged when it changes, not on every tick.
        if let Some(e) = error.as_ref().filter(|e| self.error.as_ref() != Some(*e)) {
            eprintln!("network: {e}");
        }
        self.error = error;
        result
    }

    fn try_apply(&mut self, refresh: bool) -> Result<(), String> {
        let found = self.discover();
        if refresh || self.applied.as_ref() != Some(&found) {
            self.applied = None;
            self.prepare_links(&found)?;
            self.route(&found)?;
            self.applied = Some(found.clone());
        }
        if self.loaded.is_some() {
            match self.counters() {
                Ok(live) => self.live = live,
                // Something else removed the table.
                Err(_) => self.loaded = None,
            }
        }
        let table = self.render(&found);
        if self.loaded.as_ref() != Some(&table) {
            // A new table starts from zero, so what was counted is carried over.
            for (number, (up, down)) in self.live.drain() {
                let total = self.before.entry(number).or_default();
                *total = (total.0 + up, total.1 + down);
            }
            self.loaded = None;
            self.runner.run("nft", &["-f", "-"], Some(&table.0))?;
            self.loaded = Some(table);
        }
        Ok(())
    }

    /// The table for the apps running now. A rule holds the group a path meant when it was
    /// loaded, so the groups' identities are part of what must stay the same.
    fn render(&mut self, found: &Found) -> (String, Vec<u64>) {
        let mut groups = Vec::new();
        let mut identities = Vec::new();
        let cgroups = self.sys.join("fs/cgroup");
        for (id, paths) in scan(&cgroups, self.uid) {
            let next = self.numbers.len() as u16 + 1;
            if next > MAX_APPS && !self.numbers.contains_key(&id) {
                continue;
            }
            let rule = self.config.apps.get(&id).copied().unwrap_or_default();
            let choice = if rule.link == Link::Auto { self.config.other } else { rule.link };
            let lane = match choice {
                Link::Auto => None,
                Link::Ethernet => Some(Lane::Ethernet),
                Link::Wifi => Some(Lane::Wifi),
            };
            let identity = |path: &String| fs::metadata(cgroups.join(path)).map_or(0, |m| m.ino());
            identities.extend(paths.iter().map(identity));
            groups.push(Group {
                index: *self.numbers.entry(id).or_insert(next),
                paths,
                lane: lane.filter(|l| found.usable(*l).is_some()),
                blocked: rule.blocked,
            });
        }
        let name = |lane| found.usable(lane).map(|l| l.name.clone());
        let links = Links { ethernet: name(Lane::Ethernet), wifi: name(Lane::Wifi) };
        (render(&groups, &links), identities)
    }

    fn counters(&mut self) -> Result<Bytes, String> {
        let text = self.runner.run("nft", &["-j", "list", "counters", "table", "inet", TABLE], None)?;
        let reply: Value = serde_json::from_str(&text).map_err(|e| format!("unreadable counters: {e}"))?;
        let mut bytes = Bytes::new();
        for counter in reply["nftables"].as_array().into_iter().flatten().map(|item| &item["counter"]) {
            let (Some(name), Some(count)) = (counter["name"].as_str(), counter["bytes"].as_u64()) else {
                continue;
            };
            let Some((way, number)) = name.split_once('_') else { continue };
            let Ok(number) = number.parse() else { continue };
            let entry = bytes.entry(number).or_default();
            if way == "up" {
                entry.0 = count;
            } else {
                entry.1 = count;
            }
        }
        Ok(bytes)
    }

    fn ip(&mut self, family: &str, args: &[&str]) -> Result<String, String> {
        let mut all = vec![family];
        all.extend_from_slice(args);
        self.runner.run("ip", &all, None)
    }

    fn ip_list(&mut self, family: &str, args: &[&str]) -> Result<Vec<Value>, String> {
        let mut all = vec!["-j", family];
        all.extend_from_slice(args);
        let text = self.runner.run("ip", &all, None)?;
        serde_json::from_str(&text).map_err(|e| format!("unreadable reply from ip: {e}"))
    }

    fn priorities(&mut self, family: &str) -> Result<Vec<u32>, String> {
        let rules = self.ip_list(family, &["rule", "show"])?;
        Ok(rules.iter().filter_map(|r| r["priority"].as_u64()).map(|p| p as u32).collect())
    }

    /// Before the first change: nobody else may be using the names this service takes.
    fn refuse_conflicts(&mut self) -> Result<(), String> {
        for family in FAMILIES {
            let taken = self.priorities(family)?.into_iter().find(|p| (LOCAL_RULE..=LANES[1].1).contains(p));
            if let Some(priority) = taken {
                return Err(format!("another program uses network rule priority {priority}"));
            }
            for (_, _, table) in LANES {
                // `ip` reports an error for a table that does not exist yet.
                let routes = self.ip_list(family, &["route", "show", "table", &table.to_string()]);
                if routes.is_ok_and(|r| !r.is_empty()) {
                    return Err(format!("another program uses route table {table}"));
                }
            }
        }
        Ok(())
    }

    /// The connected Ethernet and Wi-Fi links, and whether something else carries the internet.
    fn discover(&mut self) -> Found {
        let mut found = Found::default();
        let mut routes = self.ip_list("-4", &["route", "show", "default"]).unwrap_or_default();
        routes.sort_by_key(|r| r["metric"].as_u64().unwrap_or(0));
        let routes6 = self.ip_list("-6", &["route", "show", "default"]).unwrap_or_default();
        for route in &routes {
            let Some(name) = route["dev"].as_str() else { continue };
            let Some(gateway) = route["gateway"].as_str().and_then(|g| g.parse().ok()) else { continue };
            let Some(lane) = self.kind(name) else { continue };
            let gateway6 = routes6
                .iter()
                .filter(|r| r["dev"].as_str() == Some(name))
                .find_map(|r| r["gateway"].as_str()?.parse().ok());
            let slot = match lane {
                Lane::Ethernet => &mut found.ethernet,
                Lane::Wifi => &mut found.wifi,
            };
            slot.get_or_insert(Uplink { name: name.into(), gateway, gateway6 });
        }
        // Asks the kernel which way internet traffic goes; nothing is sent.
        for (family, address, default) in
            [("-4", "1.1.1.1", &routes), ("-6", "2606:4700:4700::1111", &routes6)]
        {
            let way = self.ip_list(family, &["route", "get", address]).unwrap_or_default();
            let why = match way.first().and_then(|r| r["dev"].as_str()) {
                Some(name) if self.kind(name).is_none() => {
                    format!("A VPN or tunnel ({name}) carries internet traffic, so link choices are paused.")
                }
                // There is a connection, but something keeps it from being used. A route with a
                // type leads nowhere, such as one that switches IPv6 off.
                None if default.iter().any(|r| r["type"].is_null()) => {
                    "Link choices are paused: the system cannot tell \
                     which way internet traffic goes, so there may be a VPN."
                        .into()
                }
                _ => continue,
            };
            found.paused.get_or_insert(why);
        }
        found
    }

    /// Wi-Fi or Ethernet hardware; anything virtual is neither.
    fn kind(&self, name: &str) -> Option<Lane> {
        let usable =
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        let dir = self.sys.join("class/net").join(name);
        if !usable || name.starts_with('.') {
            None
        } else if dir.join("wireless").exists() {
            Some(Lane::Wifi)
        } else if dir.join("device").exists() {
            Some(Lane::Ethernet)
        } else {
            None
        }
    }

    fn sysctl(&self, key: &str) -> PathBuf {
        self.proc.join("sys/net/ipv4/conf").join(key)
    }

    fn load(&self) -> Result<Saved, String> {
        let path = self.run.join(SAVED);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!("network: {}: {e}; going by the system's defaults", path.display());
            let guess = self.guess();
            // Restoring changes what the guess goes by, so another try must find it noted.
            if let Err(e) = self.save(&guess) {
                eprintln!("network: {e}");
            }
            guess
        }))
    }

    /// For when the noted values are lost: where a link still has ours, what new links get. A link
    /// with only one or two of them has those from someone else.
    fn guess(&self) -> Saved {
        let links = fs::read_dir(self.sys.join("class/net")).into_iter().flatten().flatten();
        let names = links.filter_map(|link| link.file_name().into_string().ok());
        let mut saved = Saved::default();
        let read = |key: &str| fs::read_to_string(self.sysctl(key)).ok();
        for name in names.filter(|name| self.kind(name).is_some()) {
            let mut ours = SETTINGS.to_vec();
            ours.retain(|(setting, value)| {
                read(&format!("{name}/{setting}")).is_some_and(|now| now.trim() == *value)
            });
            if ours.len() < 3 {
                continue;
            }
            for (setting, _) in ours {
                if let Some(value) = read(&format!("default/{setting}")) {
                    saved.sysctls.insert(format!("{name}/{setting}"), value.trim().into());
                }
            }
        }
        saved
    }

    fn save(&self, saved: &Saved) -> Result<(), String> {
        let path = self.run.join(SAVED);
        let part = path.with_extension("part");
        let bytes = serde_json::to_vec(saved).map_err(|e| e.to_string())?;
        fs::write(&part, bytes)
            .and_then(|()| fs::rename(&part, &path))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Sets what two links on one router need, noting the old values first.
    fn prepare_links(&mut self, found: &Found) -> Result<(), String> {
        if found.paused.is_some() {
            return Ok(());
        }
        let mut saved = self.load()?;
        for link in [&found.ethernet, &found.wifi].into_iter().flatten() {
            for (setting, value) in SETTINGS {
                let key = format!("{}/{setting}", link.name);
                let path = self.sysctl(&key);
                let failed = |e: std::io::Error| format!("{}: {e}", path.display());
                if let Entry::Vacant(slot) = saved.sysctls.entry(key) {
                    let old = fs::read_to_string(&path).map_err(failed)?;
                    slot.insert(old.trim().into());
                    self.save(&saved)?;
                }
                fs::write(&path, value).map_err(failed)?;
            }
        }
        Ok(())
    }

    fn route(&mut self, found: &Found) -> Result<(), String> {
        let any = LANES.iter().any(|(lane, ..)| found.usable(*lane).is_some());
        for family in FAMILIES {
            let present = self.priorities(family)?;
            let local = LOCAL_RULE.to_string();
            if any && !present.contains(&LOCAL_RULE) {
                self.ip(
                    family,
                    &["rule", "add", "priority", &local, "lookup", "main", "suppress_prefixlength", "0"],
                )?;
            } else if !any && present.contains(&LOCAL_RULE) {
                self.ip(family, &["rule", "del", "priority", &local])?;
            }
            for (lane, priority, table) in LANES {
                let (number, table) = (priority.to_string(), table.to_string());
                let Some(link) = found.usable(lane) else {
                    if present.contains(&priority) {
                        self.ip(family, &["rule", "del", "priority", &number])?;
                    }
                    let _ = self.ip(family, &["route", "flush", "table", &table]);
                    continue;
                };
                let gateway = if family == "-4" { Some(link.gateway) } else { link.gateway6 };
                match gateway.map(|g| g.to_string()) {
                    Some(gateway) => self.ip(
                        family,
                        &["route", "replace", "default", "via", &gateway, "dev", &link.name, "table", &table],
                    )?,
                    None => {
                        self.ip(family, &["route", "replace", "unreachable", "default", "table", &table])?
                    }
                };
                if !present.contains(&priority) {
                    let mark = format!("{:#010x}/{LINK_MASK:#010x}", MARK | lane as u32);
                    self.ip(
                        family,
                        &["rule", "add", "priority", &number, "fwmark", &mark, "lookup", &table],
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::find_program;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn finds_program_in_directory_order_and_rejects_invalid_or_missing() {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("sl-find-prog-{}-{n}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();

        fs::write(second.join("nft"), b"").unwrap();
        assert_eq!(find_program("nft", &[&first, &second]).unwrap(), second.join("nft"));

        fs::write(first.join("nft"), b"").unwrap();
        assert_eq!(find_program("nft", &[&first, &second]).unwrap(), first.join("nft"));

        let err = find_program("missing-tool", &[&first, &second]).unwrap_err();
        assert!(err.contains("system paths"), "{err}");
        assert!(find_program("", &[&first, &second]).is_err());
        assert!(find_program("/usr/bin/nft", &[&first, &second]).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
