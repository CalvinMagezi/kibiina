//! Room for a fetch (G-281).
//!
//! A big file's size is only what its record says, and any writer can write a
//! record. So before a byte is fetched or written, what each file needs is set
//! against what the disk has free. A file that does not fit is left out and
//! said, and the others are still written. The smallest go first, so one huge
//! claim cannot crowd out the rest.
//!
//! How much is free comes from the caller: the command asks the system, a test
//! makes a number up, and `None` means nobody can tell, which checks nothing.

use std::fs;
use std::path::Path;

/// Bytes free at a folder, or `None` when it cannot be told.
pub type FreeSpace<'a> = &'a dyn Fn(&Path) -> Option<u64>;

/// Left free for everything else this device has to write: its database, the
/// records of the next sync.
pub const RESERVE_BYTES: u64 = 16 << 20;

/// What one file would take.
pub(crate) struct Wants {
    /// The file itself, written next to the old copy before it replaces it.
    pub plain: u64,
    /// Sealed pieces fetched and cached under this device's home.
    pub cache: u64,
    /// The copy it replaces, given back once it is replaced.
    pub replaces: u64,
}

/// A file left out of a fetch for want of room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoRoom {
    pub path: String,
    pub need: u64,
    pub free: u64,
}

fn same_disk(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => true,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b, fs::metadata::<&Path>);
        true // counted together, which only asks for more
    }
}

/// Which of the wanted files fit, as indexes in the order to write them, and
/// for the others how much they need against how much is left.
pub(crate) fn fit(
    wants: &[Wants],
    root: &Path,
    home: &Path,
    free_space: Option<FreeSpace<'_>>,
) -> (Vec<usize>, Vec<(usize, u64, u64)>) {
    let mut order: Vec<usize> = (0..wants.len()).collect();
    let Some(free_space) = free_space else {
        return (order, Vec::new());
    };
    order.sort_by_key(|&i| wants[i].plain);
    let usable = |p: &Path| free_space(p).map(|n| n.saturating_sub(RESERVE_BYTES));
    let one_disk = same_disk(root, home);
    let mut at_root = usable(root);
    let mut at_home = if one_disk { None } else { usable(home) };
    let (mut yes, mut no) = (Vec::new(), Vec::new());
    for i in order {
        let w = &wants[i];
        let here = if one_disk {
            w.plain.saturating_add(w.cache)
        } else {
            w.plain
        };
        let there = if one_disk { 0 } else { w.cache };
        if let Some(free) = at_root.filter(|&f| f < here) {
            no.push((i, here, free));
        } else if let Some(free) = at_home.filter(|&f| f < there) {
            no.push((i, there, free));
        } else {
            at_root = at_root.map(|f| (f - here).saturating_add(w.replaces));
            at_home = at_home.map(|f| f - there);
            yes.push(i);
        }
    }
    (yes, no)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(plain: u64, replaces: u64) -> Wants {
        Wants {
            plain,
            cache: 0,
            replaces,
        }
    }

    #[test]
    fn a_huge_claim_does_not_crowd_out_the_small_files() {
        let free = |_: &Path| Some(RESERVE_BYTES + 100);
        let wants = [want(16 << 30, 0), want(40, 0), want(50, 0)];
        let here = Path::new(".");
        let (yes, no) = fit(&wants, here, here, Some(&free));
        assert_eq!(yes, [1, 2]);
        assert_eq!(no, [(0, 16 << 30, 10)]);
    }

    #[test]
    fn a_replaced_copy_gives_its_room_back_and_unknown_checks_nothing() {
        let free = |_: &Path| Some(RESERVE_BYTES + 100);
        let here = Path::new(".");
        // Two nightly backups of 90 bytes, each over an old copy of 90.
        let (yes, no) = fit(&[want(90, 90), want(90, 90)], here, here, Some(&free));
        assert_eq!((yes.len(), no.len()), (2, 0));
        let unknown = |_: &Path| None;
        assert!(
            fit(&[want(u64::MAX, 0)], here, here, Some(&unknown))
                .1
                .is_empty()
        );
        assert!(fit(&[want(u64::MAX, 0)], here, here, None).1.is_empty());
    }
}
