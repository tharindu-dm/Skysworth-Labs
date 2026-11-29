//! One window per user: a later start hands its request to the running one.
use std::fs::{self, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread;
use std::time::Duration;

/// Longest accepted request line, in bytes.
const LIMIT: u64 = 1100;

/// What a start asks of the window. The string is a Wayland activation token,
/// without which a window may not bring itself to the front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Show(Option<String>),
    Toggle(Option<String>),
}

impl Request {
    pub fn encode(&self) -> String {
        let (word, token) = match self {
            Self::Show(token) => ("show", token),
            Self::Toggle(token) => ("toggle", token),
        };
        match token {
            Some(token) => format!("{word} {token}\n"),
            None => format!("{word}\n"),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        if line.len() as u64 > LIMIT {
            return None;
        }
        let mut words = line.strip_suffix('\n').unwrap_or(line).split(' ');
        let word = words.next()?;
        let token = match words.next() {
            Some(t) if !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()) => Some(t.to_string()),
            Some(_) => return None,
            None => None,
        };
        if words.next().is_some() {
            return None;
        }
        match word {
            "show" => Some(Self::Show(token)),
            "toggle" => Some(Self::Toggle(token)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Show,
    Hide,
}

/// Toggling hides a window only when the person is looking at it.
pub fn decide(request: &Request, visible: bool, focused: bool) -> Action {
    match request {
        Request::Toggle(_) if visible && focused => Action::Hide,
        _ => Action::Show,
    }
}

pub enum Claim {
    /// Another window is running and has received the request.
    Handed,
    /// This is the only window; serve this socket.
    Ours(UnixListener),
}

pub fn claim(socket: &Path, request: &Request) -> io::Result<Claim> {
    if let Ok(mut running) = UnixStream::connect(socket) {
        running.set_write_timeout(Some(Duration::from_secs(2)))?;
        running.write_all(request.encode().as_bytes())?;
        return Ok(Claim::Handed);
    }
    // Nobody answers: what is there was left by a crash.
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    Ok(Claim::Ours(listener))
}

/// Passes every request from later starts to `handle`, in the background.
pub fn serve(listener: UnixListener, handle: impl Fn(Request) + Send + 'static) {
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let read = stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .and_then(|()| BufReader::new(stream.take(LIMIT + 1)).read_line(&mut line));
            if let (Ok(_), Some(request)) = (read, Request::parse(&line)) {
                handle(request);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    fn socket() -> PathBuf {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sl-ui-{}-{n}.sock", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn requests_survive_the_socket() {
        for request in [
            Request::Show(None),
            Request::Toggle(None),
            Request::Show(Some("kwin-12".into())),
            Request::Toggle(Some("a/b+c=".into())),
        ] {
            assert_eq!(Request::parse(&request.encode()), Some(request));
        }
    }

    #[test]
    fn nonsense_is_ignored() {
        let long = format!("show {}", "x".repeat(2000));
        for line in ["", "\n", "quit\n", "show a b\n", "toggle \u{7}\n", long.as_str()] {
            assert_eq!(Request::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn show_always_shows() {
        for (visible, focused) in [(false, false), (true, false), (true, true)] {
            assert_eq!(decide(&Request::Show(None), visible, focused), Action::Show);
        }
    }

    #[test]
    fn toggle_hides_only_what_is_in_front() {
        let toggle = Request::Toggle(None);
        assert_eq!(decide(&toggle, true, true), Action::Hide);
        assert_eq!(decide(&toggle, true, false), Action::Show);
        assert_eq!(decide(&toggle, false, false), Action::Show);
        assert_eq!(decide(&toggle, false, true), Action::Show);
    }

    #[test]
    fn the_first_start_owns_the_socket_privately() {
        let path = socket();
        assert!(matches!(claim(&path, &Request::Show(None)).unwrap(), Claim::Ours(_)));
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_leftover_socket_does_not_block_a_start() {
        let path = socket();
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        assert!(matches!(claim(&path, &Request::Show(None)).unwrap(), Claim::Ours(_)));
    }

    #[test]
    fn a_second_start_hands_over_to_the_first() {
        let path = socket();
        let Claim::Ours(listener) = claim(&path, &Request::Show(None)).unwrap() else {
            panic!("first start")
        };
        let (sender, received) = mpsc::channel();
        serve(listener, move |request| sender.send(request).unwrap());
        // Garbage from some other client must not stop the service.
        UnixStream::connect(&path).unwrap().write_all(b"\xff\xfe nonsense\n").unwrap();
        let second = Request::Toggle(Some("token-1".into()));
        assert!(matches!(claim(&path, &second).unwrap(), Claim::Handed));
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), second);
    }
}
