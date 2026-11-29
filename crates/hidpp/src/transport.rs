use std::collections::VecDeque;
use std::io;
use std::time::Duration;

/// Moves raw HID reports to and from one device.
pub trait Transport {
    fn send(&mut self, report: &[u8]) -> io::Result<()>;
    /// `Ok(None)` means nothing arrived within `timeout`.
    fn recv(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>>;
}

/// Scripted transport for tests: each `send` releases the next batch of replies.
#[derive(Default)]
pub struct MockTransport {
    script: VecDeque<Vec<Vec<u8>>>,
    pending: VecDeque<Vec<u8>>,
    sent: Vec<Vec<u8>>,
    disconnected: bool,
}

impl MockTransport {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn respond(&mut self, reports: Vec<Vec<u8>>) {
        self.script.push_back(reports);
    }
    pub fn disconnect(&mut self) {
        self.disconnected = true;
    }
    pub fn sent(&self) -> &[Vec<u8>] {
        &self.sent
    }
}

impl Transport for MockTransport {
    fn send(&mut self, report: &[u8]) -> io::Result<()> {
        if self.disconnected {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.sent.push(report.to_vec());
        self.pending.extend(self.script.pop_front().unwrap_or_default());
        Ok(())
    }
    fn recv(&mut self, _timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        Ok(self.pending.pop_front())
    }
}

/// Wraps a transport and keeps a hex log of the traffic, for fixtures.
pub struct Recording<T> {
    pub inner: T,
    pub log: Vec<String>,
}

impl<T> Recording<T> {
    pub fn new(inner: T) -> Self {
        Self { inner, log: Vec::new() }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl<T: Transport> Transport for Recording<T> {
    fn send(&mut self, report: &[u8]) -> io::Result<()> {
        self.log.push(format!("> {}", hex(report)));
        self.inner.send(report)
    }
    fn recv(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let report = self.inner.recv(timeout)?;
        // Only vendor reports: never write ordinary key presses into a log.
        if let Some(r) = report.as_deref().filter(|r| matches!(r.first(), Some(0x10..=0x12))) {
            self.log.push(format!("< {}", hex(r)));
        }
        Ok(report)
    }
}
