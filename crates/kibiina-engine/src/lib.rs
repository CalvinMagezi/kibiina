//! kibiina-engine: what the Kibiina app talks to (ADR-0050).
//!
//! An app runs the engine and sends it one JSON request per line on standard
//! input; the engine writes replies and events, one per line, on standard
//! output, and its log to standard error. A desktop app written in Rust may
//! link this crate and use the same types without a pipe.
//!
//! [`serve::serve`] is the engine (ADR-0051): one owner of a home, with the
//! commands of the contract, events, cancel, progress and a sync loop that
//! backs off. The fake engine replays fixtures, so screens can be built
//! without a circle.

mod api;
pub mod contract;
pub mod doctor;
mod fail;
pub mod fake;
pub mod home;
pub mod hub;
pub mod json;
mod pipe;
pub mod reference;
mod road;
pub mod schedule;
pub mod serve;
pub mod update;
