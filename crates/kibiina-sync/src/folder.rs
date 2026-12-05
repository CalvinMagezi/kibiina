//! The sync conversation over a blind store: push our own entries as sealed
//! segments, pull everyone else's. See `spec/04-sync.md` and `spec/05`.
//!
//! Both directions are idempotent and safe to cut at any point. Pulling never
//! lowers anything we hold: a store that serves an old listing only makes us
//! report that it lacks entries, it cannot roll us back.

use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::circle::Circle;
use kibiina_core::crypto::Entropy;
use kibiina_core::entry::{Entry, EntryClass};
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_core::log::{Crypto, Ingested};

use crate::blind::{BlindStore, StoreError};
use crate::segment::{
    MAX_SEGMENT_ENTRIES, Segment, SegmentName, author_tag, circle_tag, decode_segment,
    encode_segment,
};

/// Epoch keys this device holds.
/// Most sealed payload bytes one segment is written with. A reader refuses a
/// segment over 8 MiB once opened, and the rest of the segment is headers.
const SEGMENT_BYTE_BUDGET: usize = 4 << 20;

pub type Keys = BTreeMap<Epoch, [u8; 32]>;

/// What one sync did, in numbers a person can be told.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    /// Segments written to the store.
    pub uploaded: Vec<String>,
    /// Segments fetched and opened.
    pub fetched: u32,
    /// Entries newly stored.
    pub stored: u32,
    /// Entries we already held.
    pub duplicates: u32,
    /// Entries refused, by error name.
    pub rejected: BTreeMap<&'static str, u32>,
    /// Names that did not open or did not decode: garbage, or a key we lack.
    pub unreadable: u32,
    /// Entries still waiting for the ones before them.
    pub held: u32,
    /// Names where the store held different bytes under a name we tried to
    /// write, with different entries inside: fork evidence (S35).
    pub store_forks: Vec<String>,
    /// Authors whose newest entries the store does not list (stale listing, a
    /// lost segment, or our own entries not yet uploaded).
    pub store_lacks: Vec<DeviceId>,
}

impl SyncReport {
    /// Add another report's numbers to this one (several pull rounds).
    pub fn absorb(&mut self, o: SyncReport) {
        self.uploaded.extend(o.uploaded);
        self.fetched += o.fetched;
        self.stored += o.stored;
        self.duplicates += o.duplicates;
        for (k, v) in o.rejected {
            *self.rejected.entry(k).or_default() += v;
        }
        self.unreadable += o.unreadable;
        self.held = o.held;
        self.store_forks.extend(o.store_forks);
        self.store_lacks = o.store_lacks;
    }

    pub fn rejected_total(&self) -> u32 {
        self.rejected.values().sum()
    }
}

/// Ranges of `author`'s seqs the store already lists, under any epoch key we
/// hold, as sorted `(first, last)` pairs.
fn stored_ranges(
    store: &dyn BlindStore,
    circle: &Circle,
    author: &DeviceId,
    keys: &Keys,
    crypto: &Crypto,
    through: u64,
) -> Result<Vec<(u64, u64)>, StoreError> {
    let mut ranges = Vec::new();
    if through > 0 {
        // Already known to be in the store: ask only for what comes after.
        ranges.push((1, through));
    }
    for key in keys.values() {
        let prefix = format!(
            "{}/{}/",
            circle_tag(crypto.hasher, key, &circle.id()),
            author_tag(crypto.hasher, key, author)
        );
        let names = if through > 0 {
            store.list_after(&prefix, &after_seq(&prefix, through))?
        } else {
            store.list(&prefix)?
        };
        for n in names {
            if let Ok(name) = SegmentName::parse(&n) {
                ranges.push((name.first_seq, name.last_seq));
            }
        }
    }
    ranges.sort_unstable();
    Ok(ranges)
}

/// A name that sorts before every segment of `dir` that starts after `seq`, and
/// after every one that starts at or before it. Names are fixed-width hex, so
/// plain string order is log order.
fn after_seq(dir: &str, seq: u64) -> String {
    format!("{dir}{:016x}-", seq + 1)
}

/// The seqs in `1..=len` that no listed range covers, as runs. A lost segment
/// leaves a hole here, and filling it is what makes put-if-absent a repair (S34).
fn holes(ranges: &[(u64, u64)], len: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    let mut next = 1;
    for &(f, l) in ranges {
        if f > next && next <= len {
            out.push((next, (f - 1).min(len)));
        }
        next = next.max(l + 1);
    }
    if next <= len {
        out.push((next, len));
    }
    out
}

/// Upload what the store lacks of `author`'s entries, including any hole left by
/// a lost segment. A segment holds entries of one epoch only, at most 500, and is
/// sealed under that epoch's key. So a device that holds an old key can read up
/// to the key change, learn the new key from it, and carry on into the next
/// epoch's directory, while a removed device cannot read what comes after.
/// Write access is only ever for our own log.
pub fn push(
    circle: &Circle,
    author: &DeviceId,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    entropy: &dyn Entropy,
) -> Result<SyncReport, StoreError> {
    push_after(circle, author, store, keys, crypto, entropy, 0)
}

/// [`push`] when the caller knows the store already holds `author`'s entries
/// `1..=through`: it lists only what comes after. A hole below `through` (a
/// segment the store lost) is not seen, so use `through = 0` now and then to look
/// at the whole directory (G-151).
pub fn push_after(
    circle: &Circle,
    author: &DeviceId,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    entropy: &dyn Entropy,
    through: u64,
) -> Result<SyncReport, StoreError> {
    let mut report = SyncReport::default();
    let chain = circle.log().chain(author);
    let through = through.min(chain.len() as u64);
    let ranges = stored_ranges(store, circle, author, keys, crypto, through)?;
    for (hole_first, hole_last) in holes(&ranges, chain.len() as u64) {
        let mut first = hole_first;
        while first <= hole_last {
            // One run: same epoch, at most 500 entries, within the hole.
            let epoch = chain[(first - 1) as usize].header.epoch;
            let mut last = first;
            // A reader refuses a segment over 8 MiB (G-132), so a run also stops
            // when the sealed payloads in it reach half of that.
            let mut bytes = chain[(first - 1) as usize].ciphertext.len();
            while last < hole_last
                && last - first + 1 < MAX_SEGMENT_ENTRIES
                && chain[last as usize].header.epoch == epoch
                && bytes + chain[last as usize].ciphertext.len() <= SEGMENT_BYTE_BUDGET
            {
                bytes += chain[last as usize].ciphertext.len();
                last += 1;
            }
            let Some(key) = keys.get(&epoch) else {
                // An epoch whose key we do not hold cannot be sealed by us.
                first = last + 1;
                continue;
            };
            let entries = chain[(first - 1) as usize..last as usize].to_vec();
            let seg = Segment {
                circle: circle.id(),
                author: *author,
                first_seq: first,
                first_prev: if first > 1 {
                    Some(chain[(first - 2) as usize].id)
                } else {
                    None
                },
                entries,
            };
            let name = SegmentName {
                circle_tag: circle_tag(crypto.hasher, key, &circle.id()),
                author_tag: author_tag(crypto.hasher, key, author),
                first_seq: first,
                last_seq: last,
            };
            let bytes = encode_segment(&seg, &name, key, crypto.aead, entropy);
            if store.put_if_absent(&name.format(), &bytes)? {
                report.uploaded.push(name.format());
            } else {
                // Someone wrote this name first. The same entries inside is
                // fine. Different entries is evidence of a fork (S35).
                let same = store
                    .get(&name.format())?
                    .and_then(|b| decode_segment(&b, &name, key, crypto.aead, crypto.hasher).ok())
                    .is_some_and(|other| {
                        other
                            .entries
                            .iter()
                            .map(|e| e.id)
                            .eq(seg.entries.iter().map(|e| e.id))
                    });
                if !same {
                    report.store_forks.push(name.format());
                }
            }
            first = last + 1;
        }
    }
    Ok(report)
}

/// Fetch every segment we have not finished with and ingest what is inside.
///
/// `seen` holds names that are fully dealt with: stored, refused for good, or
/// unreadable. A segment whose entries still wait for earlier ones is left out
/// of `seen`, so it is fetched again once the gap is filled (S34).
pub fn pull(
    circle: &mut Circle,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    now_ms: u64,
    seen: &mut BTreeSet<String>,
) -> Result<SyncReport, StoreError> {
    let mut report = SyncReport::default();
    let mut incoming: Vec<(String, Vec<Entry>)> = Vec::new();
    let mut listed: BTreeSet<(String, u64)> = BTreeSet::new();
    // A cut link ends the fetching, never what was already fetched: every
    // segment that arrived is ingested before the error is returned, so a
    // catch-up that dies half way keeps its progress (G-150). Ingest judges no
    // roles (those are judged by seq at replay, ADR-0012), so a part of the
    // history is safe to ingest on its own.
    let cid = circle.id();
    let fetched: Result<(), StoreError> = (|| {
        for key in keys.values() {
            let ctag = circle_tag(crypto.hasher, key, &cid);
            for n in store.list(&format!("{ctag}/"))? {
                let Ok(name) = SegmentName::parse(&n) else {
                    if seen.insert(n) {
                        report.unreadable += 1;
                    }
                    continue;
                };
                listed.insert((name.author_tag.clone(), name.last_seq));
                if seen.contains(&n) {
                    continue;
                }
                let Some(bytes) = store.get(&n)? else {
                    continue; // vanished between list and get
                };
                report.fetched += 1;
                match decode_segment(&bytes, &name, key, crypto.aead, crypto.hasher) {
                    Ok(seg) if seg.circle == cid => incoming.push((n, seg.entries)),
                    // It opened under our key but names another circle: that never changes.
                    Ok(_) => {
                        report.unreadable += 1;
                        seen.insert(n);
                    }
                    // It did not open: cut short by a sync tool, damaged on the way, or
                    // swapped by a store. Not remembered as dealt with, or that author's log
                    // stops here for good (G-130). Asked again next time.
                    Err(_) => report.unreadable += 1,
                }
            }
        }
        Ok(())
    })();
    ingest_all(circle, crypto, now_ms, incoming, seen, &mut report);
    fetched?;

    // Report authors whose newest entries the store does not list.
    let authors: Vec<DeviceId> = circle.log().authors().copied().collect();
    for author in authors {
        let head = circle.log().head_seq(&author);
        let best = keys
            .values()
            .flat_map(|k| {
                let tag = author_tag(crypto.hasher, k, &author);
                listed
                    .iter()
                    .filter(move |(t, _)| *t == tag)
                    .map(|(_, l)| *l)
                    .collect::<Vec<_>>()
            })
            .max()
            .unwrap_or(0);
        if best < head {
            report.store_lacks.push(author);
        }
    }
    Ok(report)
}

/// [`pull`] for a circle that has grown: instead of listing every segment of every
/// author, ask each author's directory only for names that start after the
/// entries we already hold (G-151). Needs one request per author, so it pays
/// only when the directory is long; a short one is cheaper to list whole.
///
/// What it does not do: it never looks at an author we know nothing about (their
/// segments are read once a control entry names them, in a later round of this
/// same call), at a segment that starts at or before what we hold, or at our own
/// directory (nobody else writes there). It cannot say which authors the store
/// lacks entries of (`store_lacks` stays empty). A whole listing now and then
/// ([`pull`]) covers all three.
pub fn pull_delta(
    circle: &mut Circle,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    now_ms: u64,
    seen: &mut BTreeSet<String>,
    me: &DeviceId,
) -> Result<SyncReport, StoreError> {
    let mut report = SyncReport::default();
    let cid = circle.id();
    let mut asked: BTreeSet<DeviceId> = BTreeSet::new();
    loop {
        // Everyone the circle knows of: members, and anyone with entries.
        let todo: Vec<DeviceId> = circle
            .state()
            .members
            .keys()
            .chain(circle.log().authors())
            .filter(|a| *a != me && !asked.contains(*a))
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if todo.is_empty() {
            return Ok(report);
        }
        let mut incoming: Vec<(String, Vec<Entry>)> = Vec::new();
        let fetched: Result<(), StoreError> = (|| {
            for author in &todo {
                let head = circle.log().head_seq(author);
                for key in keys.values() {
                    let dir = format!(
                        "{}/{}/",
                        circle_tag(crypto.hasher, key, &cid),
                        author_tag(crypto.hasher, key, author)
                    );
                    for n in store.list_after(&dir, &after_seq(&dir, head))? {
                        let Ok(name) = SegmentName::parse(&n) else {
                            if seen.insert(n) {
                                report.unreadable += 1;
                            }
                            continue;
                        };
                        if seen.contains(&n) {
                            continue;
                        }
                        let Some(bytes) = store.get(&n)? else {
                            continue;
                        };
                        report.fetched += 1;
                        match decode_segment(&bytes, &name, key, crypto.aead, crypto.hasher) {
                            Ok(seg) if seg.circle == cid => incoming.push((n, seg.entries)),
                            // It opened under our key but names another circle: that never changes.
                            Ok(_) => {
                                report.unreadable += 1;
                                seen.insert(n);
                            }
                            // It did not open: cut short by a sync tool, damaged on the way, or
                            // swapped by a store. Not remembered as dealt with, or that author's log
                            // stops here for good (G-130). Asked again next time.
                            Err(_) => report.unreadable += 1,
                        }
                    }
                }
            }
            Ok(())
        })();
        asked.extend(todo);
        let mut round = SyncReport::default();
        ingest_all(circle, crypto, now_ms, incoming, seen, &mut round);
        report.stored += round.stored;
        report.duplicates += round.duplicates;
        for (k, v) in round.rejected {
            *report.rejected.entry(k).or_default() += v;
        }
        report.held = round.held;
        fetched?;
    }
}

/// Ingest loose entries, for instance from a bundle: control entries first,
/// then the rest, retrying what arrives ahead of its chain. Returns what
/// happened and how many entries still wait.
pub fn ingest_batch(
    circle: &mut Circle,
    crypto: &Crypto,
    now_ms: u64,
    entries: Vec<Entry>,
) -> SyncReport {
    let mut report = SyncReport::default();
    let mut seen = BTreeSet::new();
    ingest_all(
        circle,
        crypto,
        now_ms,
        vec![("batch".to_string(), entries)],
        &mut seen,
        &mut report,
    );
    report
}

/// Ingest every entry from the new segments. Control entries go first, since
/// the rest cannot be judged without them. Entries that arrive ahead of their
/// chain are retried until nothing more moves.
fn ingest_all(
    circle: &mut Circle,
    crypto: &Crypto,
    now_ms: u64,
    incoming: Vec<(String, Vec<Entry>)>,
    seen: &mut BTreeSet<String>,
    report: &mut SyncReport,
) {
    let mut pending: Vec<(usize, Entry)> = incoming
        .iter()
        .enumerate()
        .flat_map(|(i, (_, es))| es.iter().cloned().map(move |e| (i, e)))
        .collect();
    pending.sort_by_key(|(_, e)| {
        (
            e.header.class != EntryClass::Control,
            e.header.author,
            e.header.seq,
        )
    });
    // One rebuild of the membership state at the end, not one per control entry.
    let mut waiting_segments: BTreeSet<usize> = BTreeSet::new();
    pending = circle.batch(|circle| {
        loop {
            let before = pending.len();
            let mut next = Vec::new();
            waiting_segments.clear();
            for (i, e) in pending {
                match circle.ingest(crypto, now_ms, e.clone()) {
                    Ok(Ingested::Duplicate) => report.duplicates += 1,
                    Ok(_) => report.stored += 1,
                    Err(Error::NonContiguous { .. }) => {
                        waiting_segments.insert(i);
                        next.push((i, e));
                    }
                    Err(err) => *report.rejected.entry(err.kind()).or_default() += 1,
                }
            }
            pending = next;
            if pending.is_empty() || pending.len() == before {
                break;
            }
        }
        pending
    });
    report.held += pending.len() as u32;
    for (i, (name, _)) in incoming.iter().enumerate() {
        if !waiting_segments.contains(&i) {
            seen.insert(name.clone());
        }
    }
}
