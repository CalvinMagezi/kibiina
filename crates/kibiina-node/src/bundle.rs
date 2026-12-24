//! `.circle` bundles: a file that carries a circle's sealed segments by hand,
//! over a chat, an email or a cable. A bundle is what a blind store holds, in
//! one file, so importing is the same as pulling. The sender of the file learns
//! no more than a store would: names, sizes, nothing readable.

use std::collections::BTreeSet;

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_crypto::{OsEntropy, Suite};
use kibiina_sync::{BlindStore, Keys, MemBlindStore, SyncReport, circle_tag};

use crate::profile::{Profile, now_ms};

const MAGIC: &[u8; 16] = b"KIBIINA-BUNDLE\x00\x01";
/// Most files in one bundle, and the biggest one. Parsers must not be made to
/// allocate without limit by a hostile file.
const MAX_FILES: u64 = 100_000;
const MAX_FILE_BYTES: usize = 8 << 20;
/// Longest segment name we accept.
const MAX_NAME: usize = 200;

/// Files of a bundle as `(store name, sealed bytes)`.
pub type Files = Vec<(String, Vec<u8>)>;

pub fn encode_bundle(files: &Files) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(files.len() as u64);
    for (name, bytes) in files {
        e.array(2).text(name).bytes(bytes);
    }
    let mut out = MAGIC.to_vec();
    out.extend(e.finish());
    out
}

pub fn decode_bundle(bytes: &[u8]) -> Result<Files, Error> {
    let body = bytes
        .strip_prefix(MAGIC.as_slice())
        .ok_or(Error::BadEncoding("this is not a Kibiina bundle"))?;
    let mut d = Dec::new(body);
    let n = d.array()?;
    if n > MAX_FILES {
        return Err(Error::BadEncoding("bundle has too many files"));
    }
    let mut out = Vec::new();
    for _ in 0..n {
        if d.array()? != 2 {
            return Err(Error::BadEncoding("bundle file shape"));
        }
        let name = d.text(MAX_NAME)?.to_string();
        out.push((name, d.bytes(MAX_FILE_BYTES)?.to_vec()));
    }
    d.end()?;
    Ok(out)
}

impl Profile {
    /// Write a bundle of what this device holds, for sending by hand: every
    /// record, and the pictures on records that are here (G-840). Kept files do
    /// not travel this way.
    pub fn export(&self) -> Result<Vec<u8>, Error> {
        #[cfg_attr(not(feature = "native"), allow(unused_mut))]
        let mut files = self.record_files()?;
        #[cfg(feature = "native")]
        files.extend(self.pieces_to_carry()?);
        Ok(encode_bundle(&files))
    }

    /// The same without the pictures, for a file that must be small.
    pub fn export_without_pictures(&self) -> Result<Vec<u8>, Error> {
        Ok(encode_bundle(&self.record_files()?))
    }

    /// What a blind store would hold of this device's records.
    fn record_files(&self) -> Result<Files, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let mem = MemBlindStore::new();
        let authors: Vec<DeviceId> = c.log().authors().copied().collect();
        for a in authors {
            kibiina_sync::push(c, &a, &mem, &self.keys, &suite.crypto(), &OsEntropy)
                .map_err(|e| Error::Storage(e.to_string()))?;
        }
        // A member that is owed a key finds it in the file too (ADR-0039).
        self.leave_keys(&mem, true)?;
        // And someone with only the words finds the way in, as in a store: the
        // carried file is the one restore road with no server (ADR-0065). It is
        // sealed to the recovery member, so the words are needed to open it.
        self.publish_pointer(&mem)?;
        let files: Files = mem
            .names()
            .into_iter()
            .filter_map(|n| mem.get(&n).ok().flatten().map(|b| (n, b)))
            .collect();
        Ok(files)
    }

    /// Whether a bundle holds another circle's records and none of this one's,
    /// so that a screen can say so and not "nothing new" (G-557). Told by the
    /// names alone, which only this circle's keys can make.
    pub fn bundle_is_foreign(&self, bytes: &[u8]) -> Result<bool, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let files = decode_bundle(bytes)?;
        let mut tags = Vec::new();
        for epoch in 0..=c.state().epoch.0 {
            for key in self.keys.all(&Epoch(epoch)) {
                tags.push(format!("{}/", circle_tag(&suite.hasher, key, &c.id())));
            }
        }
        let segments = |n: &str| n.ends_with(".seg");
        Ok(files.iter().any(|(n, _)| segments(n))
            && !files
                .iter()
                .any(|(n, _)| segments(n) && tags.iter().any(|t| n.starts_with(t.as_str()))))
    }

    /// Read a bundle. Everything in it goes through the same checks as a pull.
    pub fn import(&mut self, bytes: &[u8]) -> Result<SyncReport, Error> {
        let files = decode_bundle(bytes)?;
        let mem = MemBlindStore::new();
        for (name, data) in &files {
            // A name that breaks the rules is a damaged bundle, not a crash.
            mem.put_if_absent(name, data)
                .map_err(|_| Error::BadEncoding("the bundle has a bad file name"))?;
        }
        let suite = Suite::default();
        let mut report = SyncReport::default();
        let mut hints = Keys::new();
        let mut looked = false;
        for _ in 0..8 {
            let mut keys = self.keys.clone();
            for (e, k) in &hints {
                keys.insert(*e, *k);
            }
            let c = self.circle_mut()?;
            let pulled = kibiina_sync::pull(
                c,
                &mem,
                &keys,
                &suite.crypto(),
                now_ms(),
                &mut BTreeSet::new(),
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
            self.persist_new()?;
            let mut more = self.refresh_keys()?;
            more |= self.confirm_keys(&hints)?;
            // A later round meets again what an earlier one stored: only the
            // first round's duplicates are news.
            let duplicates = if report.stored > 0 {
                report.duplicates
            } else {
                pulled.duplicates
            };
            report.absorb(pulled);
            report.duplicates = duplicates;
            if !looked && self.wants_drop(report.held) {
                looked = true;
                hints = self.read_drops(&mem)?;
                more |= !hints.is_empty();
            }
            if !more {
                break;
            }
        }
        // Once the records are in, the pictures they name.
        #[cfg(feature = "native")]
        self.take_pieces(&files)?;
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_refusals() {
        let files: Files = vec![("a/b/c.seg".into(), vec![1, 2, 3]), ("d".into(), vec![])];
        let b = encode_bundle(&files);
        assert_eq!(decode_bundle(&b).unwrap(), files);
        assert!(decode_bundle(b"nope").is_err());
        assert!(decode_bundle(&b[..b.len() - 1]).is_err());
        let mut extra = b.clone();
        extra.push(0);
        assert!(decode_bundle(&extra).is_err());
    }
}
