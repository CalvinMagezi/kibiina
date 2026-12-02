//! Starting a circle with a recovery phrase, taking a member out, and coming
//! back from nothing (spec 06). Extra methods on [`Profile`].

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_backup::words;
use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Hasher, KeyAgreement, Signer};
use kibiina_core::entry::{EntryClass, Header};
use kibiina_core::error::Error;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, Epoch};
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::recovery::{self, Argon};
use kibiina_crypto::{Ed25519Signer, OsEntropy, Suite};
use kibiina_sync::{BlindStore, DirBlindStore};

use crate::profile::{Created, Device, Profile, now_ms, random32};

static TEMP_N: AtomicU32 = AtomicU32::new(0);

/// What a restore found, in numbers a person can check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    pub circle: CircleId,
    pub entries: usize,
    /// The wall time of the newest entry restored: compare it with when the
    /// last record was really written to see how far behind the store was (S26).
    pub newest_ms: Option<u64>,
    /// Hash of the history before this device added itself.
    pub state_hash: [u8; 32],
}

/// What `restore-test` found.
#[derive(Debug, Clone, PartialEq)]
pub struct RestoreTest {
    pub equal: bool,
    pub live_entries: usize,
    pub restored_entries: usize,
    /// Entries the live device holds that the restore did not get.
    pub missing: usize,
    pub extra: usize,
    pub seconds: f64,
}

impl Profile {
    /// Use different Argon2 settings for the recovery phrase. For tests only:
    /// a real circle must use the same settings to restore as to create.
    pub fn use_argon_for_tests(&mut self, a: Argon) {
        self.argon = a;
    }

    /// Start a new circle with this device as its owner and admin. The recovery
    /// phrase is made here, returned once, and never stored.
    pub fn init(&mut self, tag: &str) -> Result<Created, Error> {
        if self.circle.is_some() {
            return Err(Error::BadEncoding("this device is already in a circle"));
        }
        let suite = Suite::default();
        let epoch_key = random32();
        let mut entropy = [0u8; words::PHRASE_BYTES];
        kibiina_core::crypto::Entropy::fill(&OsEntropy, &mut entropy);
        let phrase: Vec<String> = words::encode(&entropy)
            .into_iter()
            .map(String::from)
            .collect();
        let rk = recovery::derive(&entropy, self.argon);
        let recovery = Device::from_secrets(rk.signing_seed, rk.agreement_secret);
        let create = Control::Create {
            tag: tag.to_string(),
            creator_agreement: self.device.agreement,
            recovery: recovery.signer.device_id(),
            recovery_agreement: recovery.agreement,
            sealed_keys: vec![
                (
                    self.device_id(),
                    suite
                        .boxes
                        .seal_to(&self.device.agreement, &epoch_key, &OsEntropy),
                ),
                (
                    recovery.signer.device_id(),
                    suite
                        .boxes
                        .seal_to(&recovery.agreement, &epoch_key, &OsEntropy),
                ),
            ],
        };
        let header = Header {
            circle: CircleId([0; 32]),
            author: self.device_id(),
            seq: 1,
            prev: None,
            epoch: Epoch(0),
            class: EntryClass::Control,
            hlc: HlcClock::new().tick(now_ms()),
            control_head: None,
            kind: create.kind().to_string(),
            schema: 1,
        };
        let genesis = seal_entry(
            &suite.hasher,
            &self.device.signer,
            &suite.aead,
            &OsEntropy,
            &epoch_key,
            header,
            &create.encode(),
        )?;
        let circle = circle_id_of(&suite.hasher, &genesis.id);
        self.store.kv_set("circle", &circle.0)?;
        self.circle = Some(Circle::new(circle));
        self.learn_key(Epoch(0), epoch_key)?;
        self.circle_mut()?
            .ingest(&suite.crypto(), now_ms(), genesis)?;
        self.persist_new()?;
        Ok(Created {
            circle,
            device: self.device_id(),
            words: phrase,
        })
    }

    /// Learn epoch keys that control entries addressed to this device carry:
    /// a key change after a removal, or the keys of an add. True if any was new.
    pub(crate) fn refresh_keys(&mut self) -> Result<bool, Error> {
        let suite = Suite::default();
        let me = self.device_id();
        let mut found: Vec<(Epoch, [u8; 32])> = Vec::new();
        {
            let c = self.need_circle()?;
            for e in c.log().replay() {
                if e.header.class != EntryClass::Control || c.status(&e.id) != Some(Status::Valid) {
                    continue;
                }
                let Some(p) = c.log().payload(&e.id) else {
                    continue;
                };
                let open = |sealed: &[u8]| -> Option<[u8; 32]> {
                    suite
                        .boxes
                        .open_sealed(&self.device.secret, sealed)?
                        .try_into()
                        .ok()
                };
                match Control::decode(&e.header.kind, p) {
                    Ok(Control::Rotate {
                        new_epoch,
                        sealed_keys,
                    }) if !self.keys.contains_key(&new_epoch) => {
                        if let Some((_, b)) = sealed_keys.iter().find(|(d, _)| *d == me) {
                            if let Some(k) = open(b) {
                                found.push((new_epoch, k));
                            }
                        }
                    }
                    Ok(Control::Add {
                        device,
                        sealed_keys,
                        ..
                    }) if device == me => {
                        for (epoch, b) in sealed_keys {
                            if !self.keys.contains_key(&epoch) {
                                if let Some(k) = open(&b) {
                                    found.push((epoch, k));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let learned = !found.is_empty();
        for (e, k) in found {
            self.learn_key(e, k)?;
        }
        Ok(learned)
    }

    /// The recovery member's public agreement key, from the genesis.
    fn recovery_public(&self) -> Result<[u8; 32], Error> {
        self.need_circle()?
            .state()
            .members
            .values()
            .find(|m| m.recovery)
            .map(|m| m.agreement)
            .ok_or(Error::BadEncoding("the circle has no recovery member yet"))
    }

    /// Write the recovery pointer for the newest epoch, if the store lacks it.
    pub(crate) fn publish_pointer(&self, store: &dyn BlindStore) -> Result<(), Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        if c.state().genesis.is_none() {
            return Ok(()); // the genesis has not arrived, so there is nothing to point at
        }
        kibiina_sync::publish_pointer(
            store,
            &suite.hasher,
            &suite.boxes,
            &self.recovery_public()?,
            &c.id(),
            &self.keys,
            &OsEntropy,
        )
        .map(|_| ())
        .map_err(|e| Error::Storage(e.to_string()))
    }

    /// Take a member out: remove it with a pin, then change the epoch key and
    /// seal the new one to everyone who is left. `who` is the start of its id.
    pub fn remove(&mut self, who: &str) -> Result<DeviceId, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let who = who.trim().to_lowercase();
        let hits: Vec<DeviceId> = c
            .state()
            .members
            .keys()
            .filter(|d| d.to_hex().starts_with(&who) && !who.is_empty())
            .copied()
            .collect();
        let [target] = hits[..] else {
            return Err(Error::BadEncoding(if hits.is_empty() {
                "no member starts with that"
            } else {
                "more than one member starts with that: type more of it"
            }));
        };
        let pin = c.log().head_seq(&target);
        let new_epoch = Epoch(c.state().epoch.0 + 1);
        let remaining: Vec<(DeviceId, [u8; 32])> = c
            .state()
            .members
            .iter()
            .filter(|(d, m)| **d != target && !m.is_removed())
            .map(|(d, m)| (*d, m.agreement))
            .collect();
        let new_key = random32();
        let rm = Control::Remove {
            device: target,
            pin,
            new_epoch,
        };
        let e = self.write_entry(EntryClass::Control, rm.kind(), &rm.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::BadEncoding(why));
        }
        let rot = Control::Rotate {
            new_epoch,
            sealed_keys: remaining
                .iter()
                .map(|(d, agreement)| (*d, suite.boxes.seal_to(agreement, &new_key, &OsEntropy)))
                .collect(),
        };
        let e = self.write_entry(EntryClass::Control, rot.kind(), &rot.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::BadEncoding(why));
        }
        self.learn_key(new_epoch, new_key)?;
        Ok(target)
    }

    /// Fetch everything a blank device needs from the words and a store: the
    /// pointer, then the log. No file is written to the store.
    fn fetch_from_words(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RecoveryAccess, Error> {
        if self.circle.is_some() {
            return Err(Error::BadEncoding(
                "this device already has a circle: restore on a blank one",
            ));
        }
        let suite = Suite::default();
        let entropy = words::decode(phrase).map_err(|e| Error::Storage(e.to_string()))?;
        let rk = recovery::derive(&entropy, self.argon);
        let signer = Ed25519Signer::from_seed(rk.signing_seed);
        let public = suite.boxes.agreement_public(&rk.agreement_secret);
        let found = kibiina_sync::find_pointer(
            store,
            &suite.hasher,
            &suite.boxes,
            &rk.agreement_secret,
            &public,
        )
        .map_err(|e| Error::Storage(e.to_string()))?;
        // A wrong word, a wrong folder and a missing pointer look the same, and
        // reveal nothing about which it is (S25).
        let Some((circle, keys)) = found else {
            return Err(Error::BadEncoding(
                "these words open nothing in that folder: check each word and its order, and that it is the right folder",
            ));
        };
        self.store.kv_set("circle", &circle.0)?;
        self.circle = Some(Circle::new(circle));
        for (e, k) in keys {
            self.learn_key(e, k)?;
        }
        let mut seen = std::collections::BTreeSet::new();
        let keys = self.keys.clone();
        let c = self.circle_mut()?;
        kibiina_sync::pull(c, store, &keys, &suite.crypto(), now_ms(), &mut seen)
            .map_err(|e| Error::Storage(e.to_string()))?;
        self.store.seen_add(&seen.into_iter().collect::<Vec<_>>())?;
        self.persist_new()?;
        while self.refresh_keys()? {
            let keys = self.keys.clone();
            let c = self.circle_mut()?;
            kibiina_sync::pull(
                c,
                store,
                &keys,
                &suite.crypto(),
                now_ms(),
                &mut std::collections::BTreeSet::new(),
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
            self.persist_new()?;
        }
        Ok(RecoveryAccess { signer })
    }

    fn report(&self) -> Result<RestoreReport, Error> {
        let c = self.need_circle()?;
        Ok(RestoreReport {
            circle: c.id(),
            entries: c.log().len(),
            newest_ms: c.log().replay().iter().map(|e| e.header.hlc.wall_ms).max(),
            state_hash: self.state_hash()?,
        })
    }

    /// Come back from nothing: this blank device takes the words and the store,
    /// reads the circle, and adds itself as a new member signed by the recovery
    /// member. It never reuses an old device key (spec 06, option A).
    pub fn restore(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RestoreReport, Error> {
        let access = self.fetch_from_words(phrase, store)?;
        let report = self.report()?;
        let suite = Suite::default();
        let rec_id = access.signer.device_id();
        let is_recovery = self
            .need_circle()?
            .state()
            .members
            .get(&rec_id)
            .is_some_and(|m| m.recovery);
        if !is_recovery {
            return Err(Error::BadEncoding(
                "the words belong to this circle's store but not to its recovery member",
            ));
        }
        // Add this device. Admin if the circle has room for another, else writer.
        for role in [Role::Admin, Role::Writer] {
            let sealed = self
                .keys
                .iter()
                .map(|(e, k)| {
                    (
                        *e,
                        suite.boxes.seal_to(&self.device.agreement, k, &OsEntropy),
                    )
                })
                .collect();
            let add = Control::Add {
                device: self.device_id(),
                agreement: self.device.agreement,
                role,
                label: self.label.clone(),
                allowed_kinds: Vec::new(),
                sealed_keys: sealed,
            };
            let e = self.write_entry_as(
                &access.signer,
                EntryClass::Control,
                add.kind(),
                &add.encode(),
            )?;
            if self.need_circle()?.status(&e.id) == Some(Status::Valid) {
                break;
            }
            // An invalid add stays as evidence and never counts. Try the next role.
        }
        let keys = self.keys.clone();
        let c = self.need_circle()?;
        kibiina_sync::push(c, &rec_id, store, &keys, &suite.crypto(), &OsEntropy)
            .map_err(|e| Error::Storage(e.to_string()))?;
        // Sync our own news and our own pointer, so the circle is whole again.
        self.sync_with(store)?;
        Ok(report)
    }

    /// Prove that the words and the store rebuild this circle, on a throwaway
    /// device, writing nothing to the store. Run a sync first, so the live
    /// device has sent everything it holds. The result is recorded for health.
    pub fn restore_test(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RestoreTest, Error> {
        let started = std::time::Instant::now();
        let tmp = std::env::temp_dir().join(format!(
            "kibiina-restore-{}-{}",
            std::process::id(),
            TEMP_N.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| {
            let mut blank = Profile::open(&tmp, "restore test")?;
            blank.argon = self.argon;
            blank.fetch_from_words(phrase, store)?;
            Ok::<_, Error>(blank)
        })();
        let outcome = result.map(|blank| {
            let live = self
                .need_circle()
                .map(|c| c.log().replay().iter().map(|e| e.id).collect::<Vec<_>>());
            let got = blank
                .need_circle()
                .map(|c| c.log().replay().iter().map(|e| e.id).collect::<Vec<_>>());
            (live, got, blank.state_hash(), self.state_hash())
        });
        let _ = fs::remove_dir_all(&tmp);
        let (live, got, got_hash, live_hash) = outcome?;
        let (live, got) = (live?, got?);
        let set: std::collections::BTreeSet<_> = got.iter().collect();
        let missing = live.iter().filter(|i| !set.contains(i)).count();
        let live_set: std::collections::BTreeSet<_> = live.iter().collect();
        let extra = got.iter().filter(|i| !live_set.contains(i)).count();
        let result = RestoreTest {
            equal: got_hash? == live_hash?,
            live_entries: live.len(),
            restored_entries: got.len(),
            missing,
            extra,
            seconds: started.elapsed().as_secs_f64(),
        };
        if result.equal {
            self.store.kv_set("restore_test", &now_ms().to_be_bytes())?;
        }
        Ok(result)
    }

    /// Restore from a plain folder path, for the command line.
    pub fn restore_from_folder(
        &mut self,
        phrase: &str,
        folder: &Path,
    ) -> Result<RestoreReport, Error> {
        self.set_folder(folder)?;
        self.restore(phrase, &DirBlindStore::new(PathBuf::from(folder)))
    }
}

struct RecoveryAccess {
    signer: Ed25519Signer,
}

/// Hash helper used by cards and checkpoints.
pub(crate) fn h(label: &str, parts: &[&[u8]]) -> [u8; 32] {
    Suite::default().hasher.hash(label, parts)
}
