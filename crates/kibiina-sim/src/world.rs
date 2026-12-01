//! Simulated devices over a faulty network. Everything runs from one seed.
//!
//! A [`World`] holds devices that each own a [`Log`] and write their own chain.
//! Devices exchange entries as bytes through a [`FaultPlan`]: bytes can be
//! dropped, duplicated, reordered, flipped or cut short on the way. The
//! receiver runs the real ingest checks. Entries that arrive ahead of the rest
//! of their chain are held and retried, which is what the sync layer will do.

use std::cell::RefCell;
use std::collections::BTreeMap;

use kibiina_core::codec::encode_entry;
use kibiina_core::crypto::{Aead, Entropy, Hasher, Signer};
use kibiina_core::entry::{EntryClass, Header};
use kibiina_core::error::Error;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::log::{AllowAll, Crypto, Ingested, Log};
use kibiina_core::seal::seal_entry;

use crate::{Fault, FaultPlan, Rng};

/// Seeded bytes for nonces. Not for real keys.
struct SimEntropy(RefCell<Rng>);

impl Entropy for SimEntropy {
    fn fill(&self, buf: &mut [u8]) {
        let mut r = self.0.borrow_mut();
        for b in buf {
            *b = (r.next_u64() >> 32) as u8;
        }
    }
}

/// What one device did with what it was sent.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub stored: u32,
    pub duplicate: u32,
    pub pending: u32,
    /// Rejections by error name, for example `OpenFailed` or `BadSignature`.
    pub rejected: BTreeMap<&'static str, u32>,
}

impl Report {
    fn add(&mut self, other: &Report) {
        self.stored += other.stored;
        self.duplicate += other.duplicate;
        self.pending += other.pending;
        for (k, v) in &other.rejected {
            *self.rejected.entry(k).or_default() += v;
        }
    }
}

/// One simulated device.
pub struct SimDevice {
    pub name: String,
    signer: Box<dyn Signer>,
    pub log: Log,
    clock: HlcClock,
    seq: u64,
    prev: Option<EntryId>,
    /// How far this device's wall clock is off, in milliseconds.
    pub skew_ms: i64,
    holding: Vec<Vec<u8>>,
    pub report: Report,
}

impl SimDevice {
    pub fn id(&self) -> DeviceId {
        self.signer.device_id()
    }
}

/// Devices, a network and a clock, from one seed.
pub struct World<'a> {
    crypto: Crypto<'a>,
    signing: (&'a dyn Hasher, &'a dyn Aead),
    circle: CircleId,
    epoch_key: [u8; 32],
    entropy: SimEntropy,
    rng: Rng,
    plan: FaultPlan,
    pub now_ms: u64,
    pub devices: Vec<SimDevice>,
}

impl<'a> World<'a> {
    pub fn new(crypto: Crypto<'a>, circle: CircleId, epoch_key: [u8; 32], plan: FaultPlan) -> Self {
        let seed = plan.seed;
        let signing = (crypto.hasher, crypto.aead);
        Self {
            crypto,
            signing,
            circle,
            epoch_key,
            entropy: SimEntropy(RefCell::new(Rng::new(seed ^ 0xA5A5))),
            rng: Rng::new(seed),
            plan,
            now_ms: 1_700_000_000_000,
            devices: Vec::new(),
        }
    }

    /// Add a device that signs with `signer`. Returns its index.
    pub fn add_device(&mut self, name: &str, signer: Box<dyn Signer>) -> usize {
        let mut log = Log::new(self.circle);
        log.add_epoch_key(self.crypto.aead, Epoch(0), self.epoch_key);
        self.devices.push(SimDevice {
            name: name.to_string(),
            signer,
            log,
            clock: HlcClock::new(),
            seq: 0,
            prev: None,
            skew_ms: 0,
            holding: Vec::new(),
            report: Report::default(),
        });
        self.devices.len() - 1
    }

    pub fn advance(&mut self, ms: u64) {
        self.now_ms += ms;
    }

    fn wall(&self, dev: usize) -> u64 {
        self.now_ms.saturating_add_signed(self.devices[dev].skew_ms)
    }

    /// The device writes one entry and keeps it in its own log.
    pub fn write(&mut self, dev: usize, kind: &str, payload: &[u8]) -> EntryId {
        let wall = self.wall(dev);
        let d = &mut self.devices[dev];
        d.seq += 1;
        let header = Header {
            circle: self.circle,
            author: d.signer.device_id(),
            seq: d.seq,
            prev: d.prev,
            epoch: Epoch(0),
            class: EntryClass::Data,
            hlc: d.clock.tick(wall),
            control_head: None,
            kind: kind.to_string(),
            schema: 1,
        };
        let entry = seal_entry(
            self.signing.0,
            d.signer.as_ref(),
            self.signing.1,
            &self.entropy,
            &self.epoch_key,
            header,
            payload,
        )
        .expect("the header names this device");
        d.prev = Some(entry.id);
        let id = entry.id;
        d.log
            .ingest(&self.crypto, &AllowAll, wall, entry)
            .expect("a device accepts what it just wrote");
        id
    }

    /// Run the fault plan over a batch of entry bytes.
    fn transmit(&mut self, batch: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for bytes in batch {
            if self.fires(Fault::Drop) {
                continue;
            }
            let mut copy = bytes.clone();
            if self.fires(Fault::Corrupt) && !copy.is_empty() {
                let at = self.rng.below(copy.len() as u64) as usize;
                copy[at] ^= 1 << self.rng.below(8);
            }
            if self.fires(Fault::Truncate) && copy.len() > 1 {
                let keep = self.rng.below(copy.len() as u64) as usize;
                copy.truncate(keep);
            }
            let copies = if self.fires(Fault::Duplicate) {
                2 + self.rng.below(3) as usize
            } else {
                1
            };
            for _ in 0..copies {
                out.push(copy.clone());
            }
        }
        if self.fires(Fault::Reorder) {
            for i in (1..out.len()).rev() {
                let j = self.rng.below(i as u64 + 1) as usize;
                out.swap(i, j);
            }
        }
        out
    }

    fn fires(&mut self, fault: Fault) -> bool {
        let p = self
            .plan
            .per_mille
            .iter()
            .find(|(f, _)| *f == fault)
            .map_or(0, |(_, p)| *p);
        p > 0 && self.rng.chance(p)
    }

    /// Hand `to` exactly these bytes, with no faults added. For scenarios that
    /// build one specific bad input.
    pub fn deliver_raw(&mut self, to: usize, bytes: &[u8]) -> Report {
        let mut report = Report::default();
        self.deliver(to, bytes, &mut report);
        self.devices[to].report.add(&report);
        report
    }

    fn deliver(&mut self, to: usize, bytes: &[u8], report: &mut Report) {
        let wall = self.wall(to);
        let d = &mut self.devices[to];
        match d.log.ingest_bytes(&self.crypto, &AllowAll, wall, bytes) {
            Ok(outcome @ (Ingested::Stored | Ingested::Pending)) => {
                if outcome == Ingested::Stored {
                    report.stored += 1;
                } else {
                    report.pending += 1;
                }
                // Take the stamp into our clock (a suspect one is ignored there).
                if let Ok(e) = kibiina_core::codec::decode_entry(bytes, self.crypto.hasher) {
                    d.clock.observe(wall, e.header.hlc);
                }
            }
            Ok(Ingested::Duplicate) => report.duplicate += 1,
            Err(Error::NonContiguous { .. }) => d.holding.push(bytes.to_vec()),
            Err(e) => *report.rejected.entry(e.kind()).or_default() += 1,
        }
    }

    /// `to` asks `from` for every entry it lacks. Faults apply on the way.
    pub fn pull(&mut self, to: usize, from: usize) -> Report {
        let mut batch = Vec::new();
        let (src, dst) = (&self.devices[from].log, &self.devices[to].log);
        for author in src.authors() {
            let have = dst.head_seq(author) as usize;
            for e in &src.chain(author)[have.min(src.chain(author).len())..] {
                batch.push(encode_entry(e));
            }
        }
        let arrived = self.transmit(batch);
        let mut report = Report::default();
        for bytes in &arrived {
            self.deliver(to, bytes, &mut report);
        }
        // Retry what arrived ahead of its chain until nothing more moves.
        loop {
            let held = std::mem::take(&mut self.devices[to].holding);
            if held.is_empty() {
                break;
            }
            let before = held.len();
            for bytes in &held {
                self.deliver(to, bytes, &mut report);
            }
            if self.devices[to].holding.len() >= before {
                break;
            }
        }
        self.devices[to].report.add(&report);
        report
    }

    /// Everyone pulls from everyone, in a seeded order, until all state hashes
    /// agree or `max_rounds` pass. Returns the rounds used, or None if it never
    /// converged.
    pub fn converge(&mut self, max_rounds: u32) -> Option<u32> {
        for round in 1..=max_rounds {
            let n = self.devices.len();
            let mut pairs: Vec<(usize, usize)> = (0..n)
                .flat_map(|a| (0..n).filter(move |b| *b != a).map(move |b| (a, b)))
                .collect();
            for i in (1..pairs.len()).rev() {
                let j = self.rng.below(i as u64 + 1) as usize;
                pairs.swap(i, j);
            }
            for (a, b) in pairs {
                self.pull(a, b);
            }
            if self.converged() {
                return Some(round);
            }
        }
        None
    }

    /// Do all devices hold the same history?
    pub fn converged(&self) -> bool {
        let mut hashes = self
            .devices
            .iter()
            .map(|d| d.log.state_hash(self.crypto.hasher));
        let first = hashes.next();
        hashes.all(|h| Some(h) == first)
    }

    pub fn state_hash(&self, dev: usize) -> [u8; 32] {
        self.devices[dev].log.state_hash(self.crypto.hasher)
    }
}
