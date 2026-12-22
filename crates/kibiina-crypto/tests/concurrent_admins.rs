//! G-134, ADR-0030: admins who change the circle at the same time, before they
//! have heard of each other. Two removals each write a key for the same epoch.
//! Both must count, a removed device must not stay among the holders of the
//! current epoch, and every replica must reach the same verdicts.
//!
//! The rules only: payloads here are sealed under throwaway keys that every
//! replica holds. Reading the keys back out of the boxes is the node's job and
//! `crates/kibiina-node/tests/removal_race.rs` covers it. Keys here are test
//! values, never real ones.

use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Entropy, KeyAgreement, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::log::Ingested;
use kibiina_core::membership::*;
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::{Ed25519Signer, Suite};

mod common;
use common::TestEntropy;

const NOW: u64 = 2_000_000_000_000;
const EPOCHS: u32 = 12;

fn epoch_key(e: u32) -> [u8; 32] {
    [0x10 + e as u8; 32]
}

struct Dev {
    signer: Ed25519Signer,
    agreement: Vec<u8>,
    seq: u64,
    prev: Option<EntryId>,
    wall: u64,
    entropy: TestEntropy,
}

impl Dev {
    fn new(n: u8, wall: u64) -> Self {
        let secret = [n ^ 0x80; 32];
        Self {
            signer: Ed25519Signer::from_seed([n; 32]),
            agreement: Suite::default().boxes.agreement_public(&secret),
            seq: 0,
            prev: None,
            wall,
            entropy: TestEntropy::new(u64::from(n) * 104_729),
        }
    }

    fn id(&self) -> DeviceId {
        self.signer.device_id()
    }

    fn control(
        &mut self,
        circle: CircleId,
        c: &Control,
        epoch: u32,
        head: Option<EntryId>,
    ) -> Entry {
        let suite = Suite::default();
        self.seq += 1;
        self.wall += 10;
        let header = Header {
            circle,
            author: self.id(),
            seq: self.seq,
            prev: self.prev,
            epoch: Epoch(epoch),
            class: EntryClass::Control,
            hlc: Hlc {
                wall_ms: self.wall,
                counter: 0,
            },
            control_head: head,
            kind: c.kind().to_string(),
            schema: 1,
        };
        let e = seal_entry(
            &suite.hasher,
            &self.signer,
            &suite.aead,
            &self.entropy,
            &epoch_key(epoch),
            header,
            &c.encode(),
        )
        .unwrap();
        self.prev = Some(e.id);
        e
    }
}

fn sealed(to: &[u8], e: &dyn Entropy) -> Vec<u8> {
    Suite::default()
        .boxes
        .seal_to(to, &[0x55; 32], e)
        .expect("a suite 1 key")
}

fn replica(circle: CircleId) -> Circle {
    let mut c = Circle::new(circle);
    for e in 0..EPOCHS {
        c.add_epoch_key(&Suite::default().aead, Epoch(e), epoch_key(e));
    }
    c
}

fn ingest(c: &mut Circle, e: &Entry) -> Result<Ingested, Error> {
    c.ingest(&Suite::default().crypto(), NOW, e.clone())
}

/// Hand a replica everything in `entries`, in the order given, retrying the ones
/// that arrived before the entries ahead of them in their author's chain.
fn deliver(c: &mut Circle, entries: &[Entry]) {
    let mut todo: Vec<&Entry> = entries.iter().collect();
    loop {
        let before = todo.len();
        todo.retain(|e| matches!(ingest(c, e), Err(Error::NonContiguous { .. })));
        if todo.is_empty() || todo.len() == before {
            return;
        }
    }
}

fn newest_control(c: &Circle) -> Option<EntryId> {
    c.log()
        .replay()
        .into_iter()
        .rev()
        .find(|e| e.header.class == EntryClass::Control)
        .map(|e| e.id)
}

/// The circle every test starts from: an owner who is an admin, a recovery
/// member, and the entries that admit the rest.
struct World {
    circle: CircleId,
    /// Admins first, owner at 0.
    admins: Vec<Dev>,
    writers: Vec<Dev>,
    recovery: Dev,
    /// What everyone holds before the admins part: genesis and the adds.
    shared: Vec<Entry>,
}

fn world(admins: usize, writers: usize, seed: u64) -> World {
    let suite = Suite::default();
    let rng = TestEntropy::new(seed.wrapping_mul(0x9E37_79B9) + 1);
    let mut devs: Vec<Dev> = (0..admins)
        .map(|i| Dev::new(10 + i as u8, 1_000 + rng.next_u64() % 40))
        .collect();
    let writers: Vec<Dev> = (0..writers)
        .map(|i| Dev::new(40 + i as u8, 1_000))
        .collect();
    let recovery = Dev::new(2, 1_000);
    let create = Control::Create {
        tag: "farm".into(),
        creator_agreement: devs[0].agreement.clone(),
        recovery: recovery.id(),
        recovery_agreement: recovery.agreement.clone(),
        sealed_keys: vec![
            (devs[0].id(), sealed(&devs[0].agreement, &devs[0].entropy)),
            (recovery.id(), sealed(&recovery.agreement, &devs[0].entropy)),
        ],
    };
    let genesis = devs[0].control(CircleId([0; 32]), &create, 0, None);
    let circle = circle_id_of(&suite.hasher, &genesis.id);
    let mut head = genesis.id;
    let mut shared = vec![genesis];
    let others: Vec<(DeviceId, Vec<u8>, Role)> = devs[1..]
        .iter()
        .map(|d| (d.id(), d.agreement.clone(), Role::Admin))
        .chain(
            writers
                .iter()
                .map(|d| (d.id(), d.agreement.clone(), Role::Writer)),
        )
        .collect();
    for (device, agreement, role) in others {
        let add = Control::Add {
            device,
            agreement: agreement.clone(),
            role,
            label: "device".into(),
            allowed_kinds: vec![],
            sealed_keys: vec![(Epoch(0), sealed(&agreement, &devs[0].entropy))],
            checks: Vec::new(),
        };
        let e = devs[0].control(circle, &add, 0, Some(head));
        head = e.id;
        shared.push(e);
    }
    World {
        circle,
        admins: devs,
        writers,
        recovery,
        shared,
    }
}

impl World {
    fn members(&self) -> Vec<(DeviceId, Vec<u8>)> {
        self.admins
            .iter()
            .chain(self.writers.iter())
            .chain(std::iter::once(&self.recovery))
            .map(|d| (d.id(), d.agreement.clone()))
            .collect()
    }

    /// Admin `who` removes `target` as it sees the circle in `view`, and rotates.
    fn remove(&mut self, who: usize, target: DeviceId, view: &Circle) -> Vec<Entry> {
        let head = newest_control(view);
        let epoch = view.state().epoch.0;
        let pin = view.log().head_seq(&target);
        let rm = Control::Remove {
            device: target,
            pin,
            new_epoch: Epoch(epoch + 1),
        };
        let rm_e = self.admins[who].control(self.circle, &rm, epoch, head);
        let left: Vec<(DeviceId, Vec<u8>)> = self
            .members()
            .into_iter()
            .filter(|(d, _)| {
                *d != target && view.state().members.get(d).is_some_and(|m| !m.is_removed())
            })
            .collect();
        let rot = Control::Rotate {
            new_epoch: Epoch(epoch + 1),
            sealed_keys: left
                .iter()
                .map(|(d, a)| (*d, sealed(a, &self.admins[who].entropy)))
                .collect(),
            check: None,
        };
        let rot_e = self.admins[who].control(self.circle, &rot, epoch, Some(rm_e.id));
        vec![rm_e, rot_e]
    }

    /// The healing rotation `who` writes when its replica says a removed device
    /// still holds a key of the current epoch. None when it should not.
    fn heal(&mut self, who: usize, view: &Circle) -> Option<Entry> {
        let st = view.state();
        if !st.needs_rotation() || !st.is_healer(&self.admins[who].id()) {
            return None;
        }
        let epoch = st.epoch.0;
        let recipients: Vec<(DeviceId, Vec<u8>)> = st
            .members
            .iter()
            .filter(|(_, m)| !m.is_removed())
            .map(|(d, m)| (*d, m.agreement.clone()))
            .collect();
        let rot = Control::Rotate {
            new_epoch: Epoch(epoch + 1),
            sealed_keys: recipients
                .iter()
                .map(|(d, a)| (*d, sealed(a, &self.admins[who].entropy)))
                .collect(),
            check: None,
        };
        Some(self.admins[who].control(self.circle, &rot, epoch, newest_control(view)))
    }
}

fn rotation_status(c: &Circle, e: &Entry) -> Status {
    c.status(&e.id).expect("held")
}

#[test]
fn two_rotations_to_one_epoch_both_count_and_both_removals_hold() {
    let mut w = world(2, 2, 1);
    let mut owner = replica(w.circle);
    let mut manager = replica(w.circle);
    deliver(&mut owner, &w.shared);
    deliver(&mut manager, &w.shared);
    let (x, y) = (w.writers[0].id(), w.writers[1].id());

    let by_owner = w.remove(0, x, &owner);
    let by_manager = w.remove(1, y, &manager);
    deliver(&mut owner, &by_owner);
    deliver(&mut manager, &by_manager);
    // Neither has heard of the other's removal yet: each sees one clean rotation.
    assert!(owner.state().exposed().is_empty());
    assert!(manager.state().exposed().is_empty());

    // They meet, in the two possible orders: the same verdicts either way.
    let mut a = replica(w.circle);
    let mut b = replica(w.circle);
    deliver(&mut a, &w.shared);
    deliver(&mut b, &w.shared);
    deliver(&mut a, &[by_owner.clone(), by_manager.clone()].concat());
    deliver(&mut b, &[by_manager.clone(), by_owner.clone()].concat());
    for c in [&a, &b] {
        assert_eq!(rotation_status(c, &by_owner[1]), Status::Valid);
        assert_eq!(rotation_status(c, &by_manager[1]), Status::Valid);
        assert_eq!(c.state().epoch, Epoch(1));
        assert_eq!(c.state().rotations[&Epoch(1)].len(), 2);
        assert!(c.state().members[&x].is_removed());
        assert!(c.state().members[&y].is_removed());
    }
    let hasher = Suite::default().hasher;
    assert_eq!(a.state_hash(&hasher), b.state_hash(&hasher));

    // Each removed device was given the other admin's key, so both are exposed.
    let mut want = vec![x, y];
    want.sort();
    assert_eq!(a.state().exposed(), want);
    // The admins and the recovery member hold both keys.
    let holders = &a.state().holders[&Epoch(1)];
    for d in [w.admins[0].id(), w.admins[1].id(), w.recovery.id()] {
        assert!(holders.contains(&d));
    }

    // One healing rotation leaves both out. Whoever writes it, it is valid and
    // the circle is clean again.
    let heal = w.heal(0, &a).expect("the owner heals");
    deliver(&mut a, std::slice::from_ref(&heal));
    deliver(&mut b, std::slice::from_ref(&heal));
    for c in [&a, &b] {
        assert_eq!(rotation_status(c, &heal), Status::Valid);
        assert_eq!(c.state().epoch, Epoch(2));
        assert!(c.state().exposed().is_empty());
        let holders = &c.state().holders[&Epoch(2)];
        assert!(!holders.contains(&x) && !holders.contains(&y));
        assert!(holders.contains(&w.recovery.id()));
    }
    assert_eq!(a.state_hash(&hasher), b.state_hash(&hasher));
}

#[test]
fn a_removal_with_no_rotation_leaves_the_removed_device_exposed_until_one_is_written() {
    let mut w = world(2, 2, 2);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let x = w.writers[0].id();
    // Only the first of the two entries: the admin stopped before it rotated.
    let rm_only = w.remove(0, x, &c).remove(0);
    deliver(&mut c, std::slice::from_ref(&rm_only));
    assert_eq!(c.state().epoch, Epoch(0));
    assert_eq!(c.state().exposed(), vec![x], "x was given the epoch 0 key");
    let heal = w.heal(1, &c).expect("the manager heals");
    deliver(&mut c, std::slice::from_ref(&heal));
    assert!(c.state().exposed().is_empty());
}

/// The circle of G-179: the manager (admin 1) removes x and rotates to epoch 1,
/// while the owner (admin 0) admits z with the epoch 0 key only. Returns the
/// world, a replica that holds everything, and z.
fn member_admitted_during_a_key_change() -> (World, Circle, Dev) {
    let mut w = world(2, 2, 7);
    let mut owner = replica(w.circle);
    let mut manager = replica(w.circle);
    deliver(&mut owner, &w.shared);
    deliver(&mut manager, &w.shared);
    let x = w.writers[0].id();
    let by_manager = w.remove(1, x, &manager);
    let z = Dev::new(90, 1_000);
    let add = Control::Add {
        device: z.id(),
        agreement: z.agreement.clone(),
        role: Role::Writer,
        label: "z".into(),
        allowed_kinds: vec![],
        sealed_keys: vec![(Epoch(0), sealed(&z.agreement, &w.admins[0].entropy))],
        checks: Vec::new(),
    };
    let add_e = w.admins[0].control(w.circle, &add, 0, newest_control(&owner));
    let mut both = replica(w.circle);
    deliver(&mut both, &w.shared);
    deliver(&mut both, &[by_manager, vec![add_e]].concat());
    (w, both, z)
}

#[test]
fn a_member_admitted_while_a_key_change_was_in_flight_is_handed_the_missing_key() {
    // After they meet, z is a member and holds no key of epoch 1, so it cannot
    // read what was written under it. A carry hands it the key, and no rotation
    // is needed (ADR-0031, G-179).
    let (mut w, mut both, z) = member_admitted_during_a_key_change();
    assert_eq!(both.state().epoch, Epoch(1));
    assert_eq!(both.state().unreached(), vec![z.id()]);
    assert_eq!(both.state().gaps(), vec![(z.id(), vec![Epoch(1)])]);
    assert!(both.state().needs_carry());
    assert!(
        !both.state().needs_rotation(),
        "z holds a key, so one carry is enough: no key for everyone"
    );
    let carry = Control::Carry {
        device: z.id(),
        sealed_keys: vec![(Epoch(1), sealed(&z.agreement, &w.admins[1].entropy))],
        checks: Vec::new(),
    };
    let carry_e = w.admins[1].control(w.circle, &carry, 0, newest_control(&both));
    deliver(&mut both, std::slice::from_ref(&carry_e));
    assert_eq!(both.status(&carry_e.id), Some(Status::Valid));
    assert!(both.state().unreached().is_empty());
    assert!(both.state().gaps().is_empty());
    assert!(both.state().holders[&Epoch(1)].contains(&z.id()));
    assert!(!both.state().needs_carry());
    assert!(!both.state().needs_rotation());
}

fn carry_entry(
    dev: &mut Dev,
    circle: CircleId,
    device: DeviceId,
    keys: Vec<(Epoch, Vec<u8>)>,
    head: Option<EntryId>,
) -> Entry {
    let ctl = Control::Carry {
        device,
        sealed_keys: keys,
        checks: Vec::new(),
    };
    dev.control(circle, &ctl, 0, head)
}

#[test]
fn a_carry_is_judged_the_same_in_every_order_and_only_an_admin_may_write_it() {
    let (mut w, both, z) = member_admitted_during_a_key_change();
    let (circle, head) = (w.circle, newest_control(&both));
    let box_for_z = sealed(&z.agreement, &w.admins[1].entropy);
    let one = vec![(Epoch(1), box_for_z.clone())];
    let good = carry_entry(&mut w.admins[1], circle, z.id(), one.clone(), head);
    let by_writer = carry_entry(&mut w.writers[1], circle, z.id(), one.clone(), head);
    let empty = carry_entry(&mut w.admins[0], circle, z.id(), vec![], head);
    let stranger = DeviceId([9; 32]);
    let to_stranger = carry_entry(&mut w.admins[0], circle, stranger, one.clone(), head);
    let removed = w.writers[0].id();
    let to_removed = carry_entry(&mut w.admins[0], circle, removed, one.clone(), head);
    // A carry for an epoch that does not exist yet is valid and gives nothing.
    let future = vec![(Epoch(9), box_for_z)];
    let future = carry_entry(&mut w.admins[0], circle, z.id(), future, head);
    let all = [
        good.clone(),
        by_writer.clone(),
        empty.clone(),
        to_stranger.clone(),
        to_removed.clone(),
        future.clone(),
    ];
    let hasher = Suite::default().hasher;
    let base: Vec<Entry> = both.log().replay().into_iter().cloned().collect();
    let mut hashes = Vec::new();
    for round in 0..6u64 {
        let rng = TestEntropy::new(round + 1);
        let mut d = replica(circle);
        deliver(&mut d, &shuffled(&base, &rng));
        deliver(&mut d, &shuffled(&all, &rng));
        assert_eq!(d.status(&good.id), Some(Status::Valid));
        assert!(matches!(d.status(&by_writer.id), Some(Status::Invalid(_))));
        assert!(matches!(d.status(&empty.id), Some(Status::Invalid(_))));
        assert!(matches!(
            d.status(&to_stranger.id),
            Some(Status::Invalid(_))
        ));
        assert!(matches!(d.status(&to_removed.id), Some(Status::Invalid(_))));
        assert_eq!(d.status(&future.id), Some(Status::Valid));
        assert!(!d.state().holders.contains_key(&Epoch(9)));
        assert!(d.state().gaps().is_empty());
        hashes.push(d.state_hash(&hasher));
    }
    assert!(
        hashes.windows(2).all(|p| p[0] == p[1]),
        "one state in every order"
    );
}

#[test]
fn a_carry_to_a_member_removed_at_the_same_time_leaves_it_exposed_until_a_rotation_leaves_it_out() {
    // The owner carries the epoch 1 key to z while the manager removes z. In an
    // order where the carry is judged first, z holds a key of the current epoch
    // and is removed: exposed. A healing rotation settles it, as for any race.
    let (mut w, mut both, z) = member_admitted_during_a_key_change();
    let carry = Control::Carry {
        device: z.id(),
        sealed_keys: vec![(Epoch(1), sealed(&z.agreement, &w.admins[1].entropy))],
        checks: Vec::new(),
    };
    let carry_e = w.admins[1].control(w.circle, &carry, 0, newest_control(&both));
    let remove = Control::Remove {
        device: z.id(),
        pin: 0,
        new_epoch: Epoch(2),
    };
    // The removal is written by the owner, who has not seen the carry, and its
    // clock is later, so every replica judges the carry first.
    w.admins[0].wall = 50_000;
    let rm_e = w.admins[0].control(w.circle, &remove, 0, newest_control(&both));
    deliver(&mut both, &[carry_e, rm_e]);
    assert_eq!(both.state().exposed(), vec![z.id()]);
    assert!(both.state().needs_rotation());
}

#[test]
fn a_rotation_is_not_lost_when_its_clock_sorts_before_the_rotation_it_follows() {
    // G-201. A store.config (Q) is written at a late stamp. Admin 1 rotates to
    // epoch 1 at a later stamp than admin 2, whose clock runs far behind. Admin 2
    // had read the epoch 1 rotation and rotates to epoch 2 at a stamp that sorts
    // before it. Both name Q as their head, the newest entry each holds. Judged in
    // replay order the epoch 2 rotation would meet epoch 0 and be refused.
    let mut w = world(3, 2, 11);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let q = Control::StoreConfig { sealed: vec![1] };
    w.admins[0].wall = 9_000;
    let q_e = w.admins[0].control(w.circle, &q, 0, newest_control(&c));
    let members = w.members();
    let rot = |to: u32, w: &mut World, who: usize| Control::Rotate {
        new_epoch: Epoch(to),
        sealed_keys: members
            .iter()
            .map(|(d, a)| (*d, sealed(a, &w.admins[who].entropy)))
            .collect(),
        check: None,
    };
    w.admins[1].wall = 5_000;
    let r1 = rot(1, &mut w, 1);
    let r1_e = w.admins[1].control(w.circle, &r1, 0, Some(q_e.id));
    w.admins[2].wall = 100;
    let r2 = rot(2, &mut w, 2);
    let r2_e = w.admins[2].control(w.circle, &r2, 0, Some(q_e.id));
    let ids = |c: &Circle| {
        c.log()
            .replay()
            .into_iter()
            .filter(|e| e.header.kind == KIND_ROTATE)
            .map(|e| e.id)
            .collect::<Vec<_>>()
    };
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    deliver(&mut c, &[q_e, r1_e.clone(), r2_e.clone()]);
    assert_eq!(ids(&c), vec![r2_e.id, r1_e.id], "epoch 2 sorts first");
    assert_eq!(rotation_status(&c, &r1_e), Status::Valid);
    assert_eq!(rotation_status(&c, &r2_e), Status::Valid);
    assert_eq!(c.state().epoch, Epoch(2));
    assert_eq!(c.state().rotations[&Epoch(2)].len(), 1);
}

#[test]
fn a_rotation_that_really_skips_an_epoch_is_still_refused_when_the_ones_between_never_come() {
    let mut w = world(2, 2, 5);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let members = w.members();
    let skip = Control::Rotate {
        new_epoch: Epoch(2),
        sealed_keys: members
            .iter()
            .map(|(d, a)| (*d, sealed(a, &w.admins[1].entropy)))
            .collect(),
        check: None,
    };
    let e = w.admins[1].control(w.circle, &skip, 0, newest_control(&c));
    deliver(&mut c, std::slice::from_ref(&e));
    assert!(matches!(c.status(&e.id), Some(Status::Invalid(_))));
    assert_eq!(c.state().epoch, Epoch(0));
}

#[test]
fn only_an_admin_who_is_not_removed_and_not_the_recovery_member_heals() {
    let mut w = world(2, 2, 3);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let x = w.writers[0].id();
    let rm_only = w.remove(0, x, &c).remove(0);
    deliver(&mut c, std::slice::from_ref(&rm_only));
    assert!(c.state().is_healer(&w.admins[0].id()));
    assert!(c.state().is_healer(&w.admins[1].id()));
    assert!(!c.state().is_healer(&w.writers[1].id()), "a writer");
    assert!(
        !c.state().is_healer(&w.recovery.id()),
        "the recovery member"
    );
    assert!(!c.state().is_healer(&x), "removed");
    assert!(!c.state().is_healer(&DeviceId([9; 32])), "a stranger");
}

#[test]
fn a_rotation_to_epoch_zero_or_two_epochs_ahead_or_from_a_writer_is_invalid() {
    let mut w = world(2, 2, 4);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let head = newest_control(&c);
    let rot = |epoch: u32, w: &mut World, who: usize| {
        let c = Control::Rotate {
            new_epoch: Epoch(epoch),
            sealed_keys: vec![(
                w.admins[0].id(),
                sealed(&w.admins[0].agreement.clone(), &w.admins[0].entropy),
            )],
            check: None,
        };
        w.admins[who].control(w.circle, &c, 0, head)
    };
    let zero = rot(0, &mut w, 0);
    let two = rot(2, &mut w, 0);
    deliver(&mut c, &[zero.clone(), two.clone()]);
    assert!(matches!(c.status(&zero.id), Some(Status::Invalid(_))));
    assert!(matches!(c.status(&two.id), Some(Status::Invalid(_))));
    assert_eq!(c.state().epoch, Epoch(0));
    assert!(c.state().rotations.is_empty());

    // A writer cannot write control entries at all.
    let mut writer = Dev::new(77, 1_000);
    let add = Control::Add {
        device: writer.id(),
        agreement: writer.agreement.clone(),
        role: Role::Writer,
        label: "w".into(),
        allowed_kinds: vec![],
        sealed_keys: vec![],
        checks: Vec::new(),
    };
    let add_e = w.admins[0].control(w.circle, &add, 0, newest_control(&c));
    deliver(&mut c, std::slice::from_ref(&add_e));
    let c1 = Control::Rotate {
        new_epoch: Epoch(1),
        sealed_keys: vec![(
            writer.id(),
            sealed(&writer.agreement.clone(), &writer.entropy),
        )],
        check: None,
    };
    let bad = writer.control(w.circle, &c1, 0, newest_control(&c));
    deliver(&mut c, std::slice::from_ref(&bad));
    assert!(matches!(c.status(&bad.id), Some(Status::Invalid(_))));
    assert!(!c.state().holders.contains_key(&Epoch(1)), "no key given");
}

#[test]
fn at_most_eight_rotations_count_for_one_epoch() {
    let mut w = world(2, 1, 5);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    let head = newest_control(&c);
    let mut made = Vec::new();
    for _ in 0..MAX_ROTATIONS_PER_EPOCH + 2 {
        let rot = Control::Rotate {
            new_epoch: Epoch(1),
            sealed_keys: vec![(
                w.admins[0].id(),
                sealed(&w.admins[0].agreement.clone(), &w.admins[0].entropy),
            )],
            check: None,
        };
        made.push(w.admins[0].control(w.circle, &rot, 0, head));
    }
    deliver(&mut c, &made);
    let valid = made
        .iter()
        .filter(|e| c.status(&e.id) == Some(Status::Valid))
        .count();
    assert_eq!(valid, MAX_ROTATIONS_PER_EPOCH);
    assert_eq!(
        c.state().rotations[&Epoch(1)].len(),
        MAX_ROTATIONS_PER_EPOCH
    );
}

#[test]
fn an_admin_removed_by_another_cannot_make_its_rotation_count_above_its_pin() {
    // The owner removes the manager at pin 1. The manager, offline, removed a
    // writer after that and rotated. Its removal and rotation are above the pin:
    // invalid on every replica, so its key never joins the holders.
    let mut w = world(2, 2, 6);
    let mut owner = replica(w.circle);
    let mut manager = replica(w.circle);
    deliver(&mut owner, &w.shared);
    deliver(&mut manager, &w.shared);
    let (m, x) = (w.admins[1].id(), w.writers[0].id());
    let by_owner = w.remove(0, m, &owner);
    // The manager wrote nothing yet, so the pin is 0 and everything it writes is above it.
    let by_manager = w.remove(1, x, &manager);
    let mut c = replica(w.circle);
    deliver(&mut c, &w.shared);
    deliver(&mut c, &[by_owner.clone(), by_manager.clone()].concat());
    // Whichever of the two comes first in replay order, they cannot both stand:
    // the circle never ends up with both admins removing each other.
    let removed: Vec<bool> = [m, w.admins[0].id()]
        .iter()
        .map(|d| c.state().members[d].is_removed())
        .collect();
    assert!(!(removed[0] && removed[1]), "an admin must be left");
    // Every replica agrees, whatever the order.
    let mut d = replica(w.circle);
    deliver(&mut d, &w.shared);
    deliver(&mut d, &[by_manager, by_owner].concat());
    let hasher = Suite::default().hasher;
    assert_eq!(c.state_hash(&hasher), d.state_hash(&hasher));
}

/// A small deterministic shuffle. TEST ONLY.
fn shuffled<T: Clone>(items: &[T], rng: &TestEntropy) -> Vec<T> {
    let mut v = items.to_vec();
    for i in (1..v.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        v.swap(i, j);
    }
    v
}

#[test]
#[allow(clippy::needless_range_loop)] // `who` names an admin in `w` and its view in `views`
fn random_concurrent_admins_always_end_with_one_state_and_no_exposed_device() {
    let hasher = Suite::default().hasher;
    // So that a run that never splits anything cannot pass for a test.
    let (mut healed, mut siblings, mut split) = (0, 0, 0);
    for seed in 0..150u64 {
        let rng = TestEntropy::new(seed.wrapping_mul(0x2545_F491) + 7);
        let admins = 2 + (rng.next_u64() % 2) as usize; // 2 or 3 admins besides the recovery member
        let writers = 2 + (rng.next_u64() % 4) as usize;
        let mut w = world(admins, writers, seed);
        let mut views: Vec<Circle> = (0..admins).map(|_| replica(w.circle)).collect();
        for v in &mut views {
            deliver(v, &w.shared);
        }

        // Each admin, alone, does one to three things: remove a writer (or, now
        // and then, another admin), each with its rotation.
        let mut all: Vec<Entry> = w.shared.clone();
        let everyone: Vec<DeviceId> = w
            .members()
            .into_iter()
            .map(|(d, _)| d)
            .filter(|d| *d != w.recovery.id())
            .collect();
        for who in 0..admins {
            for _ in 0..1 + rng.next_u64() % 3 {
                let target = if rng.next_u64() % 6 == 0 {
                    everyone[(rng.next_u64() % everyone.len() as u64) as usize]
                } else {
                    w.writers[(rng.next_u64() % writers as u64) as usize].id()
                };
                let view = &views[who];
                if view
                    .state()
                    .members
                    .get(&target)
                    .is_none_or(|m| m.is_removed())
                {
                    continue;
                }
                let es = w.remove(who, target, view);
                deliver(&mut views[who], &es);
                all.extend(es);
            }
        }

        // They meet over a few rounds of partial, shuffled delivery.
        for _ in 0..3 {
            for v in &mut views {
                let part: Vec<Entry> = shuffled(&all, &rng)
                    .into_iter()
                    .take(1 + (rng.next_u64() % all.len() as u64) as usize)
                    .collect();
                deliver(v, &part);
            }
        }
        for v in &mut views {
            deliver(v, &shuffled(&all, &rng));
        }

        // Heal until nobody has anything to heal. Sometimes the admins heal at the
        // same time, before hearing of each other's healing.
        let together = rng.next_u64() % 2 == 0;
        let mut passes = 0;
        loop {
            passes += 1;
            assert!(passes <= 6, "seed {seed}: healing does not settle");
            let mut wrote = Vec::new();
            for who in 0..admins {
                if let Some(e) = w.heal(who, &views[who]) {
                    healed += 1;
                    assert!(
                        matches!(
                            {
                                deliver(&mut views[who], std::slice::from_ref(&e));
                                views[who].status(&e.id)
                            },
                            Some(Status::Valid)
                        ),
                        "seed {seed}: the healing rotation must count"
                    );
                    if together {
                        wrote.push(e);
                    } else {
                        for v in &mut views {
                            deliver(v, std::slice::from_ref(&e));
                        }
                        all.push(e);
                    }
                }
            }
            if together {
                all.extend(wrote.iter().cloned());
                for v in &mut views {
                    deliver(v, &wrote);
                }
            }
            if views
                .iter()
                .enumerate()
                .all(|(who, v)| w.would_heal_nothing(who, v))
            {
                break;
            }
        }

        siblings += views[0]
            .state()
            .rotations
            .values()
            .filter(|r| r.len() > 1)
            .count();
        split += usize::from(views[0].state().rotations.values().any(|r| r.len() > 1));
        // One state, and nobody removed holds a key of the epoch that counts.
        let first = views[0].state_hash(&hasher);
        for v in &views {
            assert_eq!(v.state_hash(&hasher), first, "seed {seed}: replicas differ");
            assert_eq!(v.state().epoch, views[0].state().epoch);
            assert!(v.state().exposed().is_empty(), "seed {seed}: exposed");
            assert!(v.state().unreached().is_empty(), "seed {seed}: unreached");
            let holders = v
                .state()
                .holders
                .get(&v.state().epoch)
                .cloned()
                .unwrap_or_default();
            for (d, m) in &v.state().members {
                if m.is_removed() {
                    assert!(
                        !holders.contains(d),
                        "seed {seed}: a removed device holds the key"
                    );
                }
            }
            // The members who are left all hold a key, the recovery member included.
            assert!(holders.contains(&w.recovery.id()) || v.state().epoch == Epoch(0));
            assert!(v.state().active_admins() >= 1, "seed {seed}: no admin left");
        }
    }
    assert!(healed > 30, "only {healed} healing rotations in 150 runs");
    assert!(
        split > 60,
        "only {split} runs had two rotations for one epoch"
    );
    assert!(siblings >= split);
}

impl World {
    fn would_heal_nothing(&self, who: usize, view: &Circle) -> bool {
        let st = view.state();
        !st.needs_rotation() || !st.is_healer(&self.admins[who].id())
    }
}
