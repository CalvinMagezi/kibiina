//! One app per user. A second start asks the first to open its window and ends.
//!
//! The lock is a file lock, which the system lets go of however the process
//! ends. The "open" knock goes over a local socket (a named pipe on Windows).
//! Nothing listens on a network port. All a knock can do is open this user's
//! own window, so it carries no secret and needs none.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::thread;

use crate::paths::Dirs;

/// Held while this process is the app.
#[derive(Debug)]
pub struct Instance {
    _lock: File,
}

/// Become the app, or `None` when one runs already.
pub fn claim(dirs: &Dirs) -> io::Result<Option<Instance>> {
    dirs.make()?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dirs.lock())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Instance { _lock: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// What another start of the app may ask of the running one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Knock {
    /// Show the window.
    Open,
    /// End, so that an install can take its place.
    Exit,
}

const OPEN: &[u8; 5] = b"open\n";
const EXIT: &[u8; 5] = b"exit\n";

#[cfg(unix)]
mod socket {
    use std::io;
    use std::os::unix::net::{UnixListener, UnixStream};

    use crate::paths::Dirs;

    pub(super) type Listener = UnixListener;

    /// Call only while holding the lock: it removes a socket left behind.
    pub(super) fn listen(dirs: &Dirs) -> io::Result<Listener> {
        let _ = std::fs::remove_file(dirs.socket());
        UnixListener::bind(dirs.socket())
    }

    pub(super) fn accept(l: &Listener) -> io::Result<UnixStream> {
        Ok(l.accept()?.0)
    }

    pub(super) fn connect(dirs: &Dirs) -> io::Result<UnixStream> {
        UnixStream::connect(dirs.socket())
    }
}

#[cfg(windows)]
mod socket {
    use std::io;

    use interprocess::local_socket::prelude::*;
    use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Name};

    use crate::paths::Dirs;

    pub(super) type Listener = LocalSocketListener;

    /// Pipe names are shared by everyone on the computer, so the name is made
    /// from the folder, which is per user.
    fn name(dirs: &Dirs) -> io::Result<Name<'static>> {
        format!(
            "kibiina-app-{:016x}",
            super::fnv(&dirs.root.to_string_lossy())
        )
        .to_ns_name::<GenericNamespaced>()
    }

    pub(super) fn listen(dirs: &Dirs) -> io::Result<Listener> {
        ListenerOptions::new().name(name(dirs)?).create_sync()
    }

    pub(super) fn accept(l: &Listener) -> io::Result<LocalSocketStream> {
        l.accept()
    }

    pub(super) fn connect(dirs: &Dirs) -> io::Result<LocalSocketStream> {
        LocalSocketStream::connect(name(dirs)?)
    }
}

/// A short, stable name for a path. Not a safety measure.
#[cfg(any(windows, test))]
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Call `heard` each time another start of the app knocks. Call only while
/// holding the [`Instance`].
pub fn listen(dirs: &Dirs, heard: impl Fn(Knock) + Send + 'static) -> io::Result<()> {
    let listener = socket::listen(dirs)?;
    thread::Builder::new()
        .name("kibiina-knock".into())
        .spawn(move || {
            loop {
                let Ok(mut stream) = socket::accept(&listener) else {
                    // Do not spin if the socket breaks.
                    thread::sleep(std::time::Duration::from_secs(5));
                    continue;
                };
                let mut got = [0u8; 5];
                if stream.read_exact(&mut got).is_ok() {
                    match &got {
                        OPEN => heard(Knock::Open),
                        EXIT => heard(Knock::Exit),
                        _ => {}
                    }
                }
            }
        })?;
    Ok(())
}

fn say(dirs: &Dirs, what: &[u8]) -> io::Result<()> {
    let mut stream = socket::connect(dirs)?;
    stream.write_all(what)?;
    stream.flush()
}

/// Ask the running app to open its window.
pub fn knock(dirs: &Dirs) -> io::Result<()> {
    say(dirs, OPEN)
}

/// Ask the running app to end.
pub fn ask_to_exit(dirs: &Dirs) -> io::Result<()> {
    say(dirs, EXIT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn a_second_start_knocks_on_the_first() {
        let root = std::env::temp_dir().join(format!("kib-inst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dirs = Dirs::new(&root);
        let first = claim(&dirs).unwrap().unwrap();
        assert!(claim(&dirs).unwrap().is_none());
        let (tx, rx) = mpsc::channel();
        listen(&dirs, move |k| tx.send(k).unwrap()).unwrap();
        knock(&dirs).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Knock::Open
        );
        ask_to_exit(&dirs).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Knock::Exit
        );
        drop(first);
        assert!(claim(&dirs).unwrap().is_some());
        std::fs::remove_dir_all(&root).unwrap();
        assert_ne!(fnv("a"), fnv("b"));
    }
}
