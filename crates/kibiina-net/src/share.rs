//! What each device may put on the hub, and the room the hub keeps for records
//! (ADR-0045).
//!
//! A hub is one disk for everybody. Records are small and cannot be taken
//! again, pictures are large, so the two are counted apart:
//!
//! * the last part of the hub's limit takes only records, and
//! * a device the roster lists as `member` has a share of pictures and kept
//!   files, and a share of records, for each [`SHARE_DAYS`] days.
//!
//! The hub cannot read anything, so it tells the two apart by name: pictures
//! and kept files are stored under `blobs/`, everything else is records.
//!
//! The count is a small text file beside the roster. It goes by the hub's own
//! clock, by whole days. A wrong clock can only make a share come back early,
//! never keep a device out for good.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_core::hex;

/// A member's pictures and kept files for each [`SHARE_DAYS`] days: about a
/// thousand record book pages.
pub const PICTURES_SHARE: u64 = 200 << 20;
/// A member's records for each [`SHARE_DAYS`] days. A busy writer makes a few
/// MB a year.
pub const RECORDS_SHARE: u64 = 16 << 20;
/// The most room kept for records at the end of the hub's limit.
pub const RECORDS_ROOM: u64 = 128 << 20;
/// How long a share lasts.
pub const SHARE_DAYS: u64 = 30;
/// The least one file counts against a share, so a share also bounds how many
/// files a device can make: 16,384 records in 30 days with the usual share.
pub const MIN_COUNTED: u64 = 1 << 10;

/// What a name holds, as far as a blind store can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Pictures,
    Records,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        if name.starts_with("blobs/") {
            Kind::Pictures
        } else {
            Kind::Records
        }
    }

    fn at(self) -> usize {
        match self {
            Kind::Pictures => 0,
            Kind::Records => 1,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Kind::Pictures => "pictures and kept files",
            Kind::Records => "records",
        }
    }
}

/// The shares a hub gives. Zero means no limit.
#[derive(Debug, Clone)]
pub struct Shares {
    pub pictures: u64,
    pub records: u64,
    /// Devices with no share, by the start of their channel key (the number
    /// `kibiina status` shows), for a backup job and the like.
    pub exempt: Vec<Vec<u8>>,
    /// Where the counts are kept. `None` keeps them in memory only.
    pub file: Option<PathBuf>,
}

impl Default for Shares {
    fn default() -> Self {
        Self {
            pictures: PICTURES_SHARE,
            records: RECORDS_SHARE,
            exempt: Vec::new(),
            file: None,
        }
    }
}

impl Shares {
    /// No shares at all.
    pub fn off() -> Self {
        Self {
            pictures: 0,
            records: 0,
            ..Self::default()
        }
    }

    /// The share of `kind` for this device. Zero means no limit.
    pub fn limit(&self, device: &[u8; 32], kind: Kind) -> u64 {
        if self.exempt.iter().any(|e| device.starts_with(e)) {
            return 0;
        }
        match kind {
            Kind::Pictures => self.pictures,
            Kind::Records => self.records,
        }
    }
}

/// An upload that has a place held and no name yet.
#[derive(Debug, Clone)]
struct Pending {
    device: [u8; 32],
    kind: Kind,
    bytes: u64,
    /// What is being sent. Two tries at the same thing are one upload.
    what: String,
}

#[derive(Default)]
struct Inner {
    /// For each device, what it stored on each day: `[pictures, records]`.
    days: BTreeMap<[u8; 32], BTreeMap<u64, [u64; 2]>>,
    /// Uploads in flight, or cut and waiting to be carried on. In memory only.
    pending: HashMap<String, Pending>,
}

impl Inner {
    /// Forget days older than a share lasts. A day from the future (a clock
    /// that was wrong) counts as today, so it ages out like any other.
    fn age(&mut self, today: u64) {
        for days in self.days.values_mut() {
            let ahead = days.split_off(&(today + 1));
            for v in ahead.into_values() {
                let t = days.entry(today).or_default();
                t[0] = t[0].saturating_add(v[0]);
                t[1] = t[1].saturating_add(v[1]);
            }
            days.retain(|d, _| d.saturating_add(SHARE_DAYS) > today);
        }
        self.days.retain(|_, d| !d.is_empty());
    }

    fn stored(&self, device: &[u8; 32], kind: Kind) -> u64 {
        self.days.get(device).map_or(0, |d| {
            d.values().fold(0u64, |n, v| n.saturating_add(v[kind.at()]))
        })
    }

    fn render(&self) -> String {
        let mut s = String::from("kibiina-shares 1\n");
        for (device, days) in &self.days {
            for (day, v) in days {
                s.push_str(&format!(
                    "{} {day} {} {}\n",
                    hex::encode(device),
                    v[0],
                    v[1]
                ));
            }
        }
        s
    }

    fn parse(text: &str) -> Option<Inner> {
        let mut lines = text.lines();
        if lines.next()? != "kibiina-shares 1" {
            return None;
        }
        let mut inner = Inner::default();
        for line in lines {
            let mut p = line.split(' ');
            let device = hex::decode_array::<32>(p.next()?).ok()?;
            let day: u64 = p.next()?.parse().ok()?;
            let pictures: u64 = p.next()?.parse().ok()?;
            let records: u64 = p.next()?.parse().ok()?;
            if p.next().is_some() {
                return None;
            }
            inner
                .days
                .entry(device)
                .or_default()
                .insert(day, [pictures, records]);
        }
        Some(inner)
    }
}

/// Today, as a count of days by this machine's clock.
pub(crate) fn today() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400)
}

/// What each device has used.
pub(crate) struct Ledger {
    path: Option<PathBuf>,
    inner: Mutex<Inner>,
}

impl Ledger {
    /// Read the counts. A damaged file is said and started again: a hub that
    /// will not start costs everyone their backup, a share costs a little disk.
    pub(crate) fn open(path: Option<PathBuf>) -> (Ledger, Option<&'static str>) {
        let mut warning = None;
        let inner = match path.as_ref().map(fs::read_to_string) {
            Some(Ok(t)) => Inner::parse(&t).unwrap_or_else(|| {
                warning =
                    Some("the count of what each device has used was damaged and starts again");
                Inner::default()
            }),
            Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => {
                warning = Some(
                    "the count of what each device has used could not be read and starts again",
                );
                Inner::default()
            }
            _ => Inner::default(),
        };
        let l = Ledger {
            path,
            inner: Mutex::new(inner),
        };
        (l, warning)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hold `bytes` of the device's share for the upload `key`. False when
    /// that would pass `limit`. `what` names the thing being sent: a second try
    /// that arrives while the first is still running (the answer was lost on a
    /// poor link) takes no more room, because only one of them can be kept.
    /// Each `key` still ends on its own, with [`Self::done`] or [`Self::forget`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hold(
        &self,
        key: &str,
        what: &str,
        device: &[u8; 32],
        kind: Kind,
        bytes: u64,
        limit: u64,
        today: u64,
    ) -> bool {
        let mut g = self.lock();
        g.age(today);
        let mut others: BTreeMap<&str, u64> = BTreeMap::new();
        for p in g.pending.values() {
            if p.device == *device && p.kind == kind && p.what != what {
                let n = others.entry(&p.what).or_default();
                *n = (*n).max(p.bytes);
            }
        }
        let held = others.values().fold(0u64, |n, b| n.saturating_add(*b));
        if g.stored(device, kind)
            .saturating_add(held)
            .saturating_add(bytes)
            > limit
        {
            return false;
        }
        g.pending.insert(
            key.to_string(),
            Pending {
                device: *device,
                kind,
                bytes,
                what: what.to_string(),
            },
        );
        true
    }

    /// The upload got its name: it counts for [`SHARE_DAYS`] days from today.
    /// An error means the count could not be saved. It is still held in memory.
    pub(crate) fn done(&self, key: &str, today: u64) -> io::Result<()> {
        let mut g = self.lock();
        let Some(p) = g.pending.remove(key) else {
            return Ok(());
        };
        g.age(today);
        let v = g
            .days
            .entry(p.device)
            .or_default()
            .entry(today)
            .or_default();
        v[p.kind.at()] = v[p.kind.at()].saturating_add(p.bytes);
        let Some(path) = &self.path else {
            return Ok(());
        };
        // Not `hub.tmp`: the roster beside it is saved through that name.
        let tmp = path.with_extension("shares.tmp");
        fs::write(&tmp, g.render())?;
        kibiina_sync::place::replace(&tmp, path)
    }

    /// The upload came to nothing.
    pub(crate) fn forget(&self, key: &str) {
        self.lock().pending.remove(key);
    }

    /// What the device has stored in the days that count, both kinds together.
    pub(crate) fn used_by(&self, device: &[u8; 32], today: u64) -> u64 {
        let mut g = self.lock();
        g.age(today);
        g.stored(device, Kind::Records)
            .saturating_add(g.stored(device, Kind::Pictures))
    }

    /// What is left of the device's share. Uploads in flight are not taken off,
    /// so that a device asking about its own cut upload is not told no.
    pub(crate) fn left(&self, device: &[u8; 32], kind: Kind, limit: u64, today: u64) -> u64 {
        let mut g = self.lock();
        g.age(today);
        limit.saturating_sub(g.stored(device, kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [1; 32];
    const B: [u8; 32] = [2; 32];
    const P: Kind = Kind::Pictures;

    fn memory() -> Ledger {
        Ledger::open(None).0
    }

    #[test]
    fn names_say_which_share_they_count_against() {
        assert_eq!(Kind::of("blobs/0011223344556677/aa"), Kind::Pictures);
        assert_eq!(Kind::of("0011223344556677/x/1-1.seg"), Kind::Records);
        assert_eq!(Kind::of("blobsx/a.ptr"), Kind::Records);
    }

    #[test]
    fn a_share_fills_and_each_device_and_kind_has_its_own() {
        let l = memory();
        assert!(l.hold("1", "1", &A, P, 60, 100, 10));
        l.done("1", 10).unwrap();
        assert!(!l.hold("2", "2", &A, P, 41, 100, 10));
        assert!(l.hold("2", "2", &A, P, 40, 100, 10));
        assert!(l.hold("3", "3", &A, Kind::Records, 100, 100, 10));
        assert!(l.hold("4", "4", &B, P, 100, 100, 10));
    }

    #[test]
    fn uploads_in_flight_count_and_one_carried_on_counts_once() {
        let l = memory();
        assert!(l.hold("big", "big", &A, P, 70, 100, 10));
        assert!(
            !l.hold("other", "other", &A, P, 70, 100, 10),
            "both would pass"
        );
        assert!(
            l.hold("big", "big", &A, P, 70, 100, 10),
            "the same one, carried on"
        );
        assert_eq!(l.left(&A, P, 100, 10), 100, "nothing is stored yet");
        l.forget("big");
        assert!(l.hold("other", "other", &A, P, 70, 100, 10));
    }

    #[test]
    fn a_second_try_at_the_same_upload_takes_no_more_room() {
        let l = memory();
        assert!(l.hold("try-1", "a", &A, P, 60, 130, 10));
        assert!(l.hold("other", "b", &A, P, 60, 130, 10));
        // The answer to the first try was lost and the phone sends it again
        // before the hub has finished with it.
        assert!(l.hold("try-2", "a", &A, P, 60, 130, 10));
        assert!(!l.hold("third", "c", &A, P, 60, 130, 10), "a and b fill it");
        // One try ending does not let go of the other's room.
        l.forget("try-1");
        assert!(!l.hold("third", "c", &A, P, 60, 130, 10));
        l.done("try-2", 10).unwrap();
        l.done("other", 10).unwrap();
        assert_eq!(l.left(&A, P, 130, 10), 10, "each was counted once");
    }

    #[test]
    fn a_share_comes_back_after_its_days() {
        let l = memory();
        assert!(l.hold("1", "1", &A, P, 100, 100, 10));
        l.done("1", 10).unwrap();
        assert!(!l.hold("2", "2", &A, P, 1, 100, 10 + SHARE_DAYS - 1));
        assert!(l.hold("2", "2", &A, P, 100, 100, 10 + SHARE_DAYS));
    }

    #[test]
    fn a_clock_that_ran_ahead_does_not_keep_a_device_out_for_good() {
        let l = memory();
        assert!(l.hold("1", "1", &A, P, 100, 100, 50_000));
        l.done("1", 50_000).unwrap();
        // The clock is put right: the upload counts from the true today.
        assert!(!l.hold("2", "2", &A, P, 1, 100, 20_000));
        assert!(l.hold("2", "2", &A, P, 100, 100, 20_000 + SHARE_DAYS));
    }

    #[test]
    fn the_counts_survive_a_restart_and_damage_starts_again() {
        let dir = std::env::temp_dir().join(format!("kib-share-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hub.shares");
        let (l, w) = Ledger::open(Some(path.clone()));
        assert!(w.is_none());
        assert!(l.hold("1", "1", &A, P, 30, 100, 10));
        l.done("1", 10).unwrap();
        let (again, w) = Ledger::open(Some(path.clone()));
        assert!(w.is_none());
        assert_eq!(again.left(&A, P, 100, 10), 70);
        for bad in [
            "",
            "kibiina-shares 1\nzz 1 2 3\n",
            "kibiina-shares 1\nshort\n",
        ] {
            fs::write(&path, bad).unwrap();
            let (l, w) = Ledger::open(Some(path.clone()));
            assert!(w.is_some(), "{bad:?}");
            assert_eq!(l.left(&A, P, 100, 10), 100);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_named_device_has_no_share() {
        let mut s = Shares::default();
        s.exempt.push(A[..8].to_vec());
        assert_eq!(s.limit(&A, P), 0);
        assert_eq!(s.limit(&B, P), PICTURES_SHARE);
        assert_eq!(s.limit(&B, Kind::Records), RECORDS_SHARE);
        assert_eq!(Shares::off().limit(&B, P), 0);
    }
}
