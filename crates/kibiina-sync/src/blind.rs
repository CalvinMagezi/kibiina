//! Blind stores: write once, read, list. Nothing else.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The name breaks the naming rules. Never touches the disk.
    BadName(String),
    Io(String),
}

impl core::fmt::Display for StoreError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            StoreError::BadName(n) => write!(f, "bad store name: {n}"),
            StoreError::Io(e) => write!(f, "store i/o error: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        StoreError::Io(e.to_string())
    }
}

/// The smallest thing a circle can be stored on.
pub trait BlindStore {
    /// Write `bytes` under `name` unless the name is taken. Returns `true`
    /// when this call wrote it. Existing names are never changed.
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError>;

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError>;

    /// Every name that starts with `prefix`, sorted.
    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError>;

    /// The names that start with `prefix` and sort after `after`, sorted. A store
    /// that can answer this without sending the names before `after` saves a
    /// slow link most of a listing (G-151). The default lists everything and
    /// filters, so every store stays correct.
    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        Ok(self
            .list(prefix)?
            .into_iter()
            .filter(|n| n.as_str() > after)
            .collect())
    }
}

/// A borrowed store is a store, so two devices can share one in a test.
impl<T: BlindStore + ?Sized> BlindStore for &T {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        (**self).put_if_absent(name, bytes)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        (**self).get(name)
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        (**self).list(prefix)
    }

    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        (**self).list_after(prefix, after)
    }
}

const MAX_NAME_LEN: usize = 200;

/// Names are `/`-separated segments of `a-z 0-9 . _ -`. No segment is empty
/// or starts with a dot. That rules out `..`, hidden files and the temporary
/// files this module uses, and keeps names portable across file systems.
pub fn validate_name(name: &str) -> Result<(), StoreError> {
    let bad = || StoreError::BadName(name.to_string());
    if name.is_empty() || name.len() > MAX_NAME_LEN {
        return Err(bad());
    }
    for seg in name.split('/') {
        if seg.is_empty() || seg.starts_with('.') {
            return Err(bad());
        }
        let ok = seg.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
        });
        if !ok {
            return Err(bad());
        }
    }
    Ok(())
}

/// A blind store in a folder. Works on a laptop, an external disk, a synced
/// folder or a mounted share. Writes are atomic through a hard link, so a
/// reader never sees half a segment. File systems without hard links
/// (some FAT variants) are not supported yet.
#[derive(Debug, Clone)]
pub struct DirBlindStore {
    root: PathBuf,
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

impl DirBlindStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path_of(&self, name: &str) -> PathBuf {
        let mut p = self.root.clone();
        for seg in name.split('/') {
            p.push(seg);
        }
        p
    }
}

impl BlindStore for DirBlindStore {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        validate_name(name)?;
        let target = self.path_of(name);
        let dir = target
            .parent()
            .ok_or_else(|| StoreError::BadName(name.to_string()))?;
        fs::create_dir_all(dir)?;
        // A name made fresh and never opened through a link, so a file planted
        // beside the segments cannot make us write somewhere else (G-133).
        let (tmp, mut f) = loop {
            let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".tmp-{}-{n}", std::process::id()));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
            {
                Ok(f) => break (tmp, f),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        drop(f);
        let linked = fs::hard_link(&tmp, &target);
        let _ = fs::remove_file(&tmp);
        match linked {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        validate_name(name)?;
        match fs::read(self.path_of(name)) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        let dir_part = match prefix.rfind('/') {
            Some(i) => &prefix[..i],
            None => "",
        };
        if !dir_part.is_empty() {
            validate_name(dir_part)?;
        }
        let start = if dir_part.is_empty() {
            self.root.clone()
        } else {
            self.path_of(dir_part)
        };
        let mut names = Vec::new();
        walk(&start, dir_part, &mut names)?;
        names.retain(|n| n.starts_with(prefix));
        names.sort();
        Ok(names)
    }
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) -> Result<(), StoreError> {
    let read = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for item in read {
        let item = item?;
        let file_name = item.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if file_name.starts_with('.') {
            continue;
        }
        let name = if rel.is_empty() {
            file_name.to_string()
        } else {
            format!("{rel}/{file_name}")
        };
        let kind = item.file_type()?;
        if kind.is_dir() {
            walk(&item.path(), &name, out)?;
        } else if kind.is_file() {
            out.push(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let p = std::env::temp_dir()
                .join(format!("kibiina-test-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names_are_checked() {
        for ok in [
            "a",
            "a/b",
            "abc/def/0000000000000001-0000000000000002.seg",
            "x_y-z.1",
        ] {
            assert!(validate_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "/a",
            "a/",
            "a//b",
            "../a",
            "a/../b",
            ".hidden",
            "a/.b",
            "A",
            "a b",
            "a\\b",
            "caf\u{e9}",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name(&"a".repeat(201)).is_err());
    }

    #[test]
    fn put_get_list_and_never_overwrite() {
        let tmp = TempDir::new("blind");
        let s = DirBlindStore::new(&tmp.0);
        assert_eq!(s.get("c1/a1/seg1").unwrap(), None);
        assert!(s.put_if_absent("c1/a1/seg1", b"one").unwrap());
        assert!(
            !s.put_if_absent("c1/a1/seg1", b"two").unwrap(),
            "second write loses"
        );
        assert_eq!(s.get("c1/a1/seg1").unwrap().as_deref(), Some(&b"one"[..]));
        assert!(s.put_if_absent("c1/a1/seg2", b"three").unwrap());
        assert!(s.put_if_absent("c1/a2/seg1", b"four").unwrap());
        assert_eq!(
            s.list("c1/a1/").unwrap(),
            vec!["c1/a1/seg1".to_string(), "c1/a1/seg2".to_string()]
        );
        assert_eq!(s.list("c1/").unwrap().len(), 3);
        assert_eq!(s.list("").unwrap().len(), 3);
        assert!(s.list("nothing/here/").unwrap().is_empty());
    }

    #[test]
    fn bad_names_never_reach_the_disk() {
        let tmp = TempDir::new("badname");
        let s = DirBlindStore::new(&tmp.0);
        assert!(matches!(
            s.put_if_absent("../escape", b"x"),
            Err(StoreError::BadName(_))
        ));
        assert!(matches!(s.get("../escape"), Err(StoreError::BadName(_))));
        assert!(s.list("").unwrap().is_empty());
    }

    #[test]
    fn leftover_temp_files_are_not_listed() {
        let tmp = TempDir::new("tmpfiles");
        let s = DirBlindStore::new(&tmp.0);
        s.put_if_absent("c/a/s1", b"x").unwrap();
        fs::write(tmp.0.join("c").join("a").join(".tmp-1-1"), b"partial").unwrap();
        assert_eq!(s.list("c/").unwrap(), vec!["c/a/s1".to_string()]);
    }
}

/// A blind store in memory. For tests, the simulator and tools that want no
/// disk. Same contract as the folder store.
#[derive(Debug, Default)]
pub struct MemBlindStore {
    files: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>,
}

impl MemBlindStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Names held, for tests that inspect what a store can see.
    pub fn names(&self) -> Vec<String> {
        self.files.lock().expect("lock").keys().cloned().collect()
    }

    /// Replace bytes under a name. Only for tests that play a bad store.
    pub fn tamper(&self, name: &str, bytes: Vec<u8>) {
        self.files
            .lock()
            .expect("lock")
            .insert(name.to_string(), bytes);
    }

    /// Remove a name. Only for tests that play a store that loses a segment.
    pub fn lose(&self, name: &str) {
        self.files.lock().expect("lock").remove(name);
    }
}

impl BlindStore for MemBlindStore {
    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        validate_name(name)?;
        let mut f = self.files.lock().expect("lock");
        if f.contains_key(name) {
            return Ok(false);
        }
        f.insert(name.to_string(), bytes.to_vec());
        Ok(true)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        validate_name(name)?;
        Ok(self.files.lock().expect("lock").get(name).cloned())
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        Ok(self
            .files
            .lock()
            .expect("lock")
            .keys()
            .filter(|k| k.starts_with(prefix))
            .cloned()
            .collect())
    }
}
