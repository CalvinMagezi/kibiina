//! kibiina-fuzz: what reads bytes or text from outside gets random, damaged
//! and hostile input here. See `docs/FUZZING.md`.
//!
//! The same functions run under libFuzzer (`fuzz/`, nightly, coverage guided)
//! and under `cargo test` (proptest, stable, a few seconds). Nothing in this
//! crate ships.

pub mod appread;
pub mod engine;
pub mod hubroad;
pub mod readers;
pub mod samples;
pub mod take;
pub mod targets;

pub use targets::{TARGETS, Target};

/// Bytes as lowercase hex, the form seeds are kept in.
pub fn to_hex(bytes: &[u8]) -> String {
    kibiina_core::hex::encode(bytes)
}

/// Read a hex seed file: whitespace is ignored, `#` starts a comment line.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    let hex: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .flat_map(|l| l.split_whitespace())
        .collect();
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok())
        .collect()
}
