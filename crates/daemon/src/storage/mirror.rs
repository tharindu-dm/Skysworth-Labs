//! One-way folder mirroring. A run is planned first and then does only what was planned, so files
//! the mirror did not put in the target are not touched before the person has agreed to it.
use super::{
    check_prunable, check_separate, copy_folder, copy_folder_mode, copy_readable, ensure_target_mounted,
    is_from_restore, refuse_link, write_whole, Copied, MountEntry, EARLIER_SNAPSHOT_ROOT, SNAPSHOT_ROOT,
};
use serde::{Deserialize, Serialize};
use skysworthlabs_common::{MirrorJob, MirrorReview};
use std::collections::HashSet;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Names the job a target folder belongs to. It lies in the folder, so it goes where the drive goes.
const MARKER: &str = ".skysworthlabs-mirror.json";
/// Removing this many files is ordinary, however small the mirror is.
const FEW: u64 = 10;
/// Files named in a review.
const EXAMPLES: usize = 5;

#[derive(Serialize, Deserialize)]
struct Marker {
    /// Several jobs can fill one folder if they only copy.
    jobs: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Run {
    Done {
        copied: u64,
        deleted: u64,
        /// Files and folders of the source that were left out. Their copies are left alone.
        unread: Vec<PathBuf>,
    },
    /// Nothing was changed, because someone has to agree to this first.
    Review(MirrorReview),
}

/// Mirrors once. `accept` is the review the person agreed to; a run that would touch other files asks again.
pub(super) fn run(
    job: &MirrorJob,
    accept: Option<&MirrorReview>,
    mounts: &[MountEntry],
) -> Result<Run, String> {
    let src = Path::new(&job.source);
    let dst = Path::new(&job.target);
    if !src.is_dir() {
        return Err(format!("source folder is missing: {}", src.display()));
    }
    ensure_target_mounted(src, mounts).map_err(|_| "source drive is not mounted".to_string())?;
    ensure_target_mounted(dst, mounts)?;
    // Checked on every run: saved jobs and the folders behind their paths can change.
    check_separate(src, dst)?;
    if job.delete_extra {
        check_prunable(dst)?;
    }

    let plan = Plan::new(src, dst, job.delete_extra).map_err(|e| format!("mirror failed: {e}"))?;
    plan.check_source(src)?;
    let owners = owners(dst);
    let listed = owners.as_ref().is_some_and(|jobs| jobs.contains(&job.id));
    let trusted = Trusted {
        // Mirrors from before the marker existed did put the files there that they now update.
        replace: listed || (owners.is_none() && job.last_run_epoch.is_some()),
        remove: listed && owners.as_ref().is_some_and(|jobs| jobs.len() == 1),
    };
    if let Some(review) = plan.review(&trusted) {
        if accept != Some(&review) {
            return Ok(Run::Review(review));
        }
    }

    // The target itself may be a link: the person chose it.
    if !dst.is_dir() {
        copy_folder(src, dst).map_err(|e| format!("could not create target folder: {e}"))?;
    }
    let (copied, deleted, unread) = plan.apply(src, dst)?;

    // Only now: until a first run is complete, there are files the person was asked about.
    let mut jobs = owners.clone().unwrap_or_default();
    if job.delete_extra && unread.is_empty() {
        // What others put there is gone, or is in this source as well.
        jobs.retain(|id| *id == job.id);
    }
    if !jobs.contains(&job.id) {
        jobs.push(job.id.clone());
    }
    if owners.as_ref() != Some(&jobs) {
        serde_json::to_vec(&Marker { jobs })
            .map_err(io::Error::from)
            .and_then(|marker| write_whole(&dst.join(MARKER), &marker))
            .map_err(|e| format!("could not mark the target folder: {e}"))?;
    }
    Ok(Run::Done { copied, deleted, unread })
}

/// The jobs whose files `dst` holds, if a mirror has ever filled it.
fn owners(dst: &Path) -> Option<Vec<String>> {
    let marker = fs::read(dst.join(MARKER)).ok()?;
    serde_json::from_slice::<Marker>(&marker).ok().map(|m| m.jobs)
}

/// What a job may do in the target without asking, because the files there are its own.
struct Trusted {
    replace: bool,
    remove: bool,
}

/// What one run would do. All paths are relative to both folders.
#[derive(Default)]
struct Plan {
    folders: Vec<PathBuf>,
    new: Vec<PathBuf>,
    replaced: Vec<PathBuf>,
    extra: Vec<PathBuf>,
    /// Innermost first, so each is empty when its turn comes.
    extra_folders: Vec<PathBuf>,
    /// Source folders and files that could not be looked at.
    unread: Vec<PathBuf>,
    /// Files in the target now.
    present: u64,
    /// Whether the source had nothing to mirror when the plan was made.
    from_nothing: bool,
}

impl Plan {
    fn new(src: &Path, dst: &Path, delete_extra: bool) -> io::Result<Self> {
        let mut plan = Self::default();
        let mut seen = HashSet::new();
        plan.compare(src, dst, Path::new(""), &mut seen)?;
        plan.from_nothing = seen.is_empty();
        if delete_extra && dst.is_dir() {
            plan.find_extra(dst, Path::new(""), &seen)?;
        }
        // Folders are listed in any order, and the same files have to give the same review.
        plan.extra.sort_unstable();
        plan.replaced.sort_unstable();
        Ok(plan)
    }

    fn compare(&mut self, src: &Path, dst: &Path, dir: &Path, seen: &mut HashSet<PathBuf>) -> io::Result<()> {
        let entries = match fs::read_dir(src.join(dir)) {
            Ok(entries) => entries,
            Err(e) if dir.as_os_str().is_empty() => return Err(e),
            Err(_) => {
                self.unread.push(dir.into());
                return Ok(());
            }
        };
        for entry in entries {
            let Ok((entry, kind)) = entry.and_then(|e| e.file_type().map(|kind| (e, kind))) else {
                self.unread.push(dir.into());
                break;
            };
            let rel = dir.join(entry.file_name());
            // The marker of a source that is itself a mirror says nothing about this target.
            if kind.is_symlink() || rel == Path::new(MARKER) {
                continue;
            }
            seen.insert(rel.clone());
            if kind.is_dir() {
                refuse_link(&dst.join(&rel))?;
                self.folders.push(rel.clone());
                self.compare(src, dst, &rel, seen)?;
            } else if kind.is_file() {
                match (entry.metadata(), fs::symlink_metadata(dst.join(&rel))) {
                    (Err(_), _) => self.unread.push(rel),
                    (Ok(here), Ok(there)) if looks_same(&here, &there) => {}
                    (Ok(_), Ok(_)) => self.replaced.push(rel),
                    (Ok(_), Err(_)) => self.new.push(rel),
                }
            }
        }
        Ok(())
    }

    /// Finds what the source does not have. Backup snapshots and what a restore made stay wherever
    /// they are: a file replaced by a restore may exist nowhere else.
    fn find_extra(&mut self, dst: &Path, dir: &Path, seen: &HashSet<PathBuf>) -> io::Result<()> {
        // Nobody knows what the source holds here, so nothing here is known to be extra.
        if self.unread.iter().any(|unread| unread == dir) {
            return Ok(());
        }
        for entry in fs::read_dir(dst.join(dir))? {
            let entry = entry?;
            let name = entry.file_name();
            let rel = dir.join(&name);
            let extra = !seen.contains(&rel);
            let is_dir = entry.file_type()?.is_dir();
            let snapshots = name == SNAPSHOT_ROOT || name == EARLIER_SNAPSHOT_ROOT;
            if rel == Path::new(MARKER) || (extra && (snapshots || (is_dir && is_from_restore(&name)))) {
                continue;
            }
            if is_dir {
                match self.find_extra(dst, &rel, seen) {
                    Ok(()) => {}
                    // Such as `lost+found`: what cannot be read cannot be emptied either.
                    Err(e) if extra && e.kind() == io::ErrorKind::PermissionDenied => continue,
                    Err(e) => return Err(e),
                }
                if extra {
                    self.extra_folders.push(rel);
                }
            } else {
                self.present += 1;
                if extra {
                    self.extra.push(rel);
                }
            }
        }
        Ok(())
    }

    /// What the person has to agree to first: touching files the mirror did not put there, or
    /// removing most of what it did, which looks more like a lost source than like tidying up.
    fn review(&self, trusted: &Trusted) -> Option<MirrorReview> {
        let (remove, replace) = (self.extra.len() as u64, self.replaced.len() as u64);
        let strange = (remove > 0 && !trusted.remove) || (replace > 0 && !trusted.replace);
        let most = remove > FEW && remove * 2 > self.present;
        let mut plan = DefaultHasher::new();
        (&self.extra, &self.replaced).hash(&mut plan);
        (strange || most).then(|| MirrorReview {
            remove,
            replace,
            plan: format!("{:016x}", plan.finish()),
            examples: self
                .extra
                .iter()
                .chain(&self.replaced)
                .take(EXAMPLES)
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
        })
    }

    /// Refuses to remove anything for a source without anything to mirror, now or when the plan was
    /// made. That is a lost source or the wrong one, and the target would be emptied to match it.
    fn check_source(&self, src: &Path) -> Result<(), String> {
        if self.extra.is_empty() && self.extra_folders.is_empty() {
            return Ok(());
        }
        let counts =
            |e: fs::DirEntry| e.file_name() != MARKER && e.file_type().is_ok_and(|t| !t.is_symlink());
        let mut entries = fs::read_dir(src).map_err(|e| format!("could not read source folder: {e}"))?;
        if self.from_nothing || !entries.any(|entry| entry.is_ok_and(counts)) {
            return Err("source folder is empty, so nothing was removed from the target".into());
        }
        Ok(())
    }

    /// Returns how many files it copied, how many files and folders it removed, and what it could not read.
    fn apply(&self, src: &Path, dst: &Path) -> Result<(u64, u64, Vec<PathBuf>), String> {
        let (copied, mut unread) = self.copy(src, dst).map_err(|e| format!("mirror failed: {e}"))?;
        unread.extend(self.unread.iter().cloned());
        // Copying takes time, and the drive may have been unplugged since the plan was made.
        self.check_source(src)?;
        let deleted = self.remove(dst, &unread).map_err(|e| format!("mirror cleanup failed: {e}"))?;
        Ok((copied, deleted, unread))
    }

    fn copy(&self, src: &Path, dst: &Path) -> io::Result<(u64, Vec<PathBuf>)> {
        for rel in &self.folders {
            copy_folder(&src.join(rel), &dst.join(rel))?;
            // It may be from an earlier run, and the source more private since.
            copy_folder_mode(&src.join(rel), &dst.join(rel));
        }
        let (mut copied, mut unread) = (0, Vec::new());
        for rel in self.new.iter().chain(&self.replaced) {
            match copy_readable(&src.join(rel), &dst.join(rel))? {
                Copied::Bytes(_) => copied += 1,
                // The next run deals with its copy.
                Copied::Gone => {}
                Copied::Unreadable => unread.push(rel.clone()),
            }
        }
        Ok((copied, unread))
    }

    /// Leaves alone what lies below a path in `unread`: the source did not replace it yet.
    fn remove(&self, dst: &Path, unread: &[PathBuf]) -> io::Result<u64> {
        let known = |rel: &&PathBuf| !unread.iter().any(|unread| rel.starts_with(unread));
        let mut deleted = 0;
        for rel in self.extra.iter().filter(known) {
            match fs::remove_file(dst.join(rel)) {
                Ok(()) => deleted += 1,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        for rel in self.extra_folders.iter().filter(known) {
            match fs::remove_dir(dst.join(rel)) {
                Ok(()) => deleted += 1,
                Err(e) if matches!(e.kind(), io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(deleted)
    }
}

fn looks_same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    let secs = |m: &fs::Metadata| {
        m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|age| age.as_secs())
    };
    // 2-second window for exFAT / FAT32 timestamp granularity.
    a.len() == b.len() && matches!((secs(a), secs(b)), (Some(a), Some(b)) if a.abs_diff(b) <= 2)
}

#[cfg(test)]
pub(super) fn done(copied: u64, deleted: u64) -> Run {
    Run::Done { copied, deleted, unread: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{manager, mirror_job, tmp_dir};
    use super::*;

    /// A source with one file, and a target that already holds the person's own files.
    fn populated(tag: &str) -> (PathBuf, MirrorJob) {
        let root = tmp_dir(tag);
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(dst.join("album")).unwrap();
        fs::write(src.join("report.txt"), "from the source").unwrap();
        fs::write(src.join("sub/new.txt"), "new").unwrap();
        fs::write(dst.join("report.txt"), "my own report").unwrap();
        fs::write(dst.join("album/photo.jpg"), "only copy").unwrap();
        (root.clone(), mirror_job(&src, &dst))
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_populated_folder_survives_until_someone_agrees() {
        let (root, job) = populated("mirror-populated");
        let dst = root.join("dst");
        let mut mgr = manager(&root);
        mgr.mirrors.push(job);

        // Scheduled runs change nothing at all, and wait instead of asking again every time.
        mgr.tick();
        mgr.tick();
        assert_eq!(read(dst.join("report.txt")), "my own report");
        assert_eq!(read(dst.join("album/photo.jpg")), "only copy");
        assert!(!dst.join("sub").exists() && !dst.join(MARKER).exists());
        let review = mgr.mirrors[0].review.clone().expect("a review");
        assert_eq!((review.remove, review.replace), (1, 1));
        assert_eq!(review.examples, ["album/photo.jpg", "report.txt"]);
        assert!(mgr.mirrors[0].last_status.starts_with("Waiting"), "{}", mgr.mirrors[0].last_status);
        assert_eq!(mgr.mirrors[0].last_run_epoch, None);

        // Asking for a sync without agreeing is not agreeing.
        let view = mgr.run_mirror("mirror-1", None).unwrap();
        assert_eq!(view.mirrors[0].review.as_ref(), Some(&review));
        assert!(dst.join("album/photo.jpg").exists());

        let view = mgr.run_mirror("mirror-1", Some(&review)).unwrap();
        assert_eq!(view.mirrors[0].review, None);
        assert_eq!(read(dst.join("report.txt")), "from the source");
        assert_eq!(read(dst.join("sub/new.txt")), "new");
        assert!(!dst.join("album").exists());

        // From here on the folder is the mirror's own.
        fs::remove_file(root.join("src/sub/new.txt")).unwrap();
        let view = mgr.run_mirror("mirror-1", None).unwrap();
        assert_eq!((view.mirrors[0].files_deleted, &view.mirrors[0].review), (1, &None));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn agreeing_covers_only_what_was_shown() {
        let (root, job) = populated("mirror-grown");
        let Ok(Run::Review(shown)) = run(&job, None, &[]) else { panic!("no review") };
        fs::write(root.join("dst/another.txt"), "added since").unwrap();

        let Ok(Run::Review(now)) = run(&job, Some(&shown), &[]) else { panic!("went ahead") };
        assert_eq!(now.remove, 2);
        assert!(root.join("dst/another.txt").exists());
        assert!(root.join("dst/album/photo.jpg").exists());

        // As many files as before, but not the same ones.
        fs::remove_file(root.join("dst/another.txt")).unwrap();
        fs::rename(root.join("dst/album/photo.jpg"), root.join("dst/album/other.jpg")).unwrap();
        assert!(matches!(run(&job, Some(&shown), &[]), Ok(Run::Review(_))));
        assert_eq!(read(root.join("dst/album/other.jpg")), "only copy");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_mirror_that_only_copies_also_asks_before_replacing_strange_files() {
        let (root, mut job) = populated("mirror-copy-only");
        job.delete_extra = false;
        let Ok(Run::Review(review)) = run(&job, None, &[]) else { panic!("no review") };
        assert_eq!((review.remove, review.replace), (0, 1));

        // It has run before, so these are its own files from a version without the marker.
        job.last_run_epoch = Some(1);
        assert_eq!(run(&job, None, &[]), Ok(done(2, 0)));
        assert!(root.join("dst/album/photo.jpg").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn losing_most_of_the_source_does_not_empty_the_mirror() {
        let root = tmp_dir("mirror-most");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        for n in 0..30 {
            fs::write(src.join(format!("{n}.txt")), "x").unwrap();
        }
        let job = mirror_job(&src, &dst);
        assert_eq!(run(&job, None, &[]), Ok(done(30, 0)));

        for n in 0..10 {
            fs::remove_file(src.join(format!("{n}.txt"))).unwrap();
        }
        assert_eq!(run(&job, None, &[]), Ok(done(0, 10)), "a third is ordinary");
        for n in 10..25 {
            fs::remove_file(src.join(format!("{n}.txt"))).unwrap();
        }
        let Ok(Run::Review(review)) = run(&job, None, &[]) else { panic!("removed most of it") };
        assert_eq!(review.remove, 15);
        assert!(dst.join("24.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_marker_belongs_to_one_job_and_one_folder() {
        let (root, job) = populated("mirror-marker");
        let Ok(Run::Review(review)) = run(&job, None, &[]) else { panic!("no review") };
        run(&job, Some(&review), &[]).unwrap();

        // Another job into the same folder would remove the first one's files.
        let other = root.join("other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join("b.txt"), "b").unwrap();
        let second = MirrorJob { id: "mirror-2".into(), ..mirror_job(&other, &root.join("dst")) };
        assert!(matches!(run(&second, None, &[]), Ok(Run::Review(_))));

        // A mirror of the mirror gets a marker of its own.
        let third = MirrorJob { id: "mirror-3".into(), ..mirror_job(&root.join("dst"), &root.join("far")) };
        assert_eq!(run(&third, None, &[]), Ok(done(2, 0)));
        assert_eq!(owners(&root.join("far")), Some(vec!["mirror-3".to_string()]));
        assert_eq!(run(&third, None, &[]), Ok(done(0, 0)));
        let _ = fs::remove_dir_all(&root);
    }

    /// Two jobs that only copy, into one folder.
    fn sharing(tag: &str) -> (PathBuf, MirrorJob, MirrorJob) {
        let root = tmp_dir(tag);
        let job = |n: u8| {
            let src = root.join(format!("src{n}"));
            fs::create_dir_all(&src).unwrap();
            fs::write(src.join(format!("{n}.txt")), "own").unwrap();
            let base = mirror_job(&src, &root.join("dst"));
            MirrorJob { id: format!("mirror-{n}"), delete_extra: false, last_run_epoch: Some(1), ..base }
        };
        (root.clone(), job(1), job(2))
    }

    #[test]
    fn a_folder_of_another_job_is_asked_about_even_after_earlier_runs() {
        let (root, first, second) = sharing("mirror-foreign");
        run(&first, None, &[]).unwrap();
        fs::write(root.join("src2/1.txt"), "something else").unwrap();
        let Ok(Run::Review(review)) = run(&second, None, &[]) else { panic!("replaced it") };
        assert_eq!((review.remove, review.replace), (0, 1));
        assert_eq!(read(root.join("dst/1.txt")), "own");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn jobs_that_only_copy_can_share_a_folder() {
        let (root, first, second) = sharing("mirror-shared");
        run(&first, None, &[]).unwrap();
        run(&second, None, &[]).unwrap();
        // Each updates its own files without asking, whoever ran last.
        for (job, file) in [(&first, "1.txt"), (&second, "2.txt"), (&first, "1.txt")] {
            let grown = read(Path::new(&job.source).join(file)) + " and more";
            fs::write(Path::new(&job.source).join(file), &grown).unwrap();
            run(job, None, &[]).unwrap();
            assert_eq!(read(root.join("dst").join(file)), grown);
        }
        // A third one that also deletes would take their files, however few they are.
        let third = MirrorJob { id: "mirror-3".into(), delete_extra: true, ..first.clone() };
        assert!(matches!(run(&third, None, &[]), Ok(Run::Review(_))));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_run_that_could_not_read_everything_does_not_take_over_a_shared_folder() {
        use std::os::unix::fs::PermissionsExt;
        let (root, first, second) = sharing("mirror-partial");
        let (theirs, mine) = (root.join("src1/sub"), root.join("src2/sub"));
        for dir in [&theirs, &mine] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(theirs.join("own.txt"), "of the first job").unwrap();
        run(&first, None, &[]).unwrap();
        fs::rename(root.join("dst/1.txt"), root.join("src2/1.txt")).unwrap();

        // Nothing to ask about, because nobody knows yet what `sub` holds in this source.
        let second = MirrorJob { delete_extra: true, ..second };
        fs::set_permissions(&mine, fs::Permissions::from_mode(0o000)).unwrap();
        let unreadable = fs::read_dir(&mine).is_err();
        let ran = run(&second, None, &[]);
        fs::set_permissions(&mine, fs::Permissions::from_mode(0o700)).unwrap();
        // Root reads everything.
        if unreadable {
            assert!(matches!(ran, Ok(Run::Done { deleted: 0, .. })), "{ran:?}");
            assert!(matches!(run(&second, None, &[]), Ok(Run::Review(_))), "it took the folder over");
            assert_eq!(read(root.join("dst/sub/own.txt")), "of the first job");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_whose_replacement_cannot_be_read_stays() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_dir("mirror-unread-file");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("docs")).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(src.join("docs/only.txt"), "only").unwrap();
        let job = mirror_job(&src, &dst);
        run(&job, None, &[]).unwrap();

        fs::remove_dir_all(src.join("docs")).unwrap();
        fs::write(src.join("docs"), "a file now").unwrap();
        fs::set_permissions(src.join("docs"), fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads everything.
        if fs::File::open(src.join("docs")).is_err() {
            let ran = run(&job, None, &[]);
            assert!(matches!(ran, Ok(Run::Done { deleted: 0, .. })), "{ran:?}");
            assert_eq!(read(dst.join("docs/only.txt")), "only");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_first_run_that_fails_does_not_make_the_folder_its_own() {
        use std::os::unix::fs::PermissionsExt;
        let (root, job) = populated("mirror-half");
        let Ok(Run::Review(review)) = run(&job, None, &[]) else { panic!("no review") };
        let album = root.join("dst/album");
        fs::set_permissions(&album, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = run(&job, Some(&review), &[]).is_err();
        fs::set_permissions(&album, fs::Permissions::from_mode(0o700)).unwrap();
        // Root may delete it anyway.
        if failed {
            assert!(
                matches!(run(&job, None, &[]), Ok(Run::Review(_))),
                "it was agreed to once, not for good"
            );
            assert_eq!(read(album.join("photo.jpg")), "only copy");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_source_with_nothing_to_mirror_does_not_empty_the_target() {
        let root = tmp_dir("mirror-marker-only");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let job = mirror_job(&src, &dst);
        run(&job, None, &[]).unwrap();
        // The source is a mirror itself and lost its files, but not the marker.
        fs::rename(src.join("a.txt"), src.join(MARKER)).unwrap();
        std::os::unix::fs::symlink("/", src.join("link")).unwrap();
        assert!(run(&job, None, &[]).unwrap_err().contains("source folder is empty"));
        assert!(dst.join("a.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_empty_source_is_no_problem_while_nothing_would_be_removed() {
        let root = tmp_dir("mirror-both-empty");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        let job = mirror_job(&src, &dst);
        for _ in 0..2 {
            assert_eq!(run(&job, None, &[]), Ok(done(0, 0)));
        }
        fs::create_dir_all(dst.join("albums")).unwrap();
        assert!(run(&job, None, &[]).unwrap_err().contains("source folder is empty"));
        assert!(dst.join("albums").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn folders_made_by_a_restore_are_not_extra() {
        let root = tmp_dir("mirror-restores");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        let job = mirror_job(&src, &dst);
        run(&job, None, &[]).unwrap();
        let kept = ["replaced-1766000000", "restored-1766000000-2", "sub/my docs-replaced-1766000000"];
        let extra = ["docs-restored-2024-01-02", "restored-", "unreplaced-1766000000"];
        for folder in kept.iter().chain(&extra) {
            fs::create_dir_all(dst.join(folder)).unwrap();
            fs::write(dst.join(folder).join("notes.txt"), "only copy").unwrap();
        }
        // Three files and the three folders they were in.
        assert_eq!(run(&job, None, &[]), Ok(done(0, 6)));
        for folder in kept {
            assert_eq!(read(dst.join(folder).join("notes.txt")), "only copy", "{folder}");
        }
        for folder in extra {
            assert!(!dst.join(folder).exists(), "{folder}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_source_that_goes_away_during_a_run_does_not_empty_the_target() {
        let root = tmp_dir("mirror-gone");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(dst.join("b.txt"), "b").unwrap();
        let plan = Plan::new(&src, &dst, true).unwrap();
        // An unplugged drive leaves an empty folder, or none.
        fs::remove_file(src.join("a.txt")).unwrap();
        assert!(plan.apply(&src, &dst).unwrap_err().contains("source folder is empty"));
        fs::remove_dir(&src).unwrap();
        assert!(plan.apply(&src, &dst).is_err());
        assert_eq!(read(dst.join("b.txt")), "b");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_plan_made_while_the_source_was_empty_removes_nothing() {
        let root = tmp_dir("mirror-back");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("a.txt"), "a").unwrap();
        let plan = Plan::new(&src, &dst, true).unwrap();
        // The drive is back, and the plan still counts its files as gone.
        fs::write(src.join("a.txt"), "a").unwrap();
        assert!(plan.apply(&src, &dst).is_err_and(|e| e.contains("source folder is empty")));
        assert_eq!(read(dst.join("a.txt")), "a");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn marking_a_folder_does_not_write_through_a_link() {
        let root = tmp_dir("mirror-tmp-link");
        let (src, dst) = (root.join("src"), root.join("dst"));
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::write(root.join("mine"), "outside the target").unwrap();
        std::os::unix::fs::symlink(root.join("mine"), dst.join(".skysworthlabs-mirror.tmp")).unwrap();
        let job = MirrorJob { delete_extra: false, ..mirror_job(&src, &dst) };
        run(&job, None, &[]).unwrap();
        assert_eq!(read(root.join("mine")), "outside the target");
        assert_eq!(owners(&dst), Some(vec!["mirror-1".to_string()]));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_that_cannot_be_read_does_not_stop_the_mirror() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp_dir("mirror-lost-found");
        let (src, dst) = (root.join("src"), root.join("dst"));
        let locked = dst.join("lost+found");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&locked).unwrap();
        fs::write(src.join("a.txt"), "a").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&locked).is_err() {
            assert_eq!(run(&mirror_job(&src, &dst), None, &[]), Ok(done(1, 0)));
            assert!(locked.exists());
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        let _ = fs::remove_dir_all(&root);
    }
}
