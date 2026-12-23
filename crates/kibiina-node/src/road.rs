//! The secret the circle holds for its hubs (ADR-0043). Extra methods on
//! [`Profile`].
//!
//! A removed device keeps the link line, so after a removal an admin device
//! draws a new secret and writes it into the circle as an ordinary data record,
//! sealed under the new epoch's key, which the removed device never gets. The
//! protocol does not read it (ADR-0004); the hub command does.

use std::collections::BTreeSet;

use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::ids::{DeviceId, EntryId};
use kibiina_core::membership::Member;

use crate::profile::{Profile, random32};

/// The record's kind. Kinds that start `kibiina.` are not shown in `list`.
pub const KIND_HUB_SECRET: &str = "kibiina.hub.secret";

const MAGIC: &str = "hub-secret/1";
/// Set when a new secret is wanted although no removal calls for one.
const DUE: &str = "hub_secret_due";

/// The secret the circle holds now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubSecret {
    /// The record it came from, so a device takes each one once.
    pub entry: EntryId,
    pub secret: [u8; 32],
    /// How many removed devices it was drawn after.
    pub removals: u64,
}

fn encode(secret: &[u8; 32], removed: &BTreeSet<DeviceId>) -> Vec<u8> {
    let mut s = format!("{MAGIC}\nsecret {}\n", hex::encode(secret));
    for d in removed {
        s.push_str(&format!("removed {}\n", hex::encode(&d.0)));
    }
    s.into_bytes()
}

fn decode(payload: &[u8]) -> Option<([u8; 32], BTreeSet<DeviceId>)> {
    let text = std::str::from_utf8(payload).ok()?;
    let mut lines = text.lines();
    if lines.next()? != MAGIC {
        return None;
    }
    let secret = hex::decode_array::<32>(lines.next()?.strip_prefix("secret ")?).ok()?;
    let mut removed = BTreeSet::new();
    for line in lines {
        let id = hex::decode_array::<32>(line.strip_prefix("removed ")?).ok()?;
        removed.insert(DeviceId(id));
    }
    Some((secret, removed))
}

impl Profile {
    /// The record that counts: written by an admin who is still one, drawn
    /// after the most removals, and the newest of those. Only devices that
    /// really are removed count, so a record that names others gains nothing.
    fn hub_secret_record(&self) -> Option<(HubSecret, BTreeSet<DeviceId>)> {
        let c = self.circle()?;
        let st = c.state();
        let (_, found) = c.newest_valid(usize::MAX, |e| {
            e.header.class == EntryClass::Data
                && e.header.kind == KIND_HUB_SECRET
                && st.is_healer(&e.header.author)
        });
        found
            .into_iter()
            .filter_map(|e| {
                let (secret, mut removed) = decode(c.log().payload(&e.id)?)?;
                removed.retain(|d| st.members.get(d).is_some_and(Member::is_removed));
                Some((e, secret, removed))
            })
            .max_by_key(|(e, _, removed)| (removed.len(), e.order_key()))
            .map(|(e, secret, removed)| {
                let found = HubSecret {
                    entry: e.id,
                    secret,
                    removals: removed.len() as u64,
                };
                (found, removed)
            })
    }

    /// The secret the circle holds for its hubs, if it has ever drawn one.
    pub fn hub_secret(&self) -> Option<HubSecret> {
        self.hub_secret_record().map(|(s, _)| s)
    }

    /// May this device write a new one? Only an admin may.
    pub fn may_write_hub_secret(&self) -> bool {
        let me = self.device_id();
        self.circle().is_some_and(|c| c.state().is_healer(&me))
    }

    /// Ask for a new secret at the next sync, whatever the circle holds.
    pub fn ask_new_hub_secret(&mut self) -> Result<(), Error> {
        self.store.kv_set(DUE, &[1])
    }

    /// Write a new secret if a removal is not covered by the one the circle
    /// holds, or if one was asked for. True if it wrote one.
    pub(crate) fn renew_hub_secret(&mut self) -> Result<bool, Error> {
        if !self.may_write_hub_secret() {
            return Ok(false);
        }
        let asked = self.store.kv_get(DUE)?.is_some_and(|v| !v.is_empty());
        let removed: BTreeSet<DeviceId> = {
            let st = self.need_circle()?.state();
            // While a removed device still holds the current key (ADR-0030),
            // a record sealed now could be opened by it: wait for the heal.
            if !st.exposed().is_empty() {
                return Ok(false);
            }
            st.members
                .iter()
                .filter(|(_, m)| m.is_removed())
                .map(|(d, _)| *d)
                .collect()
        };
        if !asked {
            let covered = self
                .hub_secret_record()
                .is_some_and(|(_, had)| removed.is_subset(&had));
            if removed.is_empty() || covered {
                return Ok(false);
            }
        }
        if self.writing_key().is_err() {
            return Ok(false); // this device lacks the current key
        }
        let payload = encode(&random32(), &removed);
        self.write_entry(EntryClass::Data, KIND_HUB_SECRET, &payload)?;
        self.store.kv_set(DUE, &[])?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_reads_back_and_junk_does_not() {
        let removed: BTreeSet<DeviceId> = [DeviceId([2; 32]), DeviceId([1; 32])].into();
        let p = encode(&[7; 32], &removed);
        assert_eq!(decode(&p), Some(([7; 32], removed)));
        assert_eq!(decode(b"hub-secret/1\n"), None);
        assert_eq!(decode(b"hub-secret/2\nsecret 00\n"), None);
        let mut bad = encode(&[7; 32], &BTreeSet::new());
        bad.extend_from_slice(b"more\n");
        assert_eq!(decode(&bad), None);
    }
}
