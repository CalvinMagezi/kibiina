//! Errors shared by the circle crates.

use core::fmt;

use crate::ids::DeviceId;

/// Everything that can go wrong in the pure core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Text or bytes that do not decode to the expected value.
    BadEncoding(&'static str),
    /// This device has not started or joined a circle.
    NotInCircle,
    /// This device is in a circle already, and holds one at a time.
    AlreadyInCircle,
    /// No shared folder is set, and the command needs one.
    NoFolder,
    /// The recovery words were replaced by newer ones.
    OldWords,
    /// This device does not hold the key it would need.
    MissingKey(&'static str),
    /// A rule or a limit says no. The text says which, in plain words.
    Refused(&'static str),
    /// An entry arrived out of order. The sync layer buffers and retries.
    NonContiguous {
        author: DeviceId,
        expected: u64,
        got: u64,
    },
    /// Two different entries claim the same (author, seq). This is evidence
    /// that a device key was cloned or a device is misbehaving. See spec 03.
    Fork { author: DeviceId, seq: u64 },
    /// The format version is not one this code reads (check 1).
    UnknownVersion(u64),
    /// A key or sealed box names a suite this code does not know (ADR-0019).
    UnknownSuite(u8),
    /// The entry belongs to another circle (check 2).
    WrongCircle,
    /// The claimed id is not the hash of the header and ciphertext (check 3).
    BadId,
    /// The signature does not verify for the claimed author (check 4).
    BadSignature,
    /// `prev` is not the id of the author's stored entry at `seq - 1` (check 5).
    BadChain { author: DeviceId, seq: u64 },
    /// The author is quarantined after a fork. Nothing more is accepted from it.
    AuthorQuarantined { author: DeviceId },
    /// The author's role does not allow this entry (check 6, from M2).
    NotPermitted,
    /// This replica already holds as much of the author's entries that do not
    /// count as it keeps (G-022). A local limit, not a verdict on the entry.
    OverQuota { author: DeviceId },
    /// The payload did not open under the epoch key (check 7).
    OpenFailed,
    /// The device's own storage failed (disk full, file locked, damaged).
    Storage(String),
    /// A feature that belongs to a later milestone.
    NotImplemented(&'static str),
}

impl Error {
    /// A short stable name for reports and test vectors.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::BadEncoding(_) => "BadEncoding",
            Error::NotInCircle => "NotInCircle",
            Error::AlreadyInCircle => "AlreadyInCircle",
            Error::NoFolder => "NoFolder",
            Error::OldWords => "OldWords",
            Error::MissingKey(_) => "MissingKey",
            Error::Refused(_) => "Refused",
            Error::UnknownVersion(_) => "UnknownVersion",
            Error::UnknownSuite(_) => "UnknownSuite",
            Error::WrongCircle => "WrongCircle",
            Error::BadId => "BadId",
            Error::BadSignature => "BadSignature",
            Error::NonContiguous { .. } => "NonContiguous",
            Error::BadChain { .. } => "BadChain",
            Error::Fork { .. } => "Fork",
            Error::AuthorQuarantined { .. } => "AuthorQuarantined",
            Error::NotPermitted => "NotPermitted",
            Error::OverQuota { .. } => "OverQuota",
            Error::OpenFailed => "OpenFailed",
            Error::Storage(_) => "Storage",
            Error::NotImplemented(_) => "NotImplemented",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadEncoding(why) => write!(f, "bad encoding: {why}"),
            Error::NotInCircle => write!(
                f,
                "this device is not in a circle yet: run init or join first"
            ),
            Error::AlreadyInCircle => write!(f, "this device is already in a circle"),
            Error::NoFolder => write!(f, "no shared folder is set: use --folder"),
            Error::OldWords => write!(
                f,
                "these are old recovery words: they were replaced. Use the newest card"
            ),
            Error::MissingKey(what) | Error::Refused(what) => write!(f, "{what}"),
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
            Error::UnknownVersion(v) => write!(f, "unknown format version {v}"),
            Error::UnknownSuite(s) => write!(f, "unknown suite {s}"),
            Error::WrongCircle => write!(f, "entry belongs to another circle"),
            Error::BadId => write!(f, "entry id does not match its contents"),
            Error::BadSignature => write!(f, "signature does not verify"),
            Error::BadChain { author, seq } => {
                write!(f, "chain broken for {author:?} at seq {seq}")
            }
            Error::AuthorQuarantined { author } => {
                write!(f, "{author:?} is quarantined after a fork")
            }
            Error::NotPermitted => write!(f, "role does not allow this entry"),
            Error::OverQuota { author } => {
                write!(
                    f,
                    "{author:?} has used up what this device keeps of its entries that do not count"
                )
            }
            Error::OpenFailed => write!(f, "payload did not open"),
            Error::Storage(why) => write!(f, "storage: {why}"),
            Error::NotImplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl std::error::Error for Error {}
