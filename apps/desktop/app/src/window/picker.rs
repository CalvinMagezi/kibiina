//! The system's own file and folder windows. Tests answer them by hand.

use std::path::PathBuf;

pub trait Picker {
    fn folder(&mut self, title: &str) -> Option<PathBuf>;
    fn open_file(&mut self, title: &str) -> Option<PathBuf>;
    fn save_file(&mut self, title: &str, name: &str) -> Option<PathBuf>;
    /// Show a picture the engine wrote, with whatever opens pictures here.
    fn show(&mut self, file: &std::path::Path) -> bool {
        kibiina_desktop_core::browser::open(file).is_ok()
    }
    /// Open a circle app's address in the person's web browser.
    fn browse(&mut self, url: &str) -> bool {
        use kibiina_desktop_core::{browser, paths::Dirs};
        Dirs::from_env(|n| std::env::var_os(n)).is_some_and(|dirs| {
            dirs.make().is_ok()
                && browser::write_redirect(&dirs.root, url)
                    .and_then(|page| browser::open(&page))
                    .is_ok()
        })
    }
}

/// The real ones. On macOS and Windows they are the system's dialogs.
pub struct System;

#[cfg(any(windows, target_os = "macos"))]
impl Picker for System {
    fn folder(&mut self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_folder()
    }

    fn open_file(&mut self, title: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_title(title).pick_file()
    }

    fn save_file(&mut self, title: &str, name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(name)
            .save_file()
    }
}

/// Linux is for development only: the path comes from `KIBIINA_APP_PICK`, so no
/// dialog library is needed.
#[cfg(not(any(windows, target_os = "macos")))]
impl Picker for System {
    fn folder(&mut self, _: &str) -> Option<PathBuf> {
        std::env::var_os("KIBIINA_APP_PICK").map(Into::into)
    }

    fn open_file(&mut self, title: &str) -> Option<PathBuf> {
        self.folder(title)
    }

    fn save_file(&mut self, title: &str, name: &str) -> Option<PathBuf> {
        self.folder(title).map(|p| p.join(name))
    }
}
