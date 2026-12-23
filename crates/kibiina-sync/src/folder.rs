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
use kibiina_core::ids::{CircleId, DeviceId, Epoch};
use kibiina_core::log::{Crypto, Ingested};

use crate::blind::{BlindStore, StoreError};
use crate::segment::{
    MAX_SEGMENT_ENTRIES, Segment, SegmentName, TARGET_SEGMENT_BYTES, author_tag, circle_tag,
    decode_segment, encode_segment,
};

/// Epoch keys this device holds. An epoch usually has one. It has more when
/// admins removed someone at the same time and each wrote a key for the same
/// epoch (ADR-0030): a device then keeps every one it was given, since records
/// are sealed under either.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Keys {
    /// Each epoch's keys, sorted and without repeats, so that [`Keys::get`]
    /// names the same key on every device that holds the same ones.
    map: BTreeMap<Epoch, Vec<[u8; 32]>>,
}

impl Keys {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep a key for an epoch. False if this one was already held.
    pub fn insert(&mut self, epoch: Epoch, key: [u8; 32]) -> bool {
        let list = self.map.entry(epoch).or_default();
        match list.binary_search(&key) {
            Ok(_) => false,
            Err(at) => {
                list.insert(at, key);
                true
            }
        }
    }

    /// The key to seal a segment or a picture of this epoch under: the smallest
    /// held, so devices that hold the same keys choose the same one.
    pub fn get(&self, epoch: &Epoch) -> Option<&[u8; 32]> {
        self.map.get(epoch).and_then(|l| l.first())
    }

    /// Every key held for an epoch.
    pub fn all(&self, epoch: &Epoch) -> &[[u8; 32]] {
        self.map.get(epoch).map_or(&[], Vec::as_slice)
    }

    pub fn contains_key(&self, epoch: &Epoch) -> bool {
        self.map.contains_key(epoch)
    }

    pub fn contains(&self, epoch: &Epoch, key: &[u8; 32]) -> bool {
        self.all(epoch).contains(key)
    }

    /// Every key held, in epoch order.
    pub fn values(&self) -> impl Iterator<Item = &[u8; 32]> {
        self.map.values().flatten()
    }

    /// Every (epoch, key) pair held, in epoch order.
    pub fn iter(&self) -> impl Iterator<Item = (&Epoch, &[u8; 32])> {
        self.map
            .iter()
            .flat_map(|(e, l)| l.iter().map(move |k| (e, k)))
    }

    /// How many epochs have a key.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// How many keys are held in all.
    pub fn count(&self) -> usize {
        self.map.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The newest epoch that has a key.
    pub fn newest(&self) -> Option<Epoch> {
        self.map.keys().next_back().copied()
    }
}

impl FromIterator<(Epoch, [u8; 32])> for Keys {
    fn from_iter<I: IntoIterator<Item = (Epoch, [u8; 32])>>(iter: I) -> Self {
        let mut keys = Keys::new();
        for (e, k) in iter {
            keys.insert(e, k);
        }
        keys
    }
}

impl<'a> IntoIterator for &'a Keys {
    type Item = (&'a Epoch, &'a [u8; 32]);
    type IntoIter = Box<dyn Iterator<Item = (&'a Epoch, &'a [u8; 32])> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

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
    /// Rotations this device wrote because a removed device still held a key
    /// of the current epoch (ADR-0030).
    pub healed: u32,
    /// Carries this device wrote to hand a member keys it was never given
    /// (ADR-0031).
    pub carried: u32,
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
        self.healed += o.healed;
        self.carried += o.carried;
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
    // Nothing of ours that the store is not known to hold: ask it nothing.
    if through == chain.len() as u64 && (through > 0 || chain.is_empty()) {
        return Ok(report);
    }
    let ranges = stored_ranges(store, circle, author, keys, crypto, through)?;
    for (hole_first, hole_last) in holes(&ranges, chain.len() as u64) {
        let mut first = hole_first;
        while first <= hole_last {
            let last = run_end(chain, first, hole_last);
            let epoch = chain[(first - 1) as usize].header.epoch;
            if let Some(key) = keys.get(&epoch) {
                put_run(
                    circle,
                    author,
                    (first, last),
                    key,
                    store,
                    crypto,
                    entropy,
                    &mut report,
                )?;
            }
            // An epoch whose key we do not hold cannot be sealed by us.
            first = last + 1;
        }
    }
    Ok(report)
}

/// Bytes one entry adds to a segment: its sealed payload and signature, and the
/// header fields that remain once the repeated ones are dropped (spec 05).
fn entry_cost(e: &Entry) -> usize {
    e.ciphertext.len() + e.signature.len() + 70
}

/// The last seq of the run that starts at `first`: one epoch, at most
/// [`MAX_SEGMENT_ENTRIES`] entries, about [`TARGET_SEGMENT_BYTES`] bytes, and no
/// further than `limit`. A run is a single request to send and to fetch, and a
/// cut link can only start it again, so it must be short enough to finish between
/// two cuts (G-153).
fn run_end(chain: &[Entry], first: u64, limit: u64) -> u64 {
    let epoch = chain[(first - 1) as usize].header.epoch;
    let mut last = first;
    let mut bytes = entry_cost(&chain[(first - 1) as usize]);
    while last < limit
        && last - first + 1 < MAX_SEGMENT_ENTRIES
        && chain[last as usize].header.epoch == epoch
    {
        bytes += entry_cost(&chain[last as usize]);
        if bytes > TARGET_SEGMENT_BYTES {
            break;
        }
        last += 1;
    }
    last
}

/// Seal entries `first..=last` of `author`'s log as one segment and write it
/// unless the name is taken. The same entries under a taken name is fine,
/// different ones is fork evidence (S35).
#[allow(clippy::too_many_arguments)]
fn put_run(
    circle: &Circle,
    author: &DeviceId,
    (first, last): (u64, u64),
    key: &[u8; 32],
    store: &dyn BlindStore,
    crypto: &Crypto,
    entropy: &dyn Entropy,
    report: &mut SyncReport,
) -> Result<(), StoreError> {
    let chain = circle.log().chain(author);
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
    Ok(())
}

/// Fewest small neighbouring segments worth joining.
const COMPACT_MIN_RUN: usize = 8;

/// Join runs of small segments of `author`'s into segments of about
/// [`TARGET_SEGMENT_BYTES`], so that someone catching up makes a few requests and
/// not one per sync that ever had news (G-152). The small ones stay where they
/// are, because nothing may be removed during a sync (spec 05), and readers skip
/// what a wider segment covers. Returns the names written. Lists the whole
/// directory, so call it now and then and not on every sync.
pub fn compact(
    circle: &Circle,
    author: &DeviceId,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    entropy: &dyn Entropy,
) -> Result<Vec<String>, StoreError> {
    let chain = circle.log().chain(author);
    let mut ranges = stored_ranges(store, circle, author, keys, crypto, 0)?;
    // What a wider segment covers is already joined: leave it out, or the same
    // small ones would be joined again at every pass.
    ranges.sort_by_key(|&(f, l)| (f, std::cmp::Reverse(l)));
    let mut reach = 0;
    ranges.retain(|&(_, l)| {
        let fresh = l > reach;
        reach = reach.max(l);
        fresh
    });
    // A range is small when it holds well under a target's worth of bytes. A
    // name beyond our own log is not ours to judge.
    let small = |&(f, l): &(u64, u64)| {
        l as usize <= chain.len()
            && chain[(f - 1) as usize..l as usize]
                .iter()
                .map(entry_cost)
                .sum::<usize>()
                < TARGET_SEGMENT_BYTES / 2
    };
    let mut report = SyncReport::default();
    let mut i = 0;
    while i < ranges.len() {
        // A run of small ranges that follow one another with no gap and no overlap.
        let mut j = i;
        while j < ranges.len()
            && small(&ranges[j])
            && (j == i || ranges[j].0 == ranges[j - 1].1 + 1)
        {
            j += 1;
        }
        if j - i >= COMPACT_MIN_RUN {
            let (from, to) = (ranges[i].0, ranges[j - 1].1);
            let mut first = from;
            while first <= to {
                let last = run_end(chain, first, to);
                let epoch = chain[(first - 1) as usize].header.epoch;
                if let Some(key) = keys.get(&epoch) {
                    put_run(
                        circle,
                        author,
                        (first, last),
                        key,
                        store,
                        crypto,
                        entropy,
                        &mut report,
                    )?;
                }
                first = last + 1;
            }
        }
        i = j.max(i + 1);
    }
    Ok(report.uploaded)
}

/// Fetch the segments in `names` that we have not dealt with, in log order, and
/// add what opens to `incoming`. A segment whose range a wider one already
/// covers is not fetched: its entries came with the wider one (G-152). A wider
/// one that does not open covers nothing, so the narrow ones are still read.
#[allow(clippy::too_many_arguments)]
fn fetch_names(
    names: Vec<String>,
    key: &[u8; 32],
    cid: &CircleId,
    store: &dyn BlindStore,
    crypto: &Crypto,
    seen: &mut BTreeSet<String>,
    report: &mut SyncReport,
    incoming: &mut Vec<(String, Vec<Entry>)>,
    listed: &mut BTreeSet<(String, u64)>,
) -> Result<(), StoreError> {
    let mut parsed: Vec<(String, SegmentName)> = Vec::new();
    for n in names {
        match SegmentName::parse(&n) {
            Ok(name) => parsed.push((n, name)),
            Err(_) => {
                if seen.insert(n) {
                    report.unreadable += 1;
                }
            }
        }
    }
    // Author by author in log order, and the wider one first when two start
    // together. A segment that covers another never starts after it, so it is
    // always met first, and a cut leaves us with a clean run from the start.
    parsed.sort_by_key(|(_, n)| {
        (
            n.author_tag.clone(),
            n.first_seq,
            std::cmp::Reverse(n.last_seq),
        )
    });
    // The ranges already in hand, for one author at a time.
    let mut covered: Vec<(u64, u64)> = Vec::new();
    let mut covered_for = String::new();
    for (n, name) in parsed {
        listed.insert((name.author_tag.clone(), name.last_seq));
        if covered_for != name.author_tag {
            covered.clear();
            covered_for = name.author_tag.clone();
        }
        let is_covered = covered
            .iter()
            .any(|&(f, l)| f <= name.first_seq && name.last_seq <= l);
        if is_covered {
            seen.insert(n);
            continue;
        }
        if seen.contains(&n) {
            covered.push((name.first_seq, name.last_seq));
            continue;
        }
        let Some(bytes) = store.get(&n)? else {
            continue; // vanished between list and get
        };
        report.fetched += 1;
        match decode_segment(&bytes, &name, key, crypto.aead, crypto.hasher) {
            Ok(seg) if seg.circle == *cid => {
                covered.push((name.first_seq, name.last_seq));
                incoming.push((n, seg.entries));
            }
            // It opened under our key but names another circle: that never changes.
            Ok(_) => {
                report.unreadable += 1;
                seen.insert(n);
            }
            // It did not open: cut short by a sync tool, damaged on the way, or
            // swapped by a store. Not remembered as dealt with, or that author's log
            // stops here for good (G-130). Asked again next time. It covers nothing,
            // so the narrow segments inside it are still read.
            Err(_) => report.unreadable += 1,
        }
    }
    Ok(())
}

/// How many entries are checked between two calls of a [`Step`].
pub const STEP: usize = 1_000;

/// Told, every [`STEP`] entries and once at the end, how far the checking of
/// what was fetched has got: `(circle, finished, done, total)`. A first sync on
/// a cheap phone checks for tens of seconds, so a caller can say how far it has
/// got and keep what is already checked (G-092). `finished` names the segments
/// dealt with since the last call: keep their entries before writing the names
/// down (G-131). The circle's state is not to be read from here (it is rebuilt
/// when the batch ends); its log may be.
pub type Step<'a> = dyn FnMut(&Circle, &[String], usize, usize) + 'a;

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
    pull_in_steps(
        circle,
        store,
        keys,
        crypto,
        now_ms,
        seen,
        &mut |_, _, _, _| {},
    )
}

/// [`pull`] that says how far it has got.
pub fn pull_in_steps(
    circle: &mut Circle,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    now_ms: u64,
    seen: &mut BTreeSet<String>,
    step: &mut Step<'_>,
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
            let names = store.list(&format!("{ctag}/"))?;
            fetch_names(
                names,
                key,
                &cid,
                store,
                crypto,
                seen,
                &mut report,
                &mut incoming,
                &mut listed,
            )?;
        }
        Ok(())
    })();
    ingest_all(circle, crypto, now_ms, incoming, seen, &mut report, step);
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
/// Over a network it first asks one question, the newest name in every
/// directory ([`BlindStore::heads`]), and then lists only the directories that
/// have something new, so a sync with no news is one request (G-155).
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
    pull_delta_in_steps(
        circle,
        store,
        keys,
        crypto,
        now_ms,
        seen,
        me,
        &mut |_, _, _, _| {},
    )
}

/// [`pull_delta`] that says how far it has got.
#[allow(clippy::too_many_arguments)]
pub fn pull_delta_in_steps(
    circle: &mut Circle,
    store: &dyn BlindStore,
    keys: &Keys,
    crypto: &Crypto,
    now_ms: u64,
    seen: &mut BTreeSet<String>,
    me: &DeviceId,
    step: &mut Step<'_>,
) -> Result<SyncReport, StoreError> {
    let mut report = SyncReport::default();
    let cid = circle.id();
    let mut asked: BTreeSet<DeviceId> = BTreeSet::new();
    // For each key, the newest name of each directory, when the store can say
    // cheaply. Asked once: what arrives later is found by the next sync.
    let mut heads: BTreeMap<[u8; 32], Vec<String>> = BTreeMap::new();
    if store.answers_heads() {
        for key in keys.values() {
            let ctag = circle_tag(crypto.hasher, key, &cid);
            heads.insert(*key, store.heads(&format!("{ctag}/"))?);
        }
    }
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
                    let after = after_seq(&dir, head);
                    let quiet = heads
                        .get(key)
                        .is_some_and(|h| !h.iter().any(|n| n.starts_with(&dir) && *n > after));
                    if quiet {
                        continue;
                    }
                    let names = store.list_after(&dir, &after)?;
                    fetch_names(
                        names,
                        key,
                        &cid,
                        store,
                        crypto,
                        seen,
                        &mut report,
                        &mut incoming,
                        &mut BTreeSet::new(),
                    )?;
                }
            }
            Ok(())
        })();
        asked.extend(todo);
        let mut round = SyncReport::default();
        ingest_all(circle, crypto, now_ms, incoming, seen, &mut round, step);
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
        &mut |_, _, _, _| {},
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
    step: &mut Step<'_>,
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
    // How many entries of each segment are still to be dealt with.
    let mut left: Vec<usize> = incoming.iter().map(|(_, es)| es.len()).collect();
    let mut finished: Vec<String> = incoming
        .iter()
        .filter(|(_, es)| es.is_empty())
        .map(|(n, _)| n.clone())
        .collect();
    let total = pending.len();
    let mut done = 0usize;
    // One rebuild of the membership state at the end, not one per control entry.
    pending = circle.batch(|circle| {
        loop {
            let before = pending.len();
            let mut next = Vec::new();
            for (i, e) in pending {
                // The very entry we hold needs no second signature check, so
                // that a catch-up stopped part way goes on where it was.
                let held = e
                    .header
                    .seq
                    .checked_sub(1)
                    .and_then(|at| circle.log().chain(&e.header.author).get(at as usize))
                    == Some(&e);
                let outcome = if held {
                    Ok(Ingested::Duplicate)
                } else {
                    circle.ingest(crypto, now_ms, e.clone())
                };
                match outcome {
                    Ok(Ingested::Duplicate) => report.duplicates += 1,
                    Ok(_) => report.stored += 1,
                    Err(Error::NonContiguous { .. }) => {
                        next.push((i, e));
                        continue;
                    }
                    Err(err) => *report.rejected.entry(err.kind()).or_default() += 1,
                }
                done += 1;
                left[i] -= 1;
                if left[i] == 0 {
                    finished.push(incoming[i].0.clone());
                }
                if done % STEP == 0 && done < total {
                    step(circle, &finished, done, total);
                    finished.clear();
                }
            }
            pending = next;
            if pending.is_empty() || pending.len() == before {
                break;
            }
        }
        pending
    });
    if total > 0 {
        step(circle, &finished, done, total);
    }
    report.held += pending.len() as u32;
    // A segment with entries still waiting is fetched again once the gap fills.
    for (i, (name, _)) in incoming.iter().enumerate() {
        if left[i] == 0 {
            seen.insert(name.clone());
        }
    }
}
