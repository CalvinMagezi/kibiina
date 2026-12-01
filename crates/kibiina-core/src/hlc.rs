//! Hybrid logical clock with a drift bound. See `spec/03-entry-format.md`.

use crate::entry::Hlc;

/// A received entry may not pull our clock more than this far past our wall clock.
pub const MAX_DRIFT_MS: u64 = 24 * 60 * 60 * 1000;

/// One device's clock. The wall time is handed in on every call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HlcClock {
    last: Hlc,
}

impl HlcClock {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start from a value read back from storage.
    pub fn from_last(last: Hlc) -> Self {
        Self { last }
    }

    pub fn last(&self) -> Hlc {
        self.last
    }

    /// Stamp a local event. Never goes backward: if the wall clock stepped back
    /// or did not move, hold the last wall value and count up.
    pub fn tick(&mut self, wall_ms: u64) -> Hlc {
        self.last = if wall_ms > self.last.wall_ms {
            Hlc {
                wall_ms,
                counter: 0,
            }
        } else {
            Hlc {
                wall_ms: self.last.wall_ms,
                counter: self.last.counter.saturating_add(1),
            }
        };
        self.last
    }

    /// Take in a received stamp. Returns true if the stamp is `clock_suspect`,
    /// meaning it claims a time more than 24 hours past our wall clock. The entry
    /// is still accepted. A suspect stamp never moves our own clock.
    pub fn observe(&mut self, wall_ms: u64, remote: Hlc) -> bool {
        if remote.wall_ms > wall_ms.saturating_add(MAX_DRIFT_MS) {
            return true;
        }
        if remote > self.last {
            self.last = remote;
        }
        false
    }
}

/// Is this stamp more than 24 hours ahead of the given wall clock?
pub fn is_clock_suspect(wall_ms: u64, stamp: Hlc) -> bool {
    stamp.wall_ms > wall_ms.saturating_add(MAX_DRIFT_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_equal_and_backward_wall_time() {
        let mut c = HlcClock::new();
        assert_eq!(
            c.tick(100),
            Hlc {
                wall_ms: 100,
                counter: 0
            }
        );
        assert_eq!(
            c.tick(100),
            Hlc {
                wall_ms: 100,
                counter: 1
            }
        );
        // The wall clock steps back: the stamp still rises (S39).
        assert_eq!(
            c.tick(40),
            Hlc {
                wall_ms: 100,
                counter: 2
            }
        );
        assert_eq!(
            c.tick(101),
            Hlc {
                wall_ms: 101,
                counter: 0
            }
        );
    }

    #[test]
    fn stamps_are_strictly_increasing_whatever_the_wall_does() {
        let mut c = HlcClock::new();
        let mut prev = c.tick(50);
        for wall in [50, 49, 10, 50, 51, 51, 0, 1000, 999] {
            let next = c.tick(wall);
            assert!(next > prev);
            prev = next;
        }
    }

    #[test]
    fn a_far_future_stamp_is_flagged_and_ignored() {
        let mut c = HlcClock::new();
        c.tick(1_000);
        let far = Hlc {
            wall_ms: 1_000 + MAX_DRIFT_MS + 1,
            counter: 0,
        };
        assert!(c.observe(1_000, far));
        assert_eq!(
            c.last(),
            Hlc {
                wall_ms: 1_000,
                counter: 0
            }
        );
        assert!(is_clock_suspect(1_000, far));
    }

    #[test]
    fn a_stamp_inside_the_bound_moves_the_clock() {
        let mut c = HlcClock::new();
        c.tick(1_000);
        let ahead = Hlc {
            wall_ms: 1_000 + MAX_DRIFT_MS,
            counter: 4,
        };
        assert!(!c.observe(1_000, ahead));
        assert_eq!(c.last(), ahead);
        // The next local stamp is after it.
        assert!(c.tick(1_001) > ahead);
    }
}
