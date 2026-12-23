//! The guard: the part of a web app that decides which release may run.
//!
//! It is a small WebAssembly module inside a service worker that does not
//! change from one release to the next (ADR-0061). The worker fetches and
//! stores bytes; this crate judges them. It holds no files, reads no clock and
//! talks to no network.

pub mod book;

pub use book::{Book, Held, Offer, Offered};

#[cfg(target_arch = "wasm32")]
mod wasm;
