//! The Kibiina app. One program, two modes: with no flag it is the tray
//! process, which owns the home and runs the engine; with `--window` it is the
//! window, which speaks to the tray over its standard input and output
//! (`docs/app/DESKTOP_TOOLKIT.md`).

// No console window opens with it on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

mod icon;
#[cfg(windows)]
mod install;
mod tray;
mod window;

/// Set when the app is built for people (`scripts/build-number.sh`). A build
/// without one never updates itself.
const BUILD_NUMBER: Option<&str> = option_env!("KIBIINA_BUILD_NUMBER");

/// The same number as text in the program file, for the release script.
#[used]
static BUILD_MARK: &str = env!("KIBIINA_BUILD_MARK");

fn main() -> ExitCode {
    let build = BUILD_NUMBER.and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut args = std::env::args().skip(1);
    let mut window_ids = None;
    let mut background = false;
    let mut crashes = 0;
    let mut setup = Setup::AsNamed;
    while let Some(arg) = args.next() {
        let mut number = || args.next().and_then(|v| v.parse::<i64>().ok());
        match arg.as_str() {
            "--window" => window_ids = window_ids.or(Some(0)),
            "--id-base" => window_ids = number().or(Some(0)),
            "--background" => background = true,
            "--after-crash" => crashes = number().unwrap_or(1),
            "--self-check" => return self_check(build),
            "--install" => setup = Setup::Install,
            "--uninstall" => setup = Setup::Uninstall,
            // macOS adds its own arguments to apps opened from Finder.
            _ => {}
        }
    }
    #[cfg(windows)]
    if window_ids.is_none() {
        let done = match setup {
            Setup::Uninstall => Some(install::uninstall()),
            Setup::Install => Some(install::install(build)),
            Setup::AsNamed if !background && install::is_setup() => Some(install::install(build)),
            Setup::AsNamed => None,
        };
        if let Some(done) = done {
            return report(done);
        }
    }
    #[cfg(not(windows))]
    let _ = setup;
    let result = match window_ids {
        Some(id_base) => window::run(id_base),
        None => tray::run(background, crashes, build),
    };
    report(result)
}

/// Whether to install or remove, which only Windows does (ADR-0057).
enum Setup {
    /// By the file's name, as when a person double clicks the download.
    AsNamed,
    Install,
    Uninstall,
}

fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kibiina-app: {e}");
            ExitCode::FAILURE
        }
    }
}

/// What a new build is asked before it replaces the one in use.
fn self_check(build: u64) -> ExitCode {
    match kibiina_desktop_core::update::self_check(build) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("kibiina-app: {e}");
            ExitCode::FAILURE
        }
    }
}
