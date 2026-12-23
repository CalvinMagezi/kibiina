//! The signed app release (ADR-0033), the publisher's keys (ADR-0044) and the
//! rules a device applies before it runs one.
//!
//! It is its own crate because two hosts must judge a release the same way: the
//! native installer (`kibiina-node::app`) and the guard worker in a browser
//! (`kibiina-guard`, ADR-0061). Nothing here reads a file or a clock, or draws
//! randomness except through `Entropy`, and it stays small: it is what the
//! guard trusts.

use kibiina_core::crypto::Hasher;
use kibiina_core::error::Error;
use kibiina_crypto::Suite;

pub mod keys;
mod path;
pub mod release;
pub mod rule;
pub mod rules;
pub mod trial;

pub use path::{MAX_PATH_BYTES, check_path};

/// Domain label for everything in this crate (spec 01).
pub const LABEL: &str = "circle/v0/app";
/// The label of a blob's content hash (spec 07). A release names its files with
/// the same hash, so the same bytes are named once everywhere.
const LABEL_CONTENT: &str = "circle/v0/blob-key";
/// Most bytes in one file of a release: what one blob holds.
pub const MAX_FILE_BYTES: usize = 32 << 20;

/// The hash a release names a file by.
pub fn file_hash(bytes: &[u8]) -> [u8; 32] {
    Suite::default()
        .hasher
        .hash(LABEL_CONTENT, &[b"content", bytes])
}

/// A decoding refusal, in the words of this crate.
pub fn bad(why: &'static str) -> Error {
    Error::BadEncoding(why)
}

pub(crate) fn h(parts: &[&[u8]]) -> [u8; 32] {
    Suite::default().hasher.hash(LABEL, parts)
}

/// An app name: lower case letters, digits and single dashes, so it is safe as
/// a folder name and easy to say aloud.
pub fn check_app_name(name: &str) -> Result<(), &'static str> {
    let ok = !name.is_empty()
        && name.len() <= release::MAX_APP_NAME
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err("an app name is lower case letters, digits and single dashes, up to 48 characters")
    }
}
