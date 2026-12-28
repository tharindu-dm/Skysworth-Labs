//! The files the daemon remembers its choices in.
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// `None` if nothing was saved yet. A file that cannot be read or is not `usable` is moved out
/// of the way, because the next save would replace it; the error says where it is now.
pub fn load<T: DeserializeOwned>(path: &Path, usable: impl Fn(&T) -> bool) -> Result<Option<T>, String> {
    let read = fs::read(path);
    if matches!(&read, Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return Ok(None);
    }
    let saved = read.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).filter(usable);
    if saved.is_some() {
        return Ok(saved);
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let aside_at = |at: u64| {
        let mut aside = path.as_os_str().to_owned();
        aside.push(format!(".bad-{at}"));
        aside
    };
    // Never in place of one that is kept already.
    let aside = (now..).map(aside_at).find(|aside| !Path::new(aside).exists()).unwrap_or_default();
    let told = match fs::rename(path, &aside) {
        Ok(()) => format!("{} could not be read and is now {}", path.display(), aside.to_string_lossy()),
        Err(e) => format!("{} could not be read or set aside: {e}", path.display()),
    };
    eprintln!("{told}");
    Err(told)
}

/// A damaged file that [`load`] moved out of the way earlier, even before a restart.
pub fn set_aside(path: &Path) -> Option<PathBuf> {
    let name = format!("{}.bad-", path.file_name()?.to_str()?);
    let files = std::fs::read_dir(path.parent()?).ok()?.flatten();
    files.filter(|f| f.file_name().to_string_lossy().starts_with(&name)).map(|f| f.path()).max()
}

pub fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    write_whole(path, &serde_json::to_vec_pretty(value)?)
}

/// Writes a file so that it is either the old one or the new one, never a part.
pub fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    // Made anew, so a link left under that name is not written through.
    let _ = fs::remove_file(&tmp);
    let mut file = File::create_new(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_damaged_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("sl-saved-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("choices.json");
        for damaged in ["one", "two", "three"] {
            fs::write(&path, damaged).unwrap();
            load::<bool>(&path, |_| true).unwrap_err();
        }
        let files = fs::read_dir(&dir).unwrap().flatten();
        let mut kept: Vec<_> = files.map(|f| fs::read_to_string(f.path()).unwrap()).collect();
        kept.sort();
        assert_eq!(kept, ["one", "three", "two"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
