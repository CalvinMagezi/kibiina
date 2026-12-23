//! Where the app keeps things on this computer, one place per user.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Overrides the folder, for tests and for trying the app beside a real one.
pub const OVERRIDE: &str = "KIBIINA_APP_DIR";

/// The app's folder. The engine's home is a folder inside it, apart from the
/// command's `~/.kibiina`: moving from the command line is joining the circle
/// as a new device, never copying keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    pub root: PathBuf,
}

impl Dirs {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub fn prefs(&self) -> PathBuf {
        self.root.join("app.json")
    }

    pub fn lock(&self) -> PathBuf {
        self.root.join("app.lock")
    }

    pub fn socket(&self) -> PathBuf {
        self.root.join("app.sock")
    }

    /// The folder for this user, from the variables the system sets.
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(dir) = set(OVERRIDE) {
            return Some(Self::new(dir));
        }
        let root = if cfg!(windows) {
            // Local, not roaming: a circle belongs to this computer.
            set("LOCALAPPDATA")?.join("Kibiina")
        } else if cfg!(target_os = "macos") {
            set("HOME")?.join("Library/Application Support/Kibiina")
        } else {
            set("XDG_DATA_HOME")
                .or_else(|| Some(set("HOME")?.join(".local/share")))?
                .join("kibiina-app")
        };
        Some(Self::new(root))
    }

    /// Make the folder, readable by its owner only where the system has modes.
    pub fn make(&self) -> std::io::Result<()> {
        make_private(&self.root)
    }
}

fn make_private(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_wins_and_nothing_set_is_nowhere() {
        let d = Dirs::from_env(|n| (n == OVERRIDE).then(|| "/tmp/example".into())).unwrap();
        assert_eq!(d.home(), Path::new("/tmp/example/home"));
        assert_eq!(Dirs::from_env(|_| None), None);
    }
}
