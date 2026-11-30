use skysworthlabs_daemon::data_path;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

fn base() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skysworthlabs-paths-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_location_when_nothing_exists() {
    let base = base();
    assert_eq!(data_path(&base, "backups"), base.join("skysworthlabs/backups"));
}

#[test]
fn old_location_while_only_it_exists() {
    let base = base();
    fs::create_dir_all(base.join("localhub/backups")).unwrap();
    assert_eq!(data_path(&base, "backups"), base.join("localhub/backups"));
}

#[test]
fn new_location_wins_once_it_exists() {
    let base = base();
    fs::create_dir_all(base.join("localhub/backups")).unwrap();
    fs::create_dir_all(base.join("skysworthlabs/backups")).unwrap();
    assert_eq!(data_path(&base, "backups"), base.join("skysworthlabs/backups"));
}

#[test]
fn works_for_a_single_file() {
    let base = base();
    fs::create_dir_all(base.join("localhub")).unwrap();
    fs::write(base.join("localhub/keyboard.json"), "{}").unwrap();
    assert_eq!(data_path(&base, "keyboard.json"), base.join("localhub/keyboard.json"));
}

#[test]
fn old_location_prefers_victuslabs_over_localhub() {
    let base = base();
    fs::create_dir_all(base.join("localhub/backups")).unwrap();
    fs::create_dir_all(base.join("victuslabs/backups")).unwrap();
    assert_eq!(data_path(&base, "backups"), base.join("victuslabs/backups"));
}

#[test]
fn old_location_prefers_strikelabs_over_older_names() {
    let base = base();
    fs::create_dir_all(base.join("victuslabs/backups")).unwrap();
    fs::create_dir_all(base.join("strikelabs/backups")).unwrap();
    assert_eq!(data_path(&base, "backups"), base.join("strikelabs/backups"));
}
