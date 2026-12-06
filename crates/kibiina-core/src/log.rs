//! One replica's view of a circle's entries: ingest, chains, forks, replay.
//!
//! Pure and deterministic. Time comes in as an argument, keys come in through
//! [`Log::add_epoch_key`], and the crypto comes in through [`Crypto`].

use std::collections::{BTreeMap, BTreeSet};

use crate::codec::{decode_entry, encode_header};
use crate::crypto::{Aead, Hasher, Verifier};
use crate::entry::{Entry, EntryClass, Header};
use crate::error::Error;
use crate::hlc::is_clock_suspect;
use crate::ids::{CircleId, DeviceId, EntryId, Epoch};
use crate::membership::KIND_CREATE;
use crate::seal::{circle_id_of, entry_id, open_payload, signing_message};

/// Domain label for the replay state hash (spec 01).
pub const LABEL_STATE_HASH: &str = "circle/v0/state-hash";

/// The checks need these three and nothing else.
pub struct Crypto<'a> {
    pub hasher: &'a dyn Hasher,
    pub verifier: &'a dyn Verifier,
    pub aead: &'a dyn Aead,
}

/// Check 6: may this author write this entry at its `control_head`? Membership
/// and roles arrive in M2. Until then [`AllowAll`] stands in.
pub trait Membership {
    fn check(&self, header: &Header) -> Result<(), Error>;
}

/// Accepts every author. Only for tests and the milestones before M2.
pub struct AllowAll;

impl Membership for AllowAll {
    fn check(&self, _header: &Header) -> Result<(), Error> {
        Ok(())
    }
}

/// What happened to an entry that passed every check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ingested {
    /// Stored and its payload opened.
    Stored,
    /// Already held. Nothing changed.
    Duplicate,
    /// Stored, but the epoch key is missing so the payload is still sealed (S14).
    Pending,
}

/// Two different entries from one author at one seq. Both are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkEvidence {
    pub author: DeviceId,
    pub seq: u64,
    pub kept: EntryId,
    pub other: Entry,
}

/// One replica's entries for one circle.
pub struct Log {
    circle: CircleId,
    chains: BTreeMap<DeviceId, Vec<Entry>>,
    /// Where each held entry sits: its author and its place in that chain.
    /// `get` is called once per entry by list views and by key arrival, so it
    /// must not walk every chain (G-222).
    index: BTreeMap<EntryId, (DeviceId, usize)>,
    /// Every key held for an epoch. Two admins who rotate at once leave two keys
    /// for one epoch (ADR-0030), and an entry is sealed under either.
    keys: BTreeMap<Epoch, Vec<[u8; 32]>>,
    payloads: BTreeMap<EntryId, Vec<u8>>,
    pending: BTreeSet<EntryId>,
    quarantined: BTreeSet<DeviceId>,
    forks: Vec<ForkEvidence>,
    suspect: BTreeSet<EntryId>,
}

impl Log {
    pub fn new(circle: CircleId) -> Self {
        Self {
            circle,
            chains: BTreeMap::new(),
            index: BTreeMap::new(),
            keys: BTreeMap::new(),
            payloads: BTreeMap::new(),
            pending: BTreeSet::new(),
            quarantined: BTreeSet::new(),
            forks: Vec::new(),
            suspect: BTreeSet::new(),
        }
    }

    pub fn circle(&self) -> CircleId {
        self.circle
    }

    /// Check 1 (strict decode, which also derives the id) and then the rest.
    /// `bytes` must be one canonical entry.
    pub fn ingest_bytes(
        &mut self,
        crypto: &Crypto,
        membership: &dyn Membership,
        now_ms: u64,
        bytes: &[u8],
    ) -> Result<Ingested, Error> {
        let entry = decode_entry(bytes, crypto.hasher)?;
        self.ingest(crypto, membership, now_ms, entry)
    }

    /// Run checks 2 to 7 in spec order. Nothing is stored unless all pass.
    pub fn ingest(
        &mut self,
        crypto: &Crypto,
        membership: &dyn Membership,
        now_ms: u64,
        entry: Entry,
    ) -> Result<Ingested, Error> {
        let h = &entry.header;
        // 2. circle. The genesis names the circle by its own hash, so it carries
        // zeros here and is accepted when its hash is this circle's id.
        if h.circle != self.circle {
            let genesis = h.circle == CircleId([0; 32])
                && h.class == EntryClass::Control
                && h.kind == KIND_CREATE
                && h.seq == 1
                && circle_id_of(crypto.hasher, &entry.id) == self.circle;
            if !genesis {
                return Err(Error::WrongCircle);
            }
        }
        // 3. id
        let header_bytes = encode_header(h);
        if entry_id(crypto.hasher, &header_bytes, &entry.ciphertext) != entry.id {
            return Err(Error::BadId);
        }
        // 4. signature
        if !crypto
            .verifier
            .verify(&h.author, &signing_message(&entry.id), &entry.signature)
        {
            return Err(Error::BadSignature);
        }
        // 5. chain
        // Read the chain without creating one: an entry that is turned away
        // must leave no trace, or throwaway keys fill `authors()` (G-174).
        let chain: &[Entry] = self.chains.get(&h.author).map_or(&[], Vec::as_slice);
        let have = chain.len() as u64;
        if h.seq <= have {
            let existing = &chain[(h.seq - 1) as usize];
            if existing.id == entry.id {
                return Ok(Ingested::Duplicate);
            }
            let evidence = ForkEvidence {
                author: h.author,
                seq: h.seq,
                kept: existing.id,
                other: entry.clone(),
            };
            self.quarantined.insert(h.author);
            self.forks.push(evidence);
            return Err(Error::Fork {
                author: h.author,
                seq: h.seq,
            });
        }
        if self.quarantined.contains(&h.author) {
            return Err(Error::AuthorQuarantined { author: h.author });
        }
        if h.seq != have + 1 {
            return Err(Error::NonContiguous {
                author: h.author,
                expected: have + 1,
                got: h.seq,
            });
        }
        if h.prev != chain.last().map(|e| e.id) {
            return Err(Error::BadChain {
                author: h.author,
                seq: h.seq,
            });
        }
        // 6. role (M2)
        membership.check(h)?;
        // 7. open the payload under any key held for the epoch, or hold it as
        // pending. Epoch 0 has the one key the genesis made, so a failure there
        // is a bad entry. Any later epoch may have a second key, because admins
        // who removed someone at the same time each wrote one (ADR-0030): a
        // failure to open means the key may not have reached us yet. Dropping the
        // entry would leave a hole in the author's chain that no later key could
        // fill, and the signature already says who wrote these bytes.
        let held = self.keys.get(&h.epoch);
        let opened = held.and_then(|ks| {
            ks.iter()
                .find_map(|k| open_payload(crypto.aead, k, &entry).ok())
        });
        if opened.is_none() && h.epoch == Epoch(0) && held.is_some() {
            return Err(Error::OpenFailed);
        }
        let outcome = match opened {
            Some(payload) => {
                self.payloads.insert(entry.id, payload);
                Ingested::Stored
            }
            None => {
                self.pending.insert(entry.id);
                Ingested::Pending
            }
        };
        if is_clock_suspect(now_ms, h.hlc) {
            self.suspect.insert(entry.id);
        }
        let chain = self.chains.entry(h.author).or_default();
        self.index.insert(entry.id, (h.author, chain.len()));
        chain.push(entry);
        Ok(outcome)
    }

    /// Learn an epoch key and open every pending entry it unlocks. Returns the
    /// ids that opened. An entry that does not open under its key stays pending
    /// and is listed by [`Log::pending`].
    pub fn add_epoch_key(&mut self, aead: &dyn Aead, epoch: Epoch, key: [u8; 32]) -> Vec<EntryId> {
        let held = self.keys.entry(epoch).or_default();
        if held.contains(&key) {
            return Vec::new();
        }
        held.push(key);
        let waiting: Vec<EntryId> = self.pending.iter().copied().collect();
        let mut opened = Vec::new();
        for id in waiting {
            let Some(entry) = self.get(&id) else { continue };
            if entry.header.epoch != epoch {
                continue;
            }
            if let Ok(payload) = open_payload(aead, &key, entry) {
                self.payloads.insert(id, payload);
                self.pending.remove(&id);
                opened.push(id);
            }
        }
        opened
    }

    pub fn get(&self, id: &EntryId) -> Option<&Entry> {
        let (author, at) = self.index.get(id)?;
        self.chains.get(author)?.get(*at)
    }

    /// The opened payload, if the entry is held and its key is known.
    pub fn payload(&self, id: &EntryId) -> Option<&[u8]> {
        self.payloads.get(id).map(Vec::as_slice)
    }

    /// Authors we hold entries from.
    pub fn authors(&self) -> impl Iterator<Item = &DeviceId> {
        self.chains.keys()
    }

    /// One author's entries in seq order, with no gaps.
    pub fn chain(&self, author: &DeviceId) -> &[Entry] {
        self.chains.get(author).map_or(&[], Vec::as_slice)
    }

    /// Highest contiguous seq held for an author. Zero if none.
    pub fn head_seq(&self, author: &DeviceId) -> u64 {
        self.chains.get(author).map_or(0, |c| c.len() as u64)
    }

    pub fn len(&self) -> usize {
        self.chains.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pending(&self) -> &BTreeSet<EntryId> {
        &self.pending
    }

    pub fn forks(&self) -> &[ForkEvidence] {
        &self.forks
    }

    pub fn is_quarantined(&self, author: &DeviceId) -> bool {
        self.quarantined.contains(author)
    }

    /// Entries whose stamp claimed a time over 24 hours ahead of ours.
    pub fn clock_suspect(&self) -> &BTreeSet<EntryId> {
        &self.suspect
    }

    /// Every held entry in replay order: `(hlc, author, seq)`. Two replicas
    /// holding the same set return the same list.
    pub fn replay(&self) -> Vec<&Entry> {
        let mut all: Vec<&Entry> = self.chains.values().flatten().collect();
        all.sort_by_key(|e| e.order_key());
        all
    }

    /// A hash over the ids in replay order. Equal hashes mean equal histories.
    pub fn state_hash(&self, hasher: &dyn Hasher) -> [u8; 32] {
        let order = self.replay();
        let parts: Vec<&[u8]> = order.iter().map(|e| e.id.0.as_slice()).collect();
        hasher.hash(LABEL_STATE_HASH, &parts)
    }
}
