//! kibiina-node: what one device does. Keys on disk, a circle in SQLite,
//! join requests and invites, `.circle` bundles, folder sync, recovery and
//! health. The `kibiina` command is a thin layer over [`Profile`].

#[cfg(all(feature = "native", feature = "pq-checkpoint"))]
pub mod app;
pub mod blob;
pub mod bundle;
pub mod card;
pub mod checkpoint;
pub mod code;
/// A database kept as snapshots, with one home at a time (ADR-0071).
#[cfg(feature = "native")]
pub mod db;
mod drops;
#[cfg(feature = "native")]
pub mod evidence;
pub mod health;
#[cfg(feature = "native")]
pub mod keep;
#[cfg(feature = "native")]
pub mod keep_big;
#[cfg(feature = "native")]
pub mod keep_history;
#[cfg(feature = "native")]
mod keep_links;
#[cfg(feature = "native")]
mod keep_named;
#[cfg(feature = "native")]
mod keep_names;
#[cfg(feature = "native")]
pub mod keep_space;
#[cfg(feature = "native")]
pub mod keep_sweep;
#[cfg(feature = "native")]
pub mod keyseal;
pub mod linkcode;
pub mod listed;
mod newer;
pub mod peek;
mod people;
#[cfg(feature = "native")]
mod photo;
mod places;
pub mod profile;
pub mod recover;
#[cfg(feature = "native")]
mod reissue;
pub mod road;
mod sealed_keys;
pub mod snapshot;
#[cfg(feature = "native")]
mod view;

pub use people::Person;
pub use profile::{Created, HubRoster, Profile, Row, set_clock};
#[cfg(feature = "native")]
pub use view::{DATA_MARK, KeptFile, Note, NoteFilter, Notes, skip_code, split_record};

/// Private parsers, opened for `crates/kibiina-fuzz` and nothing else.
#[cfg(all(feature = "fuzzing", feature = "native"))]
#[doc(hidden)]
pub mod fuzzing {
    use kibiina_core::cbor::Dec;
    use kibiina_core::crypto::Hasher;
    use kibiina_core::error::Error;
    use kibiina_core::ids::{CircleId, DeviceId, EntryId};

    use crate::app::SignedRelease;
    use crate::blob::BlobRef;

    /// An `app.release` entry's payload: the signed release and where its files are.
    pub fn app_entry_decode(payload: &[u8]) -> Result<(SignedRelease, Vec<BlobRef>), Error> {
        crate::app::entry_decode(payload)
    }

    pub fn app_entry_encode(release: &SignedRelease, blobs: &[BlobRef]) -> Vec<u8> {
        crate::app::entry_encode(release, blobs)
    }

    /// An `app.pin` entry's payload: the app and who publishes it.
    pub fn app_pin_decode(payload: &[u8]) -> Result<(String, [u8; 32]), Error> {
        crate::app::decode_pin(payload)
    }

    pub fn app_pin_encode(app: &str, pin: &[u8; 32]) -> Vec<u8> {
        crate::app::encode_pin(app, pin)
    }

    pub type Heads = Vec<(DeviceId, u64, EntryId)>;

    pub fn get_heads(d: &mut Dec) -> Result<Heads, Error> {
        crate::checkpoint::get_heads(d)
    }

    pub fn heads_root(heads: &Heads) -> [u8; 32] {
        crate::checkpoint::heads_root(heads)
    }

    pub fn statement(circle: &CircleId, ms: u64, count: u64, root: &[u8; 32]) -> [u8; 32] {
        crate::checkpoint::statement(circle, ms, count, root)
    }

    pub fn wrap(hasher: &dyn Hasher, kind: &str, body: Vec<u8>) -> String {
        crate::code::wrap(hasher, kind, body)
    }

    pub fn keep_decode(kind: &str, payload: &[u8]) -> Result<(String, Option<BlobRef>), Error> {
        crate::keep::decode(kind, payload).map(|d| (d.path, d.file))
    }

    /// The record of a file bigger than one blob (ADR-0036).
    pub fn keep_big_decode(payload: &[u8]) -> Result<(String, crate::keep_big::BigRef), Error> {
        crate::keep_big::decode(payload).map(|d| (d.path, d.big))
    }

    /// The manifest of a big file, checked for shape against its total.
    pub fn keep_big_manifest(bytes: &[u8], total: u64) -> Result<Vec<BlobRef>, Error> {
        crate::keep_big::parse_manifest(bytes, total)
    }

    /// One author's mark in a note: the author, the seq, the head and the digest.
    pub type NoteMark = (DeviceId, u64, EntryId, [u8; 32]);

    /// What an open decided from a note: which ids skip the signature check.
    pub struct NotePlan {
        pub trusted: std::collections::BTreeSet<[u8; 32]>,
        pub used_note: bool,
        pub changed_authors: u64,
        pub next_cursor: u64,
    }

    pub const NOTE_AUDIT_DIV: u64 = crate::snapshot::AUDIT_DIV;
    pub const NOTE_RULES: u32 = crate::snapshot::RULES;

    /// The marks an honest device would keep after it checked `entries`
    /// (authors in order, each in seq order), as `refresh_note` makes them.
    pub fn note_marks(h: &dyn Hasher, entries: &[kibiina_core::entry::Entry]) -> Vec<NoteMark> {
        let mut by: std::collections::BTreeMap<DeviceId, Vec<&kibiina_core::entry::Entry>> =
            std::collections::BTreeMap::new();
        for e in entries {
            by.entry(e.header.author).or_default().push(e);
        }
        by.into_iter()
            .map(|(a, chain)| {
                let mut d = crate::snapshot::chain_start(h, &a);
                for e in &chain {
                    d = crate::snapshot::chain_step(h, &d, e);
                }
                let last = chain.last().expect("a chain is not empty");
                (a, chain.len() as u64, last.id, d)
            })
            .collect()
    }

    fn note_of(
        rules: u32,
        circle: &CircleId,
        cursor: u64,
        full_ms: u64,
        marks: &[NoteMark],
    ) -> crate::snapshot::Snapshot {
        crate::snapshot::Snapshot {
            rules,
            circle: *circle,
            written_ms: 0,
            full_ms,
            cursor,
            marks: marks
                .iter()
                .map(|(a, seq, head, digest)| {
                    (
                        *a,
                        crate::snapshot::Mark {
                            seq: *seq,
                            head: *head,
                            digest: *digest,
                        },
                    )
                })
                .collect(),
        }
    }

    /// Work out what a note covers, as `Profile` does on open.
    pub fn note_plan(
        h: &dyn Hasher,
        rules: u32,
        circle: &CircleId,
        cursor: u64,
        marks: &[NoteMark],
        entries: &[kibiina_core::entry::Entry],
        now_ms: u64,
    ) -> NotePlan {
        let note = note_of(rules, circle, cursor, 7, marks);
        let p = crate::snapshot::plan(h, Some(&note), circle, entries, now_ms);
        NotePlan {
            trusted: p.trusted,
            used_note: matches!(p.how, crate::snapshot::OpenHow::Snapshot),
            changed_authors: p.changed_authors,
            next_cursor: p.next_cursor,
        }
    }

    /// Read a note's plain bytes, and write what was read back. `None` when
    /// the bytes are not a note.
    pub fn note_decode_encode(bytes: &[u8]) -> Option<Vec<u8>> {
        let s = crate::snapshot::Snapshot::decode(bytes).ok()?;
        Some(s.encode())
    }

    /// A note in plain bytes (before sealing), for a starting input.
    pub fn note_plain(circle: &CircleId, marks: &[NoteMark]) -> Vec<u8> {
        note_of(crate::snapshot::RULES, circle, 3, 7, marks).encode()
    }

    /// Seal a note the way a device does, for the round trip.
    pub fn note_seal(
        aead: &dyn kibiina_core::crypto::Aead,
        entropy: &dyn kibiina_core::crypto::Entropy,
        key: &[u8; 32],
        circle: &CircleId,
        marks: &[NoteMark],
    ) -> Vec<u8> {
        note_of(crate::snapshot::RULES, circle, 3, 7, marks).seal(aead, entropy, key)
    }

    /// Open a stored note. The marks, when it opens.
    pub fn note_open(
        aead: &dyn kibiina_core::crypto::Aead,
        key: &[u8; 32],
        circle: &CircleId,
        stored: &[u8],
    ) -> Option<Vec<NoteMark>> {
        let s = crate::snapshot::Snapshot::open(aead, key, circle, stored)?;
        Some(
            s.marks
                .into_iter()
                .map(|(a, m)| (a, m.seq, m.head, m.digest))
                .collect(),
        )
    }
}
