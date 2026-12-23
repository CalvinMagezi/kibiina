//! What a folder on this system can hold (G-261, G-518 to G-520): names
//! Windows cannot write, folders that take no notice of capital letters, and
//! files another program holds.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::keep::Kept;

/// Names Windows keeps for devices, with or without an ending. Writing to one
/// there does not make a file, so such a path is not written on Windows.
fn windows_reserved(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end_matches(' ');
    let up = stem.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&up.as_str()) {
        return true;
    }
    let Some(n) = up.strip_prefix("COM").or_else(|| up.strip_prefix("LPT")) else {
        return false;
    };
    matches!(
        n,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
    )
}

/// Why this system cannot hold a file by this name, though another can.
pub(crate) fn cannot_hold(path: &str) -> Option<&'static str> {
    if !cfg!(windows) {
        return None;
    }
    path.split('/').find_map(windows_cannot)
}

fn windows_cannot(part: &str) -> Option<&'static str> {
    if windows_reserved(part) {
        Some("Windows keeps this name for a device: rename it elsewhere")
    } else if part.contains(['<', '>', '"', '|', '?', '*']) {
        Some("Windows does not allow a character in this name: rename it elsewhere")
    } else {
        None
    }
}

/// What Windows puts in folders by itself: never kept, like hidden files.
pub(crate) fn windows_own(name: &str, at_the_top: bool) -> bool {
    cfg!(windows)
        && (["desktop.ini", "thumbs.db"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
            || (at_the_top
                && ["System Volume Information", "$RECYCLE.BIN"]
                    .iter()
                    .any(|n| name.eq_ignore_ascii_case(n))))
}

/// Is another program holding this file so that it cannot be read, replaced or
/// removed? Only Windows does that.
#[cfg(windows)]
pub(crate) fn held_open(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    let refused = fs::OpenOptions::new()
        .access_mode(GENERIC_READ | DELETE)
        .open(path);
    // ERROR_SHARING_VIOLATION.
    matches!(refused, Err(e) if e.raw_os_error() == Some(32))
}

#[cfg(not(windows))]
pub(crate) fn held_open(_path: &Path) -> bool {
    false
}

pub(crate) const HELD_OPEN: &str = "it is open in another program: close it there and try again";

/// Does this folder treat `a` and `A` as one name, as Windows and macOS do and
/// a FAT stick does anywhere?
pub(crate) fn folds_case(root: &Path) -> bool {
    let name = format!(".kibiina-Case-{}", std::process::id());
    let probe = root.join(&name);
    if fs::File::create(&probe).is_err() {
        return false;
    }
    let same = root.join(name.to_ascii_uppercase()).exists();
    let _ = fs::remove_file(&probe);
    same
}

/// Paths that differ from an earlier one of the list only in capital letters.
pub(crate) fn case_twins<'a>(paths: impl Iterator<Item = &'a String>) -> BTreeSet<&'a String> {
    let mut first = BTreeSet::new();
    paths.filter(|p| !first.insert(p.to_lowercase())).collect()
}

/// Call each file found on disk what the circle already calls it, where only
/// capital letters differ and the folder takes no notice of those. Without
/// this a folder renamed by its case alone, or written on Windows, would look
/// like one file removed and another added.
pub(crate) fn known_spelling(
    files: &mut [(String, PathBuf)],
    known: &BTreeMap<String, Kept>,
    folds: impl FnOnce() -> bool,
) {
    let mut by_fold: BTreeMap<String, &String> = BTreeMap::new();
    for (path, k) in known {
        if k.is_there() {
            by_fold.entry(path.to_lowercase()).or_insert(path);
        }
    }
    let found: BTreeSet<&String> = files.iter().map(|(p, _)| p).collect();
    let renames: Vec<(usize, String)> = files
        .iter()
        .enumerate()
        .filter(|(_, (p, _))| !known.get(p).is_some_and(Kept::is_there))
        .filter_map(|(i, (p, _))| {
            let was = by_fold.get(&p.to_lowercase())?;
            (!found.contains(was)).then(|| (i, (*was).clone()))
        })
        .collect();
    if renames.is_empty() || !folds() {
        return;
    }
    for (i, was) in renames {
        files[i].0 = was;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_windows_cannot_write_are_known() {
        for bad in [
            "a?.txt", "a*b", "\"x\"", "a<b", "a>b", "a|b", "con", "Com1.log",
        ] {
            assert!(windows_cannot(bad).is_some(), "{bad}");
        }
        for ok in ["a.txt", "war & peace (1).pdf", "console", "100%"] {
            assert!(windows_cannot(ok).is_none(), "{ok}");
        }
    }

    #[test]
    fn twins_in_capitals_are_found() {
        let paths: Vec<String> = ["Book.txt", "a/b", "a/c", "book.txt", "A/B"]
            .map(String::from)
            .to_vec();
        let twins = case_twins(paths.iter());
        let twins: Vec<&str> = twins.iter().map(|s| s.as_str()).collect();
        assert_eq!(twins, ["A/B", "book.txt"]);
    }

    #[test]
    fn windows_device_names_are_known() {
        for bad in [
            "CON",
            "nul",
            "Aux.txt",
            "com1",
            "LPT9.tar.gz",
            "nul .x",
            "COM¹",
        ] {
            assert!(windows_reserved(bad), "{bad}");
        }
        for ok in ["console", "nullable.txt", "com", "com10", "lpt0", "a.con"] {
            assert!(!windows_reserved(ok), "{ok}");
        }
    }
}
