//! What is looked at when a person asks whether something is wrong. Facts only:
//! `kibiina doctor` and the app's `doctor.run` each say them in their own words,
//! so the two cannot come to disagree.

use std::path::{Path, PathBuf};

use kibiina_node::Profile;
use kibiina_node::health::Report;

/// Whether others on this machine can read or enter `path`. Not known on a
/// system without unix modes, and so `false` there.
pub fn open_to_others(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// The shared folder, as it is right now.
pub enum Folder {
    Unset,
    /// Set, and not there: unplugged, not mounted, or not made yet.
    Gone(PathBuf),
    Unreadable(PathBuf),
    Fine(PathBuf),
}

pub fn folder(p: &Profile) -> Folder {
    match p.folder() {
        None => Folder::Unset,
        Some(dir) if !dir.is_dir() => Folder::Gone(dir.to_path_buf()),
        Some(dir) if std::fs::read_dir(dir).is_err() => Folder::Unreadable(dir.to_path_buf()),
        Some(dir) => Folder::Fine(dir.to_path_buf()),
    }
}

/// Where the eight words stand on this device.
pub enum Words {
    /// Someone else looks after them: a writer has nothing to test (G-292).
    KeptElsewhere,
    NeverTested,
    Tested,
}

pub fn words(report: &Report) -> Words {
    match report.last_restore_ms {
        _ if !report.tests_restore => Words::KeptElsewhere,
        None => Words::NeverTested,
        Some(_) => Words::Tested,
    }
}

/// How many devices besides this one are in the circle.
pub fn other_devices(report: &Report) -> usize {
    report.rows.iter().filter(|r| !r.is_me).count()
}
