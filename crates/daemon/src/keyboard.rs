//! Keyboard lighting. The G512 has no memory for it, so the service keeps it
//! in a file and puts it back on the keyboard when needed.
use crate::saved;
use serde::{Deserialize, Serialize};
use skysworthlabs_common::KeyboardLighting;
use skysworthlabs_hidpp::device::{Device, Error};
use skysworthlabs_hidpp::lighting;
use skysworthlabs_hidpp::transport::Transport;
use std::io;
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
    let saved = saved::load(path, |s: &Saved| s.schema == SCHEMA);
    saved.ok().flatten().map_or(KeyboardLighting::Default, |s| s.lighting)
}

pub fn save(path: &Path, lighting: &KeyboardLighting) -> io::Result<()> {
    saved::save(path, &Saved { schema: SCHEMA, lighting: lighting.clone() })
}
