//! Helpers for tests across the workspace: a deterministic "random" source, a
//! device with throwaway keys, and a ready-made circle. Every key here is a
//! test value derived from a small number. Never use any of it for real.

use std::cell::Cell;

use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Entropy, KeyAgreement, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::Control;
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::{Ed25519Signer, Suite};

/// Deterministic bytes from a seed (xorshift). TEST ONLY: never use for keys.
pub struct TestEntropy(Cell<u64>);

impl TestEntropy {
    pub fn new(seed: u64) -> Self {
        Self(Cell::new(seed | 1))
    }
    pub fn next_u64(&self) -> u64 {
        let mut x = self.0.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0.set(x);
        x
    }
}

impl Entropy for TestEntropy {
    fn fill(&self, buf: &mut [u8]) {
        for b in buf {
            *b = (self.next_u64() >> 24) as u8;
        }
    }
}

/// The epoch key for tests: a fixed pattern per epoch. Not a secret.
pub fn epoch_key(e: u32) -> [u8; 32] {
    [0x10 + e as u8; 32]
}

/// A device with a signing key and an agreement key.
pub struct Dev {
    pub signer: Ed25519Signer,
    pub secret: [u8; 32],
    pub agreement: Vec<u8>,
    pub seq: u64,
    pub prev: Option<EntryId>,
    pub wall: u64,
    pub entropy: TestEntropy,
}

impl Dev {
    pub fn new(n: u8) -> Self {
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

    pub fn id(&self) -> DeviceId {
        self.signer.device_id()
    }

    /// Write any entry. `circle` is zero for the genesis only.
    pub fn entry(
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

    pub fn control(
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

    pub fn data(
        &mut self,
        circle: CircleId,
        kind: &str,
        epoch: u32,
        head: Option<EntryId>,
    ) -> Entry {
        self.entry(circle, EntryClass::Data, kind, b"record", epoch, head)
    }
}

pub fn seal_to(dev: &Dev, epoch: u32, e: &dyn Entropy) -> Vec<u8> {
    Suite::default()
        .boxes
        .seal_to(&dev.agreement, &epoch_key(epoch), e)
        .expect("a test device has a valid agreement key")
}

/// A circle with an owner (admin), a recovery member, and the genesis entry.
pub struct Fixture {
    pub circle: CircleId,
    pub owner: Dev,
    pub recovery: Dev,
    pub genesis: Entry,
    /// The newest control entry the owner has written or seen.
    pub head: EntryId,
}

pub fn fixture() -> Fixture {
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
    pub fn replica(&self) -> Circle {
        let mut c = Circle::new(self.circle);
        c.add_epoch_key(&Suite::default().aead, Epoch(0), epoch_key(0));
        c
    }

    /// The owner adds a device.
    pub fn add(&mut self, who: &Dev, role: Role, kinds: &[&str]) -> Entry {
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

    pub fn ctl(&mut self, c: Control) -> Entry {
        let e = self.owner.control(self.circle, &c, 0, Some(self.head));
        self.head = e.id;
        e
    }
}
