//! Installing on Windows without a third party installer (ADR-0057). The
//! program installs itself for one person: no administrator, no second tool,
//! one file to carry. Records are kept elsewhere and are never touched.
//!
//! The pieces that are only bytes and files are here and tested on every
//! system. The registry is Windows only.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The program's name once installed.
pub const PROGRAM: &str = "kibiina-app.exe";

/// Where an install puts things.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    /// The folder of the program. Not the folder of the records.
    pub folder: PathBuf,
    /// The person's Start Menu.
    pub menu: PathBuf,
}

impl Places {
    pub fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Option<Self> {
        let set = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        Some(Self {
            folder: set("LOCALAPPDATA")?.join("Programs").join("Kibiina"),
            menu: set("APPDATA")?
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        })
    }

    pub fn program(&self) -> PathBuf {
        self.folder.join(PROGRAM)
    }

    pub fn shortcut(&self) -> PathBuf {
        self.menu.join("Kibiina.lnk")
    }
}

/// The download meant for installing is the same program under a name with
/// "setup" in it, such as `Kibiina-setup.exe` or `Kibiina-setup (1).exe`.
pub fn is_setup_name(exe: &Path) -> bool {
    exe.file_stem()
        .is_some_and(|s| s.to_string_lossy().to_ascii_lowercase().contains("setup"))
}

/// Copy the program into place. A program that is running can be renamed but
/// not overwritten, so the old one is moved aside.
pub fn put_in_place(exe: &Path, places: &Places) -> io::Result<PathBuf> {
    fs::create_dir_all(&places.folder)?;
    let program = places.program();
    let new = places.folder.join(".kibiina-app.new.exe");
    fs::copy(exe, &new)?;
    if program.exists() {
        let previous = places.folder.join(".kibiina-app.previous.exe");
        let _ = fs::remove_file(&previous);
        fs::rename(&program, &previous)?;
    }
    fs::rename(&new, &program)?;
    Ok(program)
}

/// What Windows is asked to run to make the Start Menu entry, with the paths in
/// the environment so that no folder name is ever read as part of a command.
/// Windows writes the shortcut itself: one we wrote by hand it could not read
/// (G-663).
pub const SHORTCUT_SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
    $s = (New-Object -ComObject WScript.Shell).CreateShortcut($env:KIBIINA_LNK); \
    $s.TargetPath = $env:KIBIINA_TARGET; \
    $s.WorkingDirectory = $env:KIBIINA_FOLDER; \
    $s.Description = 'Kibiina'; \
    $s.Save()";

/// What Windows lists under Settings, Apps.
#[cfg(windows)]
pub mod listed {
    use std::io;

    use super::Places;

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\org.kibiina.app";

    pub fn write(places: &Places, build: u64) -> io::Result<()> {
        let key = windows_registry::CURRENT_USER
            .create(KEY)
            .map_err(io::Error::other)?;
        let program = places.program().to_string_lossy().into_owned();
        let text = [
            ("DisplayName", "Kibiina".to_string()),
            ("DisplayVersion", build.to_string()),
            ("Publisher", "Kibiina".to_string()),
            ("DisplayIcon", program.clone()),
            (
                "InstallLocation",
                places.folder.to_string_lossy().into_owned(),
            ),
            ("UninstallString", format!("\"{program}\" --uninstall")),
        ];
        for (name, value) in text {
            key.set_string(name, &value).map_err(io::Error::other)?;
        }
        for name in ["NoModify", "NoRepair"] {
            key.set_u32(name, 1).map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// The installed build, when there is an install.
    pub fn build() -> Option<u64> {
        windows_registry::CURRENT_USER
            .open(KEY)
            .and_then(|k| k.get_string("DisplayVersion"))
            .ok()?
            .parse()
            .ok()
    }

    /// Keep the listed version right after the app updated itself.
    pub fn note(places: &Places, running: &std::path::Path, now: u64) {
        if running == places.program() && build().is_some_and(|b| b != now) {
            let _ = write(places, now);
        }
    }

    pub fn remove() -> io::Result<()> {
        if windows_registry::CURRENT_USER.open(KEY).is_ok() {
            windows_registry::CURRENT_USER
                .remove_tree(KEY)
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_is_told_by_its_name() {
        for yes in ["Kibiina-setup.exe", "kibiina-SETUP (1).exe", "setup.exe"] {
            assert!(is_setup_name(Path::new(yes)), "{yes}");
        }
        for no in ["kibiina-app.exe", "Kibiina.exe"] {
            assert!(!is_setup_name(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn an_install_copies_the_program_and_moves_the_old_one_aside() {
        let root = std::env::temp_dir().join(format!("kib-setup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let places = Places::from_env(|n| Some(root.join(n).into_os_string())).unwrap();
        let download = root.join("Kibiina-setup.exe");
        fs::write(&download, b"one").unwrap();
        assert_eq!(put_in_place(&download, &places).unwrap(), places.program());
        assert_eq!(fs::read(places.program()).unwrap(), b"one");
        fs::write(&download, b"two").unwrap();
        put_in_place(&download, &places).unwrap();
        assert_eq!(fs::read(places.program()).unwrap(), b"two");
        assert!(places.folder.join(".kibiina-app.previous.exe").is_file());
        // The records are never under the program's folder.
        assert!(!places.folder.starts_with(root.join("LOCALAPPDATA/Kibiina")));
        fs::remove_dir_all(&root).unwrap();
    }
}
