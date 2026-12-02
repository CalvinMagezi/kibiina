//! kibiina-sim: the gap finder.
//!
//! The plan is a harness that runs many simulated devices over a network
//! that drops, duplicates, reorders, delays, partitions, corrupts and
//! truncates, with clocks that disagree, all driven by one seed so any
//! failure replays exactly. This file holds the parts that exist today: the
//! seeded random source, the fault vocabulary, and the list of scenarios,
//! which is read straight from `docs/TEST_PLAN.md` so the plan and the code
//! cannot drift apart.

pub mod world;

pub use world::{Report, SimDevice, World};

/// Small seeded generator (xorshift64*). Not for cryptography. Same seed,
/// same sequence, on every machine.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n`. `n` must be above zero.
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "below(0) has no answer");
        self.next_u64() % n
    }

    /// True about `per_mille` times in a thousand.
    pub fn chance(&mut self, per_mille: u32) -> bool {
        self.below(1000) < u64::from(per_mille)
    }
}

/// What can go wrong between two devices or inside one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// A message or segment never arrives.
    Drop,
    /// It arrives twice or more.
    Duplicate,
    /// Later things arrive before earlier things.
    Reorder,
    /// It arrives late, possibly after the sender went offline.
    Delay,
    /// Two groups of devices cannot reach each other for a while.
    Partition,
    /// Bytes flip in flight or at rest.
    Corrupt,
    /// A segment is cut short, as when a transfer or a write is interrupted.
    Truncate,
    /// An old valid segment is served again as if it were new.
    Replay,
    /// A device clock runs fast, slow or jumps.
    ClockSkew,
}

/// Which faults to inject and how often, under one seed.
#[derive(Debug, Clone)]
pub struct FaultPlan {
    pub seed: u64,
    pub per_mille: Vec<(Fault, u32)>,
}

impl FaultPlan {
    /// No faults. The baseline every scenario must pass first.
    pub fn clean(seed: u64) -> Self {
        Self {
            seed,
            per_mille: Vec::new(),
        }
    }

    pub fn with(mut self, fault: Fault, per_mille: u32) -> Self {
        self.per_mille.push((fault, per_mille));
        self
    }
}

/// A faulty network between devices. Hand it a batch of entry bytes and it
/// returns what arrives: some dropped, some flipped or cut short, some repeated,
/// the order possibly shuffled. All from the plan's seed.
#[derive(Debug, Clone)]
pub struct Net {
    rng: Rng,
    plan: FaultPlan,
}

impl Net {
    pub fn new(plan: FaultPlan) -> Self {
        Self {
            rng: Rng::new(plan.seed ^ 0x5EED),
            plan,
        }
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

    pub fn transmit(&mut self, batch: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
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
}

const TEST_PLAN: &str = include_str!("../../../docs/TEST_PLAN.md");

/// Scenario ids (`S01`, `S02`, ...) in the order the test plan lists them.
pub fn scenario_ids() -> Vec<String> {
    TEST_PLAN
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("| S")?;
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            (digits.len() == 2).then(|| format!("S{digits}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let xs: Vec<u64> = (0..8).map(|_| a.next_u64()).collect();
        let ys: Vec<u64> = (0..8).map(|_| b.next_u64()).collect();
        assert_eq!(xs, ys);
        assert_ne!(xs[0], xs[1]);
        assert_ne!(Rng::new(1).next_u64(), Rng::new(2).next_u64());
    }

    #[test]
    fn zero_seed_still_moves() {
        let mut r = Rng::new(0);
        assert_ne!(r.next_u64(), r.next_u64());
    }

    #[test]
    fn chance_extremes() {
        let mut r = Rng::new(7);
        assert!((0..100).all(|_| !r.chance(0)));
        assert!((0..100).all(|_| r.chance(1000)));
    }

    #[test]
    fn below_stays_in_range() {
        let mut r = Rng::new(9);
        assert!((0..1000).all(|_| r.below(10) < 10));
    }

    #[test]
    fn plan_builder() {
        let p = FaultPlan::clean(1)
            .with(Fault::Drop, 50)
            .with(Fault::Corrupt, 5);
        assert_eq!(p.per_mille.len(), 2);
        assert!(FaultPlan::clean(1).per_mille.is_empty());
    }

    #[test]
    fn scenarios_come_from_the_test_plan_without_gaps() {
        let ids = scenario_ids();
        assert!(
            ids.len() >= 30,
            "the plan should list at least 30 scenarios"
        );
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(
                id,
                &format!("S{:02}", i + 1),
                "ids must be unique and in order"
            );
        }
    }
}
