//! kibiina-sync: moving sealed entries between devices without trusting the
//! road they travel on.
//!
//! A blind store is any place that can keep named byte strings: a folder, a
//! WebDAV share, a Drive folder, an object bucket. It sees only ciphertext
//! and names. See `spec/05-segments-and-blind-stores.md`.
//!
//! Built: the [`BlindStore`] trait with a folder and an in-memory store, sealed
//! segments, and the push and pull of the folder road.

pub mod blind;
pub mod folder;
pub mod meter;
pub mod place;
pub mod pointer;
pub mod private;
pub mod segment;
pub mod simlink;

pub use blind::{
    BlindStore, DirBlindStore, MemBlindStore, NoRoom, StoreError, newest_per_dir, validate_name,
};
pub use folder::{
    Keys, STEP, Step, SyncReport, compact, ingest_batch, pull, pull_delta, pull_delta_in_steps,
    pull_in_steps, push, push_after,
};
pub use meter::{Meter, MeteredStore};
pub use place::{Links, STALE_CLAIM, place_new};
pub use pointer::{
    Pointer, drop_name, drop_tag, find_key_drops, find_pointer, pointer_name, publish_key_drop,
    publish_pointer, publish_tombstone, recovery_tag,
};
pub use segment::{
    Segment, SegmentName, author_tag, circle_tag, decode_segment, encode_segment, parse_segment,
};
pub use simlink::{LinkProfile, LinkStats, SimLink};

/// Private parsers, opened for `crates/kibiina-fuzz` and nothing else.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub mod fuzzing {
    use kibiina_core::crypto::KeyAgreement;
    use kibiina_core::error::Error;

    pub use crate::pointer::Pointer;

    pub fn open_pointer(
        boxes: &dyn KeyAgreement,
        secret: &[u8; 32],
        bytes: &[u8],
    ) -> Result<Pointer, Error> {
        crate::pointer::open(boxes, secret, bytes)
    }
}
