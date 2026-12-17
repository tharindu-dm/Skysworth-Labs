//! Finding the desktop's apps: systemd gives each one a control group named after it.
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Deepest nesting of slices below the user's service manager that is searched.
const DEPTH: usize = 5;

/// The app a control group belongs to, from systemd's naming scheme for desktop apps:
/// `app[-launcher]-ID[@random].service`, `app[-launcher]-ID-random.scope`,
/// and Snap scopes (`snap.<pkg>.<app>-<uuid>.scope` / `snap.<pkg>.<app>.<uuid>.scope`).
pub fn app_id(group: &str) -> Option<String> {
    if let Some(snap) = group.strip_prefix("snap.").and_then(|s| s.strip_suffix(".scope")) {
        let mut parts = snap.splitn(2, '.');
        let pkg = parts.next()?.trim();
        let rest = parts.next().unwrap_or("");
        let app = strip_snap_suffix(rest);
        let app = app.split('.').next().unwrap_or(app);
        let id = if app.is_empty() || app == pkg { pkg.to_string() } else { format!("{pkg}_{app}") };
        return (!id.is_empty()).then_some(id);
    }

    let id = if let Some(name) = group.strip_suffix(".service") {
        let name = name.strip_prefix("app-")?;
        name.split_once('@').map_or(name, |(id, _)| id)
    } else {
        let name = group.strip_suffix(".scope")?.strip_prefix("app-")?;
        match name.rsplit_once('-') {
            Some((id, random)) if !random.is_empty() && random.bytes().all(|b| b.is_ascii_digit()) => id,
            _ => name,
        }
    };
    // Dashes inside an id are escaped, so a plain one ends the launcher's name.
    let id = id.rsplit_once('-').map_or(id, |(_, id)| id);
    let id = unescape(id)?;
    (!id.is_empty()).then_some(id)
}

/// Strips a trailing Snap scope instance/UUID suffix (digits, hex-with-digits, or UUID).
fn strip_snap_suffix(name: &str) -> &str {
    // Strip a trailing UUID (`8-4-4-4-12` hex) separated by `-` or `.`.
    if name.len() > 37 {
        let (prefix, tail) = name.split_at(name.len() - 36);
        if (prefix.ends_with('-') || prefix.ends_with('.')) && is_uuid(tail) {
            return &prefix[..prefix.len() - 1];
        }
    }
    match name.rsplit_once('-') {
        Some((id, random))
            if !random.is_empty()
                && (random.bytes().all(|b| b.is_ascii_digit())
                    || (random.len() >= 4
                        && random.bytes().all(|b| b.is_ascii_hexdigit())
                        && random.bytes().any(|b| b.is_ascii_digit()))) =>
        {
            id
        }
        _ => match name.rsplit_once('.') {
            Some((id, random))
                if random.len() >= 4
                    && random.bytes().all(|b| b.is_ascii_hexdigit())
                    && random.bytes().any(|b| b.is_ascii_digit()) =>
            {
                id
            }
            _ => name,
        },
    }
}

fn is_uuid(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        let hyphen = matches!(i, 8 | 13 | 18 | 23);
        if hyphen && b != b'-' {
            return false;
        }
        if !hyphen && !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Undoes systemd's `\xNN` escapes.
fn unescape(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        match tail {
            [b'x', high, low, after @ ..] if first == b'\\' => {
                let hex = [*high, *low];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
                rest = after;
            }
            _ => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8(bytes).ok().filter(|s| !s.chars().any(char::is_control))
}

/// Only these may appear in a group name that goes into a firewall rule. Any process
/// of the user can create a group, so anything else is left out.
fn safe(name: &str) -> bool {
    name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._@:-\\".contains(&b))
}

/// Every running app of the user, with its groups as paths below the cgroup root.
pub fn scan(cgroups: &Path, uid: u32) -> BTreeMap<String, Vec<String>> {
    let mut found = BTreeMap::new();
    let base = format!("user.slice/user-{uid}.slice/user@{uid}.service");
    walk(cgroups, &base, DEPTH, &mut found);
    for paths in found.values_mut() {
        paths.sort();
    }
    found
}

fn walk(cgroups: &Path, path: &str, depth: usize, found: &mut BTreeMap<String, Vec<String>>) {
    let Ok(entries) = fs::read_dir(cgroups.join(path)) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !safe(&name) {
            continue;
        }
        let child = format!("{path}/{name}");
        match app_id(&name) {
            // Groups inside an app's group are matched through it.
            Some(id) => found.entry(id).or_default().push(child),
            None if depth > 0 => walk(cgroups, &child, depth - 1, found),
            None => {}
        }
    }
}
