//! Files and folders that only their owner may read (G-133, G-261, ADR-0059).
//!
//! On Unix this is the file mode: 0600 for a file, 0700 for a folder. Windows
//! has no mode. It has a list of who may do what (the ACL), which a new file
//! takes from its folder. Here a secret gets a list of its own that names this
//! person and the system, and nobody else. The list is set with `icacls`, the
//! tool Windows ships, because the calls behind it need unsafe code and our
//! crates have none.
//!
//! A new secret file is opened so that no one else can open it while this
//! process holds it, and its list is set before anything is written to it, so
//! there is no moment when another account can read the secret.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

/// Make the folder, and every folder above it, if it is not there. The folder
/// is closed to other people if this call made it or found it empty. A folder
/// that already holds things is left as it is: it may be someone's whole disk.
pub fn make_dir(dir: &Path) -> io::Result<()> {
    imp::make_dir(dir)
}

/// Close a folder that the caller has just made.
pub fn close_dir(dir: &Path) -> io::Result<()> {
    imp::close_dir(dir)
}

/// Make a new private file. It fails if the name is taken.
pub fn create_new(path: &Path) -> io::Result<File> {
    imp::open(
        path,
        OpenOptions::new().write(true).create_new(true),
        Must::Close,
    )
}

/// Make a private file, or empty the one that is there and close it.
pub fn create(path: &Path) -> io::Result<File> {
    imp::open(
        path,
        OpenOptions::new().write(true).create(true).truncate(true),
        Must::Close,
    )
}

/// Like [`create`], for a file the person asked to have somewhere of their own
/// choosing, such as a code to carry on a USB stick. A drive that cannot keep
/// other people out (FAT, some network shares) does not stop the write.
pub fn create_carried(path: &Path) -> io::Result<File> {
    imp::open(
        path,
        OpenOptions::new().write(true).create(true).truncate(true),
        Must::Try,
    )
}

/// Make sure the file is there and private, without touching what it holds.
pub fn touch(path: &Path) -> io::Result<()> {
    imp::open(
        path,
        OpenOptions::new().write(true).create(true).truncate(false),
        Must::Close,
    )
    .map(drop)
}

/// Close a file that is there and open to other people, in a closed folder or
/// not. Nothing is done to a file that is already private.
pub fn close_again(path: &Path) -> io::Result<()> {
    imp::close_again(path)
}

/// Can other people read or change this? `None` when the system cannot say.
pub fn too_open(path: &Path) -> Option<bool> {
    imp::too_open(path)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Must {
    /// Fail if the file cannot be closed to others.
    Close,
    /// Close it where the drive can.
    Try,
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

    pub(super) fn make_dir(dir: &Path) -> io::Result<()> {
        if dir.exists() {
            return Ok(());
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        // The mode above is narrowed by the umask: say it outright.
        close_dir(dir)
    }

    pub(super) fn close_dir(dir: &Path) -> io::Result<()> {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }

    pub(super) fn open(path: &Path, how: &mut OpenOptions, must: Must) -> io::Result<File> {
        let f = how.mode(0o600).open(path)?;
        // A file that was already there keeps its old mode: tighten it.
        let closed = f.set_permissions(fs::Permissions::from_mode(0o600));
        if must == Must::Close {
            closed?;
        }
        Ok(f)
    }

    pub(super) fn close_again(path: &Path) -> io::Result<()> {
        if too_open(path) == Some(true) {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    pub(super) fn too_open(path: &Path) -> Option<bool> {
        let mode = fs::metadata(path).ok()?.permissions().mode();
        Some(mode & 0o077 != 0)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::BTreeSet;
    use std::ffi::OsStr;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::PathBuf;
    use std::process::{Command, Output};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};

    /// Folders this process has already seen to be private, so that writing a
    /// file in one does not start a program each time.
    static PRIVATE_DIRS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    /// The same for files that were there when this process first opened them.
    static PRIVATE_FILES: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

    pub(super) fn make_dir(dir: &Path) -> io::Result<()> {
        let fresh = !dir.exists() || fs::read_dir(dir)?.next().is_none();
        fs::create_dir_all(dir)?;
        if fresh {
            close_dir(dir)?;
        }
        Ok(())
    }

    pub(super) fn close_dir(dir: &Path) -> io::Result<()> {
        // Reset first: an empty folder that was there may name other people
        // itself, and narrowing alone would leave those entries.
        restrict(dir, true, true)?;
        remember(dir);
        Ok(())
    }

    pub(super) fn open(path: &Path, how: &mut OpenOptions, must: Must) -> io::Result<File> {
        let existed = fs::symlink_metadata(path).is_ok();
        if !existed {
            // No sharing: until this handle is closed nobody else can open the
            // file for reading or writing. Changing who may is still allowed.
            how.share_mode(0);
        }
        let f = how.open(path)?;
        // In a private folder a new file is private from the start. A file that
        // was there may name other people itself, whatever its folder says, so
        // it is looked at, once in a process.
        let closed = if existed {
            close_if_open(path)
        } else if dir_is_private(path) {
            Ok(())
        } else {
            restrict(path, false, false)
        };
        if must == Must::Close {
            closed?;
        }
        Ok(f)
    }

    /// Close a file that is there, if it is open to other people.
    fn close_if_open(path: &Path) -> io::Result<()> {
        let full = std::path::absolute(path)?;
        let seen = || PRIVATE_FILES.lock().unwrap_or_else(|p| p.into_inner());
        if seen().contains(&full) {
            return Ok(());
        }
        match too_open(&full) {
            Some(true) => restrict(&full, false, true)?,
            Some(false) => {}
            // Nothing to learn here (a drive with no lists): ask again.
            None => return Ok(()),
        }
        seen().insert(full);
        Ok(())
    }

    pub(super) fn close_again(path: &Path) -> io::Result<()> {
        close_if_open(path)
    }

    fn parent_of(path: &Path) -> Option<PathBuf> {
        let full = std::path::absolute(path).ok()?;
        full.parent().map(Path::to_path_buf)
    }

    fn remember(dir: &Path) {
        if let Ok(full) = std::path::absolute(dir) {
            PRIVATE_DIRS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(full);
        }
    }

    fn dir_is_private(path: &Path) -> bool {
        let Some(dir) = parent_of(path) else {
            return false;
        };
        let known = PRIVATE_DIRS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains(&dir);
        if known {
            return true;
        }
        let private = too_open(&dir) == Some(false);
        if private {
            remember(&dir);
        }
        private
    }

    /// A program that ships with Windows, by its full path so that nothing
    /// else with the same name is run in its place.
    fn system(exe: &str) -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Path::new(&root).join("System32").join(exe)
    }

    fn run(exe: &str, args: &[&OsStr]) -> io::Result<Output> {
        let out = Command::new(system(exe)).args(args).output()?;
        if out.status.success() {
            return Ok(out);
        }
        let said = if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        };
        Err(io::Error::other(format!(
            "{exe} failed: {}",
            String::from_utf8_lossy(said).trim()
        )))
    }

    /// This account's identifier, which `icacls` takes in every language.
    fn me() -> Option<&'static str> {
        static SID: OnceLock<Option<String>> = OnceLock::new();
        SID.get_or_init(|| {
            let args = ["/user", "/fo", "csv", "/nh"].map(OsStr::new);
            let out = run("whoami.exe", &args).ok()?;
            super::sddl::sid_from_whoami(&String::from_utf8_lossy(&out.stdout))
        })
        .as_deref()
    }

    /// Leave only this account and the system on the list.
    fn restrict(path: &Path, dir: bool, had_list: bool) -> io::Result<()> {
        let not_closed = |why: io::Error| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "cannot keep other people out of {} (a FAT drive or a network share cannot): {why}",
                    path.display()
                ),
            )
        };
        let me = me().ok_or_else(|| not_closed(io::Error::other("whoami did not answer")))?;
        // `icacls` reads a leading `/` as a switch, so give it the whole path.
        let full = std::path::absolute(path)?;
        if had_list {
            // Drop entries someone added by hand before narrowing the list.
            run("icacls.exe", &[full.as_os_str(), OsStr::new("/reset")]).map_err(not_closed)?;
        }
        let inherit = if dir { "(OI)(CI)" } else { "" };
        let mine = format!("*{me}:{inherit}F");
        let system = format!("*S-1-5-18:{inherit}F");
        run(
            "icacls.exe",
            &[
                full.as_os_str(),
                OsStr::new("/inheritance:r"),
                OsStr::new("/grant:r"),
                OsStr::new(&mine),
                OsStr::new(&system),
            ],
        )
        .map_err(not_closed)?;
        Ok(())
    }

    pub(super) fn too_open(path: &Path) -> Option<bool> {
        static N: AtomicU64 = AtomicU64::new(0);
        let me = me()?;
        let full = std::path::absolute(path).ok()?;
        let saved = std::env::temp_dir().join(format!(
            "kibiina-acl-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let done = run(
            "icacls.exe",
            &[full.as_os_str(), OsStr::new("/save"), saved.as_os_str()],
        );
        let bytes = fs::read(&saved);
        let _ = fs::remove_file(&saved);
        done.ok()?;
        super::sddl::others_allowed(&super::sddl::utf16(&bytes.ok()?), me)
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use super::*;

    pub(super) fn make_dir(dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)
    }

    pub(super) fn close_dir(_dir: &Path) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn open(path: &Path, how: &mut OpenOptions, _must: Must) -> io::Result<File> {
        how.open(path)
    }

    pub(super) fn close_again(_path: &Path) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn too_open(_path: &Path) -> Option<bool> {
        None
    }
}

/// Reading what Windows says about a file's list. Plain text in, plain answer
/// out, so it is tested on every system.
#[cfg(any(windows, test))]
mod sddl {
    /// The account identifier in the output of `whoami /user /fo csv /nh`.
    pub(super) fn sid_from_whoami(out: &str) -> Option<String> {
        let last = out.trim().rsplit(',').next()?.trim().trim_matches('"');
        let ok =
            last.starts_with("S-1-") && last[4..].chars().all(|c| c.is_ascii_digit() || c == '-');
        ok.then(|| last.to_string())
    }

    /// The file `icacls /save` writes is UTF-16, low byte first.
    pub(super) fn utf16(bytes: &[u8]) -> String {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    }

    /// Does the list let anyone in besides this account, the system and the
    /// administrators? `None` when there is no list to read in `saved`.
    pub(super) fn others_allowed(saved: &str, me: &str) -> Option<bool> {
        let line = saved.lines().find(|l| l.contains("D:"))?;
        let dacl = &line[line.find("D:")? + 2..];
        if dacl.starts_with("NO_ACCESS_CONTROL") {
            return Some(true);
        }
        // What follows the last entry may be the audit list, `S:`.
        let dacl = dacl.split(")S:").next().unwrap_or(dacl);
        for ace in dacl.split('(').skip(1) {
            let ace = ace.split(')').next().unwrap_or("");
            let fields: Vec<&str> = ace.split(';').collect();
            let (Some(kind), Some(who)) = (fields.first(), fields.get(5)) else {
                return None;
            };
            if !matches!(*kind, "A" | "OA" | "XA" | "ZA") {
                continue;
            }
            // SY system, BA administrators, CO and OW the owner. LA is how
            // Windows writes the built-in administrator, whose number is 500.
            let trusted = *who == me
                || matches!(
                    *who,
                    "SY" | "BA" | "CO" | "OW" | "S-1-5-18" | "S-1-5-32-544" | "S-1-3-4"
                )
                || (*who == "LA" && me.ends_with("-500"));
            if !trusted {
                return Some(true);
            }
        }
        Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    const ME: &str = "S-1-5-21-11-22-33-1001";

    fn tmp(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("kibiina-private-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn the_account_is_read_from_whoami() {
        let out = format!("\"host\\\\a person, with a comma\",\"{ME}\"\r\n");
        assert_eq!(sddl::sid_from_whoami(&out).as_deref(), Some(ME));
        assert_eq!(sddl::sid_from_whoami("nonsense"), None);
        assert_eq!(sddl::sid_from_whoami(""), None);
    }

    #[test]
    fn a_list_with_only_this_account_and_the_system_is_private() {
        let saved = format!("one\r\nD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;{ME})\r\n");
        assert_eq!(sddl::others_allowed(&saved, ME), Some(false));
        // The default list of a folder in a person's own profile.
        let profile = format!("one\nD:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)(A;ID;FA;;;{ME})S:AI\n");
        assert_eq!(sddl::others_allowed(&profile, ME), Some(false));
    }

    #[test]
    fn anyone_else_on_the_list_is_seen() {
        for who in ["WD", "BU", "AU", "S-1-5-21-11-22-33-1002", "LA"] {
            let saved = format!("one\nD:(A;;FA;;;{ME})(A;;0x1200a9;;;{who})\n");
            assert_eq!(sddl::others_allowed(&saved, ME), Some(true), "{who}");
        }
        assert_eq!(
            sddl::others_allowed("one\nD:NO_ACCESS_CONTROL\n", ME),
            Some(true)
        );
        // A refusal is not a way in.
        let denied = format!("one\nD:(D;;FA;;;WD)(A;;FA;;;{ME})\n");
        assert_eq!(sddl::others_allowed(&denied, ME), Some(false));
        let admin = "S-1-5-21-11-22-33-500";
        assert_eq!(
            sddl::others_allowed("one\nD:(A;;FA;;;LA)\n", admin),
            Some(false)
        );
        assert_eq!(sddl::others_allowed("one\n", ME), None);
    }

    #[test]
    fn the_saved_file_is_utf16() {
        let bytes: Vec<u8> = "a\nD:(x)"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(sddl::utf16(&bytes), "a\nD:(x)");
    }

    #[test]
    fn a_private_file_is_written_and_read_back() {
        let t = tmp("write");
        let home = t.join("home");
        make_dir(&home).unwrap();
        let key = home.join("key");
        create_new(&key).unwrap().write_all(b"one").unwrap();
        assert!(create_new(&key).is_err(), "never replaced");
        create(&key).unwrap().write_all(b"two").unwrap();
        touch(&key).unwrap();
        assert_eq!(fs::read(&key).unwrap(), b"two");
        create_carried(&t.join("card"))
            .unwrap()
            .write_all(b"c")
            .unwrap();
        // Under Wine `icacls` answers nothing, so there is nothing to check.
        for p in [&home, &key, &t.join("card")] {
            assert_ne!(too_open(p), Some(true), "{}", p.display());
        }
        let _ = fs::remove_dir_all(&t);
    }

    /// The proof on a real Windows: a file that everyone may read is seen as
    /// such, and writing a secret over it closes it.
    #[cfg(windows)]
    #[test]
    fn a_file_opened_to_everyone_is_seen_and_closed() {
        let t = tmp("open");
        let card = t.join("card");
        fs::write(&card, b"old").unwrap();
        let everyone = std::process::Command::new("icacls")
            .arg(&card)
            .args(["/grant", "*S-1-1-0:F"])
            .output()
            .unwrap();
        assert!(everyone.status.success());
        if too_open(&card).is_none() {
            eprintln!("skipped: icacls cannot save a list here (Wine)");
            return;
        }
        assert_eq!(too_open(&card), Some(true));
        create(&card).unwrap().write_all(b"words").unwrap();
        assert_eq!(too_open(&card), Some(false));
        assert_eq!(fs::read(&card).unwrap(), b"words");

        let shared = t.join("home");
        fs::create_dir(&shared).unwrap();
        assert!(
            std::process::Command::new("icacls")
                .arg(&shared)
                .args(["/grant", "*S-1-1-0:(OI)(CI)F"])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert_eq!(too_open(&shared), Some(true));
        make_dir(&shared).unwrap(); // empty, so it is closed
        assert_eq!(too_open(&shared), Some(false));
        let inside = shared.join("inside");
        fs::write(&inside, b"x").unwrap();
        assert_eq!(too_open(&inside), Some(false), "it takes the folder's list");
        let _ = fs::remove_dir_all(&t);
    }
}
