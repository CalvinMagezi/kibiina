//! Errors shared by the circle crates.

use core::fmt;

use crate::ids::DeviceId;

/// Everything that can go wrong in the pure core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Text or bytes that do not decode to the expected value.
    BadEncoding(&'static str),
    /// An entry arrived out of order. The sync layer buffers and retries.
    NonContiguous {
        author: DeviceId,
        expected: u64,
        got: u64,
    },
    /// Two different entries claim the same (author, seq). This is evidence
    /// that a device key was cloned or a device is misbehaving. See spec 03.
    Fork { author: DeviceId, seq: u64 },
    /// A feature that belongs to a later milestone.
    NotImplemented(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadEncoding(why) => write!(f, "bad encoding: {why}"),
            Error::NonContiguous {
                author,
                expected,
                got,
            } => write!(
                f,
                "entry from {author:?} out of order: expected seq {expected}, got {got}"
            ),
            Error::Fork { author, seq } => {
                write!(
                    f,
                    "fork: two different entries from {author:?} at seq {seq}"
                )
            }
            Error::NotImplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl std::error::Error for Error {}
