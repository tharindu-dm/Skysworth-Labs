//! Prints a ruleset for the apps running now, with every kind of rule, for the load test.
//! Usage: ruleset <cgroup root> <uid>
use skysworthlabs_rootd::apps::scan;
use skysworthlabs_rootd::ruleset::{render, Group, Lane, Links};

fn main() {
    let mut args = std::env::args().skip(1);
    let root = args.next().expect("cgroup root");
    let uid = args.next().and_then(|u| u.parse().ok()).expect("uid");
    let groups: Vec<Group> = scan(root.as_ref(), uid)
        .into_values()
        .zip(1..)
        .map(|(paths, index)| Group {
            index,
            paths,
            lane: [None, Some(Lane::Ethernet), Some(Lane::Wifi)][usize::from(index % 3)],
            blocked: index % 4 == 0,
        })
        .collect();
    let links = Links { ethernet: Some("eno1".into()), wifi: Some("wlan0".into()) };
    print!("{}", render(&groups, &links));
}
