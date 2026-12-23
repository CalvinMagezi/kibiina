//! Addresses where a hub has answered before (ADR-0052). The link line says
//! where the hub was; a router changes that. An address goes in only after the
//! secure hello worked there, so the list holds nothing a stranger chose. It
//! stays on this device: it is not part of the circle and not in any bundle.

use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use kibiina_core::hex;

const MAGIC: &str = "kibiina-hub-addresses 1";
/// Home, the shed, a phone's hotspot and a few more.
const MAX: usize = 8;

/// The addresses of one hub, kept in one file.
#[derive(Debug, Clone)]
pub struct AddressBook {
    path: PathBuf,
    hub_public: [u8; 32],
}

impl AddressBook {
    pub fn new(path: impl Into<PathBuf>, hub_public: [u8; 32]) -> Self {
        Self {
            path: path.into(),
            hub_public,
        }
    }

    /// The last address that worked first. Empty when there is no file, it
    /// belongs to another hub, or it cannot be read: these are hints.
    pub fn load(&self) -> Vec<SocketAddr> {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        let mut lines = text.lines();
        let hub = format!("hub {}", hex::encode(&self.hub_public));
        if lines.next() != Some(MAGIC) || lines.next() != Some(hub.as_str()) {
            return Vec::new();
        }
        lines.filter_map(|l| l.parse().ok()).take(MAX).collect()
    }

    /// The hub answered at `at`. Writes only when that changes the list, so a
    /// sync every minute does not wear a cheap phone's storage.
    pub fn remember(&self, at: SocketAddr) {
        let mut list = self.load();
        if list.first() == Some(&at) {
            return;
        }
        list.retain(|a| *a != at);
        list.insert(0, at);
        list.truncate(MAX);
        let mut text = format!("{MAGIC}\nhub {}\n", hex::encode(&self.hub_public));
        for a in list {
            text.push_str(&format!("{a}\n"));
        }
        let _ = write_private(&self.path, &text);
    }

    /// Forget everything: the person gave a new line.
    pub fn forget(path: &Path) {
        let _ = fs::remove_file(path);
    }
}

/// Written beside and renamed, readable by its owner only.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&tmp)?.write_all(text.as_bytes())?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn keeps_the_last_good_one_first_and_only_for_its_hub() {
        let dir = std::env::temp_dir().join(format!("kibiina-book-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.seen");
        let book = AddressBook::new(&path, [1; 32]);
        assert!(book.load().is_empty());
        book.remember(at("192.168.1.5:8787"));
        // A link-local address keeps the interface it was heard on.
        book.remember(at("[fe80::1%3]:8787"));
        book.remember(at("192.168.1.5:8787"));
        assert_eq!(
            book.load(),
            [at("192.168.1.5:8787"), at("[fe80::1%3]:8787")]
        );
        for n in 1..=20 {
            book.remember(at(&format!("10.0.0.{n}:8787")));
        }
        let got = book.load();
        assert_eq!((got.len(), got[0]), (MAX, at("10.0.0.20:8787")));
        assert!(AddressBook::new(&path, [2; 32]).load().is_empty());
        fs::write(&path, "junk\n1.2.3.4:5\n").unwrap();
        assert!(book.load().is_empty());
        AddressBook::forget(&path);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
