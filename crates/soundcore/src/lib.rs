//! Soundcore Space Q45 (A3040) client over Bluetooth Classic RFCOMM.
pub mod protocol;
pub mod rfcomm;

use protocol::{
    build_packet, parse_a3040_state, parse_packet, parse_paired_devices, A3040State, AmbientMode,
    AmbientState, Packet, PairedDevice, ProtocolError, CMD_GET_PAIRED_DEVICES, CMD_GET_STATE,
    CMD_SET_AMBIENT, DEFAULT_RFCOMM_CHANNEL,
};
use rfcomm::{RfcommStream, TransportError};
use std::fmt;
use std::time::Duration;

const IO_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug)]
pub enum Error {
    Transport(TransportError),
    Protocol(ProtocolError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "{e}"),
            Self::Protocol(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<TransportError> for Error {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl From<ProtocolError> for Error {
    fn from(e: ProtocolError) -> Self {
        Self::Protocol(e)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Q45Snapshot {
    pub state: A3040State,
    pub paired_devices: Vec<PairedDevice>,
}

pub fn read_q45_snapshot(mac: &str) -> Result<Q45Snapshot, Error> {
    let stream = RfcommStream::connect(mac, DEFAULT_RFCOMM_CHANNEL, IO_TIMEOUT)?;
    let state_pkt = exchange(&stream, CMD_GET_STATE.0, CMD_GET_STATE.1, &[])?;
    let state = parse_a3040_state(&state_pkt.payload)?;
    let paired_devices = match exchange(&stream, CMD_GET_PAIRED_DEVICES.0, CMD_GET_PAIRED_DEVICES.1, &[]) {
        Ok(pkt) => parse_paired_devices(&pkt.payload),
        Err(_) => Vec::new(),
    };
    Ok(Q45Snapshot { state, paired_devices })
}

pub fn set_q45_ambient_mode(mac: &str, mode: AmbientMode) -> Result<A3040State, Error> {
    let stream = RfcommStream::connect(mac, DEFAULT_RFCOMM_CHANNEL, IO_TIMEOUT)?;
    let current = parse_a3040_state(&exchange(&stream, CMD_GET_STATE.0, CMD_GET_STATE.1, &[])?.payload)?;
    let next = AmbientState { mode, ..current.ambient };
    let cmd = build_packet(CMD_SET_AMBIENT.0, CMD_SET_AMBIENT.1, &next.to_bytes());
    stream.send_all(&cmd)?;
    let mut buf = [0u8; 256];
    let _ = stream.recv_some(&mut buf);
    let refreshed = parse_a3040_state(&exchange(&stream, CMD_GET_STATE.0, CMD_GET_STATE.1, &[])?.payload)?;
    Ok(refreshed)
}

fn exchange(stream: &RfcommStream, group: u8, cmd: u8, payload: &[u8]) -> Result<Packet, Error> {
    let req = build_packet(group, cmd, payload);
    stream.send_all(&req)?;
    let mut buf = [0u8; 1024];
    let n = stream.recv_some(&mut buf)?;
    Ok(parse_packet(&buf[..n])?)
}
