//! The guard's decisions, run natively with throwaway keys. The same rules run
//! in the browser (`examples/ledger-pwa/test/guard.test.mjs`).

use kibiina_crypto::OsEntropy;
use kibiina_guard::{Book, Offer};
use kibiina_release::keys::{KeyChange, ReleaseKey, SpareKey};
use kibiina_release::release::{Carried, FileEntry, Manifest, SignedRelease};
use kibiina_release::rule::Rule;
use kibiina_release::trial::{Opening, START_GAP_MS};

const APP: &str = "ledger";

fn signed(key: &ReleaseKey, version: u64) -> SignedRelease {
    let page = format!("<title>v{version}</title>").into_bytes();
    let manifest = Manifest {
        app: APP.into(),
        version,
        created_ms: 1,
        prev: None,
        entry: "index.html".into(),
        spare: *key.spare(),
        rule: key.rule().cloned(),
        files: vec![FileEntry {
            path: "index.html".into(),
            size: page.len() as u64,
            hash: kibiina_release::file_hash(&page),
        }],
    };
    key.sign(&manifest, &OsEntropy).expect("sign")
}

fn feed(release: &SignedRelease, changes: &[KeyChange]) -> Vec<u8> {
    Carried {
        release: release.clone(),
        changes: changes.to_vec(),
        files: Vec::new(),
    }
    .encode()
}

/// What the service worker does: keep the book and every signed release.
struct Browser {
    pin: [u8; 32],
    state: String,
    trial: String,
    held: Vec<Vec<u8>>,
}

impl Browser {
    fn new(key: &ReleaseKey) -> Self {
        Self {
            pin: key.identity().fingerprint(),
            state: String::new(),
            trial: String::new(),
            held: Vec::new(),
        }
    }

    fn book(&self) -> Book {
        Book::open(APP, self.pin, &self.state, &self.trial, &self.held).expect("a book")
    }

    fn keep(&mut self, b: &Book) {
        self.state = b.state_text();
        self.trial = b.trial_text();
    }

    /// Offer, and switch if taken. The refusal's code if not.
    fn publish(&mut self, release: &SignedRelease, changes: &[KeyChange]) -> Result<u64, String> {
        let mut b = self.book();
        let offered = b.offer(&feed(release, changes));
        self.keep(&b);
        match offered.offer {
            Offer::Refused(r) => Err(r.code().to_string()),
            Offer::Take(h) => {
                let mut b = self.book();
                let v = b.switch(&h.signed, true, true).map_err(|r| r.code())?;
                self.held.push(h.signed);
                self.keep(&b);
                Ok(v)
            }
        }
    }

    fn running(&self) -> u64 {
        self.book()
            .running()
            .map_or(0, |h| h.opened.manifest.version)
    }
}

#[test]
fn only_the_pinned_publisher_and_never_older() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let (stranger, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    assert_eq!(
        b.publish(&signed(&stranger, 1), &[]),
        Err("wrong-publisher".into())
    );
    assert_eq!(
        b.running(),
        0,
        "a first install takes only the pinned publisher"
    );
    assert_eq!(b.publish(&signed(&key, 5), &[]), Ok(5));
    assert_eq!(b.publish(&signed(&key, 4), &[]), Err("older".into()));
    assert_eq!(
        b.publish(&signed(&stranger, 9), &[]),
        Err("wrong-publisher".into())
    );
    assert_eq!(b.publish(&signed(&key, 6), &[]), Ok(6));
    assert_eq!(b.running(), 6);
}

#[test]
fn a_damaged_feed_or_a_forged_second_signature_is_refused() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    assert_eq!(b.publish(&signed(&key, 1), &[]), Ok(1));
    let mut forged = signed(&key, 2);
    *forged.pq_sig.last_mut().expect("a byte") ^= 1;
    assert_eq!(b.publish(&forged, &[]), Err("damaged".into()));
    // Every cut of a real feed is refused without a panic, and changes nothing.
    let good = feed(&signed(&key, 3), &[]);
    let before = b.state.clone();
    for cut in [0, 1, 7, good.len() / 2, good.len() - 1] {
        let mut book = b.book();
        assert!(matches!(book.offer(&good[..cut]).offer, Offer::Refused(_)));
        assert_eq!(book.state_text(), before);
    }
}

#[test]
fn a_version_that_never_starts_goes_back_and_stays_back() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    b.publish(&signed(&key, 1), &[]).expect("first");
    b.publish(&signed(&key, 2), &[]).expect("second");
    let mut now = 1_000_000;
    let mut went_back = false;
    for _ in 0..3 {
        let mut book = b.book();
        went_back |= book.opening(now, true, true) == Opening::WentBack;
        b.keep(&book);
        now += START_GAP_MS;
    }
    assert!(went_back);
    assert_eq!(b.running(), 1);
    assert_eq!(b.publish(&signed(&key, 2), &[]), Err("went-back".into()));
    assert_eq!(b.publish(&signed(&key, 3), &[]), Ok(3));
}

#[test]
fn a_version_that_says_it_started_stays() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    b.publish(&signed(&key, 1), &[]).expect("first");
    b.publish(&signed(&key, 2), &[]).expect("second");
    let id = {
        let book = b.book();
        kibiina_core::hex::encode(&book.running().expect("running").opened.id)
    };
    let mut book = b.book();
    book.opening(1_000, true, true);
    assert!(book.started(&id));
    b.keep(&book);
    for i in 1..6 {
        let mut book = b.book();
        book.opening(1_000 + i * START_GAP_MS, true, true);
        b.keep(&book);
    }
    assert_eq!(b.running(), 2);
}

#[test]
fn a_key_change_takes_out_what_the_old_key_signed_after_the_last_good_one() {
    let (old, spare) = ReleaseKey::generate(&OsEntropy);
    let next = SpareKey::generate(&OsEntropy);
    let change = KeyChange::sign(
        &spare,
        old.identity().keys_hash(),
        next.keys_hash(),
        &[(APP.into(), 3)],
        &OsEntropy,
    )
    .expect("a change");
    let new = ReleaseKey::from_spare(&spare, next.keys_hash(), vec![change.clone()]);
    let changes = [change];

    let mut b = Browser::new(&old);
    b.publish(&signed(&old, 3), &[]).expect("good");
    // The thief's release, with a huge number.
    b.publish(&signed(&old, 1_000_000), &[]).expect("taken");
    assert_eq!(b.publish(&signed(&new, 4), &changes), Ok(4));
    assert_eq!(b.running(), 4);
    assert_eq!(
        b.publish(&signed(&old, 1_000_001), &changes),
        Err("replaced-key".into())
    );
    // A browser that is new after the change still finds the publisher by the
    // old pin it was built with.
    let mut fresh = Browser::new(&old);
    assert_eq!(fresh.publish(&signed(&new, 4), &changes), Ok(4));
}

#[test]
fn going_back_keeps_the_left_version_out() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    b.publish(&signed(&key, 1), &[]).expect("first");
    assert_eq!(
        b.book().rollback().map_err(|r| r.code()),
        Err("nothing-before")
    );
    b.publish(&signed(&key, 2), &[]).expect("second");
    let mut book = b.book();
    assert_eq!(book.rollback().map_err(|r| r.code()), Ok(1));
    b.keep(&book);
    assert_eq!(b.running(), 1);
    assert_eq!(b.publish(&signed(&key, 2), &[]), Err("went-back".into()));
}

#[test]
fn a_swapped_copy_in_storage_is_not_served() {
    let (key, _) = ReleaseKey::generate(&OsEntropy);
    let mut b = Browser::new(&key);
    b.publish(&signed(&key, 1), &[]).expect("first");
    let n = b.held[0].len();
    b.held[0][n - 1] ^= 1;
    assert_eq!(b.running(), 0);
    let (other, _) = ReleaseKey::generate(&OsEntropy);
    b.held = vec![signed(&other, 1).encode()];
    assert_eq!(
        b.running(),
        0,
        "not even a well signed one of another publisher"
    );
}

#[test]
fn a_release_without_its_witness_never_runs() {
    let (witness, _) = ReleaseKey::generate(&OsEntropy);
    let spare = SpareKey::generate(&OsEntropy).keys_hash();
    let rule = Rule::new(1, vec![witness.identity().keys_hash()]).expect("rule");
    let publisher = ReleaseKey::new([9; 32], spare, Vec::new()).with_rule(Some(rule));
    let mut b = Browser::new(&publisher);

    let mut release = signed(&publisher, 1);
    assert_eq!(b.publish(&release, &[]), Err("not-approved".into()));
    assert_eq!(b.running(), 0);

    release.add_approval(witness.approve(&release, &OsEntropy).expect("approve"));
    assert_eq!(b.publish(&release, &[]), Ok(1));

    // A stolen working key cannot leave the witness out of the next one.
    let thief = ReleaseKey::new([9; 32], spare, Vec::new());
    assert_eq!(
        b.publish(&signed(&thief, 2), &[]),
        Err("wrong-publisher".into())
    );
    assert_eq!(
        b.publish(&signed(&publisher, 3), &[]),
        Err("not-approved".into())
    );
    assert_eq!(b.running(), 1);
}
