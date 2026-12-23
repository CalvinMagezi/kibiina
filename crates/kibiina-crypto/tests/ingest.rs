//! One test per ingest check (spec 03), plus forks, pending keys, replay order
//! and shuffled or repeated delivery (S06, S07).

mod common;

use common::*;
use kibiina_core::codec::encode_header;
use kibiina_core::codec::{decode_entry, encode_entry};
use kibiina_core::crypto::Signer;
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, Epoch};
use kibiina_core::log::{AllowAll, Ingested, Log};
use kibiina_core::seal::{entry_id, signing_message};
use kibiina_crypto::{Ed25519Signer, Suite};

const NOW: u64 = 1_000_000;

fn log_with_key() -> Log {
    let mut log = Log::new(CIRCLE);
    log.add_epoch_key(&Suite::default().aead, Epoch(0), EPOCH_KEY);
    log
}

fn ingest(log: &mut Log, e: &kibiina_core::entry::Entry) -> Result<Ingested, Error> {
    let suite = Suite::default();
    log.ingest(&suite.crypto(), &AllowAll, NOW, e.clone())
}

#[test]
fn a_good_entry_is_stored_and_its_payload_opens() {
    let mut w = Writer::new(1);
    let e = w.write(10, "test.event", b"hello");
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Stored));
    assert_eq!(log.payload(&e.id), Some(&b"hello"[..]));
    assert_eq!(log.head_seq(&w.signer.device_id()), 1);
}

#[test]
fn check_1_bytes_that_are_not_an_entry_are_refused() {
    let mut log = log_with_key();
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut b = encode_entry(&w.write(10, "test.event", b"x"));
    b.push(0);
    assert!(matches!(
        log.ingest_bytes(&suite.crypto(), &AllowAll, NOW, &b),
        Err(Error::BadEncoding(_))
    ));
    assert!(log.is_empty());
}

#[test]
fn check_2_wrong_circle() {
    let mut w = Writer::new(1);
    let e = w.write(10, "test.event", b"x");
    let mut log = Log::new(CircleId([0xEE; 32]));
    assert_eq!(ingest(&mut log, &e), Err(Error::WrongCircle));
}

#[test]
fn check_3_a_changed_seq_after_signing_breaks_the_id() {
    let mut w = Writer::new(1);
    let mut e = w.write(10, "test.event", b"x");
    e.header.seq = 5;
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &e), Err(Error::BadId));
}

#[test]
fn check_4_a_signature_from_another_key_is_refused() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut e = w.write(10, "test.event", b"x");
    let other = Ed25519Signer::from_seed([9; 32]);
    e.signature = other.sign(&signing_message(&e.id));
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &e), Err(Error::BadSignature));
    // A claimed author that is not a valid key is refused too.
    let mut f = w.write(11, "test.event", b"y");
    f.header.author = kibiina_core::ids::DeviceId([0xFF; 32]);
    let id = entry_id(&suite.hasher, &encode_header(&f.header), &f.ciphertext);
    f.id = id;
    assert_eq!(ingest(&mut log_with_key(), &f), Err(Error::BadSignature));
}

#[test]
fn check_5_a_gap_in_seq_is_non_contiguous() {
    let mut w = Writer::new(1);
    let es = w.chain(3, 10);
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &es[0]), Ok(Ingested::Stored));
    assert!(matches!(
        ingest(&mut log, &es[2]),
        Err(Error::NonContiguous {
            expected: 2,
            got: 3,
            ..
        })
    ));
    assert_eq!(ingest(&mut log, &es[1]), Ok(Ingested::Stored));
    assert_eq!(ingest(&mut log, &es[2]), Ok(Ingested::Stored));
}

#[test]
fn g174_a_turned_away_entry_leaves_no_chain_behind() {
    let mut w = Writer::new(1);
    let es = w.chain(3, 10);
    let mut log = log_with_key();
    // Out of order: refused, and the author must not appear as known.
    assert!(ingest(&mut log, &es[2]).is_err());
    assert_eq!(log.authors().count(), 0);
    assert_eq!(ingest(&mut log, &es[0]), Ok(Ingested::Stored));
    assert_eq!(log.authors().count(), 1);
}

#[test]
fn check_5_a_wrong_prev_is_a_broken_chain() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let first = w.write(10, "test.event", b"a");
    w.prev = Some(kibiina_core::ids::EntryId([0x77; 32]));
    let second = w.write(11, "test.event", b"b");
    let mut log = log_with_key();
    ingest(&mut log, &first).unwrap();
    assert!(matches!(
        log.ingest(&suite.crypto(), &AllowAll, NOW, second),
        Err(Error::BadChain { seq: 2, .. })
    ));
}

#[test]
fn check_5_two_entries_at_one_seq_are_a_fork_and_both_are_kept() {
    let mut w = Writer::new(1);
    let a = w.write(10, "test.event", b"left");
    // The same device key written on a second device: same seq, other contents.
    let mut twin = Writer::new(1);
    let b = twin.write(10, "test.event", b"right");
    assert_ne!(a.id, b.id);
    let mut log = log_with_key();
    ingest(&mut log, &a).unwrap();
    assert!(matches!(
        ingest(&mut log, &b),
        Err(Error::Fork { seq: 1, .. })
    ));
    assert_eq!(log.forks().len(), 1);
    assert_eq!(log.forks()[0].kept, a.id);
    assert_eq!(log.forks()[0].other.id, b.id);
    assert!(log.is_quarantined(&w.signer.device_id()));
    // Neither branch is extended.
    let next = w.write(11, "test.event", b"more");
    assert!(matches!(
        ingest(&mut log, &next),
        Err(Error::AuthorQuarantined { .. })
    ));
    assert_eq!(log.len(), 1);
}

#[test]
fn check_6_membership_can_refuse() {
    struct Nobody;
    impl kibiina_core::log::Membership for Nobody {
        fn check(&self, _: &kibiina_core::entry::Header) -> Result<(), Error> {
            Err(Error::NotPermitted)
        }
    }
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let e = w.write(10, "test.event", b"x");
    let mut log = log_with_key();
    assert_eq!(
        log.ingest(&suite.crypto(), &Nobody, NOW, e),
        Err(Error::NotPermitted)
    );
    assert!(log.is_empty());
}

#[test]
fn check_7_a_missing_key_holds_the_entry_as_pending_until_the_key_arrives() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let e = w.write(10, "test.event", b"later");
    let mut log = Log::new(CIRCLE);
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Pending));
    assert_eq!(log.payload(&e.id), None);
    assert!(log.pending().contains(&e.id));
    let opened = log.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    assert_eq!(opened, vec![e.id]);
    assert_eq!(log.payload(&e.id), Some(&b"later"[..]));
    assert!(log.pending().is_empty());
}

#[test]
fn check_7_a_flipped_bit_in_the_ciphertext_does_not_open() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut e = w.write(10, "test.event", b"x");
    let last = e.ciphertext.len() - 1;
    e.ciphertext[last] ^= 1;
    // Re-derive the id and signature so only the open check can catch it.
    e.id = entry_id(&suite.hasher, &encode_header(&e.header), &e.ciphertext);
    e.signature = w.signer.sign(&signing_message(&e.id));
    let mut log = log_with_key();
    // Kept, so the author's chain has no hole, and never opened (ADR-0039).
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Pending));
    assert_eq!(log.payload(&e.id), None);
}

#[test]
fn check_7_a_changed_header_with_the_same_ciphertext_does_not_open() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut e = w.write(10, "test.event", b"x");
    e.header.kind = "test.other".into();
    e.id = entry_id(&suite.hasher, &encode_header(&e.header), &e.ciphertext);
    e.signature = w.signer.sign(&signing_message(&e.id));
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Pending));
    assert_eq!(log.payload(&e.id), None);
}

#[test]
fn receiving_the_same_entry_twice_changes_nothing() {
    let mut w = Writer::new(1);
    let e = w.write(10, "test.event", b"x");
    let mut log = log_with_key();
    ingest(&mut log, &e).unwrap();
    let before = log.state_hash(&Suite::default().hasher);
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Duplicate));
    assert_eq!(log.len(), 1);
    assert_eq!(log.state_hash(&Suite::default().hasher), before);
}

#[test]
fn a_far_future_stamp_is_stored_and_flagged() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let e = w.write(NOW + 25 * 3600 * 1000, "test.event", b"x");
    let mut log = log_with_key();
    assert_eq!(
        log.ingest(&suite.crypto(), &AllowAll, NOW, e.clone()),
        Ok(Ingested::Stored)
    );
    assert!(log.clock_suspect().contains(&e.id));
}

#[test]
fn control_class_survives_the_round_trip() {
    let mut w = Writer::new(1);
    let mut h = w.header(10, "circle.create");
    h.class = EntryClass::Control;
    let suite = Suite::default();
    let e = kibiina_core::seal::seal_entry(
        &suite.hasher,
        &w.signer,
        &suite.aead,
        &w.entropy,
        &EPOCH_KEY,
        h,
        b"x",
    )
    .unwrap();
    assert_eq!(
        decode_entry(&encode_entry(&e), &suite.hasher)
            .unwrap()
            .header
            .class,
        EntryClass::Control
    );
}

#[test]
fn sealing_for_another_author_is_refused() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut h = w.header(10, "test.event");
    h.author = kibiina_core::ids::DeviceId([5; 32]);
    assert!(
        kibiina_core::seal::seal_entry(
            &suite.hasher,
            &w.signer,
            &suite.aead,
            &w.entropy,
            &EPOCH_KEY,
            h,
            b"x"
        )
        .is_err()
    );
}

/// Three writers, one of them writing over a "week" offline. Every delivery
/// order, with repeats, ends in the same replay order and state hash.
#[test]
fn shuffled_duplicated_delivery_converges() {
    let suite = Suite::default();
    let mut all = Vec::new();
    for n in 1..=3u8 {
        let mut w = Writer::new(n);
        all.extend(w.chain(20, u64::from(n) * 1000));
    }
    let mut reference = log_with_key();
    for e in &all {
        ingest(&mut reference, e).unwrap();
    }
    let want = reference.state_hash(&suite.hasher);
    let want_order: Vec<_> = reference.replay().iter().map(|e| e.id).collect();

    for seed in 1..=50u64 {
        let rng = TestEntropy::new(seed);
        // Duplicate some, then shuffle (Fisher-Yates).
        let mut feed = all.clone();
        for e in &all {
            if rng.next_u64() % 3 == 0 {
                feed.push(e.clone());
            }
        }
        for i in (1..feed.len()).rev() {
            feed.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        // Out-of-order entries are retried until the log accepts them, which is
        // what the sync layer does with `NonContiguous`.
        let mut log = log_with_key();
        let mut waiting = feed;
        while !waiting.is_empty() {
            let before = waiting.len();
            waiting.retain(|e| matches!(ingest(&mut log, e), Err(Error::NonContiguous { .. })));
            assert!(waiting.len() < before, "seed {seed} made no progress");
        }
        assert_eq!(log.state_hash(&suite.hasher), want, "seed {seed}");
        let order: Vec<_> = log.replay().iter().map(|e| e.id).collect();
        assert_eq!(order, want_order, "seed {seed}");
    }
}

#[test]
fn replay_order_is_clock_then_author_then_seq() {
    let mut a = Writer::new(1);
    let mut b = Writer::new(2);
    let ea = a.write(100, "test.event", b"a");
    let eb = b.write(100, "test.event", b"b");
    let mut log = log_with_key();
    ingest(&mut log, &eb).unwrap();
    ingest(&mut log, &ea).unwrap();
    let ids: Vec<_> = log.replay().iter().map(|e| e.id).collect();
    let (first, second) = if a.signer.device_id() < b.signer.device_id() {
        (ea.id, eb.id)
    } else {
        (eb.id, ea.id)
    };
    assert_eq!(ids, vec![first, second]);
}

#[test]
fn check_7_at_a_later_epoch_a_key_that_does_not_open_leaves_the_entry_pending() {
    // Admins who removed someone at the same time each wrote a key for the same
    // epoch (ADR-0030). An entry sealed under the other one is not bad, it only
    // needs a key we have not been given yet. Epoch 0 has one key: see above.
    let suite = Suite::default();
    let mut w = Writer::new(1);
    w.epoch = Epoch(1);
    let first = w.write(10, "test.event", b"first");
    let second = w.write(11, "test.event", b"second");
    let mut log = log_with_key();
    log.add_epoch_key(&suite.aead, Epoch(1), [0x22; 32]); // the other admin's key
    assert_eq!(ingest(&mut log, &first), Ok(Ingested::Pending));
    assert_eq!(ingest(&mut log, &second), Ok(Ingested::Pending));
    assert_eq!(
        log.head_seq(&w.signer.device_id()),
        2,
        "no hole in the chain"
    );
    assert!(log.payload(&first.id).is_none());
    // The second key arrives (from the rotation sealed to us): both open.
    let opened = log.add_epoch_key(&suite.aead, Epoch(1), EPOCH_KEY);
    assert_eq!(opened.len(), 2);
    assert_eq!(log.payload(&first.id), Some(&b"first"[..]));
    assert!(log.pending().is_empty());
    // With both keys held, an entry sealed under either opens at once.
    let mut other = Writer::new(2);
    other.epoch = Epoch(1);
    let later = other.write(12, "test.event", b"later");
    assert_eq!(ingest(&mut log, &later), Ok(Ingested::Stored));
}

#[test]
fn learning_a_key_twice_changes_nothing() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    w.epoch = Epoch(1);
    let e = w.write(10, "test.event", b"x");
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &e), Ok(Ingested::Pending));
    assert_eq!(log.add_epoch_key(&suite.aead, Epoch(1), EPOCH_KEY).len(), 1);
    assert!(
        log.add_epoch_key(&suite.aead, Epoch(1), EPOCH_KEY)
            .is_empty()
    );
}

/// G-019. A payload that never opens is kept as unreadable, so it does not stop
/// the author's later entries, and a device that stored it before it held the
/// key can still open its own store afterwards.
#[test]
fn g019_a_payload_that_never_opens_does_not_block_the_author() {
    let suite = Suite::default();
    let mut w = Writer::new(1);
    let mut bad = w.write(10, "test.event", b"x");
    let last = bad.ciphertext.len() - 1;
    bad.ciphertext[last] ^= 1;
    bad.id = entry_id(&suite.hasher, &encode_header(&bad.header), &bad.ciphertext);
    bad.signature = w.signer.sign(&signing_message(&bad.id));
    w.prev = Some(bad.id);
    let good = w.write(11, "test.event", b"after");

    // A device that holds the key when the entries arrive.
    let mut log = log_with_key();
    assert_eq!(ingest(&mut log, &bad), Ok(Ingested::Pending));
    assert_eq!(ingest(&mut log, &good), Ok(Ingested::Stored));
    assert_eq!(log.payload(&good.id), Some(&b"after"[..]));
    assert_eq!(log.payload(&bad.id), None);

    // A device that gets the key later ends with the same log.
    let mut late = Log::new(CIRCLE);
    assert_eq!(ingest(&mut late, &bad), Ok(Ingested::Pending));
    assert_eq!(ingest(&mut late, &good), Ok(Ingested::Pending));
    late.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    assert_eq!(late.pending().len(), 1);
    assert_eq!(
        late.state_hash(&suite.hasher),
        log.state_hash(&suite.hasher)
    );
}
