//! Scenarios from `docs/TEST_PLAN.md` that run in the simulator (M1 set).
//! Every one starts from a seed. Keys here are throwaway test values.

use kibiina_core::codec::{encode_entry, encode_header};
use kibiina_core::crypto::Signer;
use kibiina_core::entry::Entry;
use kibiina_core::ids::CircleId;
use kibiina_core::log::Log;
use kibiina_core::seal::{entry_id, signing_message};
use kibiina_crypto::{Ed25519Signer, Suite};
use kibiina_sim::{Fault, FaultPlan, World};

const CIRCLE: CircleId = CircleId([0xC1; 32]);
const KEY: [u8; 32] = [0x11; 32];
const YEAR_MS: i64 = 365 * 24 * 3600 * 1000;

fn world<'a>(suite: &'a Suite, plan: FaultPlan, names: &[&str]) -> World<'a> {
    world_in(suite, CIRCLE, plan, names)
}

fn world_in<'a>(suite: &'a Suite, circle: CircleId, plan: FaultPlan, names: &[&str]) -> World<'a> {
    let mut w = World::new(suite.crypto(), circle, KEY, plan);
    for (i, n) in names.iter().enumerate() {
        w.add_device(n, Box::new(Ed25519Signer::from_seed([i as u8 + 1; 32])));
    }
    w
}

fn write_many(w: &mut World, dev: usize, n: usize) {
    for i in 0..n {
        w.advance(1);
        w.write(
            dev,
            "test.event",
            format!("{}-{i}", w.devices[dev].name).as_bytes(),
        );
    }
}

#[test]
fn s01_two_devices_one_writer() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(1), &["A", "B"]);
    write_many(&mut w, 0, 100);
    w.pull(1, 0);
    assert_eq!(w.devices[1].log.len(), 100);
    assert_eq!(w.state_hash(0), w.state_hash(1));
}

#[test]
fn s02_three_devices_all_write() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(2), &["A", "B", "C"]);
    for d in 0..3 {
        write_many(&mut w, d, 50);
    }
    assert!(w.converge(3).is_some());
    assert!(w.devices.iter().all(|d| d.log.len() == 150));
}

#[test]
fn s03_a_week_offline_then_meet() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(3), &["A", "B"]);
    for _ in 0..7 {
        write_many(&mut w, 0, 5);
        write_many(&mut w, 1, 4);
        w.advance(24 * 3600 * 1000);
    }
    assert!(!w.converged());
    assert!(w.converge(2).is_some());
    assert_eq!(w.devices[0].log.len(), 63);
    assert_eq!(w.devices[0].log.replay().len(), 63);
    // Nothing duplicated: the order key is unique for every entry.
    let order: Vec<_> = w.devices[0].log.replay().iter().map(|e| e.id).collect();
    let mut dedup = order.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(dedup.len(), order.len());
}

#[test]
fn s04_chain_topology_reaches_the_far_end() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(4), &["A", "B", "C"]);
    write_many(&mut w, 0, 10);
    w.pull(1, 0); // B meets A
    w.pull(2, 1); // C meets B, never A
    assert_eq!(w.devices[2].log.len(), 10);
    assert_eq!(w.state_hash(0), w.state_hash(2));
}

#[test]
fn s06_s07_s08_any_order_any_repeat_same_state() {
    let suite = Suite::default();
    for seed in 1..=100u64 {
        // Every delivery is shuffled and repeated up to four times. Entries
        // that arrive ahead of their chain are held and applied when the gap
        // fills (S08).
        let plan = FaultPlan::clean(seed)
            .with(Fault::Reorder, 1000)
            .with(Fault::Duplicate, 700);
        let mut w = world(&suite, plan, &["A", "B", "C", "R"]);
        for d in 0..3 {
            write_many(&mut w, d, 12);
        }
        for from in 0..3 {
            w.pull(3, from);
        }
        assert_eq!(w.devices[3].log.len(), 36, "seed {seed}");
        assert!(w.converge(3).is_some(), "seed {seed}");
        assert!(w.devices.iter().all(|d| d.log.len() == 36), "seed {seed}");
    }
}

fn flip_bit(bytes: &[u8], bit: usize) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b[bit / 8] ^= 1 << (bit % 8);
    b
}

#[test]
fn s10_a_flipped_ciphertext_bit_is_rejected_once_and_the_rest_sync() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(10), &["A", "B"]);
    write_many(&mut w, 0, 5);
    let chain: Vec<Entry> = {
        let author = w.devices[0].id();
        w.devices[0].log.chain(&author).to_vec()
    };
    let third = encode_entry(&chain[2]);
    // A bit inside the sealed payload, well past the header.
    let bad = flip_bit(&third, (third.len() - 90) * 8);
    for e in &chain[..2] {
        w.deliver_raw(1, &encode_entry(e));
    }
    let r = w.deliver_raw(1, &bad);
    assert_eq!(r.rejected.values().sum::<u32>(), 1, "reported once: {r:?}");
    w.deliver_raw(1, &encode_entry(&chain[3]));
    w.deliver_raw(1, &encode_entry(&chain[4]));
    // The next honest pull brings the rest, including the entry that failed.
    w.pull(1, 0);
    assert_eq!(w.devices[1].log.len(), 5);
    assert_eq!(w.state_hash(0), w.state_hash(1));
}

#[test]
fn s11_no_single_bit_flip_anywhere_in_an_entry_is_accepted() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(11), &["A", "B"]);
    write_many(&mut w, 0, 2);
    let author = w.devices[0].id();
    let second = encode_entry(&w.devices[0].log.chain(&author)[1]);
    let first = encode_entry(&w.devices[0].log.chain(&author)[0]);
    for bit in 0..second.len() * 8 {
        let mut fresh = Log::new(CIRCLE);
        fresh.add_epoch_key(&suite.aead, kibiina_core::ids::Epoch(0), KEY);
        let c = suite.crypto();
        fresh
            .ingest_bytes(&c, &kibiina_core::log::AllowAll, 0, &first)
            .unwrap();
        let r = fresh.ingest_bytes(&c, &kibiina_core::log::AllowAll, 0, &flip_bit(&second, bit));
        assert!(r.is_err(), "bit {bit} was accepted");
        assert_eq!(fresh.len(), 1, "bit {bit} was stored");
    }
}

#[test]
fn s13_an_entry_from_another_circle_is_refused_and_cannot_be_moved() {
    let suite = Suite::default();
    let other = CircleId([0xD2; 32]);
    let mut theirs = world_in(&suite, other, FaultPlan::clean(13), &["A"]);
    write_many(&mut theirs, 0, 1);
    let author = theirs.devices[0].id();
    let entry = theirs.devices[0].log.chain(&author)[0].clone();
    let mut mine = world(&suite, FaultPlan::clean(13), &["A", "B"]);
    let r = mine.deliver_raw(1, &encode_entry(&entry));
    assert_eq!(r.rejected.get("WrongCircle"), Some(&1));

    // Move it: change the circle in the header and sign again with the same key.
    // The circle is the associated data, so the payload no longer opens.
    let signer = Ed25519Signer::from_seed([1; 32]);
    let mut moved = entry.clone();
    moved.header.circle = CIRCLE;
    moved.id = entry_id(
        &suite.hasher,
        &encode_header(&moved.header),
        &moved.ciphertext,
    );
    moved.signature = signer.sign(&signing_message(&moved.id));
    let r = mine.deliver_raw(1, &encode_entry(&moved));
    // The author signed it, so it is kept in their chain, and its payload is
    // never opened or shown (ADR-0039).
    assert!(r.rejected.is_empty(), "{:?}", r.rejected);
    assert_eq!(mine.devices[1].log.len(), 1);
    assert_eq!(mine.devices[1].log.payload(&moved.id), None);
}

#[test]
fn s37_a_clock_one_year_ahead_is_flagged_and_does_not_drag_others() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(37), &["A", "B"]);
    w.devices[0].skew_ms = YEAR_MS;
    write_many(&mut w, 0, 3);
    w.pull(1, 0);
    assert_eq!(w.devices[1].log.len(), 3, "entries are accepted");
    assert_eq!(w.devices[1].log.clock_suspect().len(), 3, "and flagged");
    w.advance(1000);
    let before_ms = w.now_ms;
    let id = w.write(1, "test.event", b"mine");
    let mine = w.devices[1].log.get(&id).unwrap().header.hlc.wall_ms;
    assert!(
        mine <= before_ms + 1,
        "B was dragged forward: {mine} vs {before_ms}"
    );
}

#[test]
fn s38_a_clock_one_year_behind_keeps_order_deterministic_and_warns() {
    let suite = Suite::default();
    let mut w = world(&suite, FaultPlan::clean(38), &["A", "B"]);
    w.devices[0].skew_ms = -YEAR_MS;
    write_many(&mut w, 0, 3);
    write_many(&mut w, 1, 3);
    assert!(w.converge(3).is_some());
    assert_eq!(w.state_hash(0), w.state_hash(1));
    let order_a: Vec<_> = w.devices[0].log.replay().iter().map(|e| e.id).collect();
    let order_b: Vec<_> = w.devices[1].log.replay().iter().map(|e| e.id).collect();
    assert_eq!(order_a, order_b);
    // The slow device sees the others a year ahead of its own clock: warning.
    assert_eq!(w.devices[0].log.clock_suspect().len(), 3);
}

/// The full fault mix, 50 seeds. Honest devices end with identical state, no
/// device holds a bad entry, and nothing is quarantined.
#[test]
fn soak_four_devices_under_the_full_fault_mix() {
    let suite = Suite::default();
    for seed in 1..=50u64 {
        let plan = FaultPlan::clean(seed)
            .with(Fault::Drop, 250)
            .with(Fault::Duplicate, 200)
            .with(Fault::Reorder, 500)
            .with(Fault::Corrupt, 80)
            .with(Fault::Truncate, 60);
        let mut w = world(&suite, plan, &["A", "B", "C", "D"]);
        for round in 0..3 {
            for d in 0..4 {
                write_many(&mut w, d, 8);
            }
            w.advance(3600 * 1000 * (round + 1));
            w.pull(round as usize % 4, (round as usize + 1) % 4);
        }
        let rounds = w.converge(200);
        assert!(rounds.is_some(), "seed {seed} did not converge");
        assert!(w.devices.iter().all(|d| d.log.len() == 96), "seed {seed}");
        assert!(
            w.devices.iter().all(|d| d.log.forks().is_empty()),
            "seed {seed}"
        );
    }
}
