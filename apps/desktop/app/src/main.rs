//! The Kibiina app. One program, two modes: with no flag it is the tray
//! process, which owns the home and runs the engine; with `--window` it is the
//! window, which speaks to the tray over its standard input and output
//! (`docs/app/DESKTOP_TOOLKIT.md`).

// No console window opens with it on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

mod icon;
mod tray;
mod window;

/// Set when the app is built for people (`scripts/build-number.sh`). A build
/// without one never updates itself.
const BUILD_NUMBER: Option<&str> = option_env!("KIBIINA_BUILD_NUMBER");

fn main() -> ExitCode {
    let build = BUILD_NUMBER.and_then(|n| n.parse().ok()).unwrap_or(0);
    let mut args = std::env::args().skip(1);
    let mut window_ids = None;
    let mut background = false;
    let mut crashes = 0;
    while let Some(arg) = args.next() {
        let mut number = || args.next().and_then(|v| v.parse::<i64>().ok());
        match arg.as_str() {
            "--window" => window_ids = window_ids.or(Some(0)),
            "--id-base" => window_ids = number().or(Some(0)),
            "--background" => background = true,
            "--after-crash" => crashes = number().unwrap_or(1),
            "--self-check" => return self_check(build),
            // macOS adds its own arguments to apps opened from Finder.
            _ => {}
        }
    }
    let result = match window_ids {
        Some(id_base) => window::run(id_base),
        None => tray::run(background, crashes, build),
    };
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
