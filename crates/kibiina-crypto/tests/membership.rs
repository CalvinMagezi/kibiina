//! M2: circle membership. Scenarios S14 to S23 at the rule level, and the ways a
//! removed or demoted device might cheat. Keys here are throwaway test values.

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

/// A well-formed suite 1 key made of one repeated byte. Not a real key.
fn key(b: u8) -> Vec<u8> {
    [&[1u8][..], &[b; 32]].concat()
}

fn epoch_key(e: u32) -> [u8; 32] {
    [0x10 + e as u8; 32]
}

/// A device with a signing key and an agreement key.
struct Dev {
    signer: Ed25519Signer,
    secret: [u8; 32],
    agreement: Vec<u8>,
    seq: u64,
    prev: Option<EntryId>,
    wall: u64,
    entropy: TestEntropy,
}

impl Dev {
    fn new(n: u8) -> Self {
        let secret = [n ^ 0x80; 32];
        Self {
            signer: Ed25519Signer::from_seed([n; 32]),
            secret,
            agreement: Suite::default().boxes.agreement_public(&secret),
            seq: 0,
            prev: None,
            wall: 1_000,
            entropy: TestEntropy::new(u64::from(n) * 104_729),
        }
    }

    fn id(&self) -> DeviceId {
        self.signer.device_id()
    }

    /// Write any entry. `circle` is zero for the genesis only.
    fn entry(
        &mut self,
        circle: CircleId,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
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
            class,
            hlc: Hlc {
                wall_ms: self.wall,
                counter: 0,
            },
            control_head: head,
            kind: kind.to_string(),
            schema: 1,
        };
        let e = seal_entry(
            &suite.hasher,
            &self.signer,
            &suite.aead,
            &self.entropy,
            &epoch_key(epoch),
            header,
            payload,
        )
        .unwrap();
        self.prev = Some(e.id);
        e
    }

    fn control(
        &mut self,
        circle: CircleId,
        c: &Control,
        epoch: u32,
        head: Option<EntryId>,
    ) -> Entry {
        self.entry(
            circle,
            EntryClass::Control,
            c.kind(),
            &c.encode(),
            epoch,
            head,
        )
    }

    fn data(&mut self, circle: CircleId, kind: &str, epoch: u32, head: Option<EntryId>) -> Entry {
        self.entry(circle, EntryClass::Data, kind, b"record", epoch, head)
    }
}

fn seal_to(dev: &Dev, epoch: u32, e: &dyn Entropy) -> Vec<u8> {
    Suite::default()
        .boxes
        .seal_to(&dev.agreement, &epoch_key(epoch), e)
        .unwrap()
}

/// A circle with an owner (admin), a recovery member, and the genesis entry.
struct Fixture {
    circle: CircleId,
    owner: Dev,
    recovery: Dev,
    genesis: Entry,
    /// The newest control entry the owner has written or seen.
    head: EntryId,
}

fn fixture() -> Fixture {
    let suite = Suite::default();
    let mut owner = Dev::new(1);
    let recovery = Dev::new(2);
    let create = Control::Create {
        tag: "farm".into(),
        creator_agreement: owner.agreement.clone(),
        recovery: recovery.id(),
        recovery_agreement: recovery.agreement.clone(),
        sealed_keys: vec![
            (owner.id(), seal_to(&owner, 0, &owner.entropy)),
            (recovery.id(), seal_to(&recovery, 0, &owner.entropy)),
        ],
    };
    let genesis = owner.control(CircleId([0; 32]), &create, 0, None);
    let circle = circle_id_of(&suite.hasher, &genesis.id);
    let head = genesis.id;
    Fixture {
        circle,
        owner,
        recovery,
        genesis,
        head,
    }
}

impl Fixture {
    fn replica(&self) -> Circle {
        let mut c = Circle::new(self.circle);
        c.add_epoch_key(&Suite::default().aead, Epoch(0), epoch_key(0));
        c
    }

    /// The owner adds a device.
    fn add(&mut self, who: &Dev, role: Role, kinds: &[&str]) -> Entry {
        let c = Control::Add {
            device: who.id(),
            agreement: who.agreement.clone(),
            role,
            label: "device".into(),
            allowed_kinds: kinds.iter().map(|k| k.to_string()).collect(),
            sealed_keys: vec![(Epoch(0), seal_to(who, 0, &self.owner.entropy))],
            checks: Vec::new(),
        };
        let e = self.owner.control(self.circle, &c, 0, Some(self.head));
        self.head = e.id;
        e
    }

    fn ctl(&mut self, c: Control) -> Entry {
        let e = self.owner.control(self.circle, &c, 0, Some(self.head));
        self.head = e.id;
        e
    }
}

fn ingest(c: &mut Circle, e: &Entry) -> Result<Ingested, Error> {
    c.ingest(&Suite::default().crypto(), NOW, e.clone())
}

/// The entry is stored (we keep evidence) and never counts.
fn assert_never_counts(c: &mut Circle, e: &Entry) {
    ingest(c, e).unwrap();
    assert!(
        matches!(c.status(&e.id), Some(Status::Invalid(_))),
        "status {:?}",
        c.status(&e.id)
    );
    assert!(c.valid_replay().iter().all(|v| v.id != e.id));
}

fn feed(c: &mut Circle, es: &[&Entry]) {
    for e in es {
        ingest(c, e).unwrap();
    }
}

#[test]
fn control_payloads_round_trip_and_reject_the_wrong_shape() {
    let owner = Dev::new(1);
    let all = [
        Control::Create {
            tag: "farm".into(),
            creator_agreement: key(1),
            recovery: DeviceId([2; 32]),
            recovery_agreement: key(3),
            sealed_keys: vec![(DeviceId([4; 32]), vec![9; 80])],
        },
        Control::Add {
            device: owner.id(),
            agreement: key(5),
            role: Role::Contributor,
            label: "phone".into(),
            allowed_kinds: vec!["farm.note".into()],
            sealed_keys: vec![(Epoch(1), vec![7; 80])],
            checks: Vec::new(),
        },
        Control::Remove {
            device: owner.id(),
            pin: 7,
            new_epoch: Epoch(1),
        },
        Control::Pin {
            device: owner.id(),
            pin: 9,
            reason: "checked".into(),
        },
        Control::RoleChange {
            device: owner.id(),
            role: Role::Reader,
            allowed_kinds: vec![],
            pin: 3,
        },
        Control::Rotate {
            new_epoch: Epoch(2),
            sealed_keys: vec![(owner.id(), vec![1; 80])],
            check: None,
        },
        Control::StoreConfig {
            sealed: vec![1, 2, 3],
        },
    ];
    for c in &all {
        assert_eq!(&Control::decode(c.kind(), &c.encode()).unwrap(), c);
        // The wrong kind for these bytes never parses.
        assert!(Control::decode("nope", &c.encode()).is_err());
    }
    assert!(Control::decode(KIND_REMOVE, &all[1].encode()).is_err());
}

#[test]
fn the_genesis_creates_the_circle_with_an_owner_and_a_recovery_member() {
    let f = fixture();
    let mut c = f.replica();
    assert_eq!(ingest(&mut c, &f.genesis), Ok(Ingested::Stored));
    let st = c.state();
    assert_eq!(st.tag.as_deref(), Some("farm"));
    assert_eq!(st.members.len(), 2);
    assert!(st.members[&f.recovery.id()].recovery);
    assert_eq!(st.active_admins(), 1);
    assert_eq!(c.status(&f.genesis.id), Some(Status::Valid));
    // A genesis offered to a different circle id is refused.
    let mut other = Circle::new(CircleId([0x99; 32]));
    assert_eq!(ingest(&mut other, &f.genesis), Err(Error::WrongCircle));
}

#[test]
fn s15_an_added_member_writes_and_can_read_every_epoch_it_was_given() {
    let mut f = fixture();
    let mut manager = Dev::new(3);
    let add = f.add(&manager, Role::Writer, &[]);
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    let sale = manager.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    assert_eq!(ingest(&mut c, &sale), Ok(Ingested::Stored));
    assert_eq!(c.status(&sale.id), Some(Status::Valid));
    // The sealed key in the add opens for the new member and nobody else.
    let Control::Add { sealed_keys, .. } =
        Control::decode(KIND_ADD, c.log().payload(&add.id).unwrap()).unwrap()
    else {
        panic!()
    };
    let boxes = Suite::default().boxes;
    assert_eq!(
        boxes
            .open_sealed(&manager.secret, &sealed_keys[0].1)
            .unwrap(),
        epoch_key(0)
    );
    assert!(
        boxes
            .open_sealed(&f.owner.secret, &sealed_keys[0].1)
            .is_none()
    );
}

#[test]
fn s14_an_entry_ahead_of_its_context_is_held_and_then_applied() {
    let mut f = fixture();
    let mut manager = Dev::new(3);
    let add = f.add(&manager, Role::Writer, &[]);
    let sale = manager.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let mut c = f.replica();
    ingest(&mut c, &f.genesis).unwrap();
    // The sale arrives before the add that makes its author a member.
    assert_eq!(ingest(&mut c, &sale), Ok(Ingested::Stored));
    assert!(matches!(c.status(&sale.id), Some(Status::Pending(_))));
    assert!(c.valid_replay().iter().all(|e| e.id != sale.id));
    ingest(&mut c, &add).unwrap();
    assert_eq!(c.status(&sale.id), Some(Status::Valid));

    // And an entry sealed under an epoch key we do not hold yet is kept pending.
    let late = manager.data(f.circle, "farm.milk_sale", 1, Some(add.id));
    assert_eq!(ingest(&mut c, &late), Ok(Ingested::Pending));
    assert!(c.log().payload(&late.id).is_none());
    c.add_epoch_key(&Suite::default().aead, Epoch(1), epoch_key(1));
    assert!(c.log().payload(&late.id).is_some());
}

/// A circle with owner, a writer who will be removed, and another writer.
struct Farm {
    f: Fixture,
    lost: Dev,
    other: Dev,
    add_lost: Entry,
    add_other: Entry,
}

fn farm() -> Farm {
    let mut f = fixture();
    let lost = Dev::new(3);
    let other = Dev::new(4);
    let add_lost = f.add(&lost, Role::Writer, &[]);
    let add_other = f.add(&other, Role::Writer, &[]);
    Farm {
        f,
        lost,
        other,
        add_lost,
        add_other,
    }
}

fn remove(f: &mut Fixture, who: &Dev, pin: u64) -> (Entry, Entry) {
    let rm = f.ctl(Control::Remove {
        device: who.id(),
        pin,
        new_epoch: Epoch(1),
    });
    let rotate = Control::Rotate {
        new_epoch: Epoch(1),
        sealed_keys: vec![(f.owner.id(), seal_to(&f.owner, 1, &f.owner.entropy))],
        check: None,
    };
    let rot = f.ctl(rotate);
    (rm, rot)
}

#[test]
fn s16_a_removed_device_is_not_given_the_new_epoch_key() {
    let mut fm = farm();
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 0);
    let mut c = fm.f.replica();
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &rm, &rot],
    );
    assert_eq!(c.state().epoch, Epoch(1));
    let Control::Rotate { sealed_keys, .. } =
        Control::decode(KIND_ROTATE, c.log().payload(&rot.id).unwrap()).unwrap()
    else {
        panic!()
    };
    assert!(sealed_keys.iter().all(|(d, _)| *d != fm.lost.id()));
    let boxes = Suite::default().boxes;
    // Even holding every box, the lost device opens none of them.
    assert!(
        sealed_keys
            .iter()
            .all(|(_, s)| boxes.open_sealed(&fm.lost.secret, s).is_none())
    );
}

#[test]
fn s17_entries_beyond_the_pin_never_count_whenever_the_removal_arrives() {
    let mut fm = farm();
    let seen = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id)); // seq 1
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 1);
    let after1 = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id)); // seq 2
    let after2 = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id)); // seq 3

    // Replica 1 hears the late writes before the removal: they count at first,
    // then stop counting when the removal arrives.
    let mut c1 = fm.f.replica();
    feed(
        &mut c1,
        &[
            &fm.f.genesis,
            &fm.add_lost,
            &fm.add_other,
            &seen,
            &after1,
            &after2,
        ],
    );
    assert_eq!(c1.status(&after1.id), Some(Status::Valid));
    feed(&mut c1, &[&rm, &rot]);
    assert_eq!(c1.status(&seen.id), Some(Status::Valid));
    assert!(matches!(c1.status(&after1.id), Some(Status::Invalid(_))));
    assert!(matches!(c1.status(&after2.id), Some(Status::Invalid(_))));

    // Replica 2 knows the removal first: same verdict, same history.
    let mut c2 = fm.f.replica();
    feed(
        &mut c2,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &seen, &rm, &rot],
    );
    assert_never_counts(&mut c2, &after1);
    assert_never_counts(&mut c2, &after2);

    // Both end with the same history.
    let h = Suite::default().hasher;
    assert_eq!(c1.state_hash(&h), c2.state_hash(&h));
}

#[test]
fn s18_backdating_the_control_head_does_not_help() {
    let mut fm = farm();
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 0);
    // After removal the lost device claims the head from before it was removed,
    // and even a head from before it was ever added.
    let a = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id));
    let b = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.f.genesis.id));
    let c_ = fm.lost.data(fm.f.circle, "farm.milk_sale", 0, None);
    let mut c = fm.f.replica();
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &rm, &rot],
    );
    for e in [&a, &b, &c_] {
        assert_never_counts(&mut c, e);
    }
}

#[test]
fn raising_the_pin_after_review_brings_offline_entries_back() {
    let mut fm = farm();
    let a = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id)); // 1
    let b = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id)); // 2, offline
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 1);
    let mut c = fm.f.replica();
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &a, &rm, &rot],
    );
    assert_never_counts(&mut c, &b);
    // The admin reviews the offline entry and raises the pin.
    let pin = fm.f.ctl(Control::Pin {
        device: fm.lost.id(),
        pin: 2,
        reason: "checked by the owner".into(),
    });
    feed(&mut c, &[&pin]);
    assert_eq!(c.status(&b.id), Some(Status::Valid));
    // A pin never goes down.
    let down = fm.f.ctl(Control::Pin {
        device: fm.lost.id(),
        pin: 1,
        reason: "oops".into(),
    });
    feed(&mut c, &[&down]);
    assert!(matches!(c.status(&down.id), Some(Status::Invalid(_))));
    assert_eq!(c.status(&b.id), Some(Status::Valid));
}

#[test]
fn s19_admins_removing_each_other_at_once_leave_one_admin_everywhere() {
    let mut f = fixture();
    let mut b = Dev::new(3);
    let add_b = f.add(&b, Role::Admin, &[]);
    // Both act on the same view: the add of B is the newest control entry.
    // Neither has seen the other's removal. The pins say what each had seen.
    let a_removes_b = f.owner.control(
        f.circle,
        &Control::Remove {
            device: b.id(),
            pin: 1,
            new_epoch: Epoch(1),
        },
        0,
        Some(add_b.id),
    );
    let b_removes_a = b.control(
        f.circle,
        &Control::Remove {
            device: f.owner.id(),
            pin: 3,
            new_epoch: Epoch(1),
        },
        0,
        Some(add_b.id),
    );
    let h = Suite::default().hasher;
    let mut hashes = Vec::new();
    for order in [[&a_removes_b, &b_removes_a], [&b_removes_a, &a_removes_b]] {
        let mut c = f.replica();
        feed(&mut c, &[&f.genesis, &add_b, order[0], order[1]]);
        assert_eq!(c.state().active_admins(), 1, "an admin remains");
        hashes.push((
            c.state_hash(&h),
            c.state().members[&b.id()].is_removed(),
            c.state().members[&f.owner.id()].is_removed(),
        ));
    }
    assert_eq!(hashes[0], hashes[1], "both orders agree");
}

#[test]
fn s20_the_last_admin_the_recovery_member_and_a_fourth_admin_are_refused() {
    let mut f = fixture();
    let mut c = f.replica();
    ingest(&mut c, &f.genesis).unwrap();
    let rm_self = f.ctl(Control::Remove {
        device: f.owner.id(),
        pin: 1,
        new_epoch: Epoch(1),
    });
    ingest(&mut c, &rm_self).unwrap();
    assert!(matches!(
        c.status(&rm_self.id),
        Some(Status::Invalid("would leave no admin"))
    ));
    let rm_rec = f.ctl(Control::Remove {
        device: f.recovery.id(),
        pin: 0,
        new_epoch: Epoch(1),
    });
    ingest(&mut c, &rm_rec).unwrap();
    assert!(matches!(c.status(&rm_rec.id), Some(Status::Invalid(_))));
    let demote = f.ctl(Control::RoleChange {
        device: f.owner.id(),
        role: Role::Writer,
        allowed_kinds: vec![],
        pin: 5,
    });
    ingest(&mut c, &demote).unwrap();
    assert!(matches!(
        c.status(&demote.id),
        Some(Status::Invalid("would leave no admin"))
    ));

    // Three admins besides the recovery member are allowed, the owner among
    // them. A fourth is not.
    let devs: Vec<Dev> = (10..12).map(Dev::new).collect();
    for d in &devs {
        let add = f.add(d, Role::Admin, &[]);
        ingest(&mut c, &add).unwrap();
    }
    assert_eq!(c.state().active_admins(), 3); // the owner and two more
    let fourth = Dev::new(20);
    let add4 = f.add(&fourth, Role::Admin, &[]);
    ingest(&mut c, &add4).unwrap();
    assert!(matches!(c.status(&add4.id), Some(Status::Invalid(_))));
    assert!(!c.state().members.contains_key(&fourth.id()));
}

#[test]
fn s21_a_contributor_counts_only_for_the_kinds_it_was_given() {
    let mut f = fixture();
    let mut relative = Dev::new(5);
    let add = f.add(&relative, Role::Contributor, &["farm.old_record"]);
    let ok = relative.data(f.circle, "farm.old_record", 0, Some(add.id));
    let no = relative.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    // The same verdict on every replica: the other kind is never counted.
    assert_eq!(ingest(&mut c, &ok), Ok(Ingested::Stored));
    assert_never_counts(&mut c, &no);
    assert_eq!(c.status(&ok.id), Some(Status::Valid));
}

#[test]
fn s22_a_reader_cannot_write() {
    let mut f = fixture();
    let mut reader = Dev::new(6);
    let add = f.add(&reader, Role::Reader, &[]);
    let data = reader.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let ctl = reader.control(
        f.circle,
        &Control::StoreConfig { sealed: vec![1] },
        0,
        Some(add.id),
    );
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    assert_never_counts(&mut c, &data);
    assert_never_counts(&mut c, &ctl);
}

#[test]
fn s23_a_role_change_applies_from_its_pin_and_offline_entries_follow_it() {
    let mut f = fixture();
    let mut m = Dev::new(7);
    let add = f.add(&m, Role::Writer, &[]);
    let s1 = m.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let s2 = m.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    // The admin saw seq 1, and demotes the device to reader from there.
    let demote = f.ctl(Control::RoleChange {
        device: m.id(),
        role: Role::Reader,
        allowed_kinds: vec![],
        pin: 1,
    });
    // The device, offline, goes on writing under the old role.
    let s3 = m.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add, &s1, &s2, &demote]);
    assert_eq!(c.status(&s1.id), Some(Status::Valid));
    assert!(matches!(c.status(&s2.id), Some(Status::Invalid(_))));
    assert_never_counts(&mut c, &s3);
    // After checking seq 2 the admin keeps it by raising the pin.
    let pin = f.ctl(Control::Pin {
        device: m.id(),
        pin: 2,
        reason: "checked".into(),
    });
    feed(&mut c, &[&pin]);
    assert_eq!(c.status(&s2.id), Some(Status::Valid));
    assert!(matches!(c.status(&s3.id), Some(Status::Invalid(_))));
}

#[test]
fn cheat_a_removed_device_cannot_be_added_back_by_replaying_an_old_add() {
    let mut fm = farm();
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 0);
    let mut c = fm.f.replica();
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &rm, &rot],
    );
    // The same bytes again change nothing.
    assert_eq!(ingest(&mut c, &fm.add_lost), Ok(Ingested::Duplicate));
    // A fresh add of the same device is judged invalid: it is already a member
    // (removed), and removal is permanent. A new device key is the way back.
    let again = fm.f.add(&fm.lost, Role::Writer, &[]);
    ingest(&mut c, &again).unwrap();
    assert!(matches!(
        c.status(&again.id),
        Some(Status::Invalid("already a member"))
    ));
    let late = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(again.id));
    assert_never_counts(&mut c, &late);
}

#[test]
fn cheat_forking_its_own_log_is_caught_even_by_a_member_in_good_standing() {
    let mut fm = farm();
    let a = fm
        .other
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_other.id));
    // The same key on a second device writes a different seq 1.
    let mut twin = Dev::new(4);
    let b = twin.data(fm.f.circle, "farm.expense", 0, Some(fm.add_other.id));
    let mut c = fm.f.replica();
    feed(&mut c, &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &a]);
    assert!(matches!(ingest(&mut c, &b), Err(Error::Fork { .. })));
    assert!(c.log().is_quarantined(&fm.other.id()));
}

#[test]
fn only_an_admin_who_is_still_an_admin_changes_the_circle() {
    let mut fm = farm();
    // A writer tries to add itself as admin, and to remove the owner.
    let rogue_add = fm.lost.control(
        fm.f.circle,
        &Control::RoleChange {
            device: fm.lost.id(),
            role: Role::Admin,
            allowed_kinds: vec![],
            pin: 0,
        },
        0,
        Some(fm.add_lost.id),
    );
    let mut c = fm.f.replica();
    feed(&mut c, &[&fm.f.genesis, &fm.add_lost, &fm.add_other]);
    assert_never_counts(&mut c, &rogue_add);
    assert_eq!(c.state().active_admins(), 1);
    assert!(c.state().members[&fm.lost.id()].current_role() == Role::Writer);
}

/// Every delivery order of the whole story ends in the same verdicts and hash.
#[test]
fn any_delivery_order_gives_the_same_circle() {
    let mut fm = farm();
    let seen = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id));
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 1);
    let late = fm
        .lost
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id));
    let ok = fm
        .other
        .data(fm.f.circle, "farm.milk_sale", 1, Some(rot.id));
    let all: Vec<Entry> = vec![
        fm.f.genesis.clone(),
        fm.add_lost.clone(),
        fm.add_other.clone(),
        seen,
        rm,
        rot,
        late,
        ok,
    ];
    let suite = Suite::default();

    let mut reference = fm.f.replica();
    reference.add_epoch_key(&suite.aead, Epoch(1), epoch_key(1));
    for e in &all {
        ingest(&mut reference, e).unwrap();
    }
    let want = reference.state_hash(&suite.hasher);

    for seed in 1..=100u64 {
        let rng = TestEntropy::new(seed);
        let mut feed = all.clone();
        for i in (1..feed.len()).rev() {
            feed.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        let mut c = fm.f.replica();
        c.add_epoch_key(&suite.aead, Epoch(1), epoch_key(1));
        // Hold what arrives ahead of its chain, retry until nothing moves.
        let mut waiting = feed;
        loop {
            let before = waiting.len();
            waiting.retain(|e| matches!(ingest(&mut c, e), Err(Error::NonContiguous { .. })));
            if waiting.is_empty() || waiting.len() == before {
                break;
            }
        }
        assert!(waiting.is_empty(), "seed {seed}");
        assert_eq!(c.state_hash(&suite.hasher), want, "seed {seed}");
    }
}

#[test]
fn an_admin_whose_clock_runs_behind_is_still_judged_after_its_own_add() {
    let mut f = fixture();
    let mut b = Dev::new(8);
    let add = f.add(&b, Role::Admin, &[]);
    // B's own clock is far behind: its entry sorts before the add that made it
    // an admin. It must still count, because it names the add as its head.
    b.wall = 1;
    let note = b.control(
        f.circle,
        &Control::StoreConfig { sealed: vec![7] },
        0,
        Some(add.id),
    );
    assert!(note.header.hlc < add.header.hlc);
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &note, &add]);
    assert_eq!(c.status(&note.id), Some(Status::Valid));
}

#[test]
fn a_control_head_that_is_not_a_control_entry_is_invalid() {
    let mut fm = farm();
    let data = fm
        .other
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_other.id));
    let bad = fm.f.owner.control(
        fm.f.circle,
        &Control::StoreConfig { sealed: vec![1] },
        0,
        Some(data.id),
    );
    let mut c = fm.f.replica();
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &data, &bad],
    );
    assert!(matches!(
        c.status(&bad.id),
        Some(Status::Invalid("control head is not a control entry"))
    ));
}

/// G-170: the verdict on a control entry must not depend on whether the data
/// entry it names as its head came first or second.
#[test]
fn g170_a_data_head_that_arrives_late_still_settles_the_verdict() {
    let mut fm = farm();
    let data = fm
        .other
        .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_other.id));
    let bad = fm.f.owner.control(
        fm.f.circle,
        &Control::StoreConfig { sealed: vec![1] },
        0,
        Some(data.id),
    );
    let before = [&fm.f.genesis, &fm.add_lost, &fm.add_other];
    let mut first = fm.f.replica();
    feed(&mut first, &before);
    feed(&mut first, &[&data, &bad]);
    let mut second = fm.f.replica();
    feed(&mut second, &before);
    feed(&mut second, &[&bad]);
    assert!(matches!(
        second.status(&bad.id),
        Some(Status::Pending("control head has not arrived"))
    ));
    feed(&mut second, &[&data]);
    for c in [&first, &second] {
        assert!(matches!(
            c.status(&bad.id),
            Some(Status::Invalid("control head is not a control entry"))
        ));
    }
    assert_eq!(first.state().status, second.state().status);
    let h = Suite::default().hasher;
    assert_eq!(first.state_hash(&h), second.state_hash(&h));
}

/// G-173: any holder of an epoch key can sign control entries with new keys,
/// and each one used to rebuild the whole membership state. A batch rebuilds once.
#[test]
fn g173_a_batch_of_control_entries_rebuilds_the_state_once() {
    let fm = farm();
    let flood: Vec<Entry> = (0..60u8)
        .map(|i| {
            let mut stranger = Dev::new(100 + i);
            stranger.control(
                fm.f.circle,
                &Control::Pin {
                    device: stranger.id(),
                    pin: 0,
                    reason: "spam".into(),
                },
                0,
                None,
            )
        })
        .collect();
    let all: Vec<&Entry> = std::iter::once(&fm.f.genesis).chain(flood.iter()).collect();

    let mut one_by_one = fm.f.replica();
    feed(&mut one_by_one, &all);
    let mut batched = fm.f.replica();
    let suite = Suite::default();
    batched.batch(|c| {
        for e in &all {
            c.ingest(&suite.crypto(), NOW, (*e).clone()).unwrap();
        }
    });

    assert!(one_by_one.rebuilds() >= 61, "{}", one_by_one.rebuilds());
    assert_eq!(batched.rebuilds(), 1);
    assert_eq!(one_by_one.state(), batched.state());
    assert_eq!(
        one_by_one.state_hash(&suite.hasher),
        batched.state_hash(&suite.hasher)
    );
    // Nothing a stranger wrote counts.
    for e in &flood {
        assert!(!matches!(batched.status(&e.id), Some(Status::Valid)));
    }
}

/// G-222: `Log::get` is called once per entry by list views, so it answers from
/// an index and not by walking every chain. The index must agree with the chains.
#[test]
fn g222_get_finds_every_held_entry_and_nothing_else() {
    let mut fm = farm();
    let head = fm.f.head;
    let circle = fm.f.circle;
    let mut written: Vec<Entry> = vec![
        fm.f.genesis.clone(),
        fm.add_lost.clone(),
        fm.add_other.clone(),
    ];
    for _ in 0..5 {
        written.push(fm.lost.data(circle, "t.k", 0, Some(head)));
        written.push(fm.other.data(circle, "t.k", 0, Some(head)));
    }
    let stranger = Dev::new(90).data(circle, "t.k", 0, Some(head));
    let mut c = fm.f.replica();
    for e in &written {
        ingest(&mut c, e).unwrap();
    }
    for e in &written {
        let got = c.log().get(&e.id).expect("a held entry is found");
        assert_eq!(got, e);
        assert_eq!(
            c.log().chain(&e.header.author)[(e.header.seq - 1) as usize],
            *e
        );
    }
    assert!(c.log().get(&stranger.id).is_none());
    // A device that is not a member is held as evidence and found too.
    ingest(&mut c, &stranger).unwrap();
    assert_eq!(c.log().get(&stranger.id), Some(&stranger));
    // The same entry again changes nothing.
    assert_eq!(ingest(&mut c, &stranger).unwrap(), Ingested::Duplicate);
    assert_eq!(c.log().len(), written.len() + 1);
}

#[test]
fn g034_the_recovery_member_can_be_replaced_by_an_admin_and_the_old_one_is_closed_at_its_pin() {
    let mut f = fixture();
    let mut old = Dev::new(2); // the fixture's recovery member (same seed)
    assert_eq!(old.id(), f.recovery.id());
    let newer = Dev::new(40);
    let c = Control::RecoveryReplace {
        device: newer.id(),
        agreement: newer.agreement.clone(),
        pin: 0,
    };
    let replace = f.ctl(c);
    // What the old words sign after the pin never counts, even with a flattering head.
    let late = old.control(
        f.circle,
        &Control::StoreConfig { sealed: vec![1] },
        0,
        Some(f.head),
    );
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &replace]);
    assert_eq!(c.status(&replace.id), Some(Status::Valid));
    let st = c.state();
    assert!(st.members[&newer.id()].recovery && !st.members[&newer.id()].is_removed());
    assert!(st.members[&old.id()].is_removed());
    assert_eq!(
        st.active_admins(),
        1,
        "the owner is still the only admin that counts"
    );
    assert_never_counts(&mut c, &late);
    // A second replacement closes the first replacement in turn.
    let third = Dev::new(41);
    let again = f.ctl(Control::RecoveryReplace {
        device: third.id(),
        agreement: third.agreement.clone(),
        pin: 0,
    });
    feed(&mut c, &[&again]);
    assert_eq!(c.status(&again.id), Some(Status::Valid));
    assert!(c.state().members[&newer.id()].is_removed());
    assert!(c.state().members[&third.id()].recovery);
}

#[test]
fn g034_a_writer_cannot_replace_the_recovery_member_and_nobody_can_reuse_a_member() {
    let mut fm = farm();
    let newer = Dev::new(42);
    let rogue = fm.lost.control(
        fm.f.circle,
        &Control::RecoveryReplace {
            device: newer.id(),
            agreement: newer.agreement.clone(),
            pin: 0,
        },
        0,
        Some(fm.add_lost.id),
    );
    let mut c = fm.f.replica();
    feed(&mut c, &[&fm.f.genesis, &fm.add_lost, &fm.add_other]);
    assert_never_counts(&mut c, &rogue);
    assert!(!c.state().members.contains_key(&newer.id()));
    // Naming a device that is already a member as the new recovery member is invalid.
    let reuse = fm.f.ctl(Control::RecoveryReplace {
        device: fm.other.id(),
        agreement: fm.other.agreement,
        pin: 0,
    });
    feed(&mut c, &[&reuse]);
    assert!(matches!(
        c.status(&reuse.id),
        Some(Status::Invalid("already a member"))
    ));
}

// ---- G-022 and G-031 (ADR-0022): what a replica keeps of what does not count ----

use kibiina_core::circle::Quota;

fn small_quota(c: &mut Circle) {
    c.set_quota(Quota {
        uncounted_entries: 5,
        uncounted_bytes: 1 << 20,
        unknown_entries: 3,
        unknown_bytes: 1 << 20,
    });
}

#[test]
fn a_reader_may_send_a_heartbeat_and_nothing_else() {
    let mut f = fixture();
    let mut reader = Dev::new(6);
    let add = f.add(&reader, Role::Reader, &[]);
    let beat = reader.data(f.circle, KIND_HEARTBEAT_FOR_TESTS, 0, Some(add.id));
    let data = reader.data(f.circle, "farm.milk_sale", 0, Some(add.id));
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    assert_eq!(ingest(&mut c, &beat), Ok(Ingested::Stored));
    assert_eq!(
        c.status(&beat.id),
        Some(Status::Valid),
        "a read-only copy can be seen"
    );
    assert_never_counts(&mut c, &data);
}

const KIND_HEARTBEAT_FOR_TESTS: &str = kibiina_core::role::KIND_HEARTBEAT;

#[test]
fn a_contributor_with_no_allowed_kinds_may_still_send_a_heartbeat() {
    let mut f = fixture();
    let mut helper = Dev::new(5);
    let add = f.add(&helper, Role::Contributor, &[]);
    let beat = helper.data(f.circle, KIND_HEARTBEAT_FOR_TESTS, 0, Some(add.id));
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    assert_eq!(ingest(&mut c, &beat), Ok(Ingested::Stored));
    assert_eq!(c.status(&beat.id), Some(Status::Valid));
}

#[test]
fn a_member_who_may_not_write_fills_only_a_small_allowance_and_then_is_turned_away() {
    let mut f = fixture();
    let mut reader = Dev::new(6);
    let add = f.add(&reader, Role::Reader, &[]);
    let junk: Vec<Entry> = (0..9)
        .map(|_| reader.data(f.circle, "farm.milk_sale", 0, Some(add.id)))
        .collect();
    let mut c = f.replica();
    small_quota(&mut c);
    feed(&mut c, &[&f.genesis, &add]);
    let results: Vec<_> = junk.iter().map(|e| ingest(&mut c, e)).collect();
    assert!(results[..5].iter().all(|r| r == &Ok(Ingested::Stored)));
    // Turned away for good, not held as "waiting for an earlier one".
    for r in &results[5..] {
        assert!(matches!(r, Err(Error::OverQuota { .. })), "{r:?}");
    }
    let use_ = c.storage_report()[&reader.id()];
    assert_eq!(
        (use_.entries, use_.uncounted_entries, use_.refused),
        (5, 5, 4)
    );
    // Nothing it wrote counts, and the owner is unaffected.
    assert!(
        c.valid_replay()
            .iter()
            .all(|e| e.header.author != reader.id())
    );
}

#[test]
fn a_removed_member_cannot_fill_a_replica_after_the_removal() {
    let mut fm = farm();
    let (rm, rot) = remove(&mut fm.f, &fm.lost, 0);
    let junk: Vec<Entry> = (0..8)
        .map(|_| {
            fm.lost
                .data(fm.f.circle, "farm.milk_sale", 0, Some(fm.add_lost.id))
        })
        .collect();
    let mut c = fm.f.replica();
    small_quota(&mut c);
    feed(
        &mut c,
        &[&fm.f.genesis, &fm.add_lost, &fm.add_other, &rm, &rot],
    );
    let kept = junk.iter().filter(|e| ingest(&mut c, e).is_ok()).count();
    assert_eq!(kept, 5);
    assert_eq!(c.storage_report()[&fm.lost.id()].refused, 3);
}

#[test]
fn a_member_who_may_write_is_never_limited() {
    let mut f = fixture();
    let mut writer = Dev::new(5);
    let add = f.add(&writer, Role::Writer, &[]);
    let mut c = f.replica();
    small_quota(&mut c);
    feed(&mut c, &[&f.genesis, &add]);
    for _ in 0..40 {
        let e = writer.data(f.circle, "farm.milk_sale", 0, Some(add.id));
        assert_eq!(ingest(&mut c, &e), Ok(Ingested::Stored));
    }
    assert_eq!(c.storage_report()[&writer.id()].uncounted_entries, 0);
}

#[test]
fn unknown_authors_share_one_allowance_and_it_frees_up_when_they_are_added() {
    let mut f = fixture();
    let mut newcomer = Dev::new(8);
    let add = f.add(&newcomer, Role::Writer, &[]);
    let early: Vec<Entry> = (0..5)
        .map(|_| newcomer.data(f.circle, "farm.milk_sale", 0, Some(add.id)))
        .collect();
    let mut c = f.replica();
    small_quota(&mut c);
    feed(&mut c, &[&f.genesis]);
    // The entries arrive before the entry that adds their author: three are
    // kept as pending, the rest are turned away.
    let held = early.iter().filter(|e| ingest(&mut c, e).is_ok()).count();
    assert_eq!(held, 3);
    // Once the author is added, what was held counts and is no longer "unknown".
    feed(&mut c, &[&add]);
    assert_eq!(c.status(&early[0].id), Some(Status::Valid));
    assert_eq!(c.storage_report()[&newcomer.id()].uncounted_entries, 0);
}

#[test]
fn a_batch_does_not_turn_away_entries_that_arrive_before_their_author_is_added() {
    let mut f = fixture();
    let mut newcomer = Dev::new(9);
    let add = f.add(&newcomer, Role::Writer, &[]);
    let early: Vec<Entry> = (0..5)
        .map(|_| newcomer.data(f.circle, "farm.milk_sale", 0, Some(add.id)))
        .collect();
    let mut c = f.replica();
    small_quota(&mut c);
    feed(&mut c, &[&f.genesis]);
    // Inside a batch the membership state is out of date, so an honest
    // author who is added later in the same load must not hit the limit.
    let results: Vec<_> = c.batch(|c| {
        let mut r: Vec<_> = early.iter().map(|e| ingest(c, e)).collect();
        r.push(ingest(c, &add));
        r
    });
    assert!(results.iter().all(|r| r.is_ok()), "{results:?}");
    assert_eq!(
        c.rebuilds(),
        2,
        "genesis, then one rebuild for the whole batch"
    );
    assert_eq!(c.status(&early[0].id), Some(Status::Valid));
    assert_eq!(c.storage_report()[&newcomer.id()].uncounted_entries, 0);
}

/// The page a list view asks for is the end of the whole history, in the same
/// order, whatever order the entries arrived in (G-090).
#[test]
fn the_newest_page_is_the_end_of_the_valid_replay() {
    let mut f = fixture();
    let mut writer = Dev::new(6);
    let add = f.add(&writer, Role::Writer, &[]);
    let data: Vec<Entry> = (0..20)
        .map(|_| writer.data(f.circle, "farm.milk_sale", 0, Some(add.id)))
        .collect();
    let mut c = f.replica();
    feed(&mut c, &[&f.genesis, &add]);
    for e in &data {
        ingest(&mut c, e).unwrap();
    }
    let keep = |e: &Entry| e.header.class == EntryClass::Data;
    let all: Vec<EntryId> = c
        .valid_replay()
        .into_iter()
        .filter(|e| keep(e))
        .map(|e| e.id)
        .collect();
    assert_eq!(all.len(), 20);
    for n in [0, 1, 7, 19, 20, 21, usize::MAX] {
        let (total, page) = c.newest_valid(n, keep);
        assert_eq!(total, 20);
        let page: Vec<EntryId> = page.into_iter().map(|e| e.id).collect();
        assert_eq!(page, all[20 - n.min(20)..]);
    }
}
