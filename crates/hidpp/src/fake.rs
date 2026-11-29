//! Simulated devices for tests. The mouse holds memory captured from a real G502.
use crate::frame::SOFTWARE_ID;
use crate::transport::Transport;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DIRECTORY: &[u8] = include_bytes!("../tests/fixtures/sector-0000.bin");
const PROFILE_2: &[u8] = include_bytes!("../tests/fixtures/sector-0002.bin");
const PROFILE_3: &[u8] = include_bytes!("../tests/fixtures/sector-0003.bin");
/// Feature IDs by index.
const FEATURES: &[u16] = &[0x0000, 0x0001, 0x0003, 0x0005, 0x2201, 0x8060, 0x8100, 0x8070];
const MOUSE_EFFECTS: &[u16] = &[0x00, 0x01, 0x0A, 0x03];
const NAME: &[u8] = b"G502 HERO Gaming Mouse";
const KEYBOARD_FEATURES: &[u16] = &[0x0000, 0x0001, 0x0005, 0x8070, 0x8080];
const KEYBOARD_NAME: &[u8] = b"G512 RGB";
/// The G512's effect list, in its order.
const KEYBOARD_EFFECTS: &[u16] = &[0x00, 0x01, 0x0A, 0x03, 0x04, 0x05, 0x0B];

/// What the simulated keyboard has been told to show.
#[derive(Debug, Default)]
pub struct KeyboardLog {
    pub effects: Vec<Vec<u8>>,
    /// Number of keys in each per-key report.
    pub batches: Vec<usize>,
    pub keys: BTreeMap<u8, [u8; 3]>,
    pub commits: usize,
}

pub struct FakeDevice {
    sectors: HashMap<u16, Vec<u8>>,
    sector_size: u16,
    active: u16,
    mode: u8,
    /// (sector, offset, remaining bytes) of the write in progress.
    write: Option<(u16, usize, usize)>,
    writes: usize,
    ignore_writes: bool,
    unplugged: bool,
    pending: VecDeque<Vec<u8>>,
    /// Present when this is the keyboard.
    keyboard: Option<Arc<Mutex<KeyboardLog>>>,
    software_lights: bool,
    /// (zone, effect index) pairs set live.
    live_effects: Vec<(u8, u8)>,
    activations: Vec<u16>,
}

impl Default for FakeDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeDevice {
    pub fn new() -> Self {
        Self::with_sector_size(256)
    }

    pub fn with_sector_size(sector_size: u16) -> Self {
        let mut sectors = HashMap::new();
        for n in (0..16).chain(0x0101..=0x0105) {
            let source = match n {
                0 => DIRECTORY,
                3 => PROFILE_3,
                1..=5 => PROFILE_2,
                _ => &[],
            };
            let mut data = source.to_vec();
            data.resize(usize::from(sector_size), 0xFF);
            sectors.insert(n, data);
        }
        Self {
            sectors,
            sector_size,
            active: 2,
            mode: 1,
            write: None,
            writes: 0,
            ignore_writes: false,
            unplugged: false,
            pending: VecDeque::new(),
            keyboard: None,
            software_lights: false,
            live_effects: Vec::new(),
            activations: Vec::new(),
        }
    }

    pub fn keyboard() -> (Self, Arc<Mutex<KeyboardLog>>) {
        let log = Arc::default();
        (Self::keyboard_logging_to(Arc::clone(&log)), log)
    }

    pub fn keyboard_logging_to(log: Arc<Mutex<KeyboardLog>>) -> Self {
        Self { keyboard: Some(log), ..Self::new() }
    }

    fn features(&self) -> &'static [u16] {
        if self.keyboard.is_some() {
            KEYBOARD_FEATURES
        } else {
            FEATURES
        }
    }

    pub fn software_lights(&self) -> bool {
        self.software_lights
    }
    pub fn live_effects(&self) -> Vec<(u8, u8)> {
        self.live_effects.clone()
    }
    /// Sectors selected as the active profile, in order.
    pub fn activations(&self) -> Vec<u16> {
        self.activations.clone()
    }

    pub fn sector(&self, n: u16) -> Vec<u8> {
        self.sectors[&n].clone()
    }
    /// Number of completed memory writes.
    pub fn writes(&self) -> usize {
        self.writes
    }
    pub fn ignore_writes(&mut self) {
        self.ignore_writes = true;
    }
    pub fn unplug(&mut self) {
        self.unplugged = true;
    }

    /// Returns reply parameters, or a HID++ error code.
    fn answer(&mut self, feature: u16, function: u8, p: &[u8]) -> Result<Vec<u8>, u8> {
        let word = |i: usize| u16::from_be_bytes([p[i], p[i + 1]]);
        if let Some(log) = &self.keyboard {
            let mut log = log.lock().map_err(|_| 4)?;
            match (feature, function) {
                (0x0001, 0) => return Ok(vec![KEYBOARD_FEATURES.len() as u8 - 1]),
                (0x0001, 1) => {
                    return Ok(KEYBOARD_FEATURES.get(usize::from(p[0])).ok_or(2)?.to_be_bytes().to_vec())
                }
                (0x0005, 0) => return Ok(vec![KEYBOARD_NAME.len() as u8]),
                (0x0005, 1) => return Ok(KEYBOARD_NAME[usize::from(p[0])..].to_vec()),
                (0x0005, 2) => return Ok(vec![0]),
                (0x8070, 1) => return Ok(vec![p[0], 0, 1, KEYBOARD_EFFECTS.len() as u8]),
                (0x8070, 2) => {
                    let [h, l] = KEYBOARD_EFFECTS.get(usize::from(p[1])).ok_or(2)?.to_be_bytes();
                    return Ok(vec![p[0], p[1], h, l]);
                }
                (0x8070, 3) => {
                    log.effects.push(p.to_vec());
                    return Ok(vec![]);
                }
                (0x8080, 3) => {
                    let count = usize::from(p[3]);
                    log.batches.push(count);
                    for k in p[4..4 + count * 4].chunks(4) {
                        log.keys.insert(k[0], [k[1], k[2], k[3]]);
                    }
                    return Ok(vec![]);
                }
                (0x8080, 5) => {
                    log.commits += 1;
                    return Ok(vec![]);
                }
                (0x0000, 0) => {}
                _ => return Err(7),
            }
        }
        let features = self.features();
        Ok(match (feature, function) {
            (0x0000, 0) => vec![features.iter().position(|f| *f == word(0)).unwrap_or(0) as u8],
            (0x0001, 0) => vec![FEATURES.len() as u8 - 1],
            (0x0001, 1) => FEATURES.get(usize::from(p[0])).ok_or(2)?.to_be_bytes().to_vec(),
            (0x0003, 0) => vec![1, 0x0A, 0x0B, 0x0C, 0x0D],
            (0x0003, 1) => vec![0, b'U', b'1', b' ', 0x27, 0x03, 0x00, 0x10],
            (0x0005, 0) => vec![NAME.len() as u8],
            (0x0005, 1) => NAME[usize::from(p[0])..].iter().take(16).copied().collect(),
            (0x0005, 2) => vec![3],
            (0x2201, 1) if p[2] == 0 => vec![0, 0x00, 0x64, 0xE0, 0x32, 0x64, 0x00, 0, 0],
            (0x2201, 2) => vec![0, 0x06, 0x40, 0x09, 0x60],
            (0x8060, 0) => vec![0x8B],
            (0x8060, 1) => vec![1],
            (0x8100, 0) => {
                let [h, l] = self.sector_size.to_be_bytes();
                vec![1, 2, 1, 5, 5, 11, 16, h, l, 0x0A]
            }
            (0x8100, 1) => {
                self.mode = p[0];
                vec![]
            }
            (0x8100, 2) => vec![self.mode],
            (0x8070, 1) => vec![p[0], 0, 1, MOUSE_EFFECTS.len() as u8],
            (0x8070, 2) => {
                let [h, l] = MOUSE_EFFECTS.get(usize::from(p[1])).ok_or(2)?.to_be_bytes();
                vec![p[0], p[1], h, l]
            }
            (0x8070, 3) => {
                if !self.software_lights {
                    return Err(5);
                }
                self.live_effects.push((p[0], p[1]));
                vec![]
            }
            (0x8070, 8) => {
                self.software_lights = p[0] != 0;
                vec![]
            }
            (0x8100, 3) => {
                self.activations.push(word(0));
                self.active = word(0);
                vec![]
            }
            (0x8100, 4) => self.active.to_be_bytes().to_vec(),
            (0x8100, 5) => {
                let (sector, offset) = (word(0), usize::from(word(2)));
                self.sectors.get(&sector).and_then(|s| s.get(offset..offset + 16)).ok_or(2)?.to_vec()
            }
            (0x8100, 6) => {
                self.write = Some((word(0), usize::from(word(2)), usize::from(word(4))));
                vec![]
            }
            (0x8100, 7) => {
                let (sector, offset, left) = self.write.ok_or(5)?;
                let n = left.min(16);
                if !self.ignore_writes {
                    let target = self.sectors.get_mut(&sector).ok_or(2)?;
                    target.get_mut(offset..offset + n).ok_or(3)?.copy_from_slice(&p[..n]);
                }
                self.write = Some((sector, offset + n, left - n));
                vec![]
            }
            (0x8100, 8) => {
                let (_, _, left) = self.write.take().ok_or(5)?;
                if left != 0 {
                    return Err(5);
                }
                self.writes += 1;
                vec![]
            }
            _ => return Err(7),
        })
    }
}

impl Transport for FakeDevice {
    fn send(&mut self, report: &[u8]) -> io::Result<()> {
        if self.unplugged {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let (index, tag) = (report[2], report[3]);
        assert_eq!(tag & 0x0F, SOFTWARE_ID);
        let answer = match self.features().get(usize::from(index)) {
            Some(feature) => self.answer(*feature, tag >> 4, &report[4..]),
            None => Err(6),
        };
        let mut reply = match answer {
            Ok(data) => [vec![0x11, 0xFF, index, tag], data].concat(),
            Err(code) => vec![0x11, 0xFF, 0xFF, index, tag, code],
        };
        reply.resize(20, 0);
        self.pending.push_back(reply);
        Ok(())
    }

    fn recv(&mut self, _timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        Ok(self.pending.pop_front())
    }
}
