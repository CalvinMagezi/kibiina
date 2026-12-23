//! S14 to S23 together, over a bad network, 50 seeds. A circle is built (owner,
//! two writers, a contributor), one writer is removed with a pin and the epoch
//! rotates, the removed device keeps writing, a reader tries to write. Four
//! replicas hear all of it through drops, repeats, reordering, bit flips and
//! cut-short transfers. They must end with the same verdicts and the same hash.

use kibiina_core::circle::Circle;
use kibiina_core::codec::encode_entry;
use kibiina_core::crypto::{Entropy, KeyAgreement, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::error::Error;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::{Ed25519Signer, Suite};
use kibiina_sim::{Fault, FaultPlan, Net, Rng};

struct SimEntropy(std::cell::RefCell<Rng>);

impl Entropy for SimEntropy {
    fn fill(&self, buf: &mut [u8]) {
        let mut r = self.0.borrow_mut();
        for b in buf {
            *b = (r.next_u64() >> 32) as u8;
        }
    }
}

fn key(epoch: u32) -> [u8; 32] {
    [0x40 + epoch as u8; 32]
}

struct Dev {
    signer: Ed25519Signer,
    agreement: Vec<u8>,
    seq: u64,
    prev: Option<EntryId>,
    wall: u64,
}

#[allow(clippy::too_many_arguments)]
impl Dev {
    fn new(n: u8) -> Self {
        let secret = [n ^ 0x55; 32];
        Self {
            signer: Ed25519Signer::from_seed([n; 32]),
            agreement: Suite::default().boxes.agreement_public(&secret),
            seq: 0,
            prev: None,
            wall: 1_000_000,
        }
    }
    fn id(&self) -> DeviceId {
        self.signer.device_id()
    }
    fn write(
        &mut self,
        ent: &SimEntropy,
        circle: CircleId,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
        epoch: u32,
        head: Option<EntryId>,
    ) -> Entry {
        let suite = Suite::default();
        self.seq += 1;
        self.wall += 7;
        let h = Header {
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
            ent,
            &key(epoch),
            h,
            payload,
        )
        .unwrap();
        self.prev = Some(e.id);
        e
    }
}

struct Story {
    circle: CircleId,
    entries: Vec<Entry>,
    /// Entries that must never count, and entries that must.
    never: Vec<EntryId>,
    counts: Vec<EntryId>,
}

fn story(seed: u64) -> Story {
    let suite = Suite::default();
    let ent = SimEntropy(std::cell::RefCell::new(Rng::new(seed)));
    let (mut owner, recovery, mut w1, mut w2, mut contributor, mut reader) = (
        Dev::new(1),
        Dev::new(2),
        Dev::new(3),
        Dev::new(4),
        Dev::new(5),
        Dev::new(6),
    );
    let boxes = suite.boxes;
    let zero = CircleId([0; 32]);
    let sealed = |d: &Dev, epoch: u32| boxes.seal_to(&d.agreement, &key(epoch), &ent).unwrap();
    let mut es: Vec<Entry> = Vec::new();
    let (mut never, mut counts) = (Vec::new(), Vec::new());

    let create = Control::Create {
        tag: "farm".into(),
        creator_agreement: owner.agreement.clone(),
        recovery: recovery.id(),
        recovery_agreement: recovery.agreement.clone(),
        sealed_keys: vec![
            (owner.id(), sealed(&owner, 0)),
            (recovery.id(), sealed(&recovery, 0)),
        ],
    };
    let genesis = owner.write(
        &ent,
        zero,
        EntryClass::Control,
        create.kind(),
        &create.encode(),
        0,
        None,
    );
    let circle = circle_id_of(&suite.hasher, &genesis.id);
    let mut head = genesis.id;
    counts.push(genesis.id);
    es.push(genesis);

    let add = |owner: &mut Dev,
               who: &Dev,
               role: Role,
               kinds: &[&str],
               es: &mut Vec<Entry>,
               head: &mut EntryId,
               counts: &mut Vec<EntryId>| {
        let c = Control::Add {
            device: who.id(),
            agreement: who.agreement.clone(),
            role,
            label: "device".into(),
            allowed_kinds: kinds.iter().map(|k| k.to_string()).collect(),
            sealed_keys: vec![(
                Epoch(0),
                boxes.seal_to(&who.agreement, &key(0), &ent).unwrap(),
            )],
            checks: Vec::new(),
        };
        let e = owner.write(
            &ent,
            circle,
            EntryClass::Control,
            c.kind(),
            &c.encode(),
            0,
            Some(*head),
        );
        *head = e.id;
        counts.push(e.id);
        es.push(e);
    };
    add(
        &mut owner,
        &w1,
        Role::Writer,
        &[],
        &mut es,
        &mut head,
        &mut counts,
    );
    add(
        &mut owner,
        &w2,
        Role::Writer,
        &[],
        &mut es,
        &mut head,
        &mut counts,
    );
    add(
        &mut owner,
        &contributor,
        Role::Contributor,
        &["farm.old_record"],
        &mut es,
        &mut head,
        &mut counts,
    );
    add(
        &mut owner,
        &reader,
        Role::Reader,
        &[],
        &mut es,
        &mut head,
        &mut counts,
    );
    let head_after_adds = head;

    // w1 writes five entries; the owner saw three of them.
    for _ in 0..3 {
        let e = w1.write(
            &ent,
            circle,
            EntryClass::Data,
            "farm.milk_sale",
            b"r",
            0,
            Some(head_after_adds),
        );
        counts.push(e.id);
        es.push(e);
    }
    let seen_pin = w1.seq;
    for _ in 0..2 {
        let e = w1.write(
            &ent,
            circle,
            EntryClass::Data,
            "farm.milk_sale",
            b"r",
            0,
            Some(head_after_adds),
        );
        never.push(e.id); // offline, never reviewed: above the pin
        es.push(e);
    }
    // The owner removes w1 and rotates.
    let rm = Control::Remove {
        device: w1.id(),
        pin: seen_pin,
        new_epoch: Epoch(1),
    };
    let e = owner.write(
        &ent,
        circle,
        EntryClass::Control,
        rm.kind(),
        &rm.encode(),
        0,
        Some(head),
    );
    head = e.id;
    counts.push(e.id);
    es.push(e);
    let rot = Control::Rotate {
        new_epoch: Epoch(1),
        sealed_keys: [&owner, &w2, &contributor, &reader]
            .iter()
            .map(|d| (d.id(), sealed(d, 1)))
            .collect(),
        check: None,
    };
    let e = owner.write(
        &ent,
        circle,
        EntryClass::Control,
        rot.kind(),
        &rot.encode(),
        0,
        Some(head),
    );
    head = e.id;
    counts.push(e.id);
    es.push(e);

    // After removal: w1 backdates its head and keeps writing under the old key.
    for _ in 0..2 {
        let e = w1.write(
            &ent,
            circle,
            EntryClass::Data,
            "farm.milk_sale",
            b"x",
            0,
            Some(genesis_id(&es)),
        );
        never.push(e.id);
        es.push(e);
    }
    // Everyone else carries on under epoch 1.
    for _ in 0..4 {
        let e = w2.write(
            &ent,
            circle,
            EntryClass::Data,
            "farm.milk_sale",
            b"r",
            1,
            Some(head),
        );
        counts.push(e.id);
        es.push(e);
    }
    let ok = contributor.write(
        &ent,
        circle,
        EntryClass::Data,
        "farm.old_record",
        b"r",
        1,
        Some(head),
    );
    let no = contributor.write(
        &ent,
        circle,
        EntryClass::Data,
        "farm.milk_sale",
        b"r",
        1,
        Some(head),
    );
    counts.push(ok.id);
    never.push(no.id);
    es.push(ok);
    es.push(no);
    // A reader tries to write data.
    let e = reader.write(
        &ent,
        circle,
        EntryClass::Data,
        "farm.milk_sale",
        b"r",
        1,
        Some(head),
    );
    never.push(e.id);
    es.push(e);
    Story {
        circle,
        entries: es,
        never,
        counts,
    }
}

fn genesis_id(es: &[Entry]) -> EntryId {
    es[0].id
}

fn replica(circle: CircleId) -> Circle {
    let suite = Suite::default();
    let mut c = Circle::new(circle);
    c.add_epoch_key(&suite.aead, Epoch(0), key(0));
    c.add_epoch_key(&suite.aead, Epoch(1), key(1));
    c
}

/// `to` asks `from` for what it lacks, through the faulty net.
fn pull(net: &mut Net, to: &mut Circle, from: &Circle) {
    let suite = Suite::default();
    let mut batch = Vec::new();
    for author in from.log().authors() {
        let have = to.log().head_seq(author) as usize;
        let chain = from.log().chain(author);
        for e in &chain[have.min(chain.len())..] {
            batch.push(encode_entry(e));
        }
    }
    let mut held: Vec<Vec<u8>> = Vec::new();
    for bytes in net.transmit(batch) {
        if let Err(Error::NonContiguous { .. }) =
            to.ingest_bytes(&suite.crypto(), 5_000_000, &bytes)
        {
            held.push(bytes);
        }
    }
    loop {
        let before = held.len();
        let mut next = Vec::new();
        for bytes in held {
            if let Err(Error::NonContiguous { .. }) =
                to.ingest_bytes(&suite.crypto(), 5_000_000, &bytes)
            {
                next.push(bytes);
            }
        }
        held = next;
        if held.is_empty() || held.len() == before {
            break;
        }
    }
}

#[test]
fn membership_story_converges_under_the_full_fault_mix() {
    let suite = Suite::default();
    for seed in 1..=50u64 {
        let st = story(seed);
        let plan = FaultPlan::clean(seed)
            .with(Fault::Drop, 250)
            .with(Fault::Duplicate, 200)
            .with(Fault::Reorder, 500)
            .with(Fault::Corrupt, 80)
            .with(Fault::Truncate, 60);
        let mut net = Net::new(plan);
        // One origin holds the whole story. Four replicas hear it, and each
        // other, through the bad network.
        let mut origin = replica(st.circle);
        for e in &st.entries {
            origin
                .ingest(&suite.crypto(), 5_000_000, e.clone())
                .unwrap();
        }
        let mut reps: Vec<Circle> = (0..4).map(|_| replica(st.circle)).collect();
        let mut rounds = 0;
        'outer: for round in 1..=300 {
            rounds = round;
            for i in 0..reps.len() {
                pull(&mut net, &mut reps[i], &origin);
                for j in 0..reps.len() {
                    if i != j {
                        let (a, b) = if i < j {
                            let (l, r) = reps.split_at_mut(j);
                            (&mut l[i], &r[0])
                        } else {
                            let (l, r) = reps.split_at_mut(i);
                            (&mut r[0], &l[j])
                        };
                        pull(&mut net, a, b);
                    }
                }
            }
            let want = origin.state_hash(&suite.hasher);
            if reps
                .iter()
                .all(|r| r.log().len() == origin.log().len() && r.state_hash(&suite.hasher) == want)
            {
                break 'outer;
            }
            rounds = 0;
        }
        assert!(rounds > 0, "seed {seed} did not converge");
        for r in &reps {
            for id in &st.counts {
                assert_eq!(
                    r.status(id),
                    Some(Status::Valid),
                    "seed {seed}: should count"
                );
            }
            for id in &st.never {
                assert!(
                    matches!(r.status(id), Some(Status::Invalid(_))),
                    "seed {seed}: should never count, got {:?}",
                    r.status(id)
                );
            }
            assert_eq!(r.state().active_admins(), 1, "seed {seed}");
        }
    }
}
