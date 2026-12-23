//! Room for snapshots: whether the next one fits, and which old ones can go.
use super::{statvfs_usage, try_clone, SnapshotManifest, Taken};
use skysworthlabs_common::BackupJob;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(super) const MANIFEST: &str = "manifest.json";

/// Refuses a snapshot of `src` that does not fit on the drive `snap_dir` is on.
pub(super) fn check_space(src: &Path, snap_dir: &Path) -> Result<(), String> {
    let (total, used) = statvfs_usage(&snap_dir.to_string_lossy());
    let free = total.saturating_sub(used);
    let mut drives = HashMap::new();
    measure(src, &mut drives);
    // Some file systems do not tell their size.
    if total == 0 || drives.values().map(|(bytes, _)| bytes).sum::<u64>() <= free {
        return Ok(());
    }
    // A clone takes no space, but only files on the same drive can be cloned.
    let copied = drives.values().filter(|(_, sample)| !clones(sample, snap_dir));
    let needed = copied.map(|(bytes, _)| bytes).sum();
    if needed <= free {
        return Ok(());
    }
    let (needed, free) = (readable_size(needed), readable_size(free));
    Err(format!("not enough space on the target: the backup needs {needed} and {free} are free"))
}

/// Adds up the files below `dir` for each drive they are on, with one of them as a sample. What
/// cannot be read is not copied either.
fn measure(dir: &Path, drives: &mut HashMap<u64, (u64, PathBuf)>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => measure(&entry.path(), drives),
            Ok(kind) if kind.is_file() => {
                if let Ok(meta) = File::open(entry.path()).and_then(|file| file.metadata()) {
                    drives.entry(meta.dev()).or_insert_with(|| (0, entry.path())).0 += meta.len();
                }
            }
            _ => {}
        }
    }
}

fn clones(file: &Path, into: &Path) -> bool {
    let probe = into.join("clone-test");
    let cloned = File::open(file)
        .and_then(|from| File::create_new(&probe).map(|to| try_clone(&from, &to)))
        .unwrap_or(false);
    let _ = fs::remove_file(probe);
    cloned
}

fn readable_size(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 1000.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{:.1} GB", mb / 1000.0)
    }
}

/// Removes snapshots that were cut off, by a crash or a lost drive: they have no manifest.
pub(super) fn clear_unfinished(job_dir: &Path) {
    for (path, name) in folders(job_dir) {
        let ours = name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_digit() || c == '-');
        let manifest = fs::symlink_metadata(path.join(MANIFEST));
        if ours && matches!(manifest, Err(e) if e.kind() == io::ErrorKind::NotFound) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

/// Removes all but the newest `keep` snapshots, counting `newest`, which was just made and holds
/// `taken`. One with more than twice as many files stays: the source may have lost what it holds. So
/// do the last ones with something that could not be read this time.
pub(super) fn remove_old(job: &BackupJob, keep: u32, newest: &Path, taken: &Taken) -> String {
    let Some(job_dir) = newest.parent() else { return String::new() };
    let mut old: Vec<(PathBuf, SnapshotManifest)> = folders(job_dir)
        .filter(|(path, _)| path != newest)
        .filter_map(|(path, _)| {
            let manifest = fs::read(path.join(MANIFEST)).ok()?;
            Some((path, serde_json::from_slice(&manifest).ok()?))
        })
        .filter(|(_, m): &(_, SnapshotManifest)| m.job_id == job.id && m.source == job.source)
        .collect();
    old.sort_by_key(|(_, m)| std::cmp::Reverse(m.created_epoch));

    let last: Vec<usize> = taken.unread.iter().flat_map(|rel| last_with(rel, &old)).collect();
    let (mut removed, mut held) = (0, 0);
    for (n, (path, manifest)) in old.iter().enumerate().skip(keep.saturating_sub(1) as usize) {
        if manifest.file_count > taken.files.saturating_mul(2) || last.contains(&n) {
            held += 1;
        // Without its manifest a half-removed one is not listed, and is cleared next time.
        } else if fs::remove_file(path.join(MANIFEST)).is_ok() && fs::remove_dir_all(path).is_ok() {
            removed += 1;
        }
    }
    let mut note = String::new();
    if removed > 0 {
        note += &format!("; {removed} old snapshot{} removed", if removed == 1 { "" } else { "s" });
    }
    if held > 0 {
        note += &format!("; kept {held} older with files that are missing now");
    }
    note
}

/// Which of the `old` snapshots, newest first, hold `rel`: back to one that holds all of it, because
/// newer ones with only a part may have files that came later.
fn last_with(rel: &Path, old: &[(PathBuf, SnapshotManifest)]) -> Vec<usize> {
    let mut found = Vec::new();
    for (n, (path, manifest)) in old.iter().enumerate() {
        if path.join("files").join(rel).exists() {
            found.push(n);
            if !manifest.left_out.iter().any(|left| Path::new(left).starts_with(rel)) {
                break;
            }
        }
    }
    found
}

/// The real folders in `dir`, leaving out links, and their names.
fn folders(dir: &Path) -> impl Iterator<Item = (PathBuf, String)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| (entry.path(), entry.file_name().to_string_lossy().into_owned()))
}
