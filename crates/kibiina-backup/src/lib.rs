//! kibiina-backup: how safe is this circle, and can it be rebuilt from words?
//!
//! Built so far: the entropy arithmetic behind the recovery phrase decision
//! (Q2 in `docs/OPEN_QUESTIONS.md`) and the health rules from
//! `spec/06-recovery.md`. The phrase encoding, key derivation and the
//! restore test itself are milestone M4.

/// Bits of guessing difficulty in a phrase of `words` words drawn uniformly
/// from a list of `list_size` words.
pub fn entropy_bits(words: u32, list_size: u32) -> f64 {
    f64::from(words) * f64::from(list_size).log2()
}

pub const MS_PER_DAY: u64 = 86_400_000;

/// A replica counts as a live copy if it synced within this many days.
pub const COPY_FRESH_DAYS: u64 = 14;
/// Restore test older than this turns the circle amber.
pub const RESTORE_AMBER_DAYS: u64 = 35;
/// Restore test older than this turns the circle red.
pub const RESTORE_RED_DAYS: u64 = 90;
/// Copies wanted, in at least [`WANTED_LOCATIONS`] places.
pub const WANTED_COPIES: usize = 3;
pub const WANTED_LOCATIONS: usize = 2;

/// One place that holds the whole circle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replica {
    /// Human label such as "farm iPad" or "home laptop".
    pub label: String,
    /// Where it physically lives, as the owner names it: "farm", "home",
    /// "offsite". Two copies in one building are one location.
    pub location: String,
    pub last_synced_ms: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Green,
    Amber,
    Red,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub level: Level,
    pub fresh_copies: usize,
    pub locations: usize,
    pub reasons: Vec<String>,
}

/// Judge a circle. Red means one accident from losing data or no proof the
/// backups work. Amber means fine today, not yet proven or not yet spread
/// out. Green needs three fresh copies in two places and a recent restore.
pub fn evaluate(now_ms: u64, replicas: &[Replica], last_restore_test_ms: Option<u64>) -> Health {
    let fresh: Vec<&Replica> = replicas
        .iter()
        .filter(|r| {
            r.last_synced_ms
                .is_some_and(|t| now_ms.saturating_sub(t) <= COPY_FRESH_DAYS * MS_PER_DAY)
        })
        .collect();
    let mut places: Vec<&str> = fresh.iter().map(|r| r.location.as_str()).collect();
    places.sort_unstable();
    places.dedup();

    let mut level = Level::Green;
    let mut reasons = Vec::new();
    let mut raise = |to: Level, why: String| {
        if (to as u8) > (level as u8) {
            level = to;
        }
        reasons.push(why);
    };

    if fresh.len() < 2 {
        raise(
            Level::Red,
            format!("only {} fresh copy; need at least 2", fresh.len()),
        );
    } else if fresh.len() < WANTED_COPIES {
        raise(
            Level::Amber,
            format!("{} fresh copies; want {WANTED_COPIES}", fresh.len()),
        );
    }
    if places.len() < 2 {
        raise(
            Level::Red,
            "all fresh copies are in one place; a fire or theft loses everything".to_string(),
        );
    }
    match last_restore_test_ms {
        None => raise(Level::Amber, "restore has never been tested".to_string()),
        Some(t) => {
            let age_days = now_ms.saturating_sub(t) / MS_PER_DAY;
            if age_days > RESTORE_RED_DAYS {
                raise(
                    Level::Red,
                    format!("last restore test was {age_days} days ago"),
                );
            } else if age_days > RESTORE_AMBER_DAYS {
                raise(
                    Level::Amber,
                    format!("last restore test was {age_days} days ago"),
                );
            }
        }
    }

    Health {
        level,
        fresh_copies: fresh.len(),
        locations: places.len(),
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = MS_PER_DAY;
    const NOW: u64 = 1_000 * DAY;

    fn rep(label: &str, loc: &str, days_ago: Option<u64>) -> Replica {
        Replica {
            label: label.into(),
            location: loc.into(),
            last_synced_ms: days_ago.map(|d| NOW - d * DAY),
        }
    }

    #[test]
    fn phrase_entropy() {
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(close(entropy_bits(6, 2048), 66.0));
        assert!(close(entropy_bits(7, 2048), 77.0));
        assert!(close(entropy_bits(8, 2048), 88.0));
    }

    #[test]
    fn green_needs_three_copies_two_places_and_a_recent_restore() {
        let r = [
            rep("farm ipad", "farm", Some(1)),
            rep("home laptop", "home", Some(2)),
            rep("main laptop", "home", Some(0)),
        ];
        let h = evaluate(NOW, &r, Some(NOW - 10 * DAY));
        assert_eq!(h.level, Level::Green);
        assert_eq!((h.fresh_copies, h.locations), (3, 2));
        assert!(h.reasons.is_empty());
    }

    #[test]
    fn one_building_is_red_even_with_many_copies() {
        let r = [
            rep("a", "home", Some(0)),
            rep("b", "home", Some(0)),
            rep("c", "home", Some(0)),
        ];
        let h = evaluate(NOW, &r, Some(NOW));
        assert_eq!(h.level, Level::Red);
    }

    #[test]
    fn stale_replicas_do_not_count() {
        let r = [rep("a", "farm", Some(0)), rep("b", "home", Some(30))];
        let h = evaluate(NOW, &r, Some(NOW));
        assert_eq!(h.fresh_copies, 1);
        assert_eq!(h.level, Level::Red);
    }

    #[test]
    fn restore_age_moves_the_level() {
        let r = [
            rep("a", "farm", Some(0)),
            rep("b", "home", Some(0)),
            rep("c", "offsite", Some(0)),
        ];
        assert_eq!(evaluate(NOW, &r, None).level, Level::Amber);
        assert_eq!(evaluate(NOW, &r, Some(NOW - 36 * DAY)).level, Level::Amber);
        assert_eq!(evaluate(NOW, &r, Some(NOW - 91 * DAY)).level, Level::Red);
    }

    #[test]
    fn two_copies_in_two_places_is_amber() {
        let r = [rep("a", "farm", Some(0)), rep("b", "home", Some(0))];
        assert_eq!(evaluate(NOW, &r, Some(NOW)).level, Level::Amber);
    }
}
