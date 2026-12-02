//! How safe the circle is, from what this device knows: who the copies are,
//! where they live, when each was last seen, and when a restore last worked.

use kibiina_backup::{Health, Replica, evaluate};
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::DeviceId;

use crate::profile::{Profile, now_ms};

const DAY_MS: u64 = 86_400_000;
/// A device that has written nothing for this long writes one small heartbeat
/// entry when it syncs, so others can tell it is alive and syncing.
pub const HEARTBEAT_EVERY_MS: u64 = DAY_MS;
/// Entries of this kind are the heartbeat. The `kibiina.` prefix is reserved.
pub const HEARTBEAT_KIND: &str = "kibiina.heartbeat";

/// One line of `status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    pub device: DeviceId,
    pub label: String,
    pub role: String,
    pub place: String,
    pub last_seen_ms: Option<u64>,
    pub is_me: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub health: Health,
    pub rows: Vec<StatusRow>,
    pub last_restore_ms: Option<u64>,
    pub now_ms: u64,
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

    /// Name where a device lives ("farm", "home", "offsite"). A note on this
    /// device only: places are the owner's words. `who` is the start of the id,
    /// or `me`.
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
                return Err(Error::BadEncoding("no single member starts with that"));
            };
            t
        };
        self.store
            .kv_set(&format!("place/{}", target.to_hex()), place.as_bytes())?;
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
        let may = m
            .role_at(next)
            .is_some_and(|r| r.can_write_kind(&[], HEARTBEAT_KIND));
        let quiet = chain
            .last()
            .is_none_or(|e| now.saturating_sub(e.header.hlc.wall_ms) >= HEARTBEAT_EVERY_MS);
        if may && quiet {
            self.write_entry(EntryClass::Data, HEARTBEAT_KIND, b"")?;
        }
        Ok(())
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
        let mut rows = Vec::new();
        let mut replicas = Vec::new();
        for (d, m) in &c.state().members {
            if m.recovery || m.is_removed() {
                continue;
            }
            let place = self
                .store
                .kv_get(&format!("place/{}", d.to_hex()))?
                .map_or_else(
                    || "unnamed".to_string(),
                    |p| String::from_utf8_lossy(&p).into_owned(),
                );
            let seen = if *d == me {
                last_sync
            } else {
                self.store
                    .kv_get(&format!("seen/{}", d.to_hex()))?
                    .and_then(|v| be(v.get(8..16)?))
            };
            replicas.push(Replica {
                label: m.label.clone(),
                location: place.clone(),
                last_synced_ms: seen,
            });
            rows.push(StatusRow {
                device: *d,
                label: m.label.clone(),
                role: m.current_role().as_str().to_string(),
                place,
                last_seen_ms: seen,
                is_me: *d == me,
            });
        }
        Ok(Report {
            health: evaluate(now, &replicas, last_restore),
            rows,
            last_restore_ms: last_restore,
            now_ms: now,
        })
    }
}
