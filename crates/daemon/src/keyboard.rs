//! Keyboard lighting. The G512 has no memory for it, so the service keeps it
//! in a file and puts it back on the keyboard when needed.
use serde::{Deserialize, Serialize};
use skysworthlabs_common::KeyboardLighting;
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::lighting;
use skysworthlabs_hidpp::transport::Transport;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

const SCHEMA: u32 = 1;
const MAX_KEYS: usize = 160;

#[derive(Serialize, Deserialize)]
struct Saved {
    schema: u32,
    lighting: KeyboardLighting,
}

pub fn apply<T: Transport>(device: &mut Device<T>, wanted: &KeyboardLighting) -> Result<(), Error> {
    match wanted {
        KeyboardLighting::Default => Ok(()),
        KeyboardLighting::Effect { effect } => lighting::set_effect(device, 0, effect),
        KeyboardLighting::Keys { keys } if keys.len() > MAX_KEYS => Err(Error::Protocol("too many keys")),
        KeyboardLighting::Keys { keys } => lighting::set_keys(device, keys),
    }
}

/// The saved lighting; the default when there is none or it cannot be read.
pub fn load(path: &Path) -> KeyboardLighting {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return KeyboardLighting::Default,
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return KeyboardLighting::Default;
        }
    };
    match serde_json::from_str::<Saved>(&text) {
        Ok(saved) if saved.schema == SCHEMA => saved.lighting,
        _ => {
            eprintln!("ignoring unreadable {}", path.display());
            KeyboardLighting::Default
        }
    }
}

/// Replaces the file in one step, so a crash cannot leave half of it.
pub fn save(path: &Path, lighting: &KeyboardLighting) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    let saved = Saved { schema: SCHEMA, lighting: lighting.clone() };
    file.write_all(&serde_json::to_vec(&saved)?)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}
