//! What this device can show about the copies of its circle (ADR-0075).
//!
//! A device in a circle is not a backed up device. This module keeps the facts
//! apart: what a sync sent to one place, what still waits, and whether that
//! place alone can rebuild what this device keeps. Where there is no fact, the
//! answer is `None` and never a guess.

use std::collections::BTreeSet;
use std::fs;

use kibiina_core::circle::Circle;
use kibiina_core::crypto::Hasher;
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::{EntryId, Epoch};
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use crate::blob::{BlobRef, LABEL_BLOB_CHUNK};
use crate::health::HEARTBEAT_KIND;
use crate::keep_big::BigRef;
use crate::places::{CHECKED, SYNCED};
use crate::profile::{Profile, io, now_ms};

/// A check names at most this many things that are missing.
const NAMED_MOST: usize = 20;

/// What this device has noted about one place, from its own disk alone.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlaceNotes {
    /// When a sync with the place last finished, by this device's clock.
    pub sent_ms: Option<u64>,
    /// Records this device wrote that the place has not been sent.
    pub unsent_records: u64,
    pub checked: Option<Checked>,
}

/// The last time the place was read back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checked {
    pub at_ms: u64,
    /// Everything looked for could be rebuilt from the place alone.
    pub whole: bool,
    /// Nothing has been added to the circle since. A heartbeat does not count.
    pub current: bool,
}

/// What [`Profile::check_copy`] found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CopyCheck {
    pub records: usize,
    pub records_missing: usize,
    pub files: usize,
    pub databases: usize,
    /// Pictures and app files this device holds a piece of.
    pub other_pieces: usize,
    /// What could not be rebuilt, the first few by name.
    pub missing: Vec<String>,
    pub missing_count: usize,
}

impl CopyCheck {
    pub fn whole(&self) -> bool {
        self.records_missing == 0 && self.missing_count == 0
    }

    fn lacks(&mut self, what: String) {
        self.missing_count += 1;
        if self.missing.len() < NAMED_MOST {
            self.missing.push(what);
        }
    }
}

impl Profile {
    /// Every record that a second copy should hold.
    fn records(&self) -> Result<Vec<EntryId>, Error> {
        Ok(self
            .need_circle()?
            .log()
            .replay()
            .iter()
            .filter(|e| !(e.header.class == EntryClass::Data && e.header.kind == HEARTBEAT_KIND))
            .map(|e| e.id)
            .collect())
    }

    /// What is noted about `place`. Reads nothing outside this device.
    pub fn place_notes(&self, place: &str) -> Result<PlaceNotes, Error> {
        let me = self.device_id();
        let head = self.need_circle()?.log().head_seq(&me);
        let sent = self.noted_ms(&format!("pushed_through/{place}"))?;
        let checked = match self.store.kv_get(&format!("{CHECKED}/{place}"))? {
            Some(v) if v.len() == 24 => {
                let at = |i: usize| u64::from_be_bytes(v[i..i + 8].try_into().unwrap_or_default());
                Some(Checked {
                    at_ms: at(0),
                    current: at(8) == self.records()?.len() as u64,
                    whole: at(16) == 0,
                })
            }
            _ => None,
        };
        Ok(PlaceNotes {
            sent_ms: self.noted_ms(&format!("{SYNCED}/{place}"))?,
            unsent_records: head.saturating_sub(sent.unwrap_or(0)),
            checked,
        })
    }

    /// When the eight words last rebuilt this circle from a shared place, on
    /// this device.
    pub fn restore_tested_ms(&self) -> Result<Option<u64>, Error> {
        self.noted_ms("restore_test")
    }

    /// What a check of the kept files and databases would have to read.
    pub fn check_copy_bytes(&self) -> Result<(usize, u64), Error> {
        let view = self.keep_view()?;
        let files = view.latest.values().filter_map(|k| k.size());
        let dbs = self.databases()?;
        let dbs = dbs
            .iter()
            .filter_map(|d| d.latest.as_ref().map(|s| s.total));
        Ok(files
            .chain(dbs)
            .fold((0, 0), |(n, b), size| (n + 1, b + size)))
    }

    /// Can `store` alone rebuild what this device keeps? Every record this
    /// device holds, the newest version of every kept file and database, and
    /// the pieces of pictures and app files held here are read from the store
    /// and checked against their hashes. Nothing is read from this device's
    /// own pieces, and nothing is written to the store. The answer is noted.
    pub fn check_copy(&mut self, store: &dyn BlindStore) -> Result<CopyCheck, Error> {
        let suite = Suite::default();
        self.catch_up()?;
        let mut out = CopyCheck::default();

        let mine = self.records()?;
        let mut there = Circle::new(self.need_circle()?.id());
        kibiina_sync::pull(
            &mut there,
            store,
            &self.keys,
            &suite.crypto(),
            now_ms(),
            &mut BTreeSet::new(),
        )
        .map_err(|e| Error::Storage(e.to_string()))?;
        let found: BTreeSet<EntryId> = there.log().replay().iter().map(|e| e.id).collect();
        out.records = mine.len();
        out.records_missing = mine.iter().filter(|i| !found.contains(i)).count();

        // Pieces already looked at, so a picture check does not read them twice.
        let mut looked = BTreeSet::new();
        let view = self.keep_view()?;
        for (path, kept) in &view.latest {
            let ok = match (&kept.file, &kept.big) {
                (Some(blob), _) => self.in_store(blob, store, &mut looked)?.is_some(),
                (None, Some(big)) => self.big_in_store(big, store, &mut looked)?,
                (None, None) => continue,
            };
            out.files += 1;
            if !ok {
                out.lacks(format!("file {path}"));
            }
        }
        for d in self.databases()? {
            let Some(snapshot) = d.latest.as_ref() else {
                continue;
            };
            out.databases += 1;
            if !self.db_in_store(snapshot, store, &mut looked)? {
                out.lacks(format!("database {}", d.name));
            }
        }
        self.other_pieces_in_store(store, &looked, &mut out)?;

        let mut note = Vec::with_capacity(24);
        let bad = out.records_missing + out.missing_count;
        for n in [now_ms(), mine.len() as u64, bad as u64] {
            note.extend_from_slice(&n.to_be_bytes());
        }
        self.store
            .kv_set(&format!("{CHECKED}/{}", store.place()), &note)?;
        Ok(out)
    }

    /// The bytes of `blob` read from `store` alone. `None` when a piece is not
    /// there or is not what its name says.
    pub(crate) fn in_store(
        &self,
        blob: &BlobRef,
        store: &dyn BlindStore,
        looked: &mut BTreeSet<String>,
    ) -> Result<Option<Vec<u8>>, Error> {
        let dir = self.blob_dir(blob.epoch)?;
        let hasher = Suite::default().hasher;
        let mut sealed = Vec::with_capacity(blob.chunks.len());
        for want in &blob.chunks {
            let name = hex::encode(want);
            let got = store
                .get(&format!("{dir}{name}"))
                .map_err(|e| Error::Storage(e.to_string()))?;
            looked.insert(name);
            match got {
                Some(b) if hasher.hash(LABEL_BLOB_CHUNK, &[&b]) == *want => sealed.push(b),
                _ => return Ok(None),
            }
        }
        Ok(self.blob_open(blob, &sealed).ok())
    }

    fn big_in_store(
        &self,
        big: &BigRef,
        store: &dyn BlindStore,
        looked: &mut BTreeSet<String>,
    ) -> Result<bool, Error> {
        let Some(list) = self.in_store(&big.manifest, store, looked)? else {
            return Ok(false);
        };
        let Ok(parts) = crate::keep_big::decode_manifest(&list, big) else {
            return Ok(false);
        };
        for part in &parts {
            if self.in_store(part, store, looked)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The pieces on this device that a record names and no kept file or
    /// database covers: pictures, and the files of apps.
    fn other_pieces_in_store(
        &self,
        store: &dyn BlindStore,
        looked: &BTreeSet<String>,
        out: &mut CopyCheck,
    ) -> Result<(), Error> {
        let hasher = Suite::default().hasher;
        let named = self.named_elsewhere();
        for epoch in 0..=self.need_circle()?.state().epoch.0 {
            let Ok(dir) = self.blob_dir(Epoch(epoch)) else {
                continue; // a key this device never held
            };
            let stash = match fs::read_dir(self.stash_dir(Epoch(epoch))) {
                Ok(s) => s,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(io(e)),
            };
            for f in stash {
                let name = f.map_err(io)?.file_name().to_string_lossy().into_owned();
                if !named.contains(&name) || looked.contains(&name) {
                    continue;
                }
                let got = store
                    .get(&format!("{dir}{name}"))
                    .map_err(|e| Error::Storage(e.to_string()))?;
                out.other_pieces += 1;
                let whole =
                    got.is_some_and(|b| hex::encode(&hasher.hash(LABEL_BLOB_CHUNK, &[&b])) == name);
                if !whole {
                    out.lacks("a piece of a picture or an app file".to_string());
                }
            }
        }
        Ok(())
    }
}
