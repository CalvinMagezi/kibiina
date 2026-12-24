//! What the desktop app does, apart from drawing.
//!
//! One program, two modes (`docs/app/DESKTOP_TOOLKIT.md`). The tray process
//! owns the home, runs the engine and decides what the icon and menu say
//! ([`supervisor`]). The window is a second run of the same program that speaks
//! the engine contract through the tray ([`relay`]). Everything here can be
//! tested without a screen.

pub mod autostart;
pub mod browser;
pub mod client;
pub mod engine;
pub mod instance;
pub mod keys;
pub mod paths;
pub mod prefs;
pub mod relay;
pub mod sentence;
pub mod setup;
pub mod supervisor;
pub mod system;
pub mod update;
pub mod words;
