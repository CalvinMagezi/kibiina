//! How much data this device has used with a hub, kept as a running total
//! (G-157). A person with a small bundle can ask `kibiina status`. Only what
//! this device's own calls moved is counted: a shared folder costs none, and
//! what a hub serves to others is not counted.

use std::path::Path;
use std::sync::{Arc, Mutex};

use kibiina_net::client::Stats;

const FILE: &str = "data-used";

/// Each hub client this run made, with what of its count is already saved.
static CLIENTS: Mutex<Vec<(Arc<Stats>, u64)>> = Mutex::new(Vec::new());

/// Count what this client moves from now on.
pub fn track(stats: Arc<Stats>) {
    if let Ok(mut c) = CLIENTS.lock() {
        c.push((stats, 0));
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Total {
    pub bytes: u64,
    /// When counting started, in milliseconds since 1970.
    pub since_ms: u64,
}

pub fn read(home: &Path) -> Option<Total> {
    let text = std::fs::read_to_string(home.join(FILE)).ok()?;
    let mut f = text.split_whitespace();
    Some(Total {
        since_ms: f.next()?.parse().ok()?,
        bytes: f.next()?.parse().ok()?,
    })
}

/// Add what was moved since the last save to the total on disk. A count that
/// cannot be written is not worth failing a sync over, so errors are dropped.
pub fn save(home: &Path) {
    let Ok(mut clients) = CLIENTS.lock() else {
        return;
    };
    let mut new = 0u64;
    for (stats, saved) in clients.iter_mut() {
        let s = stats.snapshot();
        let now = s.sent + s.received;
        new += now - *saved;
        *saved = now;
    }
    // A client that is gone moves nothing more. The engine makes new ones for
    // as long as it runs, so the list must not only grow.
    clients.retain(|(stats, _)| Arc::strong_count(stats) > 1);
    if new > 0 {
        add(home, new, now_ms());
    }
}

fn add(home: &Path, bytes: u64, now: u64) {
    let mut t = read(home).unwrap_or(Total {
        bytes: 0,
        since_ms: now,
    });
    t.bytes = t.bytes.saturating_add(bytes);
    // Written beside and renamed, so a reader never sees half a number.
    let tmp = home.join(format!("{FILE}.tmp-{}", std::process::id()));
    if std::fs::write(&tmp, format!("{} {}\n", t.since_ms, t.bytes)).is_ok()
        && kibiina_sync::place::replace(&tmp, &home.join(FILE)).is_err()
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_total_adds_up_and_keeps_its_first_day() {
        let dir = std::env::temp_dir().join(format!("kibiina-usage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read(&dir), None);
        add(&dir, 1_000, 5);
        add(&dir, 500, 9);
        assert_eq!(
            read(&dir),
            Some(Total {
                bytes: 1_500,
                since_ms: 5
            })
        );
        std::fs::write(dir.join(FILE), "rubbish").unwrap();
        assert_eq!(read(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
