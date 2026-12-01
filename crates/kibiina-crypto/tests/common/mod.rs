//! Shared helpers for the integration tests. Keys and "randomness" here are
//! throwaway test values, never real ones.
#![allow(dead_code)]

use std::cell::Cell;

use kibiina_core::codec::encode_entry;
use kibiina_core::crypto::{Entropy, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header};
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, EntryId, Epoch};
use kibiina_core::seal::seal_entry;
use kibiina_crypto::{Ed25519Signer, Suite};

pub const CIRCLE: CircleId = CircleId([0xC1; 32]);
/// A throwaway epoch key for tests. Not a secret.
pub const EPOCH_KEY: [u8; 32] = [0x11; 32];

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

/// One device writing its own chain.
pub struct Writer {
    pub signer: Ed25519Signer,
    pub seq: u64,
    pub prev: Option<EntryId>,
    pub clock: HlcClock,
    pub epoch: Epoch,
    pub entropy: TestEntropy,
}

impl Writer {
    pub fn new(n: u8) -> Self {
        Self {
            signer: Ed25519Signer::from_seed([n; 32]),
            seq: 0,
            prev: None,
            clock: HlcClock::new(),
            epoch: Epoch(0),
            entropy: TestEntropy::new(u64::from(n) * 7919),
        }
    }

    pub fn header(&mut self, wall_ms: u64, kind: &str) -> Header {
        self.seq += 1;
        Header {
            circle: CIRCLE,
            author: self.signer.device_id(),
            seq: self.seq,
            prev: self.prev,
            epoch: self.epoch,
            class: EntryClass::Data,
            hlc: self.clock.tick(wall_ms),
            control_head: None,
            kind: kind.to_string(),
            schema: 1,
        }
    }

    pub fn write(&mut self, wall_ms: u64, kind: &str, payload: &[u8]) -> Entry {
        let suite = Suite::default();
        let header = self.header(wall_ms, kind);
        let e = seal_entry(
            &suite.hasher,
            &self.signer,
            &suite.aead,
            &self.entropy,
            &EPOCH_KEY,
            header,
            payload,
        )
        .unwrap();
        self.prev = Some(e.id);
        e
    }

    pub fn chain(&mut self, n: u64, start_ms: u64) -> Vec<Entry> {
        (0..n)
            .map(|i| self.write(start_ms + i, "test.event", format!("p{i}").as_bytes()))
            .collect()
    }
}

pub fn bytes(e: &Entry) -> Vec<u8> {
    encode_entry(e)
}
