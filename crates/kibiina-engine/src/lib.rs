//! kibiina-engine: what the Kibiina app talks to (ADR-0050).
//!
//! An app runs the engine and sends it one JSON request per line on standard
//! input; the engine writes replies and events, one per line, on standard
//! output, and its log to standard error. A desktop app written in Rust may
//! link this crate and use the same types without a pipe.
//!
//! Today this crate holds the contract and a fake engine that replays
//! fixtures, so screens can be built before the engine is done. The real
//! engine moves here from the command line (T2 in `docs/app/PLAN.md`).

pub mod contract;
pub mod fake;
pub mod json;
pub mod reference;
