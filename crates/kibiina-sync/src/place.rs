//! Putting a finished file under a name that is never replaced.
//!
//! The folder store and the hub both write the bytes to a hidden file first
//! and then give them their name in one step, so a reader sees the whole file
//! or nothing, and the first writer of a name keeps it. The best step is a
//! hard link, which fails if the name exists. Some places refuse links: Android
//! does for every app and for Termux (G-270, SELinux), and some FAT and
//! network shares do too. There the step is a claim and a rename:
//!
//! 1. Make `.claim-<name>` with `create_new`. The file system lets exactly one
//!    caller do that, so exactly one caller goes on.
//! 2. With the claim held, look once more that the name is free, then rename
//!    the finished file onto it. A rename is whole or nothing, so a reader
//!    still never sees half a file.
//! 3. Drop the claim.
//!
//! A claim is held for the length of one rename, so a claim that is old and
//! has no file beside it was left by a writer that died, and the next writer
//! takes it over (see [`STALE_CLAIM`] and G-293 for what that cannot promise).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

/// A claim older than this, with no file under the name, was left by a writer
/// that stopped. A live writer holds it for one rename.
pub const STALE_CLAIM: Duration = Duration::from_secs(30);

/// How long a writer that lost the claim waits for the winner to finish.
const WAIT_FOR_WINNER: Duration = Duration::from_millis(500);
const WAIT_STEP: Duration = Duration::from_millis(10);

/// Whether to try a hard link first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Links {
    /// Try a hard link. If the place refuses links for any reason other than
    /// "the name is taken", use the claim and rename.
    #[default]
    Try,
    /// Never try. For a place known to refuse links, and for tests.
    Never,
}

/// Give the finished file `tmp` the name `target`, unless `target` exists.
///
/// `Ok(true)`: the name is now ours. `Ok(false)`: it was already taken and
/// nothing changed. `tmp` is kept on `Ok(false)` and on errors. On `Ok(true)`
/// it may be gone (the rename moved it) or still there (a link): callers
/// remove it either way and ignore "not found". `tmp` and `target` must be on
/// the same file system. The parent folder of `target` must exist.
///
/// An error of kind `WouldBlock` means another writer is placing this name
/// right now and did not finish in half a second: send it again.
pub fn place_new(tmp: &Path, target: &Path, links: Links) -> io::Result<bool> {
    place_with(tmp, target, links, &|a, b| fs::hard_link(a, b))
}

fn place_with(
    tmp: &Path,
    target: &Path,
    links: Links,
    link: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<bool> {
    if links == Links::Try {
        match link(tmp, target) {
            Ok(()) => return Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            // Refused: PermissionDenied on Android, Unsupported on some
            // shares, or something this file system calls by another name.
            // Whatever it was, a claim and a rename will say if the place
            // can be written at all.
            Err(_) => {}
        }
    }
    claim_and_rename(tmp, target)
}

/// Rename `from` onto `to`, replacing what is there. On Windows another
/// program, such as a virus scanner or an indexer, may hold either of them for
/// a moment, and then the rename is refused: wait and try again, for a little
/// over a second in all.
pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    if cfg!(windows) {
        for ms in [1, 4, 10, 25, 50, 100, 200, 400, 400] {
            match fs::rename(from, to) {
                // ERROR_ACCESS_DENIED and ERROR_SHARING_VIOLATION.
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => {
                    thread::sleep(Duration::from_millis(ms));
                }
                done => return done,
            }
        }
    }
    fs::rename(from, to)
}

fn claim_path(target: &Path) -> io::Result<PathBuf> {
    let leaf = target
        .file_name()
        .and_then(|l| l.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    Ok(target.with_file_name(format!(".claim-{leaf}")))
}

fn taken(target: &Path) -> bool {
    fs::symlink_metadata(target).is_ok()
}

fn claim_and_rename(tmp: &Path, target: &Path) -> io::Result<bool> {
    let claim = claim_path(target)?;
    let (mut tries, mut refused) = (0, 0);
    while tries < 3 {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&claim)
        {
            Ok(f) => {
                drop(f);
                // Ours. The name may have been taken between the first look
                // and the claim, so look again with the claim held.
                let placed = if taken(target) {
                    Ok(false)
                } else {
                    replace(tmp, target).map(|()| true)
                };
                let _ = fs::remove_file(&claim);
                return placed;
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if !taken(target) && claim_age(&claim).is_some_and(|age| age > STALE_CLAIM) {
                    let _ = fs::remove_file(&claim);
                    continue;
                }
                tries += 1;
                if wait_for_winner(target, &claim) {
                    return Ok(false);
                }
                // The claim is still there and nothing came of it, or it went
                // and nothing came of it. Only a claim that is old is taken
                // over: a young one is a writer at work.
                if claim_age(&claim).is_some_and(|age| age > STALE_CLAIM) {
                    let _ = fs::remove_file(&claim);
                } else if fs::symlink_metadata(&claim).is_ok() {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another writer is placing this name",
                    ));
                }
            }
            // Windows answers "access denied" for a name that is just being
            // removed, which here is the winner dropping its claim (G-522). A
            // folder we may really not write to says so every time, for the
            // half second this goes on.
            Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
                if taken(target) {
                    return Ok(false);
                }
                refused += 1;
                if refused > WAIT_FOR_WINNER.as_millis() / WAIT_STEP.as_millis() {
                    return Err(e);
                }
                thread::sleep(WAIT_STEP);
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "could not take the claim on this name",
    ))
}

/// True when the name appeared. False when the claim went away or time ran out.
fn wait_for_winner(target: &Path, claim: &Path) -> bool {
    let mut waited = Duration::ZERO;
    loop {
        if taken(target) {
            return true;
        }
        if fs::symlink_metadata(claim).is_err() || waited >= WAIT_FOR_WINNER {
            return false;
        }
        thread::sleep(WAIT_STEP);
        waited += WAIT_STEP;
    }
}

fn claim_age(claim: &Path) -> Option<Duration> {
    let made = fs::symlink_metadata(claim).ok()?.modified().ok()?;
    SystemTime::now().duration_since(made).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let p = std::env::temp_dir().join(format!(
                "kibiina-place-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// What Android does: every link is refused, and not as "exists".
    fn refuse(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    fn staged(dir: &Path, n: usize, bytes: &[u8]) -> PathBuf {
        let p = dir.join(format!(".tmp-test-{n}"));
        fs::write(&p, bytes).unwrap();
        p
    }

    fn visible(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_link_is_used_when_the_place_allows_it() {
        let t = TempDir::new("link");
        let target = t.0.join("one");
        let tmp = staged(&t.0, 1, b"first");
        assert!(place_new(&tmp, &target, Links::Try).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"first");
        // A link leaves the staged file for the caller to remove.
        assert!(tmp.exists());
        let tmp2 = staged(&t.0, 2, b"second");
        assert!(!place_new(&tmp2, &target, Links::Try).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"first");
    }

    #[test]
    fn a_place_that_refuses_links_still_takes_one_write_and_no_second() {
        let t = TempDir::new("refuse");
        let target = t.0.join("one");
        let tmp = staged(&t.0, 1, b"first");
        assert!(place_with(&tmp, &target, Links::Try, &refuse).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"first");
        assert!(!tmp.exists(), "the rename moved it");
        let tmp2 = staged(&t.0, 2, b"second");
        assert!(!place_with(&tmp2, &target, Links::Try, &refuse).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"first", "never replaced");
        assert!(tmp2.exists(), "a loser keeps its file for the caller");
        // No claim is left behind.
        assert_eq!(visible(&t.0), vec![".tmp-test-2", "one"]);
    }

    #[test]
    fn never_skips_the_link_attempt() {
        let t = TempDir::new("never");
        let target = t.0.join("one");
        let tmp = staged(&t.0, 1, b"first");
        let tried = AtomicUsize::new(0);
        let counting = |a: &Path, b: &Path| {
            tried.fetch_add(1, Ordering::SeqCst);
            fs::hard_link(a, b)
        };
        assert!(place_with(&tmp, &target, Links::Never, &counting).unwrap());
        assert_eq!(tried.load(Ordering::SeqCst), 0);
        assert_eq!(fs::read(&target).unwrap(), b"first");
    }

    #[test]
    fn an_other_error_from_the_link_falls_back_the_same_way() {
        let t = TempDir::new("kinds");
        for (n, kind) in [
            io::ErrorKind::Unsupported,
            io::ErrorKind::Other,
            io::ErrorKind::PermissionDenied,
        ]
        .into_iter()
        .enumerate()
        {
            let target = t.0.join(format!("name{n}"));
            let tmp = staged(&t.0, n, b"x");
            let err = move |_: &Path, _: &Path| Err(io::Error::from(kind));
            assert!(
                place_with(&tmp, &target, Links::Try, &err).unwrap(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn many_writers_race_for_one_name_and_exactly_one_wins() {
        for round in 0..20 {
            let t = TempDir::new("race");
            let target = Arc::new(t.0.join("contested"));
            let wins = Arc::new(AtomicUsize::new(0));
            let mut handles = Vec::new();
            for n in 0..16usize {
                let (dir, target, wins) = (t.0.clone(), target.clone(), wins.clone());
                handles.push(thread::spawn(move || {
                    let body = format!("writer {n}");
                    let tmp = staged(&dir, n, body.as_bytes());
                    match place_with(&tmp, &target, Links::Try, &refuse) {
                        Ok(true) => {
                            wins.fetch_add(1, Ordering::SeqCst);
                            Some(body)
                        }
                        Ok(false) => None,
                        // A loser may be told to try again; it did not win.
                        Err(e) => {
                            assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
                            None
                        }
                    }
                }));
            }
            let winners: Vec<String> = handles
                .into_iter()
                .filter_map(|h| h.join().unwrap())
                .collect();
            assert_eq!(wins.load(Ordering::SeqCst), 1, "round {round}");
            assert_eq!(winners.len(), 1);
            // The name holds the winner's whole bytes, never a mix.
            assert_eq!(fs::read(&*target).unwrap(), winners[0].as_bytes());
            assert!(
                !visible(&t.0).iter().any(|n| n.starts_with(".claim-")),
                "no claim is left"
            );
        }
    }

    /// What a virus scanner does: hold the file that is being replaced.
    #[cfg(windows)]
    #[test]
    fn a_rename_waits_for_a_program_that_holds_the_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let t = TempDir::new("held");
        let target = t.0.join("one");
        fs::write(&target, b"old").unwrap();
        let tmp = staged(&t.0, 1, b"new");
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap();
        let holder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        replace(&tmp, &target).unwrap();
        holder.join().unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"new");
    }

    #[test]
    fn a_claim_left_by_a_dead_writer_is_taken_over() {
        let t = TempDir::new("stale");
        let target = t.0.join("one");
        let claim = t.0.join(".claim-one");
        let f = fs::File::create(&claim).unwrap();
        f.set_modified(SystemTime::now() - STALE_CLAIM - Duration::from_secs(5))
            .unwrap();
        drop(f);
        let tmp = staged(&t.0, 1, b"after the crash");
        assert!(place_with(&tmp, &target, Links::Try, &refuse).unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"after the crash");
        assert!(!claim.exists());
    }

    #[test]
    fn a_young_claim_is_a_writer_at_work_and_is_not_taken() {
        let t = TempDir::new("young");
        let target = t.0.join("one");
        let claim = t.0.join(".claim-one");
        fs::write(&claim, b"").unwrap();
        let tmp = staged(&t.0, 1, b"x");
        let e = place_with(&tmp, &target, Links::Try, &refuse).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
        assert!(!target.exists(), "nothing was named");
        assert!(claim.exists(), "the claim is not ours to drop");
        assert!(tmp.exists(), "the file is kept for the next try");
    }

    #[test]
    fn a_name_that_appears_while_we_wait_is_taken_not_an_error() {
        let t = TempDir::new("appears");
        let target = t.0.join("one");
        let claim = t.0.join(".claim-one");
        fs::write(&claim, b"").unwrap();
        let (target2, claim2) = (target.clone(), claim.clone());
        let winner = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            fs::write(&target2, b"theirs").unwrap();
            fs::remove_file(&claim2).unwrap();
        });
        let tmp = staged(&t.0, 1, b"ours");
        assert!(!place_with(&tmp, &target, Links::Try, &refuse).unwrap());
        winner.join().unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }
}
