//! The trusted local snapshot: how a device opens a big circle fast (ADR-0022).
//!
//! Opening replays every stored entry through the seven checks. Almost all of
//! the time goes on check 4, the signature: 17 s per 20,000 entries on a cheap
//! phone, about a minute by the fourth year of a farm. A device that has
//! already checked those signatures once does not need to check them again on
//! every open, so it keeps a small sealed note of what it checked.
//!
//! **What the note is.** For each author, the newest seq checked, that entry's
//! id, and a hash chain over every `(id, signature)` up to it. The note is
//! sealed (XChaCha20-Poly1305) under a key made from this device's own secrets,
//! so only this device can have written it. It never leaves the device, is
//! never sent to a store and never trusted from anyone else.
//!
//! **What it trusts.** That this device's own earlier checks were right, and
//! that nobody who can write the device's key file has tampered with it (such
//! a person can already sign as the device). Nothing from a peer, a store or a
//! hub.
//!
//! **How an open uses it.** The stored entries are hashed again and compared
//! with the chain. Any change to one id, one signature or one missing entry
//! breaks the chain for that author, and that author is checked in full. For a
//! chain that matches, the signature check is skipped for its entries, except:
//!
//! * every control entry (they decide who may write, and there are few),
//! * a rolling slice of the rest, so each entry is checked again within about
//!   [`AUDIT_DIV`] opens whatever happens (the audit),
//! * every entry newer than the note (written or received since).
//!
//! The other six checks (id, circle, chain, role, payload opens) always run.
//! A device with no note, a note it cannot open, a note from other rules
//! ([`RULES`]) or `kibiina check` checks everything.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::{Aead, Entropy, Hasher, Verifier};
use kibiina_core::entry::{Entry, EntryClass};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, EntryId};
use kibiina_core::seal::LABEL_HEADER_SIG;

/// Where the sealed note lives in the device's small settings.
pub const SNAPSHOT_KEY: &str = "snapshot/v1";
/// The version of the ingest rules the note vouches for. Raise it whenever a
/// change to the seven checks, or to who may write what, means entries that
/// passed before might not pass now. A note from another number is ignored.
pub const RULES: u32 = 3;
/// A slice of `1 / AUDIT_DIV` of the entries is checked again on every open, so
/// every signature is rechecked within this many opens.
pub const AUDIT_DIV: u64 = 32;
/// The slice is never smaller than this many entries (or all, if fewer).
pub const AUDIT_MIN: u64 = 128;

const FORMAT: u64 = 1;
const LABEL: &str = "circle/v0/local-snapshot";

/// How far a device's checks have got for one author.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mark {
    pub seq: u64,
    pub head: EntryId,
    /// Hash chain over `(id, signature)` of entries 1 to `seq`.
    pub digest: [u8; 32],
}

/// The note, opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub rules: u32,
    pub circle: CircleId,
    pub written_ms: u64,
    /// When every signature was last checked again (a full open, or the audit
    /// came all the way round).
    pub full_ms: u64,
    /// Where the audit slice starts, as a position among the stored entries.
    pub cursor: u64,
    pub marks: BTreeMap<DeviceId, Mark>,
}

pub(crate) fn chain_start(h: &dyn Hasher, author: &DeviceId) -> [u8; 32] {
    h.hash(LABEL, &[b"chain", &author.0])
}

pub(crate) fn chain_step(h: &dyn Hasher, prev: &[u8; 32], e: &Entry) -> [u8; 32] {
    h.hash(LABEL, &[b"link", prev, &e.id.0, &e.signature])
}

/// The key that seals the note. Made from this device's own secrets with a
/// domain label, so it is unrelated to any other key made from them.
pub(crate) fn note_key(h: &dyn Hasher, seed: &[u8; 32], secret: &[u8; 32]) -> [u8; 32] {
    h.hash(LABEL, &[b"key", seed, secret])
}

impl Snapshot {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut e = Enc::new();
        e.array(7)
            .uint(FORMAT)
            .uint(u64::from(self.rules))
            .bytes(&self.circle.0)
            .uint(self.written_ms)
            .uint(self.full_ms)
            .uint(self.cursor);
        e.array(self.marks.len() as u64);
        for (a, m) in &self.marks {
            e.array(4)
                .bytes(&a.0)
                .uint(m.seq)
                .bytes(&m.head.0)
                .bytes(&m.digest);
        }
        e.finish()
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let mut d = Dec::new(bytes);
        if d.array()? != 7 || d.uint()? != FORMAT {
            return Err(Error::BadEncoding("snapshot shape"));
        }
        let rules = u32::try_from(d.uint()?).map_err(|_| Error::BadEncoding("snapshot rules"))?;
        let circle = CircleId(d.bytes_exact::<32>()?);
        let (written_ms, full_ms, cursor) = (d.uint()?, d.uint()?, d.uint()?);
        let n = d.array()?;
        if n > 4096 {
            return Err(Error::BadEncoding("snapshot has too many authors"));
        }
        let mut marks = BTreeMap::new();
        for _ in 0..n {
            if d.array()? != 4 {
                return Err(Error::BadEncoding("snapshot mark shape"));
            }
            let a = DeviceId(d.bytes_exact::<32>()?);
            let m = Mark {
                seq: d.uint()?,
                head: EntryId(d.bytes_exact::<32>()?),
                digest: d.bytes_exact::<32>()?,
            };
            marks.insert(a, m);
        }
        d.end()?;
        Ok(Self {
            rules,
            circle,
            written_ms,
            full_ms,
            cursor,
            marks,
        })
    }

    /// Seal for the device's settings: a fresh nonce, then the sealed bytes.
    pub(crate) fn seal(&self, aead: &dyn Aead, entropy: &dyn Entropy, key: &[u8; 32]) -> Vec<u8> {
        let mut nonce = [0u8; 24];
        entropy.fill(&mut nonce);
        let mut out = nonce.to_vec();
        out.extend(aead.seal(key, &nonce, &self.circle.0, &self.encode()));
        out
    }

    /// Open a stored note. `None` for anything wrong with it: another device's
    /// note, damage, another circle, an unknown format. The caller then checks
    /// everything, which is always safe.
    pub(crate) fn open(
        aead: &dyn Aead,
        key: &[u8; 32],
        circle: &CircleId,
        stored: &[u8],
    ) -> Option<Self> {
        let nonce: [u8; 24] = stored.get(..24)?.try_into().ok()?;
        let plain = aead.open(key, &nonce, &circle.0, stored.get(24..)?)?;
        let s = Self::decode(&plain).ok()?;
        (s.circle == *circle).then_some(s)
    }
}

/// Why an open checked everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenHow {
    /// Nothing stored yet. Nothing to check.
    Empty,
    /// The note was used. Most signatures were not checked again.
    Snapshot,
    /// Every signature was checked, and this is why.
    Full(&'static str),
}

/// What the last open did, for `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenReport {
    /// Entries held.
    pub entries: u64,
    /// Entries whose signature check was skipped on the strength of the note.
    pub trusted: u64,
    /// Signatures actually checked during the open.
    pub checked: u64,
    pub how: OpenHow,
    /// Authors whose stored entries no longer matched the note (damage, or the
    /// database was swapped). Their entries were all checked in full.
    pub changed_authors: u64,
    /// When every signature was last checked again (milliseconds).
    pub last_full_ms: u64,
}

impl OpenReport {
    pub(crate) fn none() -> Self {
        Self {
            entries: 0,
            trusted: 0,
            checked: 0,
            how: OpenHow::Empty,
            changed_authors: 0,
            last_full_ms: 0,
        }
    }
}

/// What to trust on this open, and where the audit goes next.
pub(crate) struct Plan {
    /// Ids whose signature check is skipped.
    pub trusted: BTreeSet<[u8; 32]>,
    pub how: OpenHow,
    pub changed_authors: u64,
    pub next_cursor: u64,
    pub full_ms: u64,
}

/// Work out which stored entries the note covers. `entries` are in the order
/// the store gives them: authors in order, each in seq order.
pub(crate) fn plan(
    h: &dyn Hasher,
    prior: Option<&Snapshot>,
    circle: &CircleId,
    entries: &[Entry],
    now_ms: u64,
) -> Plan {
    let n = entries.len() as u64;
    let full = |why: &'static str| Plan {
        trusted: BTreeSet::new(),
        how: if n == 0 {
            OpenHow::Empty
        } else {
            OpenHow::Full(why)
        },
        changed_authors: 0,
        next_cursor: 0,
        full_ms: now_ms,
    };
    let Some(prior) = prior else {
        return full("no earlier check is on record");
    };
    if prior.circle != *circle {
        return full("the note is for another circle");
    }
    if prior.rules != RULES {
        return full("the rules changed since the last check");
    }
    if n == 0 {
        return full("empty");
    }

    // Pass 1: walk each author's chain once and see whether it still matches.
    struct Walk {
        count: u64,
        digest: [u8; 32],
        matched: Option<bool>,
        ordered: bool,
    }
    let mut walks: BTreeMap<DeviceId, Walk> = BTreeMap::new();
    for e in entries {
        let w = walks.entry(e.header.author).or_insert_with(|| Walk {
            count: 0,
            digest: chain_start(h, &e.header.author),
            matched: None,
            ordered: true,
        });
        w.count += 1;
        if e.header.seq != w.count {
            w.ordered = false;
        }
        w.digest = chain_step(h, &w.digest, e);
        if let Some(m) = prior.marks.get(&e.header.author)
            && m.seq == w.count
        {
            w.matched = Some(m.digest == w.digest && m.head == e.id);
        }
    }
    let mut covered: BTreeMap<DeviceId, u64> = BTreeMap::new();
    let mut changed = 0u64;
    for (a, m) in &prior.marks {
        match walks.get(a) {
            Some(w) if w.ordered && w.matched == Some(true) => {
                covered.insert(*a, m.seq);
            }
            // The note named an author whose stored entries are fewer than it
            // says, or differ from it.
            _ => changed += 1,
        }
    }

    // Pass 2: the audit slice, then the ids to trust.
    let slice = (n / AUDIT_DIV).max(AUDIT_MIN).min(n);
    let start = prior.cursor % n;
    let wrapped = start + slice >= n;
    let mut trusted = BTreeSet::new();
    for (i, e) in entries.iter().enumerate() {
        let in_slice = ((i as u64 + n - start) % n) < slice;
        let inside = covered
            .get(&e.header.author)
            .is_some_and(|s| e.header.seq <= *s);
        if inside && !in_slice && e.header.class != EntryClass::Control {
            trusted.insert(e.id.0);
        }
    }
    Plan {
        trusted,
        how: OpenHow::Snapshot,
        changed_authors: changed,
        next_cursor: (start + slice) % n,
        full_ms: if wrapped { now_ms } else { prior.full_ms },
    }
}

/// The real verifier, except that it takes the word of the note for entries the
/// note covers. It counts the signatures it does check.
pub(crate) struct NoteVerifier<'a> {
    inner: &'a dyn Verifier,
    trusted: BTreeSet<[u8; 32]>,
    checked: Cell<u64>,
    skipped: Cell<u64>,
}

impl<'a> NoteVerifier<'a> {
    pub(crate) fn new(inner: &'a dyn Verifier, trusted: BTreeSet<[u8; 32]>) -> Self {
        Self {
            inner,
            trusted,
            checked: Cell::new(0),
            skipped: Cell::new(0),
        }
    }

    pub(crate) fn checked(&self) -> u64 {
        self.checked.get()
    }

    pub(crate) fn skipped(&self) -> u64 {
        self.skipped.get()
    }
}

impl Verifier for NoteVerifier<'_> {
    fn verify(&self, who: &DeviceId, message: &[u8], signature: &[u8]) -> bool {
        // The message is the label and then the entry id (seal::signing_message).
        let id = message
            .get(LABEL_HEADER_SIG.len()..)
            .and_then(|s| <[u8; 32]>::try_from(s).ok());
        if id.is_some_and(|id| self.trusted.contains(&id)) {
            self.skipped.set(self.skipped.get() + 1);
            return true;
        }
        self.checked.set(self.checked.get() + 1);
        self.inner.verify(who, message, signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kibiina_core::entry::{Header, Hlc};
    use kibiina_core::ids::Epoch;
    use kibiina_crypto::{OsEntropy, Sha256Hasher, XChaChaAead};

    fn entry(author: u8, seq: u64, class: EntryClass) -> Entry {
        let mut id = [0u8; 32];
        id[0] = author;
        id[1..9].copy_from_slice(&seq.to_be_bytes());
        Entry {
            id: EntryId(id),
            header: Header {
                circle: CircleId([9; 32]),
                author: DeviceId([author; 32]),
                seq,
                prev: None,
                epoch: Epoch(0),
                class,
                hlc: Hlc {
                    wall_ms: seq,
                    counter: 0,
                },
                control_head: None,
                kind: "t.k".into(),
                schema: 1,
            },
            ciphertext: vec![],
            signature: vec![seq as u8; 64],
        }
    }

    fn marks_for(entries: &[Entry], upto: &BTreeMap<u8, u64>) -> BTreeMap<DeviceId, Mark> {
        let h = Sha256Hasher;
        let mut out = BTreeMap::new();
        for (a, k) in upto {
            let author = DeviceId([*a; 32]);
            let mut d = chain_start(&h, &author);
            let mut last = None;
            for e in entries
                .iter()
                .filter(|e| e.header.author == author && e.header.seq <= *k)
            {
                d = chain_step(&h, &d, e);
                last = Some(e.id);
            }
            out.insert(
                author,
                Mark {
                    seq: *k,
                    head: last.unwrap(),
                    digest: d,
                },
            );
        }
        out
    }

    fn many(per_author: u64) -> Vec<Entry> {
        let mut v = Vec::new();
        for a in [1u8, 2] {
            for s in 1..=per_author {
                let class = if s == 1 {
                    EntryClass::Control
                } else {
                    EntryClass::Data
                };
                v.push(entry(a, s, class));
            }
        }
        v
    }

    fn snap(marks: BTreeMap<DeviceId, Mark>, cursor: u64) -> Snapshot {
        Snapshot {
            rules: RULES,
            circle: CircleId([9; 32]),
            written_ms: 5,
            full_ms: 5,
            cursor,
            marks,
        }
    }

    #[test]
    fn the_note_seals_and_opens_only_for_its_own_key_and_circle() {
        let s = snap(marks_for(&many(3), &BTreeMap::from([(1, 3), (2, 2)])), 4);
        let key = [3u8; 32];
        let sealed = s.seal(&XChaChaAead, &OsEntropy, &key);
        let circle = CircleId([9; 32]);
        assert_eq!(
            Snapshot::open(&XChaChaAead, &key, &circle, &sealed),
            Some(s.clone())
        );
        assert!(Snapshot::open(&XChaChaAead, &[4; 32], &circle, &sealed).is_none());
        assert!(Snapshot::open(&XChaChaAead, &key, &CircleId([8; 32]), &sealed).is_none());
        let mut bad = sealed.clone();
        bad[30] ^= 1;
        assert!(Snapshot::open(&XChaChaAead, &key, &circle, &bad).is_none());
        assert!(Snapshot::open(&XChaChaAead, &key, &circle, &sealed[..10]).is_none());
        assert!(Snapshot::open(&XChaChaAead, &key, &circle, &[]).is_none());
    }

    #[test]
    fn a_matching_note_trusts_data_entries_but_never_control_entries() {
        let es = many(300);
        let s = snap(marks_for(&es, &BTreeMap::from([(1, 250), (2, 300)])), 0);
        let p = plan(&Sha256Hasher, Some(&s), &CircleId([9; 32]), &es, 99);
        assert_eq!(p.how, OpenHow::Snapshot);
        assert_eq!(p.changed_authors, 0);
        // The slice at the start (600 / 32 = 18, so the minimum 128) is checked.
        let checked = |a: u8, seq: u64| !p.trusted.contains(&entry(a, seq, EntryClass::Data).id.0);
        assert!(checked(1, 1), "a control entry is always checked");
        assert!(checked(1, 2), "inside the audit slice");
        assert!(!checked(1, 200), "covered and outside the slice");
        assert!(checked(1, 251), "newer than the note");
        assert!(!checked(2, 300));
        assert_eq!(p.next_cursor, 128);
        assert_eq!(p.full_ms, 5, "the audit has not come round");
    }

    #[test]
    fn the_audit_comes_round_and_says_so() {
        let es = many(300);
        let s = snap(marks_for(&es, &BTreeMap::from([(1, 300), (2, 300)])), 0);
        let mut at = 0;
        let mut seen = BTreeSet::new();
        let mut cursor = s.cursor;
        for round in 0..10 {
            let mut s2 = s.clone();
            s2.cursor = cursor;
            let p = plan(
                &Sha256Hasher,
                Some(&s2),
                &CircleId([9; 32]),
                &es,
                100 + round,
            );
            for e in &es {
                if !p.trusted.contains(&e.id.0) {
                    seen.insert((e.header.author, e.header.seq));
                }
            }
            cursor = p.next_cursor;
            if p.full_ms >= 100 {
                at = round;
                break;
            }
        }
        assert!(at >= 3, "600 entries in slices of 128 take 5 opens: {at}");
        assert_eq!(seen.len(), es.len(), "every entry was checked in the cycle");
    }

    #[test]
    fn one_changed_signature_or_missing_entry_distrusts_that_author_only() {
        let es = many(300);
        let s = snap(marks_for(&es, &BTreeMap::from([(1, 300), (2, 300)])), 0);
        let mut bent = es.clone();
        bent[10].signature[0] ^= 1;
        let p = plan(&Sha256Hasher, Some(&s), &CircleId([9; 32]), &bent, 99);
        assert_eq!(p.changed_authors, 1);
        assert!(
            !p.trusted.contains(&bent[11].id.0),
            "author 1 is all checked"
        );
        assert!(p.trusted.contains(&bent[299 + 200].id.0), "author 2 is not");
        let mut short = es.clone();
        short.remove(150);
        let p = plan(&Sha256Hasher, Some(&s), &CircleId([9; 32]), &short, 99);
        assert_eq!(p.changed_authors, 1);
    }

    #[test]
    fn no_note_wrong_circle_or_other_rules_check_everything() {
        let es = many(200);
        let good = snap(marks_for(&es, &BTreeMap::from([(1, 200), (2, 200)])), 0);
        let c = CircleId([9; 32]);
        let none = plan(&Sha256Hasher, None, &c, &es, 7);
        assert!(matches!(none.how, OpenHow::Full(_)) && none.trusted.is_empty());
        assert_eq!(none.full_ms, 7);
        let mut other = good.clone();
        other.rules = RULES + 1;
        assert!(matches!(
            plan(&Sha256Hasher, Some(&other), &c, &es, 7).how,
            OpenHow::Full(_)
        ));
        let mut elsewhere = good;
        elsewhere.circle = CircleId([1; 32]);
        assert!(matches!(
            plan(&Sha256Hasher, Some(&elsewhere), &c, &es, 7).how,
            OpenHow::Full(_)
        ));
        assert_eq!(plan(&Sha256Hasher, None, &c, &[], 7).how, OpenHow::Empty);
    }

    #[test]
    fn the_verifier_skips_only_trusted_ids_and_counts_both() {
        struct Never;
        impl Verifier for Never {
            fn verify(&self, _: &DeviceId, _: &[u8], _: &[u8]) -> bool {
                false
            }
        }
        let id = EntryId([5; 32]);
        let v = NoteVerifier::new(&Never, BTreeSet::from([[5u8; 32]]));
        let who = DeviceId([1; 32]);
        assert!(v.verify(&who, &kibiina_core::seal::signing_message(&id), b"x"));
        assert!(!v.verify(
            &who,
            &kibiina_core::seal::signing_message(&EntryId([6; 32])),
            b"x"
        ));
        assert!(!v.verify(&who, b"short", b"x"));
        assert_eq!((v.skipped(), v.checked()), (1, 2));
    }
}
