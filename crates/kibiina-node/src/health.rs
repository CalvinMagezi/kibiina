//! How safe the circle is, from what this device knows: who the copies are,
//! where they live, when each was last seen, and when a restore last worked.

use std::collections::BTreeMap;

use kibiina_backup::{Health, Level, Replica, Waiting, evaluate_for};
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::hlc::is_clock_suspect;
use kibiina_core::ids::DeviceId;
use kibiina_core::role::Role;

use crate::people::KIND_PLACE;
use crate::profile::{Profile, now_ms};

const DAY_MS: u64 = 86_400_000;
/// A device that has written nothing for this long writes one small heartbeat
/// entry when it syncs, so others can tell it is alive and syncing.
pub const HEARTBEAT_EVERY_MS: u64 = DAY_MS;
/// Entries of this kind are the heartbeat. The `kibiina.` prefix is reserved.
pub const HEARTBEAT_KIND: &str = kibiina_core::role::KIND_HEARTBEAT;
/// When this device last wrote, by its own clock.
pub(crate) const LAST_WRITE: &str = "last_write";

/// One line of `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    pub device: DeviceId,
    pub label: String,
    pub role: String,
    pub place: String,
    pub last_seen_ms: Option<u64>,
    pub is_me: bool,
    /// May not write (a reader). Still counted as a copy when seen.
    pub read_only: bool,
}

/// What one author's entries take up on this device (G-022).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRow {
    pub device: DeviceId,
    /// The member's label, or "removed" or "not added yet".
    pub label: String,
    pub entries: u64,
    pub bytes: u64,
    /// The part of it that does not count: not allowed to write, or only
    /// heartbeats from a reader.
    pub uncounted_bytes: u64,
    /// Entries this device turned away because the author used up its limit.
    pub refused: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub health: Health,
    pub rows: Vec<StatusRow>,
    pub last_restore_ms: Option<u64>,
    /// Whether this device is one that should test the eight words: an admin.
    /// Others are not asked, since the words are not theirs to hold (G-292).
    pub tests_restore: bool,
    pub now_ms: u64,
    /// Biggest first.
    pub storage: Vec<StorageRow>,
    /// How the last open went: fast from the note, or checking everything.
    pub opened: crate::snapshot::OpenReport,
}

fn be(v: &[u8]) -> Option<u64> {
    Some(u64::from_be_bytes(v.try_into().ok()?))
}

impl Profile {
    /// The number of forks this device has seen: two different entries from one
    /// device at the same seq, which means a device key was copied (S27).
    pub fn fork_count(&self) -> Result<usize, Error> {
        Ok(self.need_circle()?.log().forks().len())
    }

    /// Tell the report how many sealed pieces of pictures are on this device and
    /// in no store yet. The browser app and the folder keeper know; the circle
    /// does not. Not kept between runs: ask again each time.
    pub fn set_waiting(&mut self, waiting: Waiting) {
        self.waiting = waiting;
    }

    /// Name where a device lives ("farm", "home", "offsite"): places are the
    /// owner's words. Noted here, and said in the circle when this device may
    /// (its own place, or any as an admin). `who` is the start of the id, or
    /// `me`.
    pub fn set_place(&mut self, who: &str, place: &str) -> Result<DeviceId, Error> {
        let target = if who == "me" {
            self.device_id()
        } else {
            let who = who.to_lowercase();
            let hits: Vec<DeviceId> = self
                .need_circle()?
                .state()
                .members
                .keys()
                .filter(|d| !who.is_empty() && d.to_hex().starts_with(&who))
                .copied()
                .collect();
            let [t] = hits[..] else {
                return Err(Error::Refused("no single member starts with that"));
            };
            t
        };
        self.store
            .kv_set(&format!("place/{}", target.to_hex()), place.as_bytes())?;
        let mine = target == self.device_id() || self.is_admin();
        if mine && self.circle().is_some() && self.may_write(KIND_PLACE) {
            let said = format!("{}\n{place}", target.to_hex());
            self.write_entry(EntryClass::Data, KIND_PLACE, said.as_bytes())?;
        }
        Ok(target)
    }

    /// Remember when each member's newest entry was first seen to move.
    pub(crate) fn note_heads_seen(&mut self) -> Result<(), Error> {
        let now = now_ms();
        let heads: Vec<(DeviceId, u64)> = {
            let c = self.need_circle()?;
            c.log()
                .authors()
                .map(|a| (*a, c.log().head_seq(a)))
                .collect()
        };
        for (a, seq) in heads {
            let key = format!("seen/{}", a.to_hex());
            let old = self.store.kv_get(&key)?.and_then(|v| be(v.get(..8)?));
            if old.is_none_or(|s| seq > s) {
                let mut v = seq.to_be_bytes().to_vec();
                v.extend(now.to_be_bytes());
                self.store.kv_set(&key, &v)?;
            }
        }
        Ok(())
    }

    /// If this device can write and has been quiet for a day, say so with one
    /// tiny entry, so health can tell a quiet device from a lost one.
    pub(crate) fn maybe_heartbeat(&mut self) -> Result<(), Error> {
        let me = self.device_id();
        let now = now_ms();
        let c = self.need_circle()?;
        let Some(m) = c.state().members.get(&me) else {
            return Ok(());
        };
        let chain = c.log().chain(&me);
        let next = chain.len() as u64 + 1;
        // Every member may send a heartbeat, a reader too: that is how a
        // read-only copy is seen to be alive (G-031).
        let may = m.role_at(next).is_some();
        // A time later than now means the date was wrong then: say hello.
        let last = self
            .store
            .kv_get(LAST_WRITE)?
            .and_then(|v| be(&v))
            .or_else(|| chain.last().map(|e| e.header.hlc.wall_ms));
        let quiet = last.is_none_or(|t| t > now || now - t >= HEARTBEAT_EVERY_MS);
        // A device admitted while a key change was in flight holds no key of the
        // current epoch until the next rotation reaches it (ADR-0030). It cannot
        // write yet, and that must not stop its sync.
        if may && quiet && self.writing_key().is_ok() {
            self.write_entry(EntryClass::Data, HEARTBEAT_KIND, b"")?;
        }
        Ok(())
    }

    /// What a person should know that the count of copies does not say: keys
    /// this device is owed (G-254), records that can never be opened (G-019),
    /// and records dated far ahead of this device's clock (G-136).
    fn warnings(&self, now: u64) -> Result<Vec<String>, Error> {
        let c = self.need_circle()?;
        let st = c.state();
        let me = self.device_id();
        let name = |d: &DeviceId| {
            st.members
                .get(d)
                .map_or_else(|| "an unknown device".to_string(), |m| m.label.clone())
        };
        let mut out = Vec::new();
        let owed = self.owed_keys();
        if owed {
            let told = st.gaps().iter().any(|(d, _)| *d == me);
            out.push(if told {
                "some records are still closed to this device: an admin needs to sync".to_string()
            } else {
                "a key sent to this device does not work: another admin needs to sync".to_string()
            });
        }
        let mut damaged: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut ahead: BTreeMap<DeviceId, usize> = BTreeMap::new();
        for a in c.log().authors() {
            for e in c.log().chain(a) {
                let h = &e.header;
                // Every key of its epoch is here and none opens it.
                if c.log().pending().contains(&e.id)
                    && c.log().has_key(h.epoch)
                    && !st.lacks(&me, h.epoch)
                    && !owed
                {
                    *damaged.entry(*a).or_default() += 1;
                }
                if is_clock_suspect(now, h.hlc) {
                    *ahead.entry(*a).or_default() += 1;
                }
            }
        }
        for (a, n) in damaged {
            out.push(format!(
                "{n} record(s) from {} cannot be opened: they were damaged when written",
                name(&a)
            ));
        }
        for (a, n) in ahead {
            out.push(format!(
                "{n} record(s) from {} are dated more than a day ahead: check the date and time on that device, and on this one",
                name(&a)
            ));
        }
        // Some of the circle is out of sight until this device updates.
        out.extend(self.newer_note()?);
        Ok(out)
    }

    /// The health of the circle as this device sees it.
    pub fn status(&self) -> Result<Report, Error> {
        self.status_at(now_ms())
    }

    /// The same, judged as of a given moment. Tests use it to look ahead.
    pub fn status_at(&self, now: u64) -> Result<Report, Error> {
        let c = self.need_circle()?;
        let me = self.device_id();
        let last_sync = self.store.kv_get("last_sync")?.and_then(|v| be(&v));
        let last_restore = self.store.kv_get("restore_test")?.and_then(|v| be(&v));
        let places = self.places()?;
        let mut rows = Vec::new();
        let mut replicas = Vec::new();
        for (d, m) in &c.state().members {
            if m.recovery || m.is_removed() {
                continue;
            }
            let place = places
                .get(d)
                .cloned()
                .unwrap_or_else(|| "unnamed".to_string());
            let seen = if *d == me {
                last_sync
            } else {
                self.store
                    .kv_get(&format!("seen/{}", d.to_hex()))?
                    .and_then(|v| be(v.get(8..16)?))
            };
            let read_only = m.current_role() == Role::Reader;
            replicas.push(Replica {
                label: m.label.clone(),
                location: place.clone(),
                last_synced_ms: seen,
                read_only,
            });
            rows.push(StatusRow {
                device: *d,
                label: m.label.clone(),
                role: m.current_role().as_str().to_string(),
                place,
                last_seen_ms: seen,
                is_me: *d == me,
                read_only,
            });
        }
        let tests_restore = c
            .state()
            .members
            .get(&me)
            .is_some_and(|m| !m.is_removed() && m.current_role() == Role::Admin);
        let mut health = evaluate_for(now, &replicas, last_restore, &self.waiting, tests_restore);
        let mut storage: Vec<StorageRow> = c
            .storage_report()
            .into_iter()
            .map(|(d, u)| StorageRow {
                device: d,
                label: match c.state().members.get(&d) {
                    Some(m) if m.is_removed() => "removed".to_string(),
                    Some(m) => m.label.clone(),
                    None => "not added yet".to_string(),
                },
                entries: u.entries,
                bytes: u.bytes,
                uncounted_bytes: u.uncounted_bytes,
                refused: u.refused,
            })
            .collect();
        storage.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.device.cmp(&b.device)));
        for why in self.warnings(now)? {
            if health.level == Level::Green {
                health.level = Level::Amber;
            }
            health.reasons.push(why);
        }
        for s in storage.iter().filter(|s| s.refused > 0) {
            health.reasons.push(format!(
                "this device stopped keeping entries from {}: {} turned away after the limit",
                s.label, s.refused
            ));
        }
        Ok(Report {
            health,
            rows,
            last_restore_ms: last_restore,
            tests_restore,
            now_ms: now,
            storage,
            opened: self.opened,
        })
    }
}
