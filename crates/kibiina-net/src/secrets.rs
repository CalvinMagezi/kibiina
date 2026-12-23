//! The link secrets a hub accepts: the newest one and a few before it, so a
//! device that was switched off while the secret changed can still connect once
//! and learn the new one (ADR-0043).
//!
//! Each secret carries a number, the count of removals it was drawn after. An
//! admin device that is behind cannot put an older one back in front.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use kibiina_core::hex;

/// How many earlier secrets a hub keeps beside the newest.
pub const MAX_OLDER: usize = 8;

const MAGIC: &str = "kibiina-hub-secrets 1";

#[derive(Debug, PartialEq, Eq)]
pub enum SecretsError {
    /// The hub already holds one drawn after more removals.
    Stale { held: u64 },
    /// The hub could not write the file.
    Save,
}

/// Newest first, each with the number of removals it was drawn after.
type Ring = Vec<(u64, [u8; 32])>;

pub struct Secrets {
    /// The file and the hub key it belongs to.
    at: Option<(PathBuf, [u8; 32])>,
    ring: RwLock<Ring>,
}

impl Secrets {
    pub fn in_memory(first: [u8; 32]) -> Self {
        Self {
            at: None,
            ring: RwLock::new(vec![(0, first)]),
        }
    }

    /// Load the secrets kept at `path` for the hub with this public key. With no
    /// file, or one left by another hub key, `first` is the only secret.
    pub fn open(
        path: impl Into<PathBuf>,
        hub_public: [u8; 32],
        first: [u8; 32],
    ) -> io::Result<Self> {
        let path = path.into();
        let ring = match fs::read_to_string(&path) {
            Ok(t) => parse(&t, &hub_public)
                .map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        Ok(Self {
            at: Some((path, hub_public)),
            ring: RwLock::new(ring.unwrap_or_else(|| vec![(0, first)])),
        })
    }

    /// The secret the link line carries now.
    pub fn newest(&self) -> [u8; 32] {
        self.ring.read().unwrap()[0].1
    }

    /// Every secret the hub answers to, newest first.
    pub fn all(&self) -> Vec<[u8; 32]> {
        self.ring.read().unwrap().iter().map(|(_, s)| *s).collect()
    }

    /// Put a new secret in front. `Ok(false)` when it is already held.
    pub fn add(&self, removals: u64, secret: [u8; 32]) -> Result<bool, SecretsError> {
        let mut ring = self.ring.write().unwrap();
        if ring.iter().any(|(_, s)| *s == secret) {
            return Ok(false);
        }
        let held = ring[0].0;
        if removals < held {
            return Err(SecretsError::Stale { held });
        }
        let mut next = ring.clone();
        next.insert(0, (removals, secret));
        next.truncate(1 + MAX_OLDER);
        self.save(&next).map_err(|_| SecretsError::Save)?;
        *ring = next;
        Ok(true)
    }

    /// Forget every secret and take this one: the link line leaked, and no
    /// member can carry the news, so every device links again.
    pub fn reset(&self, secret: [u8; 32]) -> io::Result<()> {
        let mut ring = self.ring.write().unwrap();
        let next = vec![(ring[0].0, secret)];
        self.save(&next)?;
        *ring = next;
        Ok(())
    }

    fn save(&self, ring: &Ring) -> io::Result<()> {
        let Some((path, hub)) = &self.at else {
            return Ok(());
        };
        let mut text = format!("{MAGIC}\nhub {}\n", hex::encode(hub));
        for (n, s) in ring {
            text.push_str(&format!("{n} {}\n", hex::encode(s)));
        }
        write_private(path, &text)
    }
}

/// `None` when the file belongs to another hub key.
fn parse(text: &str, hub_public: &[u8; 32]) -> Result<Option<Ring>, &'static str> {
    const BAD: &str = "the hub's file of secrets is damaged";
    let mut lines = text.lines();
    if lines.next() != Some(MAGIC) {
        return Err(BAD);
    }
    let hub = lines
        .next()
        .and_then(|l| l.strip_prefix("hub "))
        .ok_or(BAD)?;
    if hub != hex::encode(hub_public) {
        return Ok(None);
    }
    let mut ring = Ring::new();
    for line in lines {
        let (n, s) = line.split_once(' ').ok_or(BAD)?;
        ring.push((
            n.parse().map_err(|_| BAD)?,
            hex::decode_array::<32>(s).map_err(|_| BAD)?,
        ));
    }
    if ring.is_empty() || ring.len() > 1 + MAX_OLDER {
        return Err(BAD);
    }
    Ok(Some(ring))
}

/// Written beside and renamed, readable by its owner only.
pub(crate) fn write_private(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp-secrets");
    let _ = fs::remove_file(&tmp);
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kibiina-secrets-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_newest_and_eight_before_it_are_kept() {
        let s = Secrets::in_memory([0; 32]);
        for n in 1..=12u8 {
            assert_eq!(s.add(u64::from(n), [n; 32]), Ok(true));
        }
        let all = s.all();
        assert_eq!(all.len(), 9);
        assert_eq!(all[0], [12; 32]);
        assert_eq!(all[8], [4; 32]);
    }

    #[test]
    fn an_admin_that_is_behind_cannot_put_an_old_secret_in_front() {
        let s = Secrets::in_memory([0; 32]);
        assert_eq!(s.add(2, [2; 32]), Ok(true));
        assert_eq!(s.add(2, [2; 32]), Ok(false));
        assert_eq!(s.add(1, [1; 32]), Err(SecretsError::Stale { held: 2 }));
        // Two admins after the same removals: both are held.
        assert_eq!(s.add(2, [3; 32]), Ok(true));
        assert_eq!(s.all(), vec![[3; 32], [2; 32], [0; 32]]);
    }

    #[test]
    fn they_survive_a_restart_and_a_new_hub_key_starts_over() {
        let d = dir("restart");
        let path = d.join("hub.secrets");
        let s = Secrets::open(&path, [7; 32], [1; 32]).unwrap();
        s.add(1, [2; 32]).unwrap();
        let again = Secrets::open(&path, [7; 32], [1; 32]).unwrap();
        assert_eq!(again.all(), vec![[2; 32], [1; 32]]);
        again.reset([5; 32]).unwrap();
        let third = Secrets::open(&path, [7; 32], [1; 32]).unwrap();
        assert_eq!(third.all(), vec![[5; 32]]);
        // The person deleted hub.channel: a new key, so the old ring is void.
        let fresh = Secrets::open(&path, [8; 32], [9; 32]).unwrap();
        assert_eq!(fresh.all(), vec![[9; 32]]);
        fs::write(&path, "junk").unwrap();
        assert!(Secrets::open(&path, [8; 32], [9; 32]).is_err());
        let _ = fs::remove_dir_all(&d);
    }
}
