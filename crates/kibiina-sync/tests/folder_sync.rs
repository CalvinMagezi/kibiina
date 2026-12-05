//! M3 sync scenarios over blind stores: S05, S09, S12, S31 to S36, S45, S54.
//! Keys are throwaway test values from `kibiina-testkit`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use kibiina_core::circle::Circle;
use kibiina_core::entry::EntryClass;
use kibiina_core::ids::Epoch;
use kibiina_crypto::Suite;
use kibiina_sync::{
    BlindStore, Keys, MemBlindStore, StoreError, SyncReport, circle_tag, pull, push,
};
use kibiina_testkit::{Fixture, TestEntropy, epoch_key, fixture};

const NOW: u64 = 5_000_000_000_000;

fn keys() -> Keys {
    [(Epoch(0), epoch_key(0))].into_iter().collect()
}

/// An owner who has written `n` data entries of 100 bytes each.
fn owner_with(n: usize) -> (Fixture, Circle) {
    owner_with_kind(n, "farm.milk_sale", 7)
}

fn owner_with_kind(n: usize, kind: &str, fill: u8) -> (Fixture, Circle) {
    let mut f = fixture();
    let suite = Suite::default();
    let mut c = f.replica();
    c.ingest(&suite.crypto(), NOW, f.genesis.clone()).unwrap();
    let head = f.head;
    for _ in 0..n {
        let e = f.owner.entry(
            f.circle,
            EntryClass::Data,
            kind,
            &[fill; 100],
            0,
            Some(head),
        );
        c.ingest(&suite.crypto(), NOW, e).unwrap();
    }
    (f, c)
}

fn blank(f: &Fixture) -> Circle {
    f.replica()
}

fn do_push(c: &Circle, f: &Fixture, s: &dyn BlindStore) -> Result<SyncReport, StoreError> {
    let suite = Suite::default();
    push(
        c,
        &f.owner.id(),
        s,
        &keys(),
        &suite.crypto(),
        &TestEntropy::new(99),
    )
}

fn do_pull(
    c: &mut Circle,
    s: &dyn BlindStore,
    seen: &mut BTreeSet<String>,
) -> Result<SyncReport, StoreError> {
    let suite = Suite::default();
    pull(c, s, &keys(), &suite.crypto(), NOW, seen)
}

fn hash(c: &Circle) -> [u8; 32] {
    c.state_hash(&Suite::default().hasher)
}

#[test]
fn two_replicas_converge_through_a_store_and_the_second_push_is_empty() {
    let (f, a) = owner_with(30);
    let store = MemBlindStore::new();
    let r = do_push(&a, &f, &store).unwrap();
    assert_eq!(r.uploaded.len(), 1);
    assert!(do_push(&a, &f, &store).unwrap().uploaded.is_empty());
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    let r = do_pull(&mut b, &store, &mut seen).unwrap();
    assert_eq!(r.stored, 31); // the genesis and 30 entries
    assert_eq!(hash(&a), hash(&b));
    assert_eq!(r.rejected_total(), 0);
}

#[test]
fn in_segment_entry_overhead_for_a_100_byte_payload() {
    // The genesis carries two public keys and two sealed keys, about 5 KB with the
    // hybrid suite (ADR-0019), paid once per circle. The budget is for every
    // entry after it, so measure the marginal cost between two sizes.
    let stored = |n: usize| -> usize {
        let (f, a) = owner_with(n);
        let store = MemBlindStore::new();
        do_push(&a, &f, &store).unwrap();
        store
            .names()
            .iter()
            .map(|name| store.get(name).unwrap().unwrap().len())
            .sum()
    };
    let (small, large) = (stored(100), stored(200));
    let per_entry = (large - small) as f64 / 100.0;
    println!(
        "S47 in a segment: {per_entry:.1} bytes per entry, {:.1} added to a 100-byte payload; the circle's start cost {} bytes",
        per_entry - 100.0,
        small - 100 * per_entry as usize
    );
    assert!(
        per_entry - 100.0 <= 140.0,
        "budget is 140 bytes added, got {per_entry}"
    );
}

#[test]
fn s09_a_cut_segment_is_dropped_whole_and_earlier_ones_are_kept() {
    let (f, a) = owner_with(1100); // 1,101 entries: segments of 500, 500, 101
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    let names = store.names();
    assert_eq!(names.len(), 3);
    let last = names.last().unwrap().clone();
    let bytes = store.get(&last).unwrap().unwrap();
    store.tamper(&last, bytes[..bytes.len() / 2].to_vec());
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    let r = do_pull(&mut b, &store, &mut seen).unwrap();
    assert_eq!(r.unreadable, 1);
    assert_eq!(b.log().len(), 1000, "the two whole segments are kept");
}

#[test]
fn s12_serving_old_segments_again_changes_nothing() {
    let (f, a) = owner_with(20);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    do_pull(&mut b, &store, &mut seen).unwrap();
    let before = hash(&b);
    // A fresh replica that forgot what it saw fetches the same segments again.
    let r = do_pull(&mut b, &store, &mut BTreeSet::new()).unwrap();
    assert_eq!(r.stored, 0);
    assert_eq!(r.duplicates, 21);
    assert_eq!(hash(&b), before);
}

/// A store that can be switched off, to play a store that is down (S31).
struct Switch<'a> {
    inner: &'a MemBlindStore,
    down: Cell<bool>,
}

impl BlindStore for Switch<'_> {
    fn put_if_absent(&self, n: &str, b: &[u8]) -> Result<bool, StoreError> {
        if self.down.get() {
            return Err(StoreError::Io("store is down".into()));
        }
        self.inner.put_if_absent(n, b)
    }
    fn get(&self, n: &str) -> Result<Option<Vec<u8>>, StoreError> {
        if self.down.get() {
            return Err(StoreError::Io("store is down".into()));
        }
        self.inner.get(n)
    }
    fn list(&self, p: &str) -> Result<Vec<String>, StoreError> {
        if self.down.get() {
            return Err(StoreError::Io("store is down".into()));
        }
        self.inner.list(p)
    }
}

#[test]
fn s31_a_store_that_is_down_costs_nothing_but_time() {
    let (f, mut a) = owner_with(5);
    let inner = MemBlindStore::new();
    let store = Switch {
        inner: &inner,
        down: Cell::new(true),
    };
    assert!(do_push(&a, &f, &store).is_err());
    assert!(do_pull(&mut a, &store, &mut BTreeSet::new()).is_err());
    // The device keeps working locally. Days later it catches up.
    assert_eq!(a.log().len(), 6);
    store.down.set(false);
    assert_eq!(do_push(&a, &f, &store).unwrap().uploaded.len(), 1);
    let mut b = blank(&f);
    do_pull(&mut b, &store, &mut BTreeSet::new()).unwrap();
    assert_eq!(hash(&a), hash(&b));
}

/// A store that hides names, to play an old listing (S32).
struct Stale<'a> {
    inner: &'a MemBlindStore,
    hidden: RefCell<BTreeSet<String>>,
}

impl BlindStore for Stale<'_> {
    fn put_if_absent(&self, n: &str, b: &[u8]) -> Result<bool, StoreError> {
        self.inner.put_if_absent(n, b)
    }
    fn get(&self, n: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(n)
    }
    fn list(&self, p: &str) -> Result<Vec<String>, StoreError> {
        let hidden = self.hidden.borrow();
        Ok(self
            .inner
            .list(p)?
            .into_iter()
            .filter(|n| !hidden.contains(n))
            .collect())
    }
}

#[test]
fn s32_a_stale_listing_never_rolls_a_replica_back_and_is_reported() {
    let (f, a) = owner_with(1100);
    let inner = MemBlindStore::new();
    do_push(&a, &f, &inner).unwrap();
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    do_pull(&mut b, &inner, &mut seen).unwrap();
    let held = b.log().len();
    // The store now serves a listing without the newest segment.
    let newest = inner.names().last().unwrap().clone();
    let stale = Stale {
        inner: &inner,
        hidden: RefCell::new([newest].into_iter().collect()),
    };
    let r = do_pull(&mut b, &stale, &mut seen).unwrap();
    assert_eq!(b.log().len(), held, "nothing is lowered");
    assert_eq!(
        r.store_lacks,
        vec![f.owner.id()],
        "and the staleness is reported"
    );
}

#[test]
fn s33_garbage_under_valid_names_is_ignored_and_reported() {
    let (f, a) = owner_with(10);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    let real = store.names()[0].clone();
    // Same directory, another range, random bytes. And a non-name in the circle directory.
    let dir = &real[..real.rfind('/').unwrap()];
    store
        .put_if_absent(
            &format!("{dir}/0000000000000100-0000000000000110.seg"),
            &[0xAB; 200],
        )
        .unwrap();
    let ctag = circle_tag(&Suite::default().hasher, &epoch_key(0), &f.circle);
    store
        .put_if_absent(&format!("{ctag}/readme.txt"), b"hello")
        .unwrap();
    let mut b = blank(&f);
    let r = do_pull(&mut b, &store, &mut BTreeSet::new()).unwrap();
    assert_eq!(r.unreadable, 2);
    assert_eq!(r.stored, 11);
    assert_eq!(hash(&a), hash(&b));
}

#[test]
fn s34_a_lost_segment_is_reported_and_put_if_absent_repairs_it() {
    let (f, a) = owner_with(1100);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    let middle = store.names()[1].clone();
    store.lose(&middle);
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    let r = do_pull(&mut b, &store, &mut seen).unwrap();
    assert!(r.held > 0, "the entries after the hole are held, not lost");
    // The owner's next push fills exactly the hole.
    let fixed = do_push(&a, &f, &store).unwrap();
    assert_eq!(fixed.uploaded.len(), 1);
    do_pull(&mut b, &store, &mut seen).unwrap();
    assert_eq!(hash(&a), hash(&b));
}

#[test]
fn s35_two_uploaders_of_one_name_with_different_entries_are_fork_evidence() {
    let (f, a) = owner_with(10);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    // The same device key on a second device wrote different entries at the same seqs.
    let (f2, twin) = owner_with_kind(10, "farm.expense", 9);
    assert_eq!(f2.circle, f.circle, "same genesis, so the same circle");
    // The twin pushes at the same moment, so it does not see our segment listed.
    let all: BTreeSet<String> = store.names().into_iter().collect();
    let blind = Stale {
        inner: &store,
        hidden: RefCell::new(all),
    };
    let r = do_push(&twin, &f2, &blind).unwrap();
    assert!(r.uploaded.is_empty());
    assert_eq!(r.store_forks.len(), 1);
    // Pushing our own entries again is not a fork: same entries, same name.
    assert!(do_push(&a, &f, &store).unwrap().store_forks.is_empty());
}

/// Fails every put after `allow` of them, to play a full quota (S36).
struct Quota<'a> {
    inner: &'a MemBlindStore,
    allow: Cell<usize>,
}

impl BlindStore for Quota<'_> {
    fn put_if_absent(&self, n: &str, b: &[u8]) -> Result<bool, StoreError> {
        if self.allow.get() == 0 {
            return Err(StoreError::Io("quota exceeded".into()));
        }
        self.allow.set(self.allow.get() - 1);
        self.inner.put_if_absent(n, b)
    }
    fn get(&self, n: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(n)
    }
    fn list(&self, p: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(p)
    }
}

#[test]
fn s36_a_full_quota_leaves_nothing_half_written_and_retry_resumes() {
    let (f, a) = owner_with(1100);
    let inner = MemBlindStore::new();
    let store = Quota {
        inner: &inner,
        allow: Cell::new(2),
    };
    assert!(do_push(&a, &f, &store).is_err());
    assert_eq!(inner.names().len(), 2, "two whole segments, no partial one");
    // Every visible segment opens.
    let mut b = blank(&f);
    let r = do_pull(&mut b, &inner, &mut BTreeSet::new()).unwrap();
    assert_eq!(r.unreadable, 0);
    store.allow.set(10);
    let r = do_push(&a, &f, &store).unwrap();
    assert_eq!(r.uploaded.len(), 1, "only the missing one");
    do_pull(&mut b, &inner, &mut BTreeSet::new()).unwrap();
    assert_eq!(hash(&a), hash(&b));
}

#[test]
fn s54_names_reveal_nothing() {
    let (f, a) = owner_with(1100);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    let circle_hex = f.circle.to_hex();
    let author_hex = f.owner.id().to_hex();
    for n in store.names() {
        assert!(!n.contains(&circle_hex[..16]), "{n}");
        assert!(!n.contains(&author_hex[..16]), "{n}");
        assert!(!n.contains("farm") && !n.contains("milk") && !n.contains("circle"));
        // Only hex tags, hex ranges and the suffix.
        let ok = n
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c) || "/-.sg".contains(c));
        assert!(ok, "{n}");
    }
    // The bytes are sealed whole: no header field is readable.
    let any = store.get(&store.names()[0]).unwrap().unwrap();
    assert!(!any.windows(14).any(|w| w == b"farm.milk_sale"));
}

/// 20,000 entries, the year of farm history of S45. Cut the transfer, resume.
#[test]
fn s05_s45_a_year_of_history_catches_up_and_resumes_after_a_cut() {
    let (f, a) = owner_with(20_000);
    let store = MemBlindStore::new();
    let started = std::time::Instant::now();
    let r = do_push(&a, &f, &store).unwrap();
    assert_eq!(r.uploaded.len(), 41); // 20,001 entries in runs of 500
    let bytes: usize = store
        .names()
        .iter()
        .map(|n| store.get(n).unwrap().unwrap().len())
        .sum();
    println!(
        "S45: {} segments, {} bytes, {:.1} per entry, push {:?}",
        r.uploaded.len(),
        bytes,
        bytes as f64 / 20_001.0,
        started.elapsed()
    );

    // A late joiner whose link drops after 10 segments.
    struct Cut<'a> {
        inner: &'a MemBlindStore,
        left: Cell<usize>,
    }
    impl BlindStore for Cut<'_> {
        fn put_if_absent(&self, n: &str, b: &[u8]) -> Result<bool, StoreError> {
            self.inner.put_if_absent(n, b)
        }
        fn get(&self, n: &str) -> Result<Option<Vec<u8>>, StoreError> {
            if self.left.get() == 0 {
                return Err(StoreError::Io("link dropped".into()));
            }
            self.left.set(self.left.get() - 1);
            self.inner.get(n)
        }
        fn list(&self, p: &str) -> Result<Vec<String>, StoreError> {
            self.inner.list(p)
        }
    }
    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    let cut = Cut {
        inner: &store,
        left: Cell::new(10),
    };
    assert!(do_pull(&mut b, &cut, &mut seen).is_err());
    // The cut call applied nothing and marked nothing as seen, so the retry
    // fetches everything and loses nothing.
    let t = std::time::Instant::now();
    let r = do_pull(&mut b, &store, &mut seen).unwrap();
    println!("S45: pull of {} entries took {:?}", r.stored, t.elapsed());
    assert_eq!(hash(&a), hash(&b));
    assert_eq!(b.log().len(), 20_001);
}

/// A segment holds one epoch only, sealed under that epoch's key, so a device
/// with the old key reads up to the key change and a removed device reads no
/// further (ADR-0014).
#[test]
fn segments_split_at_a_key_change_and_each_is_sealed_under_its_own_epoch() {
    let (mut f, mut a) = owner_with(3);
    let suite = Suite::default();
    // Entries in epoch 0, then entries in epoch 1.
    a.add_epoch_key(&suite.aead, Epoch(1), epoch_key(1));
    let head = f.head;
    for _ in 0..3 {
        let e = f.owner.entry(
            f.circle,
            EntryClass::Data,
            "farm.milk_sale",
            &[1u8; 20],
            1,
            Some(head),
        );
        a.ingest(&suite.crypto(), NOW, e).unwrap();
    }
    let both: Keys = [(Epoch(0), epoch_key(0)), (Epoch(1), epoch_key(1))]
        .into_iter()
        .collect();
    let store = MemBlindStore::new();
    let r = push(
        &a,
        &f.owner.id(),
        &store,
        &both,
        &suite.crypto(),
        &TestEntropy::new(5),
    )
    .unwrap();
    assert_eq!(r.uploaded.len(), 2, "one segment per epoch");
    // A device holding only the old key reads the first segment and not the second.
    let mut old = blank(&f);
    let r = pull(
        &mut old,
        &store,
        &keys(),
        &suite.crypto(),
        NOW,
        &mut BTreeSet::new(),
    )
    .unwrap();
    assert_eq!(r.stored, 4, "genesis and the three entries of epoch 0");
    assert_eq!(old.log().len(), 4);
    // With both keys it reads on.
    let mut full = blank(&f);
    full.add_epoch_key(&suite.aead, Epoch(1), epoch_key(1));
    pull(
        &mut full,
        &store,
        &both,
        &suite.crypto(),
        NOW,
        &mut BTreeSet::new(),
    )
    .unwrap();
    assert_eq!(full.log().len(), 7);
}

/// G-150: a link that dies part way through a catch-up keeps what it fetched.
/// Before, nothing was ingested until every segment had arrived, so a link
/// that could not carry the whole history in one go (a cut every 30 KB, say)
/// never finished, however often it tried.
#[test]
fn a_cut_catch_up_keeps_what_it_fetched_and_the_retry_fetches_only_the_rest() {
    struct Cut<'a> {
        inner: &'a MemBlindStore,
        left: Cell<usize>,
    }
    impl BlindStore for Cut<'_> {
        fn put_if_absent(&self, n: &str, b: &[u8]) -> Result<bool, StoreError> {
            self.inner.put_if_absent(n, b)
        }
        fn get(&self, n: &str) -> Result<Option<Vec<u8>>, StoreError> {
            if self.left.get() == 0 {
                return Err(StoreError::Io("link dropped".into()));
            }
            self.left.set(self.left.get() - 1);
            self.inner.get(n)
        }
        fn list(&self, p: &str) -> Result<Vec<String>, StoreError> {
            self.inner.list(p)
        }
    }
    // 1,200 entries make three segments (500 + 500 + 200) from one author.
    let (f, a) = owner_with(1_200);
    let store = MemBlindStore::new();
    do_push(&a, &f, &store).unwrap();
    assert_eq!(store.names().len(), 3);

    let mut b = blank(&f);
    let mut seen = BTreeSet::new();
    let cut = Cut {
        inner: &store,
        left: Cell::new(2),
    };
    assert!(do_pull(&mut b, &cut, &mut seen).is_err());
    assert_eq!(seen.len(), 2, "the two segments that arrived are done");
    assert!(b.log().len() >= 1_000, "and their entries are kept");

    let r = do_pull(&mut b, &store, &mut seen).unwrap();
    assert_eq!(r.fetched, 1, "the retry fetches only what is missing");
    assert_eq!(hash(&a), hash(&b));
}
