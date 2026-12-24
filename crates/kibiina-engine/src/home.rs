//! One engine holds one home. What the engine keeps there besides the circle:
//! the person's choices, the data used today, the kept folders and whether the
//! words were written down.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_sync::{place, private};

use crate::json::Json;
use crate::schedule::Choices;

const LOCK: &str = "engine.lock";
const STATE: &str = "engine.json";

/// The lock on a home, held while it lives. The system lets go of it when the
/// process ends, however it ends.
#[derive(Debug)]
pub struct HomeLock {
    _file: File,
}

/// Take the home, or fail because another engine holds it.
pub fn lock(home: &Path) -> io::Result<HomeLock> {
    private::make_dir(home)?;
    let mut o = OpenOptions::new();
    o.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    #[cfg(windows)]
    {
        // Nobody else may open it while this process has it.
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(0);
    }
    let file = o.open(home.join(LOCK))?;
    #[cfg(unix)]
    rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive)?;
    Ok(HomeLock { _file: file })
}

/// What the engine remembers between runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub choices: Choices,
    /// The day `today_bytes` counts, in days since 1970 (UTC).
    pub day: u64,
    pub today_bytes: u64,
    pub total_bytes: u64,
    /// Folders kept from this device, newest last.
    pub folders: Vec<String>,
    /// New words were shown and nobody has said they wrote them down.
    pub words_unchecked: bool,
    /// This device keeps for the circle, and starts again when the engine does.
    pub keeper: Option<KeeperChoice>,
}

/// What the person chose when they turned the keeper on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeeperChoice {
    /// Others on the same network can reach it.
    pub lan: bool,
    /// The most it stores. 0 is the hub's own default.
    pub limit_bytes: u64,
}

pub fn today() -> u64 {
    now_ms() / 86_400_000
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

impl State {
    /// Read what is there. A missing or damaged file is a fresh start: nothing
    /// in it is needed to keep records safe.
    pub fn read(home: &Path) -> Self {
        let Some(v) = fs::read_to_string(home.join(STATE))
            .ok()
            .and_then(|t| Json::parse(&t).ok())
        else {
            return Self::default();
        };
        let num = |k: &str| {
            v.get(k)
                .and_then(Json::as_int)
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0)
        };
        let flag = |k: &str| v.get(k).and_then(Json::as_bool).unwrap_or(false);
        let folders = match v.get("folders") {
            Some(Json::Arr(a)) => a
                .iter()
                .filter_map(|f| f.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            choices: Choices {
                wifi_only: flag("wifi_only"),
                daily_limit_bytes: num("daily_limit_bytes"),
                paused: flag("paused"),
            },
            day: num("day"),
            today_bytes: num("today_bytes"),
            total_bytes: num("total_bytes"),
            folders,
            words_unchecked: flag("words_unchecked"),
            keeper: flag("keeper").then(|| KeeperChoice {
                lan: flag("keeper_lan"),
                limit_bytes: num("keeper_limit_bytes"),
            }),
        }
    }

    /// Write it beside and rename, so a reader never sees half of it.
    pub fn write(&self, home: &Path) -> io::Result<()> {
        let int = |n: u64| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let keeper = self.keeper.unwrap_or(KeeperChoice {
            lan: false,
            limit_bytes: 0,
        });
        let v = Json::obj([
            ("keeper", Json::Bool(self.keeper.is_some())),
            ("keeper_lan", Json::Bool(keeper.lan)),
            ("keeper_limit_bytes", int(keeper.limit_bytes)),
            ("wifi_only", Json::Bool(self.choices.wifi_only)),
            ("daily_limit_bytes", int(self.choices.daily_limit_bytes)),
            ("paused", Json::Bool(self.choices.paused)),
            ("day", int(self.day)),
            ("today_bytes", int(self.today_bytes)),
            ("total_bytes", int(self.total_bytes)),
            (
                "folders",
                Json::Arr(self.folders.iter().map(Json::str).collect()),
            ),
            ("words_unchecked", Json::Bool(self.words_unchecked)),
        ]);
        let tmp: PathBuf = home.join(format!("{STATE}.tmp-{}", std::process::id()));
        write_owner_only(&tmp, v.to_string().as_bytes())?;
        place::replace(&tmp, &home.join(STATE))
    }

    /// Bytes used with a keeper today.
    pub fn used_today(&self) -> u64 {
        if self.day == today() {
            self.today_bytes
        } else {
            0
        }
    }

    pub fn add_used(&mut self, bytes: u64) {
        self.today_bytes = self.used_today().saturating_add(bytes);
        self.day = today();
        self.total_bytes = self.total_bytes.saturating_add(bytes);
    }
}

/// Make a file only its owner can read, replacing one that is there.
pub(crate) fn write_owner_only(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut f = private::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Like [`write_owner_only`], for a file in a place the person chose, such as
/// a stick. A drive that cannot keep other people out does not stop the write.
pub(crate) fn write_carried(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let mut f = private::create_carried(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Everything Kibiina writes in a home. Deleting this device's copy removes
/// these and nothing else, so a home that holds other files keeps them.
pub const OWN_FILES: &[&str] = &[
    "device.key",
    "state.db",
    "state.db-wal",
    "state.db-shm",
    "data-used",
    "hub.box",
    "hub.channel",
    "hub.kem",
    "hub.pq",
    "hub.roster",
    "hub.secrets",
    "hub.shares",
    "hub.token",
    "hub.secret-applied",
    "hub-link.token",
    "hub-link.older",
    "hub-link.applied",
    "hub-link.line",
    "hub-roster.sent",
    "hub-secret.sent",
    "hub.seen",
    STATE,
];
pub const OWN_FOLDERS: &[&str] = &[
    "chunks",
    "pictures",
    "apps",
    "updates",
    "hub-store",
    "kept-base",
    "kept-told",
];

/// Delete this device's records and keys. The lock file stays, and is let go of
/// when the engine ends.
pub fn delete_own(home: &Path) -> io::Result<()> {
    let gone = |r: io::Result<()>| match r {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    for name in OWN_FOLDERS {
        let path = home.join(name);
        // Some of these names are files (`kept-base`), and removing one as a
        // folder would stop the whole delete (G-630).
        gone(match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(&path),
            Ok(_) => fs::remove_file(&path),
            Err(e) => Err(e),
        })?;
    }
    // The key last, so a stop half way leaves a home that still opens.
    for name in OWN_FILES.iter().rev() {
        gone(fs::remove_file(home.join(name)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kibiina-home-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_second_engine_cannot_take_the_home() {
        let d = dir("lock");
        let first = lock(&d).unwrap();
        assert!(lock(&d).is_err());
        drop(first);
        assert!(lock(&d).is_ok());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn choices_and_counts_are_kept_and_a_damaged_file_is_a_fresh_start() {
        let d = dir("state");
        fs::create_dir_all(&d).unwrap();
        let mut s = State::default();
        s.choices.wifi_only = true;
        s.choices.daily_limit_bytes = 5;
        s.add_used(3);
        s.folders.push("/tmp/example".into());
        s.words_unchecked = true;
        s.write(&d).unwrap();
        assert_eq!(State::read(&d), s);
        assert_eq!(s.used_today(), 3);
        s.day -= 1;
        assert_eq!(s.used_today(), 0);
        fs::write(d.join(STATE), "{half").unwrap();
        assert_eq!(State::read(&d), State::default());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn deleting_leaves_files_that_are_not_ours() {
        let d = dir("delete");
        fs::create_dir_all(d.join("chunks/0")).unwrap();
        fs::write(d.join("device.key"), "x").unwrap();
        fs::write(d.join("holiday.jpg"), "x").unwrap();
        // Written once a folder is kept: files among the folder names (G-630).
        fs::write(d.join("kept-base"), "x").unwrap();
        fs::write(d.join("kept-told"), "x").unwrap();
        delete_own(&d).unwrap();
        assert!(!d.join("device.key").exists() && !d.join("chunks").exists());
        assert!(!d.join("kept-base").exists() && !d.join("kept-told").exists());
        assert!(d.join("holiday.jpg").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
