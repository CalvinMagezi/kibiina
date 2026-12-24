//! Pictures on records (spec 07, ADR-0069), and the pieces a sweep must leave.
//!
//! The protocol never parses payloads (ADR-0004), so this layer only seals,
//! keeps and fetches. What a record says about its picture is the app's own
//! business.

use std::collections::BTreeSet;
use std::fs;

use kibiina_core::Error;
use kibiina_core::crypto::Hasher;
use kibiina_core::entry::EntryClass;
use kibiina_core::hex;
use kibiina_core::ids::Epoch;
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use crate::blob::{BlobRef, LABEL_BLOB_CHUNK, SealedChunks};
use crate::bundle::Files;
use crate::keep::write_atomic;
use crate::profile::{Profile, io};

impl Profile {
    /// Keep the sealed pieces of a picture on this device. Call it before the
    /// record that names them is written, so that a record is never ahead of
    /// its pieces here. The next sync sends them like any other piece.
    pub fn stash_blob(&self, blob: &BlobRef, chunks: &SealedChunks) -> Result<(), Error> {
        let dir = self.stash_dir(blob.epoch);
        fs::create_dir_all(&dir).map_err(io)?;
        for (hash, bytes) in chunks {
            let at = dir.join(hex::encode(hash));
            if !at.is_file() {
                write_atomic(&at, bytes)?;
            }
        }
        Ok(())
    }

    /// The bytes of a picture, from this device or else from the stores, in the
    /// order given. `None` when some of it has not arrived yet.
    pub fn blob_fetch(
        &self,
        blob: &BlobRef,
        stores: &[&dyn BlindStore],
    ) -> Result<Option<Vec<u8>>, Error> {
        match self.keep_pieces(blob, stores)? {
            Some(sealed) => self.blob_open(blob, &sealed).map(Some),
            None => Ok(None),
        }
    }

    /// The pieces on this device that a record names, under the names a store
    /// would give them, for a carried file.
    pub(crate) fn pieces_to_carry(&self) -> Result<Files, Error> {
        let named = self.named_elsewhere();
        let mut files = Files::new();
        for epoch in 0..=self.need_circle()?.state().epoch.0 {
            let Ok(dir) = self.blob_dir(Epoch(epoch)) else {
                continue; // a key this device never held
            };
            let stash = self.stash_dir(Epoch(epoch));
            for name in &named {
                if let Ok(bytes) = fs::read(stash.join(name)) {
                    files.push((format!("{dir}{name}"), bytes));
                }
            }
        }
        Ok(files)
    }

    /// Keep the pieces a carried file brought, when a record here names them
    /// and the bytes are what the name says. Anything else is left: a file
    /// from a stranger must not fill the disk.
    pub(crate) fn take_pieces(&self, files: &Files) -> Result<(), Error> {
        let suite = Suite::default();
        let named = self.named_elsewhere();
        let dirs: Vec<(Epoch, String)> = (0..=self.need_circle()?.state().epoch.0)
            .filter_map(|e| Some((Epoch(e), self.blob_dir(Epoch(e)).ok()?)))
            .collect();
        for (path, bytes) in files {
            let Some((epoch, name)) = dirs
                .iter()
                .find_map(|(e, dir)| path.strip_prefix(dir.as_str()).map(|n| (*e, n)))
            else {
                continue;
            };
            let honest = named.contains(name)
                && hex::encode(&suite.hasher.hash(LABEL_BLOB_CHUNK, &[bytes])) == name;
            if honest {
                let stash = self.stash_dir(epoch);
                fs::create_dir_all(&stash).map_err(io)?;
                let at = stash.join(name);
                if !at.is_file() {
                    write_atomic(&at, bytes)?;
                }
            }
        }
        Ok(())
    }

    /// The names of pieces that something other than a kept file points at: a
    /// picture on a record, or a file of an app. The same bytes make the same
    /// pieces, so a sweep that looked at kept files alone could take them
    /// (G-849). It reads for hex names and not for any layout, since each app
    /// writes its records its own way, and it errs towards keeping.
    pub(crate) fn named_elsewhere(&self) -> BTreeSet<String> {
        let mut named = BTreeSet::new();
        let Ok(c) = self.need_circle() else {
            return named;
        };
        for e in c.valid_replay() {
            let kind = e.header.kind.as_str();
            if e.header.class != EntryClass::Data || kind.starts_with("keep.") {
                continue;
            }
            let Some(payload) = c.log().payload(&e.id) else {
                continue;
            };
            names_in(payload, &mut named);
            #[cfg(feature = "pq-checkpoint")]
            if kind == crate::app::circle::KIND_RELEASE
                && let Ok((_, blobs)) = crate::app::circle::decode(payload)
            {
                for blob in blobs {
                    named.extend(blob.chunks.iter().map(|c| hex::encode(c)));
                }
            }
        }
        named
    }
}

/// Every run of exactly 64 lower case hex digits.
fn names_in(bytes: &[u8], into: &mut BTreeSet<String>) {
    let digit = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    for run in bytes.split(|b| !digit(b)) {
        if run.len() == 64 {
            into.insert(String::from_utf8_lossy(run).into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::names_in;
    use std::collections::BTreeSet;

    #[test]
    fn only_whole_piece_names_are_read() {
        let name = "ab".repeat(32);
        let mut found = BTreeSet::new();
        let text = format!("x\u{1e}{{\"chunks\":[\"{name}\"]}} {name}ff");
        names_in(text.as_bytes(), &mut found);
        assert_eq!(found.into_iter().collect::<Vec<_>>(), [name]);
    }
}
