//! kibiina-sync: moving sealed entries between devices without trusting the
//! road they travel on.
//!
//! A blind store is any place that can keep named byte strings: a folder, a
//! WebDAV share, a Drive folder, an object bucket. It sees only ciphertext
//! and names. See `spec/05-segments-and-blind-stores.md`.
//!
//! Built so far: the [`BlindStore`] trait, a folder implementation and the
//! segment naming rules. The sync conversation itself is milestone M3.

pub mod blind;
pub mod segment;

pub use blind::{BlindStore, DirBlindStore, StoreError, validate_name};
pub use segment::SegmentName;
