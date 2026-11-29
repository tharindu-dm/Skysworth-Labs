//! The nftables table of the network booster, as text.
use std::fmt::Write;

pub const TABLE: &str = "strikelabs";
/// Top byte of every connection mark set here; the next bits hold the app, the last four the link.
pub const MARK: u32 = 0x5300_0000;
pub const LINK_MASK: u32 = 0xff00_000f;
const APP_MASK: u32 = 0xff00_fff0;
/// Highest app number the mark has room for.
pub const MAX_APPS: u16 = 0x0fff;

/// Destinations that never leave by a chosen link.
const LOCAL4: &str =
    "127.0.0.0/8, 224.0.0.0/4, 255.255.255.255, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16";
const LOCAL6: &str = "::1, ff00::/8, fc00::/7, fe80::/10";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Ethernet = 1,
    Wifi = 2,
}

/// One app's groups and what is to happen to its traffic.
pub struct Group {
    pub index: u16,
    pub paths: Vec<String>,
    pub lane: Option<Lane>,
    pub blocked: bool,
}

/// The interfaces that link choices can use now.
#[derive(Default)]
pub struct Links {
    pub ethernet: Option<String>,
    pub wifi: Option<String>,
}

/// A whole replacement of the table, so loading it is one step.
pub fn render(groups: &[Group], links: &Links) -> String {
    let live: Vec<(u32, &str)> = [(Lane::Ethernet, &links.ethernet), (Lane::Wifi, &links.wifi)]
        .into_iter()
        .filter_map(|(lane, name)| name.as_deref().map(|name| (MARK | lane as u32, name)))
        .collect();
    let (mut counters, mut apps, mut sent, mut received) = Default::default();
    for group in groups {
        let (up, down) = (format!("up_{}", group.index), format!("down_{}", group.index));
        let mark = MARK | u32::from(group.index) << 4;
        line(&mut counters, &format!("counter {up} {{ }}"));
        line(&mut counters, &format!("counter {down} {{ }}"));
        for path in &group.paths {
            let level = path.split('/').count();
            let from = format!("socket cgroupv2 level {level} \"{path}\"");
            if let Some(lane) = group.lane {
                let linked = mark | lane as u32;
                for (family, local) in [("ip", LOCAL4), ("ip6", LOCAL6)] {
                    line(&mut apps, &format!("{family} daddr != {{ {local} }} {from} ct mark set {linked:#010x} meta mark set ct mark return"));
                }
            }
            line(&mut apps, &format!("{from} ct mark set {mark:#010x} return"));
            let verdict = if group.blocked { "reject".to_string() } else { format!("counter name \"{up}\"") };
            line(&mut sent, &format!("{from} {verdict}"));
        }
        line(&mut received, &format!("ct mark & {APP_MASK:#010x} == {mark:#010x} counter name \"{down}\""));
    }
    let mut restore = String::new();
    let mut nat = String::new();
    for (mark, name) in live {
        let ours = format!("& {LINK_MASK:#010x} == {mark:#010x}");
        line(&mut restore, &format!("ct mark {ours} meta mark set ct mark"));
        line(&mut nat, &format!("meta mark {ours} oifname \"{name}\" masquerade"));
    }
    format!(
        "table inet {TABLE}
delete table inet {TABLE}
table inet {TABLE} {{
{counters}	chain apps {{
{apps}	}}
	chain output {{
		type route hook output priority -150; policy accept;
		oifname \"lo\" return
		ct state new ct mark 0x0 jump apps
{restore}	}}
	chain prerouting {{
		type filter hook prerouting priority mangle; policy accept;
{restore}	}}
	chain sent {{
		type filter hook output priority 0; policy accept;
		oifname \"lo\" return
{sent}	}}
	chain received {{
		type filter hook input priority 0; policy accept;
		iifname \"lo\" return
{received}	}}
	chain nat {{
		type nat hook postrouting priority srcnat; policy accept;
{nat}	}}
}}
"
    )
}

fn line(to: &mut String, text: &str) {
    // Writing to a string cannot fail.
    let _ = writeln!(to, "\t\t{text}");
}
