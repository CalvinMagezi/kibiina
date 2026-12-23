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

/// Copy the program into place and add it to the Start Menu. A program that is
/// running can be renamed but not overwritten, so the old one is moved aside.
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
    fs::create_dir_all(&places.menu)?;
    let text = program.to_str().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the folder name is not text")
    })?;
    let folder = places.folder.to_str().unwrap_or_default();
    fs::write(places.shortcut(), shortcut(text, folder))?;
    Ok(program)
}

/// The bytes of a Windows shortcut to `target`, started in `folder`: the Shell
/// Link format Microsoft publishes as MS-SHLLINK, with only the parts needed to
/// name a file on this computer. Writing it ourselves needs no unsafe code, no
/// other crate and no script.
pub fn shortcut(target: &str, folder: &str) -> Vec<u8> {
    const HAS_LINK_INFO: u32 = 0x2;
    const HAS_NAME: u32 = 0x4;
    const HAS_WORKING_DIR: u32 = 0x10;
    const UNICODE: u32 = 0x80;
    /// An ordinary file.
    const ARCHIVE: u32 = 0x20;
    const CLASS: [u8; 16] = [
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x46,
    ];
    let wide = |s: &str| -> Vec<u8> {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    // The old, one byte form of the path. The wide form below is the one used.
    let narrow: Vec<u8> = target
        .chars()
        .map(|c| if c.is_ascii() { c as u8 } else { b'?' })
        .chain(std::iter::once(0))
        .collect();

    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, n: u32| out.extend(n.to_le_bytes());
    put(&mut out, 0x4C);
    out.extend(CLASS);
    put(
        &mut out,
        HAS_LINK_INFO | HAS_NAME | HAS_WORKING_DIR | UNICODE,
    );
    put(&mut out, ARCHIVE);
    // Three times, the file's size and its icon: not known, so zero.
    out.extend([0u8; 24 + 4 + 4]);
    // Show the window as usual.
    put(&mut out, 1);
    // No hot key, and reserved.
    out.extend([0u8; 2 + 2 + 4 + 4]);

    // Where the file is.
    const HEADER: u32 = 0x24;
    const VOLUME: u32 = 0x11;
    let volume_at = HEADER;
    let base_at = volume_at + VOLUME;
    let suffix_at = base_at + narrow.len() as u32;
    let base_wide_at = suffix_at + 1;
    let suffix_wide_at = base_wide_at + wide(target).len() as u32;
    let size = suffix_wide_at + 2;
    for n in [
        size,
        HEADER,
        // A local path follows.
        1,
        volume_at,
        base_at,
        0,
        suffix_at,
        base_wide_at,
        suffix_wide_at,
    ] {
        put(&mut out, n);
    }
    // A fixed disk, no serial number, an empty label.
    for n in [VOLUME, 3, 0, 0x10] {
        put(&mut out, n);
    }
    out.push(0);
    out.extend(&narrow);
    out.push(0);
    out.extend(wide(target));
    out.extend([0u8, 0]);

    // The name shown, and the folder to start in.
    for text in ["Kibiina", folder] {
        let units: Vec<u16> = text.encode_utf16().collect();
        out.extend((units.len() as u16).to_le_bytes());
        out.extend(units.into_iter().flat_map(u16::to_le_bytes));
    }
    put(&mut out, 0);
    out
}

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

    fn word(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    fn wide_at(bytes: &[u8], at: usize) -> String {
        let units: Vec<u16> = bytes[at..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|u| *u != 0)
            .collect();
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn a_shortcut_points_at_the_program() {
        // A folder name with letters outside ASCII.
        let target = "C:\\Users\\Ex\u{e9}mple\\kibiina-app.exe";
        let b = shortcut(target, "C:\\Users\\Ex\u{e9}mple");
        assert_eq!(word(&b, 0), 0x4C);
        // LinkInfo starts after the header.
        let info = 0x4C;
        let size = word(&b, info) as usize;
        assert_eq!(word(&b, info + 4), 0x24);
        assert_eq!(wide_at(&b, info + word(&b, info + 28) as usize), target);
        let narrow = info + word(&b, info + 16) as usize;
        assert!(b[narrow..].starts_with(b"C:\\Users\\Ex?mple\\kibiina-app.exe\0"));
        // Then the name, counted and with no ending zero.
        let strings = info + size;
        assert_eq!(&b[strings..strings + 2], &7u16.to_le_bytes());
        assert!(b.ends_with(&[0, 0, 0, 0]));
    }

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
        assert!(places.shortcut().is_file());
        fs::write(&download, b"two").unwrap();
        put_in_place(&download, &places).unwrap();
        assert_eq!(fs::read(places.program()).unwrap(), b"two");
        assert!(places.folder.join(".kibiina-app.previous.exe").is_file());
        // The records are never under the program's folder.
        assert!(!places.folder.starts_with(root.join("LOCALAPPDATA/Kibiina")));
        fs::remove_dir_all(&root).unwrap();
    }
}
