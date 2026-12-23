//! Device-agnostic external/internal drive management, folder mirroring, and scheduled backups.
mod mirror;
mod retention;

use crate::dbus::{read_udisks_health, udisks_eject, udisks_mount};
use serde::{Deserialize, Serialize};
use skysworthlabs_common::{
    Backoff, BackupJob, BackupSchedule, BackupSnapshot, MirrorJob, MirrorReview, StorageDrive,
    StoragePartition, StorageView,
};
use std::collections::HashMap;
use std::ffi::{CString, OsStr};
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA: u32 = 1;
/// Seconds until a job that failed once is tried again, and the longest it ever waits.
const RETRY_FIRST: u64 = 10 * 60;
const RETRY_MAX: u64 = 6 * 60 * 60;
const SNAPSHOT_ROOT: &str = "SkysworthLabs-Backups";
/// Snapshots made under the project's earlier name: still listed, restored and never pruned.
const EARLIER_SNAPSHOT_ROOT: &str = "StrikeLabs-Backups";

#[derive(Debug, Default, Serialize, Deserialize)]
struct SavedConfig {
    schema: u32,
    #[serde(default)]
    mirrors: Vec<MirrorJob>,
    #[serde(default)]
    backups: Vec<BackupJob>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SnapshotManifest {
    job_id: String,
    job_name: String,
    source: String,
    created_epoch: u64,
    file_count: u64,
    total_bytes: u64,
    /// Files and folders that could not be read, relative to the source.
    #[serde(default)]
    left_out: Vec<String>,
}

#[derive(Debug, Clone)]
struct MountEntry {
    dev: String,
    mount_point: String,
    fs_type: String,
}

pub struct StorageManager {
    sys: PathBuf,
    proc: PathBuf,
    config_file: PathBuf,
    mirrors: Vec<MirrorJob>,
    backups: Vec<BackupJob>,
}

impl StorageManager {
    pub fn new(sys: PathBuf, proc: PathBuf, config_file: PathBuf) -> Self {
        let saved = load_config(&config_file);
        Self { sys, proc, config_file, mirrors: saved.mirrors, backups: saved.backups }
    }

    pub fn read(&self) -> StorageView {
        let drives = self.discover_drives();
        let backups = self
            .backups
            .iter()
            .map(|b| {
                let mut job = b.clone();
                job.snapshots = scan_snapshots(Path::new(&job.target), &job.id);
                job
            })
            .collect();
        StorageView { drives, mirrors: self.mirrors.clone(), backups }
    }

    pub fn mount_partition(&self, dev_path: &str) -> Result<StorageView, String> {
        if !is_valid_block_path(dev_path) {
            return Err("invalid block device path".into());
        }
        udisks_mount(dev_path)?;
        Ok(self.read())
    }

    pub fn eject_drive(&self, name: &str) -> Result<StorageView, String> {
        if !is_valid_block_name(name) {
            return Err("invalid drive name".into());
        }
        let drives = self.discover_drives();
        let drive =
            drives.iter().find(|d| d.name == name).ok_or_else(|| format!("drive {name} not found"))?;
        let mounted: Vec<String> =
            drive.partitions.iter().filter(|p| p.mount_point.is_some()).map(|p| p.dev_path.clone()).collect();
        udisks_eject(&drive.name, &mounted, drive.external)?;
        Ok(self.read())
    }

    pub fn add_mirror(
        &mut self,
        name: String,
        source: String,
        target: String,
        delete_extra: bool,
        auto_sync: bool,
        interval_mins: u32,
    ) -> Result<StorageView, String> {
        let src = expand_home(source.trim());
        let dst = expand_home(target.trim());
        if !src.is_dir() {
            return Err(format!("source folder does not exist: {}", src.display()));
        }
        check_separate(&src, &dst)?;
        if delete_extra {
            check_prunable(&dst)?;
        }
        let id = next_id("mirror", &self.mirrors.iter().map(|m| m.id.as_str()).collect::<Vec<_>>());
        let label = if name.trim().is_empty() {
            src.file_name().and_then(|s| s.to_str()).unwrap_or("Mirror").to_string()
        } else {
            name.trim().to_string()
        };
        self.mirrors.push(MirrorJob {
            id,
            name: label,
            source: src.to_string_lossy().into_owned(),
            target: dst.to_string_lossy().into_owned(),
            delete_extra,
            auto_sync,
            interval_mins: interval_mins.max(1),
            last_run_epoch: None,
            last_status: "Ready".into(),
            files_copied: 0,
            files_deleted: 0,
            review: None,
            backoff: Backoff::default(),
        });
        self.save()?;
        Ok(self.read())
    }

    pub fn remove_mirror(&mut self, id: &str) -> Result<StorageView, String> {
        self.mirrors.retain(|m| m.id != id);
        self.save()?;
        Ok(self.read())
    }

    /// Runs one mirror now. `accept` is the review the person agreed to, if the job was waiting for that.
    pub fn run_mirror(&mut self, id: &str, accept: Option<&MirrorReview>) -> Result<StorageView, String> {
        let mounts = self.read_mounts();
        let job = self.mirrors.iter_mut().find(|m| m.id == id).ok_or("mirror job not found")?;
        check_drives(&job.source, &job.target, &mounts)?;
        let ran = mirror::run(job, accept, &mounts);
        let outcome = record_mirror(job, ran);
        let saved = self.save();
        outcome.and(saved)?;
        Ok(self.read())
    }

    pub fn add_backup(
        &mut self,
        name: String,
        source: String,
        target: String,
        schedule: BackupSchedule,
        keep: Option<u32>,
    ) -> Result<StorageView, String> {
        if keep == Some(0) {
            return Err("at least one snapshot must be kept".into());
        }
        let src = expand_home(source.trim());
        let dst = expand_home(target.trim());
        if !src.is_dir() {
            return Err(format!("source folder does not exist: {}", src.display()));
        }
        check_separate(&src, &dst)?;
        let id = next_id("backup", &self.backups.iter().map(|b| b.id.as_str()).collect::<Vec<_>>());
        let label = if name.trim().is_empty() {
            src.file_name().and_then(|s| s.to_str()).unwrap_or("Backup").to_string()
        } else {
            name.trim().to_string()
        };
        self.backups.push(BackupJob {
            id,
            name: label,
            source: src.to_string_lossy().into_owned(),
            target: dst.to_string_lossy().into_owned(),
            schedule,
            keep,
            last_run_epoch: None,
            last_status: "Ready".into(),
            backoff: Backoff::default(),
            snapshots: Vec::new(),
        });
        self.save()?;
        Ok(self.read())
    }

    pub fn remove_backup(&mut self, id: &str) -> Result<StorageView, String> {
        self.backups.retain(|b| b.id != id);
        self.save()?;
        Ok(self.read())
    }

    pub fn run_backup(&mut self, id: &str) -> Result<StorageView, String> {
        let mounts = self.read_mounts();
        let job = self.backups.iter_mut().find(|b| b.id == id).ok_or("backup job not found")?;
        check_drives(&job.source, &job.target, &mounts)?;
        let ran = execute_backup(job, &mounts);
        let outcome = record_backup(job, ran);
        let saved = self.save();
        outcome.and(saved)?;
        Ok(self.read())
    }

    /// Restores into `destination`. Without one, into a new folder near the source, or into the
    /// source itself with `overwrite`. Files that get replaced are kept in a folder of their own.
    pub fn restore_backup(
        &mut self,
        job_id: &str,
        snapshot_id: &str,
        destination: Option<&str>,
        overwrite: bool,
    ) -> Result<StorageView, String> {
        let idx = self.backups.iter().position(|b| b.id == job_id).ok_or("backup job not found")?;
        let job = &self.backups[idx];
        if !is_plain_name(snapshot_id) {
            return Err("invalid snapshot id".into());
        }
        let target = Path::new(&job.target);
        let in_root = |root: &str| target.join(root).join(&job.id).join(snapshot_id);
        let mut snap_dir = in_root(SNAPSHOT_ROOT);
        if !snap_dir.is_dir() {
            snap_dir = in_root(EARLIER_SNAPSHOT_ROOT);
        }
        let files_dir = snap_dir.join("files");
        if !files_dir.is_dir() {
            return Err("snapshot files directory is missing (is the drive connected?)".into());
        }
        if !snap_dir.join(retention::MANIFEST).is_file() {
            return Err("this snapshot is incomplete, so it was not restored".into());
        }
        let named = destination.map(str::trim).filter(|s| !s.is_empty()).map(expand_home);
        let new_folder = named.is_none() && !overwrite;
        let mut dest = named.unwrap_or_else(|| PathBuf::from(&job.source));
        ensure_target_mounted(&dest, &self.read_mounts())?;
        if is_within(&resolve(&dest), &resolve(&snap_dir)) {
            return Err("a snapshot cannot be restored into itself".into());
        }
        if new_folder {
            dest = new_folder_near(&dest, &format!("restored-{snapshot_id}"))
                .map_err(|e| format!("could not create a folder to restore into: {e}"))?;
        }
        let mut restore = Restore { dest: dest.clone(), overwrite, files: 0, replaced: 0, kept: None };
        let done = fs::create_dir_all(&dest).and_then(|()| restore.tree(&files_dir, Path::new("")));
        let kept = match &restore.kept {
            Some(kept) => format!("; {} replaced files are kept in {}", restore.replaced, kept.display()),
            None => String::new(),
        };
        let (files, dest) = (restore.files, dest.display());
        let status = match &done {
            Ok(()) => format!("Restored {files} files to {dest}{kept}"),
            Err(e) => format!("restore failed after {files} files in {dest}: {e}{kept}"),
        };
        self.backups[idx].last_status.clone_from(&status);
        // The files are what matters: a status that could not be saved does not undo them.
        let _ = self.save();
        done.map_err(|_| status)?;
        Ok(self.read())
    }

    /// Runs any auto-sync mirror jobs or scheduled backups whose interval has elapsed.
    pub fn tick(&mut self) {
        let now = now_epoch();
        let mounts = self.read_mounts();
        let mut changed = false;

        for m in &mut self.mirrors {
            // A job that waits for an answer is not planned again every time.
            if !m.auto_sync || m.review.is_some() {
                continue;
            }
            let due = is_due(now, m.last_run_epoch, u64::from(m.interval_mins) * 60, m.backoff);
            if !due || check_drives(&m.source, &m.target, &mounts).is_err() {
                continue;
            }
            let before = m.clone();
            let ran = mirror::run(m, None, &mounts);
            let _ = record_mirror(m, ran);
            changed |= *m != before;
        }

        for b in &mut self.backups {
            let interval_secs = match b.schedule {
                BackupSchedule::Manual => continue,
                BackupSchedule::Hourly => 3600,
                BackupSchedule::Daily => 86_400,
                BackupSchedule::Weekly => 604_800,
            };
            let due = is_due(now, b.last_run_epoch, interval_secs, b.backoff);
            if !due || check_drives(&b.source, &b.target, &mounts).is_err() {
                continue;
            }
            let before = b.clone();
            let ran = execute_backup(b, &mounts);
            let _ = record_backup(b, ran);
            changed |= *b != before;
        }

        if changed {
            let _ = self.save();
        }
    }

    fn save(&self) -> Result<(), String> {
        if self.config_file.as_os_str().is_empty() {
            return Ok(());
        }
        save_config(&self.config_file, &self.mirrors, &self.backups)
            .map_err(|e| format!("could not save storage config: {e}"))
    }

    fn read_mounts(&self) -> Vec<MountEntry> {
        fs::read_to_string(self.proc.join("mounts")).map(|t| parse_proc_mounts(&t)).unwrap_or_default()
    }

    fn discover_drives(&self) -> Vec<StorageDrive> {
        let Ok(entries) = fs::read_dir(self.sys.join("block")) else {
            return Vec::new();
        };
        let mounts = self.read_mounts();
        let mount_by_dev: HashMap<String, &MountEntry> = mounts.iter().map(|m| (m.dev.clone(), m)).collect();

        let mut drives = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("sd") && !name.starts_with("nvme") && !name.starts_with("mmcblk") {
                continue;
            }
            let path = entry.path();
            let sectors: u64 =
                fs::read_to_string(path.join("size")).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
            if sectors == 0 {
                continue;
            }
            let size_gb = (sectors * 512) / 1_000_000_000;
            let model = read_trimmed(&path.join("device/model")).unwrap_or_else(|| name.clone());
            let vendor = read_trimmed(&path.join("device/vendor")).unwrap_or_default();
            let serial = read_trimmed(&path.join("device/serial"));
            let removable = read_trimmed(&path.join("removable")).as_deref() == Some("1");
            let kind = match read_trimmed(&path.join("queue/rotational")).as_deref() {
                Some("1") => "HDD".to_string(),
                _ => "SSD".to_string(),
            };
            let usb_id = find_usb_id(&path.join("device"));
            let is_usb = usb_id.is_some()
                || fs::canonicalize(path.join("device"))
                    .ok()
                    .is_some_and(|c| c.to_string_lossy().contains("/usb"));
            let transport = if name.starts_with("nvme") {
                "NVMe".to_string()
            } else if is_usb {
                "USB".to_string()
            } else if name.starts_with("mmcblk") {
                "MMC".to_string()
            } else {
                "SATA".to_string()
            };
            let external = removable || is_usb;
            let smart = read_udisks_health(&name);
            let temp_c = read_nvme_temp(&path).or(smart.temp_c);

            let mut partitions = Vec::new();
            if let Ok(children) = fs::read_dir(&path) {
                for child in children.flatten() {
                    let pname = child.file_name().to_string_lossy().into_owned();
                    if !pname.starts_with(&name) {
                        continue;
                    }
                    let cpath = child.path();
                    if !cpath.join("partition").exists() {
                        continue;
                    }
                    let dev_path = format!("/dev/{pname}");
                    let m = mount_by_dev.get(&dev_path);
                    let (total_bytes, used_bytes) =
                        m.map(|entry| statvfs_usage(&entry.mount_point)).unwrap_or_else(|| {
                            let psectors = fs::read_to_string(cpath.join("size"))
                                .ok()
                                .and_then(|s| s.trim().parse::<u64>().ok())
                                .unwrap_or(0);
                            (psectors * 512, 0)
                        });
                    partitions.push(StoragePartition {
                        name: pname,
                        dev_path,
                        mount_point: m.map(|e| e.mount_point.clone()),
                        fs_type: m.map(|e| e.fs_type.clone()),
                        total_bytes,
                        used_bytes,
                    });
                }
            }
            // Handle superfloppy (whole disk formatted without a partition table)
            let whole_dev = format!("/dev/{name}");
            if partitions.is_empty() {
                if let Some(m) = mount_by_dev.get(&whole_dev) {
                    let (total_bytes, used_bytes) = statvfs_usage(&m.mount_point);
                    partitions.push(StoragePartition {
                        name: name.clone(),
                        dev_path: whole_dev.clone(),
                        mount_point: Some(m.mount_point.clone()),
                        fs_type: Some(m.fs_type.clone()),
                        total_bytes,
                        used_bytes,
                    });
                }
            }
            partitions.sort_by(|a, b| a.name.cmp(&b.name));

            drives.push(StorageDrive {
                name,
                dev_path: whole_dev,
                model,
                vendor,
                serial,
                kind,
                transport,
                external,
                usb_id,
                size_gb,
                temp_c,
                health: smart.health,
                power_cycles: smart.power_cycles,
                power_on_hours: smart.power_on_hours,
                partitions,
            });
        }
        drives.sort_by(|a, b| b.external.cmp(&a.external).then_with(|| a.name.cmp(&b.name)));
        drives
    }
}

fn is_valid_block_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_block_path(path: &str) -> bool {
    path.strip_prefix("/dev/").is_some_and(is_valid_block_name)
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn read_nvme_temp(block_path: &Path) -> Option<u32> {
    let entry = fs::read_dir(block_path.join("device/hwmon")).ok()?.flatten().next()?;
    let raw: u32 = fs::read_to_string(entry.path().join("temp1_input")).ok()?.trim().parse().ok()?;
    Some(raw / 1000)
}

fn find_usb_id(device_link: &Path) -> Option<String> {
    let mut cur = fs::canonicalize(device_link).ok()?;
    for _ in 0..8 {
        let vid = read_trimmed(&cur.join("idVendor"));
        let pid = read_trimmed(&cur.join("idProduct"));
        if let (Some(v), Some(p)) = (vid, pid) {
            return Some(format!("{}:{}", v.to_ascii_lowercase(), p.to_ascii_lowercase()));
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn statvfs_usage(mount_point: &str) -> (u64, u64) {
    let Ok(cpath) = CString::new(mount_point.as_bytes()) else {
        return (0, 0);
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc != 0 {
        return (0, 0);
    }
    let frsize = if stat.f_frsize > 0 { stat.f_frsize } else { stat.f_bsize };
    let total = stat.f_blocks.saturating_mul(frsize);
    let avail = stat.f_bavail.saturating_mul(frsize);
    (total, total.saturating_sub(avail))
}

/// The mounted drives, and what else is mounted inside the folders where drives usually are.
fn parse_proc_mounts(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let dev = parts.next()?.to_string();
            let mount_point = decode_mount_escapes(parts.next()?);
            let fs_type = parts.next()?.to_string();
            // `autofs` only waits for something to be mounted, and `tmpfs` is memory.
            let shared = ["/run/media", "/media", "/mnt"]
                .iter()
                .any(|dir| mount_point != *dir && Path::new(&mount_point).starts_with(dir))
                && !matches!(fs_type.as_str(), "autofs" | "tmpfs");
            (dev.starts_with("/dev/") || shared).then_some(MountEntry { dev, mount_point, fs_type })
        })
        .collect()
}

fn decode_mount_escapes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4]) {
                if let Ok(val) = u8::from_str_radix(oct, 8) {
                    out.push(val);
                    i += 4;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Guards against writing into an unmounted `/run/media/...`, `/media/...`, or `/mnt/...` path on the root disk.
fn ensure_target_mounted(target: &Path, mounts: &[MountEntry]) -> Result<(), String> {
    let s = target.to_string_lossy();
    let is_removable_prefix =
        s.starts_with("/run/media/") || s.starts_with("/media/") || s.starts_with("/mnt/");
    if !is_removable_prefix {
        return Ok(());
    }
    let mounted = mounts.iter().any(|m| {
        let mp = Path::new(&m.mount_point);
        m.dev.starts_with("/dev/") && mp != Path::new("/") && target.starts_with(mp)
    });
    if mounted {
        Ok(())
    } else {
        Err("target drive is not mounted".into())
    }
}

/// The same for a folder that is only read. That can also be one on the network.
fn ensure_source_mounted(source: &Path, mounts: &[MountEntry]) -> Result<(), String> {
    let shared = |m: &MountEntry| !m.dev.starts_with("/dev/") && source.starts_with(&m.mount_point);
    if mounts.iter().any(shared) {
        return Ok(());
    }
    ensure_target_mounted(source, mounts).map_err(|_| "source drive is not mounted".into())
}

/// Refuses a job while a drive it needs is not plugged in. That is no failure of the job, and the
/// folder left in the source's place would look like a source that lost its files.
fn check_drives(source: &str, target: &str, mounts: &[MountEntry]) -> Result<(), String> {
    ensure_source_mounted(Path::new(source), mounts)?;
    ensure_target_mounted(Path::new(target), mounts)
}

/// The path with symlinks and `..` resolved, as far as it exists.
fn resolve(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            out.pop();
        } else {
            out.push(part);
        }
        if let Ok(real) = fs::canonicalize(&out) {
            out = real;
        }
    }
    out
}

/// Whether `inner` is `outer` or lies below it. Folders are also compared by identity, which
/// catches bind mounts and drives that ignore letter case.
fn is_within(inner: &Path, outer: &Path) -> bool {
    if inner.starts_with(outer) {
        return true;
    }
    let identity = |p: &Path| fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    identity(outer).is_some_and(|id| inner.ancestors().any(|p| identity(p) == Some(id)))
}

fn check_separate(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_absolute() || !dst.is_absolute() {
        return Err("source and target must be full paths".into());
    }
    let (src, dst) = (resolve(src), resolve(dst));
    if is_within(&src, &dst) || is_within(&dst, &src) {
        return Err("source and target must be separate folders, neither inside the other".into());
    }
    Ok(())
}

/// Refuses to remove extra files from a folder as wide as the home folder or the whole system.
fn check_prunable(dst: &Path) -> Result<(), String> {
    let dst = resolve(dst);
    let home = std::env::var_os("HOME").map(|h| resolve(Path::new(&h)));
    if dst.parent().is_none() || home.is_some_and(|h| is_within(&h, &dst)) {
        return Err("removing extra files is not allowed in the home or system root folder".into());
    }
    Ok(())
}

fn expand_home(raw: &str) -> PathBuf {
    if raw == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether an automatic run should start. Times that lie ahead come from a clock that was wrong.
fn is_due(now: u64, last_run: Option<u64>, interval_secs: u64, wait: Backoff) -> bool {
    if wait.failures > 0 {
        return now >= wait.until_epoch || wait.until_epoch - now > RETRY_MAX;
    }
    last_run.is_none_or(|last| last > now || now - last >= interval_secs)
}

/// Doubles the wait with every failure in a row.
fn after_failure(wait: Backoff, now: u64) -> Backoff {
    let delay = RETRY_FIRST.saturating_mul(1 << wait.failures.min(10)).min(RETRY_MAX);
    Backoff { failures: wait.failures.saturating_add(1), until_epoch: now + delay }
}

fn next_id(prefix: &str, existing: &[&str]) -> String {
    let base = now_epoch();
    for offset in 0..1000u64 {
        let candidate = format!("{prefix}-{}", base + offset);
        if !existing.contains(&candidate.as_str()) {
            return candidate;
        }
    }
    format!("{prefix}-{base}")
}

/// Notes on the job how its run went.
fn record_mirror(job: &mut MirrorJob, ran: Result<mirror::Run, String>) -> Result<(), String> {
    match ran {
        Ok(mirror::Run::Done { copied, deleted, unread }) => {
            job.last_run_epoch = Some(now_epoch());
            job.files_copied = copied;
            job.files_deleted = deleted;
            job.last_status = format!("Synced ({copied} copied, {deleted} removed){}", unread_note(&unread));
            job.review = None;
            job.backoff = Backoff::default();
            Ok(())
        }
        Ok(mirror::Run::Review(review)) => {
            job.last_status = format!(
                "Waiting for you: syncing would remove {} and replace {} files that are in the target now",
                review.remove, review.replace
            );
            job.review = Some(review);
            job.backoff = Backoff::default();
            Ok(())
        }
        Err(e) => {
            job.last_status.clone_from(&e);
            job.backoff = after_failure(job.backoff, now_epoch());
            Err(e)
        }
    }
}

/// Notes on the job how its run went.
fn record_backup(job: &mut BackupJob, ran: Result<Taken, String>) -> Result<(), String> {
    match ran {
        Ok(taken) => {
            job.last_run_epoch = Some(taken.epoch);
            job.last_status =
                format!("Backed up {} files{}{}", taken.files, unread_note(&taken.unread), taken.old);
            job.backoff = Backoff::default();
            Ok(())
        }
        Err(e) => {
            job.last_status.clone_from(&e);
            job.backoff = after_failure(job.backoff, now_epoch());
            Err(e)
        }
    }
}

/// Says which files a run had to leave out, naming the first few.
fn unread_note(unread: &[PathBuf]) -> String {
    if unread.is_empty() {
        return String::new();
    }
    let names: Vec<_> = unread.iter().take(3).map(|path| path.to_string_lossy()).collect();
    let more = if unread.len() > names.len() { ", …" } else { "" };
    format!("; {} could not be read: {}{more}", unread.len(), names.join(", "))
}

fn execute_backup(job: &BackupJob, mounts: &[MountEntry]) -> Result<Taken, String> {
    let src = Path::new(&job.source);
    let target_root = Path::new(&job.target);
    check_drives(&job.source, &job.target, mounts)?;
    if !src.is_dir() {
        return Err(format!("source folder is missing: {}", src.display()));
    }
    check_separate(src, target_root)?;

    let created_epoch = now_epoch();
    let job_dir = target_root.join(SNAPSHOT_ROOT).join(&job.id);
    let earlier = target_root.join(EARLIER_SNAPSHOT_ROOT).join(&job.id);
    refuse_link(&target_root.join(SNAPSHOT_ROOT))
        .and_then(|()| refuse_link(&job_dir))
        .map_err(|e| e.to_string())?;
    retention::clear_unfinished(&job_dir);
    let snap_dir = new_snapshot_dir(&job_dir, &earlier, created_epoch)
        .map_err(|e| format!("could not create snapshot dir: {e}"))?;
    let mut written = retention::check_space(src, &snap_dir)
        .and_then(|()| write_snapshot(job, src, &snap_dir, created_epoch));
    if written.is_err() {
        // Only the folder made above; without a manifest it would never be listed.
        let _ = fs::remove_dir_all(&snap_dir);
    }
    if let (Ok(taken), Some(keep)) = (&mut written, job.keep) {
        taken.old = retention::remove_old(job, keep, &snap_dir, taken);
    }
    written
}

/// Makes a folder that did not exist before, named after the time. Names already taken
/// in `earlier` are skipped too, so one name never means two snapshots.
fn new_snapshot_dir(job_dir: &Path, earlier: &Path, epoch: u64) -> io::Result<PathBuf> {
    fs::create_dir_all(job_dir)?;
    let mut id = epoch.to_string();
    for n in 2.. {
        let dir = job_dir.join(&id);
        if earlier.join(&id).exists() {
            id = format!("{epoch}-{n}");
            continue;
        }
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => id = format!("{epoch}-{n}"),
            Err(e) => return Err(e),
        }
    }
    unreachable!("the range of suffixes does not end")
}

fn write_snapshot(job: &BackupJob, src: &Path, snap_dir: &Path, epoch: u64) -> Result<Taken, String> {
    let mut taken = Taken { epoch, files: 0, bytes: 0, unread: Vec::new(), old: String::new() };
    taken.tree(src, &snap_dir.join("files"), Path::new("")).map_err(|e| format!("backup failed: {e}"))?;
    if !src.is_dir() {
        return Err("the source folder went away during the backup".into());
    }
    if taken.unread.len() as u64 > taken.files {
        return Err(format!("most of the source could not be read{}", unread_note(&taken.unread)));
    }
    if taken.files == 0 {
        return Err("the source folder is empty, so no snapshot was made".into());
    }

    let manifest = SnapshotManifest {
        job_id: job.id.clone(),
        job_name: job.name.clone(),
        source: job.source.clone(),
        created_epoch: epoch,
        file_count: taken.files,
        total_bytes: taken.bytes,
        left_out: taken.unread.iter().map(|path| path.to_string_lossy().into_owned()).collect(),
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("manifest encode error: {e}"))?;
    write_whole(&snap_dir.join("manifest.json"), &manifest_bytes)
        .map_err(|e| format!("could not write snapshot manifest: {e}"))?;
    Ok(taken)
}

/// What one snapshot holds.
struct Taken {
    epoch: u64,
    files: u64,
    bytes: u64,
    /// Files and folders left out, relative to the source.
    unread: Vec<PathBuf>,
    /// What became of the older snapshots.
    old: String,
}

impl Taken {
    /// Copies the folder `rel` of `src`.
    fn tree(&mut self, src: &Path, dst: &Path, rel: &Path) -> io::Result<()> {
        let entries = match fs::read_dir(src.join(rel)) {
            Ok(entries) => entries,
            Err(e) if rel.as_os_str().is_empty() => return Err(e),
            Err(_) => {
                self.unread.push(rel.into());
                return Ok(());
            }
        };
        copy_folder(&src.join(rel), &dst.join(rel))?;
        for entry in entries {
            let Ok((entry, kind)) = entry.and_then(|e| e.file_type().map(|kind| (e, kind))) else {
                self.unread.push(rel.into());
                break;
            };
            let rel = rel.join(entry.file_name());
            if kind.is_dir() {
                self.tree(src, dst, &rel)?;
            } else if kind.is_file() {
                match copy_readable(&entry.path(), &dst.join(&rel))? {
                    Copied::Bytes(bytes) => {
                        self.files += 1;
                        self.bytes += bytes;
                    }
                    Copied::Gone => {}
                    Copied::Unreadable => self.unread.push(rel),
                }
            }
        }
        Ok(())
    }
}

/// One restore in progress.
struct Restore {
    dest: PathBuf,
    overwrite: bool,
    files: u64,
    replaced: u64,
    /// Where replaced files go; made for the first one.
    kept: Option<PathBuf>,
}

impl Restore {
    /// Restores `src`, the snapshot's copy of the folder `rel`.
    fn tree(&mut self, src: &Path, rel: &Path) -> io::Result<()> {
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let ftype = entry.file_type()?;
            let rel = rel.join(entry.file_name());
            if ftype.is_dir() {
                copy_folder(&entry.path(), &self.dest.join(&rel))?;
                self.tree(&entry.path(), &rel)?;
            } else if ftype.is_file() {
                self.file(&entry.path(), &rel)?;
            }
        }
        Ok(())
    }

    fn file(&mut self, src: &Path, rel: &Path) -> io::Result<()> {
        let target = self.dest.join(rel);
        // Not followed: a link there is replaced itself, not the file it points to.
        if let Ok(there) = fs::symlink_metadata(&target) {
            if !self.overwrite || (there.is_file() && same_content(src, &target)?) {
                return Ok(());
            }
            self.keep(&target, rel)?;
        }
        copy_file_atomic(src, &target)?;
        self.files += 1;
        Ok(())
    }

    fn keep(&mut self, target: &Path, rel: &Path) -> io::Result<()> {
        let kept = match self.kept.take() {
            Some(kept) => kept,
            None => new_folder_near(&self.dest, &format!("replaced-{}", now_epoch()))?,
        };
        let copy = self.kept.insert(kept).join(rel);
        if let Some(parent) = copy.parent() {
            fs::create_dir_all(parent)?;
        }
        // A second name for the same file costs nothing. File systems without them get a copy, and so
        // does a file that has other names already, because it can still be changed through those.
        let there = fs::symlink_metadata(target)?;
        let linked = (there.nlink() == 1 || there.is_symlink()) && fs::hard_link(target, &copy).is_ok();
        if !linked {
            copy_file_atomic(target, &copy)?;
        }
        self.replaced += 1;
        Ok(())
    }
}

fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (a, b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (BufReader::with_capacity(1 << 16, a), BufReader::with_capacity(1 << 16, b));
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let n = left.len().min(right.len());
        if left[..n] != right[..n] {
            return Ok(false);
        }
        if n == 0 {
            return Ok(left.len() == right.len());
        }
        a.consume(n);
        b.consume(n);
    }
}

/// Makes a new, private folder for a restore: `<name>-<suffix>` beside `path`. It goes inside `path`
/// if beside it is another drive or a folder this user may not write to, such as `/home`.
fn new_folder_near(path: &Path, suffix: &str) -> io::Result<PathBuf> {
    if let (Some(parent), Some(name), true) = (path.parent(), path.file_name(), has_place_beside(path)) {
        fs::create_dir_all(parent)?;
        let mut name = name.to_owned();
        name.push(format!("-{suffix}"));
        match new_folder(parent, &name) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && path.is_dir() => {}
            made => return made,
        }
    }
    new_folder(path, suffix.as_ref())
}

/// Whether `name` is one that `new_folder_near` gives to a folder for a restore.
fn is_from_restore(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    ["restored-", "replaced-"].iter().any(|kind| {
        name.rsplit_once(kind).is_some_and(|(before, time)| {
            // Seconds since 1970, and a number if that was taken. A date someone typed is shorter.
            let mut parts = time.split('-');
            let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            (before.is_empty() || before.ends_with('-'))
                && parts.next().is_some_and(|epoch| epoch.len() >= 10 && digits(epoch))
                && parts.all(digits)
        })
    })
}

/// Whether what lies beside `path` is on the same drive. A folder that is gone was no drive's root.
fn has_place_beside(path: &Path) -> bool {
    let drive = |path: &Path| fs::metadata(path).map(|m| m.dev()).ok();
    drive(path).is_none_or(|own| path.parent().and_then(drive) == Some(own))
}

/// Makes a folder in `parent` that did not exist before, with a number after its name if need be.
fn new_folder(parent: &Path, base: &OsStr) -> io::Result<PathBuf> {
    let mut name = base.to_owned();
    for n in 2.. {
        // Private: what is put in may come from a folder that others cannot enter.
        match DirBuilder::new().mode(0o700).create(parent.join(&name)) {
            Ok(()) => return Ok(parent.join(name)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                name = base.to_owned();
                name.push(format!("-{n}"));
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("the range of suffixes does not end")
}

/// Whether `name` is one file name, with no way to point at another folder.
fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(part)) if part == name) && parts.next().is_none()
}

fn scan_snapshots(target_root: &Path, job_id: &str) -> Vec<BackupSnapshot> {
    let mut snaps = Vec::new();
    let entries = [SNAPSHOT_ROOT, EARLIER_SNAPSHOT_ROOT]
        .into_iter()
        .filter_map(|root| fs::read_dir(target_root.join(root).join(job_id)).ok());
    for entry in entries.flat_map(|dir| dir.flatten()) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(bytes) = fs::read(path.join("manifest.json")) else {
            continue;
        };
        let Ok(m) = serde_json::from_slice::<SnapshotManifest>(&bytes) else {
            continue;
        };
        let id = entry.file_name().to_string_lossy().into_owned();
        snaps.push(BackupSnapshot {
            id,
            created_epoch: m.created_epoch,
            file_count: m.file_count,
            total_bytes: m.total_bytes,
            left_out: m.left_out.len() as u64,
            path: path.to_string_lossy().into_owned(),
        });
    }
    snaps.sort_by_key(|b| std::cmp::Reverse(b.created_epoch));
    snaps
}

/// Copies through a temporary file, as an instant clone where the file system can (Btrfs, XFS), and
/// keeps the modification time and permissions.
fn copy_file_atomic(src: &Path, dst: &Path) -> io::Result<u64> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut name = dst.as_os_str().to_owned();
    name.push(".skysworthlabs-tmp");
    let tmp = PathBuf::from(name);
    let copy = || -> io::Result<u64> {
        let mut from = File::open(src)?;
        let meta = from.metadata()?;
        // Left by a copy that was cut off. The new one is private until it is complete.
        let _ = fs::remove_file(&tmp);
        let mut to = File::options().write(true).create_new(true).mode(0o600).open(&tmp)?;
        let bytes = if try_clone(&from, &to) { meta.len() } else { io::copy(&mut from, &mut to)? };
        // Some file systems refuse these; the copy is still good, and stays private.
        let _ = to.set_permissions(meta.permissions());
        let _ = to.set_modified(meta.modified()?);
        to.sync_all()?;
        fs::rename(&tmp, dst)?;
        Ok(bytes)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Makes `to` share the data of `from`, where the file system can.
fn try_clone(from: &File, to: &File) -> bool {
    // Linux FICLONE ioctl (0x40049409).
    const FICLONE: libc::Ioctl = 0x4004_9409;
    unsafe { libc::ioctl(to.as_raw_fd(), FICLONE, from.as_raw_fd()) == 0 }
}

enum Copied {
    Bytes(u64),
    /// Deleted since the folder was listed.
    Gone,
    Unreadable,
}

/// Copies a file, telling trouble with this one source file from trouble with the target, which is
/// an error because it would hit every other file too.
fn copy_readable(src: &Path, dst: &Path) -> io::Result<Copied> {
    let failed = match copy_file_atomic(src, dst) {
        Ok(bytes) => return Ok(Copied::Bytes(bytes)),
        Err(e) => e,
    };
    match File::open(src) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Copied::Gone),
        Err(_) => Ok(Copied::Unreadable),
        // A bad spot on either drive gives the same error, so see if the source reads by itself.
        Ok(file)
            if failed.raw_os_error() == Some(libc::EIO) && io::copy(&mut &file, &mut io::sink()).is_err() =>
        {
            Ok(Copied::Unreadable)
        }
        Ok(_) => Err(failed),
    }
}

/// Makes the folder `dst` with the permissions of `src`, unless it is there already. It stays open
/// to its owner, or the next run could not update it.
fn copy_folder(src: &Path, dst: &Path) -> io::Result<()> {
    refuse_link(dst)?;
    if dst.is_dir() {
        return Ok(());
    }
    DirBuilder::new().mode(0o700).recursive(true).create(dst)?;
    copy_folder_mode(src, dst);
    Ok(())
}

/// As with files: some file systems refuse this, and a new folder then stays private.
fn copy_folder_mode(src: &Path, dst: &Path) {
    if let Ok(meta) = fs::metadata(src) {
        let _ = fs::set_permissions(dst, Permissions::from_mode(meta.permissions().mode() | 0o700));
    }
}

/// Below the folders the person chose, a link would lead writes to a place they did not.
fn refuse_link(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok_and(|there| there.is_symlink()) {
        let why = format!("{} is a link to another place, so nothing was written there", path.display());
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    Ok(())
}

fn load_config(path: &Path) -> SavedConfig {
    let read = fs::read_to_string(path);
    if matches!(&read, Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return SavedConfig::default();
    }
    let saved = read.ok().and_then(|text| serde_json::from_str::<SavedConfig>(&text).ok());
    if let Some(saved) = saved.filter(|s| s.schema == SCHEMA) {
        return saved;
    }
    // The next save would replace it, so move it out of the way first.
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".bad-{}", now_epoch()));
    match fs::rename(path, &name) {
        Ok(()) => eprintln!("storage jobs could not be read; the file is now {}", name.to_string_lossy()),
        Err(e) => eprintln!("storage jobs could not be read or set aside: {e}"),
    }
    SavedConfig::default()
}

fn save_config(path: &Path, mirrors: &[MirrorJob], backups: &[BackupJob]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = SavedConfig { schema: SCHEMA, mirrors: mirrors.to_vec(), backups: backups.to_vec() };
    write_whole(path, &serde_json::to_vec_pretty(&data)?)
}

/// Writes a file so that it is either the old one or the new one, never a part.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    // Made anew, so a link left under that name is not written through.
    let _ = fs::remove_file(&tmp);
    let mut file = File::create_new(&tmp)?;
    io::Write::write_all(&mut file, bytes)?;
    file.sync_all()?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sl-storage-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn decodes_mount_spaces_and_protects_unmounted_media_paths() {
        let mounts = parse_proc_mounts("/dev/sda1 /run/media/user/External\\040Drive exfat rw 0 0\n");
        assert_eq!(mounts.len(), 1);
        assert_eq!(mounts[0].mount_point, "/run/media/user/External Drive");
        assert!(ensure_target_mounted(Path::new("/run/media/user/External Drive/Mirror"), &mounts).is_ok());
        assert!(ensure_target_mounted(Path::new("/run/media/user/OtherDrive/Mirror"), &mounts).is_err());
    }

    #[test]
    fn a_folder_on_the_network_can_be_read_from() {
        let mounts = parse_proc_mounts(
            "overlay / overlay rw 0 0\ntmpfs /run tmpfs rw 0 0\ntmpfs /mnt/ram tmpfs rw 0 0\n\
             systemd-1 /mnt/auto autofs rw 0 0\nnas:/share /mnt/nas nfs4 rw 0 0\n\
             nas:/all /media nfs4 rw 0 0\n",
        );
        let job = |src: &str, dst: &str| check_drives(src, dst, &mounts);
        assert_eq!(job("/mnt/nas/docs", "/home/me/copy"), Ok(()));
        // Not there yet, or not what the folder is for.
        // `/media/usb` may be a drive that was unplugged, and then the share shows up below it.
        for src in
            ["/media/usb/docs", "/mnt/auto/docs", "/mnt/ram/docs", "/mnt/other/docs", "/run/media/me/drive"]
        {
            assert!(job(src, "/home/me/copy").is_err(), "{src}");
        }
        assert!(job("/home/me/docs", "/mnt/nas/copy").is_err(), "writing there was never tried");
    }

    #[test]
    fn mirrors_incrementally_and_prunes_when_enabled() {
        let root = tmp_dir("mirror");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "hello").unwrap();
        fs::write(src.join("sub/b.txt"), "world").unwrap();

        let mut mgr = StorageManager::new(root.join("sys"), root.join("proc"), root.join("storage.json"));
        let view = mgr
            .add_mirror(
                "Docs".into(),
                src.to_string_lossy().into(),
                dst.to_string_lossy().into(),
                true,
                false,
                15,
            )
            .unwrap();
        let id = view.mirrors[0].id.clone();

        let after_first = mgr.run_mirror(&id, None).unwrap();
        assert_eq!(after_first.mirrors[0].files_copied, 2);
        assert_eq!(fs::read_to_string(dst.join("sub/b.txt")).unwrap(), "world");

        // Second run with no changes copies 0 files.
        let after_second = mgr.run_mirror(&id, None).unwrap();
        assert_eq!(after_second.mirrors[0].files_copied, 0);

        // Remove source file and verify delete_extra prunes it on mirror.
        fs::remove_file(src.join("a.txt")).unwrap();
        let after_prune = mgr.run_mirror(&id, None).unwrap();
        assert_eq!(after_prune.mirrors[0].files_deleted, 1);
        assert!(!dst.join("a.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn creates_and_restores_backup_snapshots() {
        let root = tmp_dir("backup");
        let src = root.join("docs");
        let target = root.join("drive");
        let restore_dest = root.join("restored");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(src.join("notes.txt"), "important").unwrap();

        let mut mgr = StorageManager::new(root.join("sys"), root.join("proc"), root.join("storage.json"));
        let view = mgr
            .add_backup(
                "Notes".into(),
                src.to_string_lossy().into(),
                target.to_string_lossy().into(),
                BackupSchedule::Daily,
                None,
            )
            .unwrap();
        let job_id = view.backups[0].id.clone();
        let ran = mgr.run_backup(&job_id).unwrap();
        assert_eq!(ran.backups[0].snapshots.len(), 1);
        let snap_id = ran.backups[0].snapshots[0].id.clone();

        mgr.restore_backup(&job_id, &snap_id, Some(restore_dest.to_str().unwrap()), true).unwrap();
        assert_eq!(fs::read_to_string(restore_dest.join("notes.txt")).unwrap(), "important");
        let _ = fs::remove_dir_all(&root);
    }

    pub(super) fn manager(root: &Path) -> StorageManager {
        StorageManager::new(root.join("sys"), root.join("proc"), root.join("storage.json"))
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn add_pruning_mirror(mgr: &mut StorageManager, src: &Path, dst: &Path) -> Result<StorageView, String> {
        mgr.add_mirror("m".into(), text(src), text(dst), true, false, 15)
    }

    pub(super) fn mirror_job(src: &Path, dst: &Path) -> MirrorJob {
        MirrorJob {
            id: "mirror-1".into(),
            name: "m".into(),
            source: text(src),
            target: text(dst),
            delete_extra: true,
            auto_sync: true,
            interval_mins: 1,
            last_run_epoch: None,
            last_status: "Ready".into(),
            files_copied: 0,
            files_deleted: 0,
            review: None,
            backoff: Backoff::default(),
        }
    }

    fn age(path: &Path) -> SystemTime {
        let old = SystemTime::now() - std::time::Duration::from_secs(86_400);
        File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
        old
    }

    fn secs(time: SystemTime) -> u64 {
        time.duration_since(UNIX_EPOCH).unwrap().as_secs()
    }

    #[test]
    fn refuses_folders_that_contain_each_other() {
        let root = tmp_dir("nested");
        let outer = root.join("outer");
        let inner = outer.join("inner");
        fs::create_dir_all(&inner).unwrap();
        std::os::unix::fs::symlink(&outer, root.join("alias")).unwrap();
        let mut mgr = manager(&root);

        for (src, dst) in [
            (inner.clone(), outer.clone()),
            (outer.clone(), inner.clone()),
            (outer.clone(), outer.join("not-yet-there")),
            (outer.clone(), root.join("alias/inner")),
            (outer.clone(), root.join("elsewhere/../outer/x")),
        ] {
            assert!(add_pruning_mirror(&mut mgr, &src, &dst).is_err(), "mirror {src:?} -> {dst:?}");
            let backup = mgr.add_backup("b".into(), text(&src), text(&dst), BackupSchedule::Manual, None);
            assert!(backup.is_err(), "backup {src:?} -> {dst:?}");
        }
        // A shared name prefix is not containment.
        assert!(add_pruning_mirror(&mut mgr, &outer, &root.join("outer-copy")).is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn running_a_saved_nested_job_removes_nothing() {
        let root = tmp_dir("saved-nested");
        let dst = root.join("documents");
        let src = dst.join("work");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("plan.txt"), "plan").unwrap();
        fs::write(dst.join("keep.txt"), "keep").unwrap();

        assert!(mirror::run(&mirror_job(&src, &dst), None, &[]).is_err());
        assert!(dst.join("keep.txt").exists());
        assert!(src.join("plan.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_empty_source_does_not_wipe_the_mirror() {
        let root = tmp_dir("empty-source");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("only-copy.txt"), "data").unwrap();

        assert!(mirror::run(&mirror_job(&src, &dst), None, &[]).is_err());
        assert!(dst.join("only-copy.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_to_remove_files_from_the_root_or_home_folder() {
        let root = tmp_dir("wide-target");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        let mut mgr = manager(&root);
        // Only ever added here, never run.
        assert!(add_pruning_mirror(&mut mgr, &src, Path::new("/")).is_err());
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert!(add_pruning_mirror(&mut mgr, &src, &home).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pruning_keeps_backup_snapshots_on_the_same_drive() {
        let root = tmp_dir("keep-snapshots");
        let (src, dst) = (root.join("src"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::create_dir_all(dst.join(SNAPSHOT_ROOT).join("backup-1")).unwrap();
        fs::write(dst.join(SNAPSHOT_ROOT).join("backup-1/saved"), "saved").unwrap();

        mirror::run(&mirror_job(&src, &dst), None, &[]).unwrap();
        assert!(dst.join(SNAPSHOT_ROOT).join("backup-1/saved").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pruning_keeps_snapshots_made_under_the_earlier_name() {
        let root = tmp_dir("keep-earlier-snapshots");
        let (src, dst) = (root.join("src"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let saved = dst.join("StrikeLabs-Backups/backup-1/saved");
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::write(&saved, "saved").unwrap();

        mirror::run(&mirror_job(&src, &dst), None, &[]).unwrap();
        assert!(saved.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshots_made_under_the_earlier_name_are_listed_and_restored() {
        let root = tmp_dir("earlier-restore");
        let (src, drive, out) = (root.join("docs"), root.join("drive"), root.join("restored"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("notes.txt"), "important").unwrap();
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("Notes".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        let old = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].id.clone();
        fs::rename(drive.join("SkysworthLabs-Backups"), drive.join("StrikeLabs-Backups")).unwrap();

        // A new snapshot goes to the new folder; both stay listed.
        let after = mgr.run_backup(&job).unwrap();
        assert_eq!(after.backups[0].snapshots.len(), 2);
        mgr.restore_backup(&job, &old, Some(out.to_str().unwrap()), true).unwrap();
        assert_eq!(fs::read_to_string(out.join("notes.txt")).unwrap(), "important");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pruning_keeps_backup_snapshots_in_a_subfolder() {
        let root = tmp_dir("keep-deep-snapshots");
        let (src, dst) = (root.join("src"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let saved = dst.join("pc").join(SNAPSHOT_ROOT).join("backup-1/saved");
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::write(&saved, "saved").unwrap();
        fs::write(dst.join("pc/stale.txt"), "stale").unwrap();

        let job = mirror_job(&src, &dst);
        let Ok(mirror::Run::Review(agreed)) = mirror::run(&job, None, &[]) else { panic!("no review") };
        assert_eq!(agreed.examples, ["pc/stale.txt"]);
        mirror::run(&job, Some(&agreed), &[]).unwrap();
        assert!(saved.exists());
        assert!(!dst.join("pc/stale.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unchanged_old_file_is_copied_once() {
        let root = tmp_dir("old-file");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("photo.jpg"), "pixels").unwrap();
        let old = age(&src.join("photo.jpg"));
        let job = mirror_job(&src, &dst);

        assert_eq!(mirror::run(&job, None, &[]), Ok(mirror::done(1, 0)));
        assert_eq!(mirror::run(&job, None, &[]), Ok(mirror::done(0, 0)));
        let copied = fs::metadata(dst.join("photo.jpg")).unwrap().modified().unwrap();
        assert_eq!(secs(copied), secs(old));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_keeps_the_original_modification_time() {
        let root = tmp_dir("mtime");
        let (src, drive, restored) = (root.join("src"), root.join("drive"), root.join("restored"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("notes.txt"), "notes").unwrap();
        let old = age(&src.join("notes.txt"));
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        let snap = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].id.clone();

        mgr.restore_backup(&job, &snap, Some(&text(&restored)), true).unwrap();
        let time = fs::metadata(restored.join("notes.txt")).unwrap().modified().unwrap();
        assert_eq!(secs(time), secs(old));
        let _ = fs::remove_dir_all(&root);
    }

    /// A job with one snapshot of `docs`, which holds an edited, an untouched and a newer file since.
    fn changed_since_backup(root: &Path) -> (StorageManager, String, String) {
        let (src, drive) = (root.join("docs"), root.join("drive"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("sub/notes.txt"), "old").unwrap();
        fs::write(src.join("same.txt"), "same").unwrap();
        let mut mgr = manager(root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        let snap = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].id.clone();
        // Same length and time as before, so only the content tells them apart.
        let time = fs::metadata(src.join("sub/notes.txt")).unwrap().modified().unwrap();
        fs::write(src.join("sub/notes.txt"), "new").unwrap();
        File::options().write(true).open(src.join("sub/notes.txt")).unwrap().set_modified(time).unwrap();
        fs::write(src.join("later.txt"), "later").unwrap();
        (mgr, job, snap)
    }

    /// The folders beside `docs` whose name starts with `docs-<kind>-`.
    fn beside_docs(root: &Path, kind: &str) -> Vec<PathBuf> {
        let prefix = format!("docs-{kind}-");
        let mut found: Vec<_> = fs::read_dir(root)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
            .map(|e| e.path())
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_plain_restore_goes_to_a_new_folder_and_leaves_the_source_alone() {
        let root = tmp_dir("restore-new");
        let (mut mgr, job, snap) = changed_since_backup(&root);

        let view = mgr.restore_backup(&job, &snap, None, false).unwrap();
        mgr.restore_backup(&job, &snap, None, false).unwrap();

        assert_eq!(fs::read_to_string(root.join("docs/sub/notes.txt")).unwrap(), "new");
        let made = beside_docs(&root, "restored");
        assert_eq!(made.len(), 2, "each restore gets its own folder: {made:?}");
        for folder in &made {
            assert_eq!(fs::read_to_string(folder.join("sub/notes.txt")).unwrap(), "old");
        }
        assert!(view.backups[0].last_status.contains(&text(&made[0])), "{}", view.backups[0].last_status);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restoring_in_place_keeps_every_file_it_replaces() {
        let root = tmp_dir("restore-in-place");
        let (mut mgr, job, snap) = changed_since_backup(&root);

        let view = mgr.restore_backup(&job, &snap, None, true).unwrap();

        assert_eq!(fs::read_to_string(root.join("docs/sub/notes.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(root.join("docs/later.txt")).unwrap(), "later");
        let kept = beside_docs(&root, "replaced");
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read_to_string(kept[0].join("sub/notes.txt")).unwrap(), "new");
        assert!(!kept[0].join("same.txt").exists(), "an unchanged file is not a replaced one");
        assert!(view.backups[0].last_status.contains(&text(&kept[0])), "{}", view.backups[0].last_status);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mirror_leaves_the_files_that_a_restore_kept() {
        let root = tmp_dir("kept-in-mirror");
        let (src, dst, drive) = (root.join("src"), root.join("dst"), root.join("drive"));
        fs::create_dir_all(src.join("docs")).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("docs/notes.txt"), "old").unwrap();
        let mirror = mirror_job(&src, &dst);
        mirror::run(&mirror, None, &[]).unwrap();

        // The person backs up a folder in the mirror, edits it, and restores it.
        let mut mgr = manager(&root);
        let docs = dst.join("docs");
        let view =
            mgr.add_backup("n".into(), text(&docs), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        let snap = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].id.clone();
        fs::write(docs.join("notes.txt"), "edited").unwrap();
        mgr.restore_backup(&job, &snap, None, true).unwrap();

        let kept = beside_docs(&dst, "replaced");
        assert_eq!(kept.len(), 1);
        assert_eq!(
            mirror::run(&mirror, None, &[]),
            Ok(mirror::Run::Done { copied: 0, deleted: 0, unread: Vec::new() })
        );
        assert_eq!(fs::read_to_string(kept[0].join("notes.txt")).unwrap(), "edited");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_kept_file_does_not_change_through_its_other_names() {
        let root = tmp_dir("kept-links");
        let (dest, snap) = (root.join("dest"), root.join("snap"));
        fs::create_dir_all(&dest).unwrap();
        fs::create_dir_all(&snap).unwrap();
        fs::write(snap.join("a.txt"), "from the snapshot").unwrap();
        fs::write(dest.join("a.txt"), "mine").unwrap();
        fs::hard_link(dest.join("a.txt"), dest.join("b.txt")).unwrap();
        let mut restore = Restore { dest: dest.clone(), overwrite: true, files: 0, replaced: 0, kept: None };
        restore.tree(&snap, Path::new("")).unwrap();
        fs::write(dest.join("b.txt"), "edited later").unwrap();
        assert_eq!(fs::read_to_string(restore.kept.unwrap().join("a.txt")).unwrap(), "mine");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folders_for_a_restore_are_private_and_need_no_room_beside_the_source() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_dir("near");
        let parent = root.join("home");
        let home = parent.join("me");
        fs::create_dir_all(&home).unwrap();
        let near = new_folder_near(&home, "restored-1").unwrap();
        assert_eq!(near, parent.join("me-restored-1"));
        assert_eq!(fs::metadata(&near).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(new_folder_near(&home, "restored-1").unwrap(), parent.join("me-restored-1-2"));

        // Like `/home/me`, whose parent belongs to root.
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o500)).unwrap();
        let writable = fs::create_dir(parent.join("probe")).is_ok();
        let inside = new_folder_near(&home, "restored-1");
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
        if !writable {
            assert_eq!(inside.unwrap(), home.join("restored-1"));
        }

        // A source that is gone is restored to where it was.
        let gone = root.join("gone/docs");
        assert_eq!(new_folder_near(&gone, "restored-1").unwrap(), root.join("gone/docs-restored-1"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_drive_has_no_place_beside_it() {
        // The root of any mounted file system will do; this only asks and makes nothing.
        let shm = Path::new("/dev/shm");
        if shm.is_dir() && fs::metadata(shm).unwrap().dev() != fs::metadata("/dev").unwrap().dev() {
            assert!(!has_place_beside(shm));
        }
        assert!(has_place_beside(&tmp_dir("beside").join("folder")));
    }

    #[test]
    fn a_restore_that_replaces_nothing_makes_no_folder_for_it() {
        let root = tmp_dir("restore-nothing-replaced");
        let (mut mgr, job, snap) = changed_since_backup(&root);
        fs::remove_file(root.join("docs/sub/notes.txt")).unwrap();

        mgr.restore_backup(&job, &snap, None, true).unwrap();
        assert_eq!(fs::read_to_string(root.join("docs/sub/notes.txt")).unwrap(), "old");
        assert!(beside_docs(&root, "replaced").is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_refuses_ids_that_are_paths_and_drives_that_are_not_mounted() {
        let root = tmp_dir("restore-refuses");
        let (mut mgr, job, snap) = changed_since_backup(&root);
        for id in ["", ".", "..", "../elsewhere", "/etc", "a/b"] {
            let refused = mgr.restore_backup(&job, id, None, false).unwrap_err();
            assert!(refused.contains("snapshot id"), "{id:?}: {refused}");
        }
        let missing = "/run/media/sl-test-nobody/drive/out";
        assert!(mgr.restore_backup(&job, &snap, Some(missing), false).is_err());
        assert!(!Path::new("/run/media/sl-test-nobody").exists());
        let inside = root.join("drive").join(SNAPSHOT_ROOT).join(&job).join(&snap).join("files/x");
        assert!(mgr.restore_backup(&job, &snap, Some(&text(&inside)), false).is_err());
        assert!(beside_docs(&root, "restored").is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn copies_keep_who_may_read_and_run_them() {
        let root = tmp_dir("modes");
        let (src, drive) = (root.join("docs"), root.join("drive"));
        fs::create_dir_all(src.join("private")).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("private/key"), "secret").unwrap();
        fs::write(src.join("run.sh"), "#!/bin/sh").unwrap();
        set_mode(&src.join("private/key"), 0o600);
        set_mode(&src.join("run.sh"), 0o755);
        set_mode(&src.join("private"), 0o700);
        set_mode(&src, 0o710);

        let same = |copy: &Path, own: u32| {
            assert_eq!(mode(copy), own, "{}", copy.display());
            assert_eq!(mode(&copy.join("private/key")), 0o600, "{}", copy.display());
            assert_eq!(mode(&copy.join("run.sh")), 0o755, "{}", copy.display());
            assert_eq!(mode(&copy.join("private")), 0o700, "{}", copy.display());
        };
        mirror::run(&mirror_job(&src, &root.join("mirror")), None, &[]).unwrap();
        same(&root.join("mirror"), 0o710);

        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        let snap = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].clone();
        same(&Path::new(&snap.path).join("files"), 0o710);
        assert_eq!(mode(Path::new(&snap.path)), 0o700, "a snapshot is for its owner only");

        mgr.restore_backup(&job, &snap.id, None, false).unwrap();
        // Snapshots from before permissions were kept say nothing about who may enter.
        same(&beside_docs(&root, "restored")[0], 0o700);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_that_became_private_is_private_in_the_mirror_too() {
        let root = tmp_dir("tightened");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("diary")).unwrap();
        fs::write(src.join("diary/a"), "a").unwrap();
        set_mode(&src.join("diary"), 0o755);
        let job = mirror_job(&src, &dst);
        mirror::run(&job, None, &[]).unwrap();
        assert_eq!(mode(&dst.join("diary")), 0o755);

        set_mode(&src.join("diary"), 0o700);
        mirror::run(&job, None, &[]).unwrap();
        assert_eq!(mode(&dst.join("diary")), 0o700);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_read_only_folder_can_be_mirrored_again() {
        let root = tmp_dir("read-only-folder");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("locked")).unwrap();
        fs::write(src.join("locked/a"), "a").unwrap();
        set_mode(&src.join("locked"), 0o555);
        let job = mirror_job(&src, &dst);
        mirror::run(&job, None, &[]).unwrap();

        set_mode(&src.join("locked"), 0o755);
        fs::write(src.join("locked/b"), "b").unwrap();
        assert_eq!(mirror::run(&job, None, &[]), Ok(mirror::done(1, 0)));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_is_written_through_links() {
        use std::os::unix::fs::symlink;
        let root = tmp_dir("links");
        let (src, outside) = (root.join("docs"), root.join("outside"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("sub/b.txt"), "b").unwrap();
        fs::write(outside.join("mine"), "mine").unwrap();
        let untouched = || {
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
            assert_eq!(fs::read_to_string(outside.join("mine")).unwrap(), "mine");
        };

        // A folder of the mirror is a link: refused before anything is copied.
        let dst = root.join("dst");
        fs::create_dir_all(&dst).unwrap();
        symlink(&outside, dst.join("sub")).unwrap();
        let refused = mirror::run(&mirror_job(&src, &dst), None, &[]).unwrap_err();
        assert!(refused.contains("is a link"), "{refused}");
        assert!(!dst.join("a.txt").exists());
        untouched();

        // So is the name a copy is written under first. Only the link itself goes.
        fs::remove_file(dst.join("sub")).unwrap();
        symlink(outside.join("mine"), dst.join("a.txt.skysworthlabs-tmp")).unwrap();
        copy_file_atomic(&src.join("a.txt"), &dst.join("a.txt")).unwrap();
        symlink(outside.join("mine"), dst.join("whole.tmp")).unwrap();
        write_whole(&dst.join("whole.json"), b"{}").unwrap();
        untouched();

        // A drive whose backup folder leads elsewhere.
        let drive = root.join("drive");
        fs::create_dir_all(&drive).unwrap();
        symlink(&outside, drive.join(SNAPSHOT_ROOT)).unwrap();
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();
        assert!(mgr.run_backup(&job).unwrap_err().contains("is a link"));
        untouched();

        // The same one level down, where something looks like an unfinished snapshot.
        fs::remove_file(drive.join(SNAPSHOT_ROOT)).unwrap();
        let elsewhere = root.join("elsewhere");
        fs::create_dir_all(elsewhere.join("123/photos")).unwrap();
        fs::create_dir_all(drive.join(SNAPSHOT_ROOT)).unwrap();
        symlink(&elsewhere, drive.join(SNAPSHOT_ROOT).join(&job)).unwrap();
        assert!(mgr.run_backup(&job).unwrap_err().contains("is a link"));
        assert!(elsewhere.join("123/photos").exists());

        // A folder that became a link since the snapshot.
        fs::remove_file(drive.join(SNAPSHOT_ROOT).join(&job)).unwrap();
        let snap = mgr.run_backup(&job).unwrap().backups[0].snapshots[0].id.clone();
        fs::remove_dir_all(src.join("sub")).unwrap();
        symlink(&outside, src.join("sub")).unwrap();
        assert!(mgr.restore_backup(&job, &snap, None, true).unwrap_err().contains("is a link"));
        untouched();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_chosen_target_itself_may_be_a_link() {
        let root = tmp_dir("target-link");
        let (src, real) = (root.join("src"), root.join("real"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&real).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        std::os::unix::fs::symlink(&real, root.join("link")).unwrap();
        mirror::run(&mirror_job(&src, &root.join("link")), None, &[]).unwrap();
        assert!(real.join("a.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn files_that_cannot_be_read_are_reported_not_fatal() {
        let root = tmp_dir("unreadable");
        let (src, drive) = (root.join("docs"), root.join("drive"));
        fs::create_dir_all(src.join("locked")).unwrap();
        fs::create_dir_all(&drive).unwrap();
        for name in ["a.txt", "b.txt", "c.txt"] {
            fs::write(src.join(name), "readable").unwrap();
        }
        fs::write(src.join("secret.txt"), "s").unwrap();
        fs::write(src.join("locked/in.txt"), "i").unwrap();
        let job = mirror_job(&src, &root.join("mirror"));
        mirror::run(&job, None, &[]).unwrap();

        fs::write(src.join("secret.txt"), "changed").unwrap();
        set_mode(&src.join("secret.txt"), 0o000);
        set_mode(&src.join("locked"), 0o000);
        if File::open(src.join("secret.txt")).is_ok() {
            return; // Root reads everything.
        }
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let id = view.backups[0].id.clone();
        let view = mgr.run_backup(&id).unwrap();
        assert_eq!(view.backups[0].snapshots[0].file_count, 3);
        assert_eq!(view.backups[0].snapshots[0].left_out, 2);
        let status = &view.backups[0].last_status;
        assert!(status.contains("2 could not be read"), "{status}");
        assert!(status.contains("secret.txt") && status.contains("locked"), "{status}");

        // The mirror's copies of them are not mistaken for files the source no longer has.
        mgr.mirrors.push(job);
        let view = mgr.run_mirror("mirror-1", None).unwrap();
        let status = &view.mirrors[0].last_status;
        assert!(status.contains("2 could not be read"), "{status}");
        assert_eq!(view.mirrors[0].files_deleted, 0);
        assert_eq!(fs::read_to_string(root.join("mirror/secret.txt")).unwrap(), "s");
        assert!(root.join("mirror/locked/in.txt").exists());

        // A snapshot that would miss most of the source is a failure, not a backup.
        fs::remove_file(src.join("a.txt")).unwrap();
        fs::remove_file(src.join("b.txt")).unwrap();
        assert!(mgr.run_backup(&id).unwrap_err().contains("most of the source"));
        assert_eq!(mgr.read().backups[0].snapshots.len(), 1);
        set_mode(&src.join("locked"), 0o700);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failing_job_waits_longer_each_time() {
        let hour = 3600;
        let mut wait = Backoff::default();
        let mut tries = Vec::new();
        for now in (1_000_000..1_000_000 + 48 * hour).step_by(30) {
            if is_due(now, None, 60, wait) {
                tries.push(now - 1_000_000);
                wait = after_failure(wait, now);
            }
        }
        assert!(tries.iter().filter(|&&at| at < hour).count() <= 3, "{tries:?}");
        assert!(tries.windows(2).all(|two| two[1] - two[0] <= RETRY_MAX + 30), "{tries:?}");
        assert!(tries.len() > 8, "it does not give up: {tries:?}");

        // A clock that was wrong for a while must not stop a job for years.
        assert!(is_due(1_000, None, 60, Backoff { failures: 1, until_epoch: 9_000_000 }));
        assert!(is_due(1_000, Some(9_000_000), 60, Backoff::default()));
        assert!(!is_due(1_030, Some(1_000), 60, Backoff::default()));
    }

    #[test]
    fn the_scheduler_backs_off_and_recovers() {
        let root = tmp_dir("backoff");
        let (src, drive) = (root.join("docs"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        // A file where the drive folder should be fails every run.
        fs::write(&drive, "not a folder").unwrap();
        let mut mgr = manager(&root);
        mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Hourly, None).unwrap();
        mgr.mirrors.push(MirrorJob { auto_sync: true, ..mirror_job(&src, &drive) });
        mgr.tick();
        let first = (mgr.backups[0].backoff, mgr.mirrors[0].backoff);
        assert_eq!((first.0.failures, first.1.failures), (1, 1));
        mgr.tick();
        assert_eq!((mgr.backups[0].backoff, mgr.mirrors[0].backoff), first, "tried again at once");

        // The wait survives a restart of the daemon, and a manual run does not have to wait.
        let mut mgr = manager(&root);
        assert_eq!(mgr.backups[0].backoff, first.0);
        fs::remove_file(&drive).unwrap();
        fs::create_dir_all(&drive).unwrap();
        let id = mgr.backups[0].id.clone();
        let view = mgr.run_backup(&id).unwrap();
        assert_eq!(view.backups[0].backoff, Backoff::default());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_drive_that_is_not_plugged_in_is_no_failure() {
        let root = tmp_dir("unplugged");
        let near = root.join("docs");
        fs::create_dir_all(&near).unwrap();
        fs::write(near.join("a.txt"), "a").unwrap();
        let away = Path::new("/run/media/sl-test-nobody/drive/docs");
        for (src, dst) in [(away, near.as_path()), (near.as_path(), away)] {
            let mut mgr = manager(&root);
            mgr.mirrors = vec![MirrorJob { auto_sync: true, ..mirror_job(src, dst) }];
            mgr.backups = vec![BackupJob {
                id: "backup-1".into(),
                source: text(src),
                target: text(dst),
                schedule: BackupSchedule::Hourly,
                ..BackupJob::default()
            }];
            let before = (mgr.mirrors.clone(), mgr.backups.clone());
            mgr.tick();
            assert!(mgr.run_mirror("mirror-1", None).unwrap_err().contains("not mounted"));
            assert!(mgr.run_backup("backup-1").unwrap_err().contains("not mounted"));
            assert_eq!((mgr.mirrors, mgr.backups), before, "the next run would have to wait");
        }
        assert!(!Path::new("/run/media/sl-test-nobody").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// A manual job on `docs` that keeps `keep` snapshots, and the folder they are in.
    fn keeping(root: &Path, keep: Option<u32>) -> (StorageManager, String, PathBuf) {
        let (src, drive) = (root.join("docs"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&drive).unwrap();
        for n in 0..4 {
            fs::write(src.join(format!("{n}.txt")), "x").unwrap();
        }
        let mut mgr = manager(root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, keep).unwrap();
        let id = view.backups[0].id.clone();
        let folder = drive.join(SNAPSHOT_ROOT).join(&id);
        (mgr, id, folder)
    }

    fn snapshot_ids(mgr: &StorageManager) -> Vec<String> {
        mgr.read().backups[0].snapshots.iter().map(|s| s.id.clone()).collect()
    }

    /// Gives a snapshot another age and size, as its manifest tells them.
    fn rewrite(folder: &Path, id: &str, new_id: &str, files: u64) {
        fs::rename(folder.join(id), folder.join(new_id)).unwrap();
        let path = folder.join(new_id).join("manifest.json");
        let mut manifest: SnapshotManifest = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest.created_epoch = new_id.parse().unwrap();
        manifest.file_count = files;
        fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    }

    /// Fills the job with snapshots named 1, 2, 3… of four files each.
    fn age_snapshots(mgr: &mut StorageManager, id: &str, folder: &Path, count: u64) {
        for n in 1..=count {
            mgr.run_backup(id).unwrap();
            let newest = snapshot_ids(mgr).into_iter().find(|s| s.parse::<u64>().unwrap() > 1_000).unwrap();
            rewrite(folder, &newest, &n.to_string(), 4);
        }
    }

    #[test]
    fn only_the_newest_snapshots_are_kept() {
        let root = tmp_dir("keep");
        let (mut mgr, id, folder) = keeping(&root, None);
        age_snapshots(&mut mgr, &id, &folder, 4);
        assert_eq!(snapshot_ids(&mgr).len(), 4, "without a limit nothing is removed");

        mgr.backups[0].keep = Some(3);
        // Not this job's: another source, a link, and something the person put there.
        let foreign = folder.join("0");
        fs::create_dir_all(&foreign).unwrap();
        let mut other: SnapshotManifest =
            serde_json::from_slice(&fs::read(folder.join("1/manifest.json")).unwrap()).unwrap();
        other.source = "/elsewhere".into();
        fs::write(foreign.join("manifest.json"), serde_json::to_vec(&other).unwrap()).unwrap();
        fs::create_dir_all(folder.join("my notes")).unwrap();

        let view = mgr.run_backup(&id).unwrap();
        let ids = snapshot_ids(&mgr);
        assert_eq!(&ids[1..], ["4", "3", "0"], "{ids:?}");
        assert!(
            view.backups[0].last_status.contains("2 old snapshots removed"),
            "{}",
            view.backups[0].last_status
        );
        assert!(!folder.join("1").exists() && !folder.join("2").exists());
        assert!(folder.join("my notes").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_nearly_empty_source_does_not_push_out_full_snapshots() {
        let root = tmp_dir("keep-full");
        let (mut mgr, id, folder) = keeping(&root, Some(1));
        age_snapshots(&mut mgr, &id, &folder, 1);
        rewrite(&folder, "1", "2", 400);

        let view = mgr.run_backup(&id).unwrap();
        assert_eq!(view.backups[0].snapshots.len(), 2);
        assert!(view.backups[0].last_status.contains("kept 1 older"), "{}", view.backups[0].last_status);

        for n in 0..4 {
            fs::remove_file(root.join("docs").join(format!("{n}.txt"))).unwrap();
        }
        assert!(mgr.run_backup(&id).unwrap_err().contains("source folder is empty"));
        assert!(folder.join("2/files/0.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_last_snapshot_with_a_file_that_cannot_be_read_now_stays() {
        let root = tmp_dir("keep-unread");
        let (mut mgr, id, folder) = keeping(&root, Some(1));
        let locked = root.join("docs/locked");
        fs::create_dir_all(&locked).unwrap();
        fs::write(locked.join("x.txt"), "only here").unwrap();
        age_snapshots(&mut mgr, &id, &folder, 1);
        set_mode(&locked, 0o000);
        if fs::read_dir(&locked).is_ok() {
            return; // Root reads everything.
        }
        let view = mgr.run_backup(&id).unwrap();
        let second = snapshot_ids(&mgr)[0].clone();
        assert!(folder.join("1/files/locked/x.txt").exists(), "{}", view.backups[0].last_status);
        assert!(view.backups[0].last_status.contains("kept 1 older"), "{}", view.backups[0].last_status);

        // Snapshots that miss it as well still make room.
        rewrite(&folder, &second, "2", 4);
        mgr.run_backup(&id).unwrap();
        assert!(folder.join("1/files/locked/x.txt").exists() && !folder.join("2").exists());

        set_mode(&locked, 0o700);
        mgr.run_backup(&id).unwrap();
        assert_eq!(snapshot_ids(&mgr).len(), 1, "it is in the newest one again");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn newer_snapshots_with_a_part_of_an_unreadable_folder_stay_as_well() {
        let root = tmp_dir("keep-parts");
        let (mut mgr, id, folder) = keeping(&root, Some(1));
        let dir = root.join("docs/dir");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a"), "a").unwrap();
        age_snapshots(&mut mgr, &id, &folder, 1);
        fs::write(dir.join("b"), "b").unwrap();
        set_mode(&dir.join("a"), 0o000);
        if File::open(dir.join("a")).is_ok() {
            return; // Root reads everything.
        }
        mgr.run_backup(&id).unwrap();
        let second = snapshot_ids(&mgr)[0].clone();
        rewrite(&folder, &second, "2", 5);
        set_mode(&dir, 0o000);
        mgr.run_backup(&id).unwrap();
        assert!(folder.join("1/files/dir/a").exists(), "the last one with all of the folder");
        assert!(folder.join("2/files/dir/b").exists(), "a file that came later");
        set_mode(&dir, 0o700);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_half_removed_snapshot_is_not_restored() {
        let root = tmp_dir("half-removed");
        let (mut mgr, id, folder) = keeping(&root, None);
        mgr.run_backup(&id).unwrap();
        let snap = snapshot_ids(&mgr)[0].clone();
        fs::remove_file(folder.join(&snap).join("manifest.json")).unwrap();
        assert!(mgr.restore_backup(&id, &snap, None, false).unwrap_err().contains("incomplete"));
        assert!(beside_docs(&root, "restored").is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn unfinished_snapshots_are_cleared_before_the_next_one() {
        let root = tmp_dir("unfinished");
        let (mut mgr, id, folder) = keeping(&root, None);
        mgr.run_backup(&id).unwrap();
        let good = folder.join(&snapshot_ids(&mgr)[0]);
        fs::create_dir_all(folder.join("123/files")).unwrap();
        fs::create_dir_all(folder.join("124-2/files")).unwrap();
        // A damaged list is not an unfinished snapshot, and neither is a folder with another name.
        fs::create_dir_all(folder.join("125")).unwrap();
        fs::write(folder.join("125/manifest.json"), "damaged").unwrap();
        fs::create_dir_all(folder.join("my notes")).unwrap();
        std::os::unix::fs::symlink(root.join("docs"), folder.join("126")).unwrap();

        mgr.run_backup(&id).unwrap();
        assert!(!folder.join("123").exists() && !folder.join("124-2").exists());
        assert!(good.exists() && folder.join("125").exists() && folder.join("my notes").exists());
        assert!(root.join("docs/0.txt").exists() && folder.join("126").is_symlink());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_backup_that_cannot_fit_is_not_started() {
        let root = tmp_dir("space");
        let (mut mgr, id, folder) = keeping(&root, Some(1));
        // Takes no space here, but its full size in a copy.
        File::create(root.join("docs/huge.img")).unwrap().set_len(1 << 42).unwrap();
        let probe = |name: &str| {
            File::options().read(true).write(true).create(true).truncate(true).open(root.join(name)).unwrap()
        };
        if try_clone(&probe("one"), &probe("two")) {
            mgr.run_backup(&id).unwrap(); // Clones take no space.
        } else {
            assert!(mgr.run_backup(&id).unwrap_err().contains("not enough space"));
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
            // What cannot be read is left out, so it needs no room.
            set_mode(&root.join("docs/huge.img"), 0o000);
            if File::open(root.join("docs/huge.img")).is_err() {
                mgr.run_backup(&id).unwrap();
            }
        }
        assert!(mgr
            .add_backup("z".into(), text(&root.join("docs")), "/z".into(), BackupSchedule::Manual, Some(0))
            .is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn two_snapshots_in_one_second_stay_separate() {
        let root = tmp_dir("same-second");
        let (src, drive) = (root.join("src"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();

        mgr.run_backup(&job).unwrap();
        let after = mgr.run_backup(&job).unwrap();
        assert_eq!(after.backups[0].snapshots.len(), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_backup_leaves_no_partial_snapshot() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_dir("partial");
        let (src, drive) = (root.join("src"), root.join("drive"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&drive).unwrap();
        fs::write(src.join("locked"), "x").unwrap();
        fs::set_permissions(src.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(src.join("locked")).is_ok() {
            return; // Running as root, so nothing can be made unreadable.
        }
        let mut mgr = manager(&root);
        let view =
            mgr.add_backup("n".into(), text(&src), text(&drive), BackupSchedule::Manual, None).unwrap();
        let job = view.backups[0].id.clone();

        assert!(mgr.run_backup(&job).is_err());
        let left = fs::read_dir(drive.join(SNAPSHOT_ROOT).join(&job)).unwrap().count();
        assert_eq!(left, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_config_is_set_aside_not_overwritten() {
        let root = tmp_dir("damaged");
        fs::write(root.join("storage.json"), "{ half a fi").unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        let mut mgr = manager(&root);
        add_pruning_mirror(&mut mgr, &root.join("src"), &root.join("dst")).unwrap();

        let kept = fs::read_dir(&root).unwrap().flatten().any(|e| {
            e.file_name().to_string_lossy().starts_with("storage.json.bad")
                && fs::read_to_string(e.path()).unwrap() == "{ half a fi"
        });
        assert!(kept);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn jobs_saved_by_an_earlier_version_still_load() {
        let root = tmp_dir("earlier-config");
        let saved = r#"{"schema":1,"mirrors":[{"id":"mirror-1","name":"m","source":"/a","target":"/b",
            "delete_extra":true,"auto_sync":false,"interval_mins":15,"last_run_epoch":7,"last_status":"Ready",
            "files_copied":1,"files_deleted":0}],"backups":[]}"#;
        fs::write(root.join("storage.json"), saved).unwrap();
        let mgr = manager(&root);
        assert_eq!(mgr.mirrors.len(), 1);
        assert_eq!(mgr.mirrors[0].review, None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_failed_automatic_sync_is_shown_on_the_job() {
        let root = tmp_dir("auto-fail");
        fs::create_dir_all(root.join("src")).unwrap();
        let mut mgr = manager(&root);
        mgr.mirrors.push(mirror_job(&root.join("src"), &root.join("src/inside")));

        mgr.tick();
        assert_ne!(mgr.mirrors[0].last_status, "Ready");
        assert!(!mgr.mirrors[0].last_status.starts_with("Synced"));
        let _ = fs::remove_dir_all(&root);
    }
}
