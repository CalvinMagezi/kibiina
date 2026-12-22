//! kibiina-backup: how safe is this circle, and can it be rebuilt from words?
//!
//! The recovery phrase (eight words, [`words`]), the entropy arithmetic behind
//! it (Q2 in `docs/OPEN_QUESTIONS.md`) and the health rules from
//! `spec/06-recovery.md`. Key derivation from the words is in `kibiina-crypto`.

pub mod words;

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

/// Pictures (and other big files) made on this device that no store holds yet.
/// Until they are sent they are one copy on one phone, and a lost phone loses
/// them (G-044). The app or the keeper counts them; the circle cannot see them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Waiting {
    /// Sealed pieces not yet in any store.
    pub pieces: u64,
    pub bytes: u64,
    /// When the oldest waiting piece was made, if known.
    pub oldest_ms: Option<u64>,
}

/// Waiting pieces older than this turn the circle amber.
pub const WAITING_AMBER_HOURS: u64 = 24;
/// Waiting pieces older than this turn it red.
pub const WAITING_RED_DAYS: u64 = 7;

/// One place that holds the whole circle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replica {
    /// Human label such as "farm iPad" or "home laptop".
    pub label: String,
    /// Where it physically lives, as the owner names it: "farm", "home",
    /// "offsite". Two copies in one building are one location.
    pub location: String,
    pub last_synced_ms: Option<u64>,
    /// A reader (or another device that may not write). It counts as a copy
    /// when it has been seen, and the report says how many are of this kind.
    pub read_only: bool,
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
    /// How many of the fresh copies are read-only devices.
    pub read_only_copies: usize,
    pub locations: usize,
    pub waiting: Waiting,
    pub reasons: Vec<String>,
}

/// Judge a circle. Red means one accident from losing data or no proof the
/// backups work. Amber means fine today, not yet proven or not yet spread
/// out. Green needs three fresh copies in two places and a recent restore.
pub fn evaluate(now_ms: u64, replicas: &[Replica], last_restore_test_ms: Option<u64>) -> Health {
    evaluate_with(now_ms, replicas, last_restore_test_ms, &Waiting::default())
}

/// [`evaluate`], also counting what is waiting to be sent from this device.
/// Waiting pieces older than a day turn the circle amber, and older than a week
/// red. Younger ones are listed and change nothing.
pub fn evaluate_with(
    now_ms: u64,
    replicas: &[Replica],
    last_restore_test_ms: Option<u64>,
    waiting: &Waiting,
) -> Health {
    evaluate_for(now_ms, replicas, last_restore_test_ms, waiting, true)
}

/// [`evaluate_with`], judged for one device. The eight words are kept by
/// whoever looks after the circle, so on any other device (`tests_restore`
/// false) an untested or old restore is not that device's to fix and does not
/// colour its health (G-292). The circle's other checks are the same everywhere.
pub fn evaluate_for(
    now_ms: u64,
    replicas: &[Replica],
    last_restore_test_ms: Option<u64>,
    waiting: &Waiting,
    tests_restore: bool,
) -> Health {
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
        _ if !tests_restore => {}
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

    if waiting.pieces > 0 {
        let age = waiting.oldest_ms.map(|t| now_ms.saturating_sub(t));
        let what = format!(
            "{} waiting pieces ({} KiB) of pictures are on this device only",
            waiting.pieces,
            waiting.bytes.div_ceil(1024)
        );
        match age {
            Some(a) if a > WAITING_RED_DAYS * MS_PER_DAY => raise(
                Level::Red,
                format!(
                    "{what}, for {} days: a lost phone loses them",
                    a / MS_PER_DAY
                ),
            ),
            Some(a) if a <= WAITING_AMBER_HOURS * 3_600_000 => {
                raise(Level::Green, format!("{what}, not sent yet"));
            }
            _ => raise(Level::Amber, format!("{what}: send them")),
        }
    }

    Health {
        level,
        fresh_copies: fresh.len(),
        read_only_copies: fresh.iter().filter(|r| r.read_only).count(),
        locations: places.len(),
        waiting: *waiting,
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
            read_only: false,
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

    #[test]
    fn a_read_only_copy_counts_and_is_reported() {
        let mut reader = rep("aunt's phone", "offsite", Some(1));
        reader.read_only = true;
        let r = [
            rep("farm ipad", "farm", Some(0)),
            rep("home laptop", "home", Some(0)),
            reader,
        ];
        let h = evaluate(NOW, &r, Some(NOW));
        assert_eq!(
            (h.level, h.fresh_copies, h.read_only_copies),
            (Level::Green, 3, 1)
        );
    }

    #[test]
    fn a_device_that_does_not_hold_the_words_is_not_judged_on_them() {
        let r = [
            rep("a", "farm", Some(0)),
            rep("b", "home", Some(0)),
            rep("c", "offsite", Some(0)),
        ];
        let w = Waiting::default();
        let admin = evaluate_for(NOW, &r, None, &w, true);
        assert_eq!(admin.level, Level::Amber);
        assert!(admin.reasons.iter().any(|x| x.contains("restore")));
        let writer = evaluate_for(NOW, &r, None, &w, false);
        assert_eq!(writer.level, Level::Green);
        assert!(writer.reasons.is_empty(), "{:?}", writer.reasons);
        // The other checks still apply to it.
        let thin = evaluate_for(NOW, &r[..1], None, &w, false);
        assert_eq!(thin.level, Level::Red);
    }

    #[test]
    fn pictures_waiting_to_send_are_a_risk_that_grows_with_age() {
        let r = [
            rep("a", "farm", Some(0)),
            rep("b", "home", Some(0)),
            rep("c", "offsite", Some(0)),
        ];
        let w = |hours_old: Option<u64>| Waiting {
            pieces: 3,
            bytes: 150_000,
            oldest_ms: hours_old.map(|h| NOW - h * 3_600_000),
        };
        let level = |w: Waiting| evaluate_with(NOW, &r, Some(NOW), &w).level;
        assert_eq!(level(Waiting::default()), Level::Green);
        assert_eq!(level(w(Some(2))), Level::Green, "just taken");
        assert_eq!(level(w(Some(30))), Level::Amber);
        assert_eq!(level(w(None)), Level::Amber, "age unknown is not good news");
        assert_eq!(level(w(Some(24 * 8))), Level::Red);
        let h = evaluate_with(NOW, &r, Some(NOW), &w(Some(2)));
        assert_eq!(h.waiting.pieces, 3);
        assert!(
            h.reasons.iter().any(|x| x.contains("not sent yet")),
            "{:?}",
            h.reasons
        );
    }
}
