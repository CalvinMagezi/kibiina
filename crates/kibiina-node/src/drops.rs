//! Keys a member is owed (ADR-0039): whether this device misses one, leaving
//! missing keys where another member can find them, and taking the ones left
//! for this device. Extra methods on [`Profile`].

use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_core::membership::{Control, KIND_CREATE, KeyCheck, MAX_CARRY_KEYS};
use kibiina_core::seal::{key_check, open_payload};
use kibiina_crypto::{OsEntropy, Suite};
use kibiina_sync::{BlindStore, Keys};

use crate::profile::{Profile, now_ms};

/// How often a drop that was already left is offered to the store again, in
/// case the store lost it.
const LEAVE_AGAIN_MS: u64 = 86_400_000;

/// Epoch keys sealed to one device, as a control entry carries them.
type SealedKeys = Vec<(Epoch, Vec<u8>)>;

impl Profile {
    /// The check of a key, as an entry of this circle names it.
    pub(crate) fn check_of(&self, epoch: Epoch, key: &[u8; 32]) -> Result<[u8; 32], Error> {
        let c = self.need_circle()?;
        Ok(key_check(&Suite::default().hasher, &c.id(), epoch, key))
    }

    /// `sealed_keys` and their checks, for a `member.add` or a carry.
    pub(crate) fn seal_keys(
        &self,
        recipient: &[u8],
        keys: &[(Epoch, [u8; 32])],
    ) -> Result<(SealedKeys, Vec<KeyCheck>), Error> {
        let mut sealed = Vec::with_capacity(keys.len());
        let mut checks = Vec::with_capacity(keys.len());
        for (e, k) in keys {
            sealed.push((*e, crate::profile::seal_to(recipient, k)?));
            checks.push(self.check_of(*e, k)?);
        }
        Ok((sealed, checks))
    }

    /// The control payload that hands `keys` to `device`.
    pub(crate) fn carry_for(
        &self,
        device: DeviceId,
        agreement: &[u8],
        keys: &[(Epoch, [u8; 32])],
    ) -> Result<Control, Error> {
        let (sealed_keys, checks) = self.seal_keys(agreement, keys)?;
        Ok(Control::Carry {
            device,
            sealed_keys,
            checks,
        })
    }

    /// Is this device a member that misses a key it should have? Either the
    /// circle says nobody gave it one, or it was sent something that is not
    /// that key (G-252).
    pub(crate) fn owed_keys(&self) -> bool {
        let Some(c) = self.circle() else {
            return false;
        };
        let st = c.state();
        let me = self.device_id();
        if st.members.get(&me).is_none_or(|m| m.is_removed()) {
            return false;
        }
        let Some(first) = st.floor.get(&me) else {
            return false;
        };
        (first.0..=st.epoch.0).map(Epoch).any(|e| {
            if st.lacks(&me, e) {
                return true;
            }
            match st.rotations.get(&e) {
                Some(list) => list.iter().filter_map(|r| r.check).any(|want| {
                    !self
                        .keys
                        .all(&e)
                        .iter()
                        .any(|k| self.check_of(e, k).is_ok_and(|got| got == want))
                }),
                None => !self.keys.contains_key(&e),
            }
        })
    }

    /// Should this device look for keys left for it, given that `held` entries
    /// are waiting for ones before them?
    pub(crate) fn wants_drop(&self, held: u32) -> bool {
        held > 0 || self.owed_keys()
    }

    /// This device's own drop directory.
    pub(crate) fn my_drop_tag(&self) -> Result<String, Error> {
        let c = self.need_circle()?;
        Ok(kibiina_sync::drop_tag(
            &Suite::default().hasher,
            &c.id(),
            &self.device.agreement,
        ))
    }

    /// The keys left for this device that it does not hold yet. They are only
    /// a hint until [`Profile::confirm_keys`] has seen them borne out.
    pub(crate) fn read_drops(&self, store: &dyn BlindStore) -> Result<Keys, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let found = kibiina_sync::find_key_drops(
            store,
            &suite.boxes,
            &self.my_drop_tag()?,
            &self.device.secret,
            &c.id(),
        )
        .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(found
            .iter()
            .filter(|(e, k)| !self.keys.contains(e, k))
            .map(|(e, k)| (*e, *k))
            .collect())
    }

    /// Keep the hinted keys that this device's own log bears out: a rotation
    /// that names the key's check, or, for the first epoch, the genesis opening
    /// under it. True if any was new. This also repairs a carry that sealed the
    /// wrong key (G-252).
    pub(crate) fn confirm_keys(&mut self, hints: &Keys) -> Result<bool, Error> {
        let suite = Suite::default();
        let mut proven = Vec::new();
        {
            let c = self.need_circle()?;
            let st = c.state();
            let me = self.device_id();
            let first = st.floor.get(&me).copied().unwrap_or(Epoch(0));
            for (e, k) in hints {
                if *e < first {
                    continue; // history this device was not given
                }
                let named = st.rotations.get(e).is_some_and(|list| {
                    let check = self.check_of(*e, k).ok();
                    list.iter().any(|r| r.check.is_some() && r.check == check)
                });
                let opens_genesis = *e == Epoch(0)
                    && c.log().replay().iter().any(|en| {
                        en.header.kind == KIND_CREATE && open_payload(&suite.aead, k, en).is_ok()
                    });
                if named || opens_genesis {
                    proven.push((*e, *k));
                }
            }
        }
        let mut learned = false;
        for (e, k) in proven {
            learned |= self.learn_key(e, k)?;
        }
        Ok(learned)
    }

    /// For each member that was not given a key by the genesis, an add or a
    /// rotation, leave the ones this device holds where that member will find
    /// them (G-250). Only an admin does. `always` writes them even if this
    /// device did so lately, for a bundle.
    pub(crate) fn leave_keys(&self, store: &dyn BlindStore, always: bool) -> Result<(), Error> {
        let suite = Suite::default();
        let me = self.device_id();
        let c = self.need_circle()?;
        let st = c.state();
        if st.uncarried.is_empty() || !st.is_healer(&me) {
            return Ok(());
        }
        let mut work = Vec::new();
        for (device, missing) in &st.uncarried {
            let Some(member) = st.members.get(device) else {
                continue;
            };
            let mut keys: Vec<(Epoch, [u8; 32])> = Vec::new();
            for e in missing.iter().rev() {
                for k in self.keys.all(e) {
                    let check = self.check_of(*e, k)?;
                    // Where rotations name their keys, leave only the ones this
                    // member was not sealed to.
                    let wanted = match st.rotations.get(e) {
                        Some(list) if list.iter().any(|r| r.check.is_some()) => list
                            .iter()
                            .any(|r| r.check == Some(check) && !r.recipients.contains(device)),
                        _ => true,
                    };
                    if wanted {
                        keys.push((*e, k.to_owned()));
                    }
                }
            }
            keys.truncate(MAX_CARRY_KEYS);
            if keys.is_empty() {
                continue;
            }
            let checks = keys
                .iter()
                .map(|(e, k)| self.check_of(*e, k))
                .collect::<Result<Vec<_>, _>>()?;
            let tag = kibiina_sync::drop_tag(&suite.hasher, &c.id(), &member.agreement);
            let name = kibiina_sync::drop_name(&suite.hasher, &tag, &checks);
            work.push((name, member.agreement.clone(), keys));
        }
        let circle = c.id();
        let now = now_ms();
        for (name, agreement, keys) in work {
            // Noted for each place, so a second copy is not left out (G-413).
            let note = format!("left/{}/{name}", store.place());
            let lately = self
                .store
                .kv_get(&note)?
                .and_then(|v| v.get(..8).and_then(|b| b.try_into().ok()))
                .map(u64::from_be_bytes)
                .is_some_and(|t| now.saturating_sub(t) < LEAVE_AGAIN_MS);
            if lately && !always {
                continue;
            }
            kibiina_sync::publish_key_drop(
                store,
                &name,
                &suite.boxes,
                &agreement,
                &circle,
                &keys.into_iter().collect(),
                &OsEntropy,
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
            if !always {
                self.store.kv_set(&note, &now.to_be_bytes())?;
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use kibiina_core::entry::EntryClass;
    use kibiina_core::membership::Control;
    use kibiina_core::role::Role;
    use kibiina_sync::DirBlindStore;

    use super::*;
    use crate::profile::random32;

    static N: AtomicU32 = AtomicU32::new(0);

    /// G-252. A carry that seals the wrong key under the right check is refused
    /// by the member, which says so, and the key left by an admin repairs it.
    #[test]
    fn a_wrong_carried_key_is_refused_said_and_repaired() {
        let root = std::env::temp_dir().join(format!(
            "kibiina-wrongkey-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let folder = root.join("shared");
        let open = |n: &str| Profile::open(&root.join(n), n).unwrap();
        let mut owner = open("owner");
        owner.init("farm").unwrap();
        owner.set_folder(&folder).unwrap();
        let mut manager = open("manager");
        let invite = owner
            .invite(&manager.join_request_code(), Role::Admin, &[])
            .unwrap();
        manager.join(&invite, Some(&folder)).unwrap();
        owner.sync().unwrap();
        manager.sync().unwrap();

        // A removal the manager does not hear of before it admits a phone.
        let second = {
            let mut p = open("second");
            let invite = owner
                .invite(&p.join_request_code(), Role::Writer, &[])
                .unwrap();
            p.join(&invite, Some(&folder)).unwrap();
            owner.sync().unwrap();
            manager.sync().unwrap();
            p
        };
        let gone = second.device_id().to_hex()[..12].to_string();
        owner.remove(&gone).unwrap();
        let mut late = open("late");
        let invite = manager
            .invite(&late.join_request_code(), Role::Writer, &[])
            .unwrap();
        late.join(&invite, Some(&folder)).unwrap();
        let bundle = manager.export().unwrap();
        owner.import(&bundle).unwrap();
        late.import(&bundle).unwrap();

        // The owner carries a key that is not the key, naming the right one.
        let epoch = owner.need_circle().unwrap().state().epoch;
        let real = owner.key_at(epoch).unwrap();
        let agreement = late.device.agreement.clone();
        let carry = Control::Carry {
            device: late.device_id(),
            sealed_keys: vec![(
                epoch,
                crate::profile::seal_to(&agreement, &random32()).unwrap(),
            )],
            checks: vec![owner.check_of(epoch, &real).unwrap()],
        };
        let signer = kibiina_crypto::Ed25519Signer::from_seed(owner.device.seed);
        owner
            .write_entry_at(
                &signer,
                EntryClass::Control,
                carry.kind(),
                &carry.encode(),
                Some(Epoch(0)),
            )
            .unwrap();
        owner.add("note", "after the removal").unwrap();
        owner.sync().unwrap();
        let _ = std::fs::remove_dir_all(folder.join(late.my_drop_tag().unwrap()));
        late.sync().unwrap();
        assert!(late.owed_keys());
        let why = late.status().unwrap().health.reasons.join("; ");
        assert!(why.contains("does not work"), "{why}");

        owner
            .leave_keys(&DirBlindStore::new(&folder), true)
            .unwrap();
        late.sync().unwrap();
        assert!(!late.owed_keys());
        assert!(
            late.list()
                .unwrap()
                .iter()
                .any(|r| r.text == "after the removal")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
