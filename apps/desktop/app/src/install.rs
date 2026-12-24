//! Install and remove on Windows, for one person and with no administrator
//! (ADR-0057). Removing the app never removes the records.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use kibiina_desktop_core::paths::Dirs;
use kibiina_desktop_core::setup::{self, Places, listed};
use kibiina_desktop_core::{autostart, instance};

/// Starts a program with no console window.
const NO_WINDOW: u32 = 0x0800_0000;

fn places() -> Result<Places, String> {
    Places::from_env(|n| std::env::var_os(n)).ok_or_else(|| "no folder for this user".into())
}

/// The download meant for installing, run from somewhere else.
pub fn is_setup() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    setup::is_setup_name(&exe) && places().is_ok_and(|p| exe != p.program())
}

/// Ask a running app to end, and wait until it has.
fn close_running() -> Result<(), String> {
    let dirs = Dirs::from_env(|n| std::env::var_os(n)).ok_or("no folder for this user")?;
    let claim = || instance::claim(&dirs).map_err(|e| e.to_string());
    if claim()?.is_some() {
        return Ok(());
    }
    let _ = instance::ask_to_exit(&dirs);
    for _ in 0..200 {
        thread::sleep(Duration::from_millis(100));
        if claim()?.is_some() {
            return Ok(());
        }
    }
    Err("Kibiina is still running. Quit it from the icon by the clock, then try again.".into())
}

pub fn install(build: u64) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let places = places()?;
    let installed = places.program();
    // Never put an older build over a newer one.
    let newer = listed::build().is_some_and(|b| b > build) && installed.is_file();
    if exe != installed && !newer {
        close_running()?;
        setup::put_in_place(&exe, &places).map_err(|e| format!("not installed: {e}"))?;
        listed::write(&places, build).map_err(|e| format!("not installed: {e}"))?;
    }
    // Said at the end: with no Start Menu entry the app still runs.
    let entry = add_to_start_menu(&places);
    // Starting at sign in follows the program to where it now is.
    if autostart::is_on() {
        let _ = autostart::set(true, &installed);
    }
    Command::new(&installed)
        .spawn()
        .map_err(|e| format!("installed, but it did not start: {e}"))?;
    entry.map_err(|e| format!("installed, but it is not in the Start Menu: {e}"))
}

/// The folder of Windows' own programs.
fn system32() -> Result<PathBuf, String> {
    std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32"))
        .ok_or_else(|| "Windows did not say where it is".into())
}

fn add_to_start_menu(places: &Places) -> Result<(), String> {
    std::fs::create_dir_all(&places.menu).map_err(|e| e.to_string())?;
    let system = system32()?;
    let done = Command::new(system.join(r"WindowsPowerShell\v1.0\powershell.exe"))
        .current_dir(&system)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            setup::SHORTCUT_SCRIPT,
        ])
        .env("KIBIINA_LNK", places.shortcut())
        .env("KIBIINA_TARGET", places.program())
        .env("KIBIINA_FOLDER", &places.folder)
        .creation_flags(NO_WINDOW)
        .status()
        .map_err(|e| e.to_string())?;
    if done.success() {
        Ok(())
    } else {
        Err("Windows would not make the entry".into())
    }
}

pub fn uninstall() -> Result<(), String> {
    let places = places()?;
    close_running()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let _ = autostart::set(false, &exe);
    let _ = std::fs::remove_file(places.shortcut());
    listed::remove().map_err(|e| e.to_string())?;
    // A program cannot remove itself: a command does it a few seconds later.
    let folder = places.folder.display();
    // By full path and from System32: a `cmd` or `ping` planted in the folder
    // this was started from is not run.
    let system = system32()?;
    Command::new(system.join("cmd.exe"))
        .current_dir(&system)
        .raw_arg(format!(
            "/c ping -n 4 127.0.0.1 >nul & rmdir /s /q \"{folder}\""
        ))
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}
