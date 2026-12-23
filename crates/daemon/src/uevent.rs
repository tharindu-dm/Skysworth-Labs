//! Event-driven Linux kernel uevent (`NETLINK_KOBJECT_UEVENT`) monitor.
//! Replaces periodic `/sys` & `hidraw` polling loops with zero-CPU `epoll` wakeups.
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::io::Interest;

const NETLINK_KOBJECT_UEVENT: i32 = 15;
const UEVENT_GROUPS_KERNEL: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uevent {
    pub action: String,
    pub subsystem: String,
    pub devname: Option<String>,
}

pub struct UeventMonitor {
    fd: AsyncFd<OwnedFd>,
}

impl UeventMonitor {
    pub fn open() -> io::Result<Self> {
        let raw = unsafe {
            libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                NETLINK_KOBJECT_UEVENT,
            )
        };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        addr.nl_groups = UEVENT_GROUPS_KERNEL;
        let rc = unsafe {
            libc::bind(
                fd.as_raw_fd(),
                (&addr as *const libc::sockaddr_nl).cast(),
                std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            )
        };
        if rc < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a live `OwnedFd` created in this function and remains owned by `AsyncFd`.
        let async_fd = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE) }
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Self { fd: async_fd })
    }

    async fn receive(&self) -> io::Result<Uevent> {
        let mut buf = [0u8; 4096];
        loop {
            let mut guard = self.fd.readable().await?;
            let n =
                unsafe { libc::recv(self.fd.get_ref().as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    guard.clear_ready();
                    continue;
                }
                return Err(err);
            }
            if let Some(ev) = parse_uevent(&buf[..n as usize]) {
                return Ok(ev);
            }
        }
    }
}

impl Source for UeventMonitor {
    async fn next_event(&self) -> io::Result<Uevent> {
        self.receive().await
    }
}

/// Where device events come from.
#[allow(async_fn_in_trait)] // Only ever awaited in place.
pub trait Source {
    async fn next_event(&self) -> io::Result<Uevent>;
}

/// What happened, in terms of what the daemon does about it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// A device may have come or gone.
    pub added: bool,
    pub removed: bool,
    /// Drives that changed; `None` stands for all of them.
    pub drives: Vec<Option<String>>,
}

impl Changes {
    fn note(&mut self, event: Uevent) {
        match (event.subsystem.as_str(), event.action.as_str()) {
            ("hidraw" | "usb", "add") => self.added = true,
            ("hidraw" | "usb", "remove") => self.removed = true,
            ("block", _) if !self.drives.contains(&event.devname) => self.drives.push(event.devname),
            _ => {}
        }
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Follows device events for good, whatever happens to the source.
pub struct Watch<S, O> {
    open: O,
    source: Option<S>,
    retry: Duration,
}

/// One plug makes a burst of events: it is over when nothing came for `QUIET`, or after `LONGEST`.
const QUIET: Duration = Duration::from_millis(250);
const LONGEST: Duration = Duration::from_secs(1);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);

impl<S: Source, O: FnMut() -> io::Result<S>> Watch<S, O> {
    pub fn new(mut open: O) -> Self {
        let source = open().inspect_err(|e| eprintln!("cannot watch for devices yet: {e}")).ok();
        Self { open, source, retry: FIRST_RETRY }
    }

    /// Waits for the next changes.
    pub async fn next(&mut self) -> Changes {
        let mut changes = Changes::default();
        while changes.is_empty() {
            self.step(&mut changes).await;
        }
        let rest = async { while tokio::time::timeout(QUIET, self.step(&mut changes)).await.is_ok() {} };
        let _ = tokio::time::timeout(LONGEST, rest).await;
        changes
    }

    async fn step(&mut self, changes: &mut Changes) {
        if let Some(source) = &self.source {
            match source.next_event().await {
                Ok(event) => {
                    self.retry = FIRST_RETRY;
                    changes.note(event);
                }
                Err(e) => {
                    eprintln!("watching for devices failed, starting over: {e}");
                    self.source = None;
                }
            }
            return;
        }
        tokio::time::sleep(self.retry).await;
        self.retry = (self.retry * 2).min(LAST_RETRY);
        if let Ok(source) = (self.open)() {
            self.source = Some(source);
            // Anything may have happened meanwhile.
            *changes = Changes { added: true, removed: changes.removed, drives: vec![None] };
        }
    }
}

pub fn parse_uevent(raw: &[u8]) -> Option<Uevent> {
    let mut action = None;
    let mut subsystem = None;
    let mut devname = None;
    for part in raw.split(|&b| b == 0) {
        let Ok(s) = std::str::from_utf8(part) else {
            continue;
        };
        if let Some(v) = s.strip_prefix("ACTION=") {
            action = Some(v.to_string());
        } else if let Some(v) = s.strip_prefix("SUBSYSTEM=") {
            subsystem = Some(v.to_string());
        } else if let Some(v) = s.strip_prefix("DEVNAME=") {
            devname = Some(v.to_string());
        }
    }
    Some(Uevent { action: action?, subsystem: subsystem?, devname })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::future::Future;

    /// Plays back what it is given, then stays quiet.
    struct Script(RefCell<VecDeque<io::Result<Uevent>>>);

    impl Source for Script {
        async fn next_event(&self) -> io::Result<Uevent> {
            let next = self.0.borrow_mut().pop_front();
            match next {
                Some(event) => event,
                None => std::future::pending().await,
            }
        }
    }

    fn event(action: &str, subsystem: &str, devname: Option<&str>) -> io::Result<Uevent> {
        let (action, subsystem) = (action.into(), subsystem.into());
        Ok(Uevent { action, subsystem, devname: devname.map(Into::into) })
    }

    /// Opens each script in turn; an empty slot is a failure to open.
    fn watch(
        scripts: Vec<Option<Vec<io::Result<Uevent>>>>,
    ) -> Watch<Script, impl FnMut() -> io::Result<Script>> {
        let mut scripts = scripts.into_iter();
        Watch::new(move || match scripts.next().flatten() {
            Some(script) => Ok(Script(RefCell::new(script.into()))),
            None => Err(io::ErrorKind::PermissionDenied.into()),
        })
    }

    fn run<T>(test: impl Future<Output = T>) -> (T, Duration) {
        let rt =
            tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
        rt.block_on(async {
            let start = tokio::time::Instant::now();
            (test.await, start.elapsed())
        })
    }

    #[test]
    fn a_failing_monitor_starts_over_and_looks_for_what_it_missed() {
        // As when more events arrive than the socket holds.
        let overrun = || Err(io::Error::from_raw_os_error(libc::ENOBUFS));
        let mut watch = watch(vec![Some(vec![overrun()]), Some(vec![event("add", "hidraw", None)])]);
        let (first, took) = run(async { watch.next().await });
        assert_eq!(first, Changes { added: true, removed: false, drives: vec![None] });
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    #[test]
    fn a_monitor_that_cannot_open_is_tried_ever_less_often() {
        let mut watch = watch(vec![None, None, None, None, None, None, None, None, Some(vec![])]);
        let (_, took) = run(async { watch.next().await });
        assert!((60..=130).contains(&took.as_secs()), "{took:?}");
    }

    #[test]
    fn one_plug_is_one_change() {
        let burst = ["usb", "usb", "hidraw", "hidraw", "input"].map(|s| event("add", s, None));
        let mut watch = watch(vec![Some(burst.into())]);
        let (changes, _) = run(async { watch.next().await });
        assert_eq!(changes, Changes { added: true, ..Changes::default() });
        let more = run(async { tokio::time::timeout(Duration::from_secs(9), watch.next()).await }).0;
        assert!(more.is_err(), "nothing else happened: {more:?}");
    }

    #[test]
    fn drives_are_named_and_unrelated_events_are_no_change() {
        let mut watch = watch(vec![Some(vec![
            event("change", "power_supply", None),
            event("change", "hidraw", None),
            event("change", "block", Some("sda")),
            event("remove", "usb", None),
        ])]);
        let (changes, _) = run(async { watch.next().await });
        assert_eq!(changes, Changes { added: false, removed: true, drives: vec![Some("sda".into())] });
    }

    #[test]
    fn endless_events_cannot_hold_up_a_change() {
        struct Endless;
        impl Source for Endless {
            async fn next_event(&self) -> io::Result<Uevent> {
                tokio::time::sleep(Duration::from_millis(20)).await;
                event("add", "usb", None)
            }
        }
        let mut watch = Watch::new(|| Ok(Endless));
        assert!(run(async { watch.next().await }).1 < Duration::from_secs(3));
    }

    #[test]
    fn parses_kernel_uevent_fields() {
        let raw = b"add@/devices/pci0/usb3/hidraw/hidraw2\0ACTION=add\0SUBSYSTEM=hidraw\0DEVNAME=hidraw2\0";
        let ev = parse_uevent(raw).unwrap();
        assert_eq!(ev.action, "add");
        assert_eq!(ev.subsystem, "hidraw");
        assert_eq!(ev.devname.as_deref(), Some("hidraw2"));
    }
}
