//! Starting a circle with a recovery phrase, taking a member out, and coming
//! back from nothing (spec 06). Extra methods on [`Profile`].

#[cfg(feature = "native")]
use std::path::Path;
use std::path::PathBuf;

use kibiina_backup::words;
use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Hasher, KeyAgreement, Signer};
use kibiina_core::entry::{EntryClass, Header};
use kibiina_core::error::Error;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::recovery::{self, Argon};
use kibiina_crypto::{Ed25519Signer, OsEntropy, Suite};
#[cfg(feature = "native")]
use kibiina_sync::DirBlindStore;
use kibiina_sync::{BlindStore, MemBlindStore};

use crate::bundle::{decode_bundle, encode_bundle};
use crate::profile::{Created, Device, Profile, now_ms, random32, seal_to};

/// How many times a restore asks for its turn before giving up.
const CLAIM_TRIES: usize = 120;

/// A key found in a box: its epoch, the key, the check the entry named for it,
/// and the rotation it came from, if it came from one.
type Found = (Epoch, [u8; 32], Option<[u8; 32]>, Option<EntryId>);

/// How old a turn must be before a person may take it over (ADR-0041).
const TAKE_OVER_MS: u64 = 2 * 60 * 1000;

/// Where an unfinished restore is noted on this device. It holds `ADOPTED`,
/// `LOST`, the name of the claim it signed under, or nothing.
const RESTORE_NOTE: &str = "restore";
const ADOPTED: &str = "adopted";
const LOST: &str = "lost";

const TURN_BUSY: &str = "another device is restoring right now: wait a few minutes and try again. If that device was switched off or gave up, restore again and take over its turn";
const TURN_LOST: &str = "another device took over this restore, so this one must send nothing. Nothing is lost: restore again in a new, empty place";

/// Whether this device may send what it wrote as the recovery member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    /// No restore is waiting to be sent.
    Free,
    /// Waiting, and this store is where the turn was taken: it is still ours.
    Mine,
    /// Waiting, and this store is not that one.
    Elsewhere,
}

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

/// One carry to write: to whom, the keys, and the epoch its entry is sealed under.
struct CarryJob {
    device: DeviceId,
    agreement: Vec<u8>,
    keys: Vec<(Epoch, [u8; 32])>,
    sealed_at: Epoch,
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
            return Err(Error::AlreadyInCircle);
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
            creator_agreement: self.device.agreement.clone(),
            recovery: recovery.signer.device_id(),
            recovery_agreement: recovery.agreement.clone(),
            sealed_keys: vec![
                (
                    self.device_id(),
                    seal_to(&self.device.agreement, &epoch_key)?,
                ),
                (
                    recovery.signer.device_id(),
                    seal_to(&recovery.agreement, &epoch_key)?,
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
    ///
    /// Every valid rotation is opened, not only the first for an epoch: admins
    /// who removed someone at the same time each wrote a key for the same epoch,
    /// and records are sealed under either (ADR-0030). Each entry is opened once.
    pub(crate) fn refresh_keys(&mut self) -> Result<bool, Error> {
        let suite = Suite::default();
        let me = self.device_id();
        let mut found: Vec<Found> = Vec::new();
        let mut opened: Vec<EntryId> = Vec::new();
        {
            let c = self.need_circle()?;
            for e in c.log().replay() {
                if e.header.class != EntryClass::Control
                    || self.opened_boxes.contains(&e.id)
                    || c.status(&e.id) != Some(Status::Valid)
                {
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
                        check,
                    }) => {
                        opened.push(e.id);
                        if let Some((_, b)) = sealed_keys.iter().find(|(d, _)| *d == me) {
                            if let Some(k) = open(b) {
                                found.push((new_epoch, k, check, Some(e.id)));
                            }
                        }
                    }
                    Ok(
                        Control::Add {
                            device,
                            sealed_keys,
                            checks,
                            ..
                        }
                        | Control::Carry {
                            device,
                            sealed_keys,
                            checks,
                        },
                    ) if device == me => {
                        opened.push(e.id);
                        for (i, (epoch, b)) in sealed_keys.iter().enumerate() {
                            if let Some(k) = open(b) {
                                found.push((*epoch, k, checks.get(i).copied(), None));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.opened_boxes.extend(opened);
        let mut learned = false;
        for (e, k, check, rotation) in found {
            // A box that holds another key than the entry said is not kept: a
            // device would seal under it and nobody could read it (G-252).
            if let Some(want) = check {
                if self.check_of(e, &k)? != want {
                    continue;
                }
            }
            if let Some(id) = rotation {
                self.rotation_keys.insert(id, k);
            }
            learned |= self.learn_key(e, k)?;
        }
        Ok(learned)
    }

    /// Hand over keys that members were never given (ADR-0031, G-179). A member
    /// admitted while another admin changed the key holds what its own admin held,
    /// and cannot read what was written under a key that admin had not heard of.
    /// If this device is an admin and holds a key such a member lacks, it writes
    /// one `epoch.carry` per member, newest epoch first, sealed to that member
    /// alone. Returns how many carries it wrote. One carry per member per call, so
    /// a member with more missing keys than fit in one gets the rest on the next
    /// sync.
    pub(crate) fn carry_missing_keys(&mut self) -> Result<usize, Error> {
        let me = self.device_id();
        let work: Vec<CarryJob> = {
            let c = self.need_circle()?;
            let st = c.state();
            if !st.needs_carry() || !st.is_healer(&me) {
                return Ok(0);
            }
            let mut work = Vec::new();
            for (device, missing) in st.gaps() {
                let Some(member) = st.members.get(&device) else {
                    continue;
                };
                // The keys of each missing epoch this member has not had, newest
                // first. Where an epoch has two, only the one it lacks.
                let mut keys: Vec<(Epoch, [u8; 32])> = Vec::new();
                for e in missing.iter().rev() {
                    for k in self.keys.all(e) {
                        if st.wants_key(&device, *e, &self.check_of(*e, k)?) {
                            keys.push((*e, *k));
                        }
                    }
                }
                keys.truncate(kibiina_core::membership::MAX_CARRY_KEYS);
                if keys.is_empty() {
                    continue; // another admin holds what this one lacks
                }
                // The entry must be one that member can open: the newest epoch
                // whose keys it has all been given and this device holds.
                let Some(at) = (0..=st.epoch.0)
                    .rev()
                    .map(Epoch)
                    .find(|e| !st.lacks(&device, *e) && self.key_at(*e).is_ok())
                else {
                    continue;
                };
                work.push(CarryJob {
                    device,
                    agreement: member.agreement.clone(),
                    keys,
                    sealed_at: at,
                });
            }
            work
        };
        let signer = Ed25519Signer::from_seed(self.device.seed);
        let mut wrote = 0;
        for CarryJob {
            device,
            agreement,
            keys,
            sealed_at: at,
        } in work
        {
            let carry = self.carry_for(device, &agreement, &keys)?;
            let e = self.write_entry_at(
                &signer,
                EntryClass::Control,
                carry.kind(),
                &carry.encode(),
                Some(at),
            )?;
            if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
                return Err(Error::Refused(why));
            }
            self.opened_boxes.insert(e.id);
            wrote += 1;
        }
        Ok(wrote)
    }

    /// Admins who removed someone at the same time each wrote a key for the same
    /// epoch, and a removed device may hold one of them (ADR-0030). If this
    /// device is an admin and a removed device was given a key of the current
    /// epoch (or a member was given no key at all), write one more rotation that seals a
    /// new key to every member who is left. True if it did. One rotation per call: if the state still says exposed
    /// afterwards, another admin's removal has not reached us yet.
    pub(crate) fn heal_exposed_epoch(&mut self) -> Result<bool, Error> {
        let me = self.device_id();
        if self.writing_key().is_err() {
            return Ok(false); // this device lacks the current key, so it cannot write
        }
        let (new_epoch, remaining, sealed_at) = {
            let c = self.need_circle()?;
            let st = c.state();
            if !st.needs_rotation() || !st.is_healer(&me) {
                return Ok(false);
            }
            let remaining: Vec<(DeviceId, Vec<u8>)> = st
                .members
                .iter()
                .filter(|(_, m)| !m.is_removed())
                .map(|(d, m)| (*d, m.agreement.clone()))
                .collect();
            // The entry that carries the new key must be one every recipient can
            // open: seal it under the newest epoch whose key all of them hold and
            // this device holds too. A member admitted during a key change holds
            // only an older one.
            let sealed_at = (0..=st.epoch.0)
                .rev()
                .map(Epoch)
                .find(|e| {
                    remaining.iter().all(|(d, _)| !st.lacks(d, *e)) && self.key_at(*e).is_ok()
                })
                .unwrap_or(st.epoch);
            (Epoch(st.epoch.0 + 1), remaining, sealed_at)
        };
        let new_key = random32();
        let rot = Control::Rotate {
            new_epoch,
            check: Some(self.check_of(new_epoch, &new_key)?),
            sealed_keys: remaining
                .iter()
                .map(|(d, agreement)| Ok((*d, seal_to(agreement, &new_key)?)))
                .collect::<Result<_, Error>>()?,
        };
        let signer = Ed25519Signer::from_seed(self.device.seed);
        let e = self.write_entry_at(
            &signer,
            EntryClass::Control,
            rot.kind(),
            &rot.encode(),
            Some(sealed_at),
        )?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::Refused(why));
        }
        self.rotation_keys.insert(e.id, new_key);
        self.opened_boxes.insert(e.id);
        self.learn_key(new_epoch, new_key)?;
        Ok(true)
    }

    /// The recovery member's public agreement key, from the genesis.
    fn recovery_public(&self) -> Result<Vec<u8>, Error> {
        self.need_circle()?
            .state()
            .members
            .values()
            .find(|m| m.recovery && !m.is_removed())
            .map(|m| m.agreement.clone())
            .ok_or(Error::Refused("the circle has no recovery member yet"))
    }

    /// The words were lost while devices survive (G-034): make new ones. The old
    /// recovery member is closed with a pin, a new one takes its place, and the
    /// epoch key changes so the old pointer, which anyone holding the old words
    /// can still open, reaches only what was written before. Returns the new
    /// words, shown once. Needs an admin device.
    pub fn replace_recovery(&mut self) -> Result<Vec<String>, Error> {
        let c = self.need_circle()?;
        let (old, _) = c
            .state()
            .members
            .iter()
            .find(|(_, m)| m.recovery && !m.is_removed())
            .ok_or(Error::Refused("the circle has no recovery member"))?;
        let pin = c.log().head_seq(old);
        let mut entropy = [0u8; words::PHRASE_BYTES];
        kibiina_core::crypto::Entropy::fill(&OsEntropy, &mut entropy);
        let phrase: Vec<String> = words::encode(&entropy)
            .into_iter()
            .map(String::from)
            .collect();
        let rk = recovery::derive(&entropy, self.argon);
        let new = Device::from_secrets(rk.signing_seed, rk.agreement_secret);
        let replace = Control::RecoveryReplace {
            device: new.signer.device_id(),
            agreement: new.agreement.clone(),
            pin,
        };
        let e = self.write_entry(EntryClass::Control, replace.kind(), &replace.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::Refused(why));
        }
        if self.need_circle()?.status(&e.id) != Some(Status::Valid) {
            return Err(Error::Refused(
                "this device may not replace the recovery words",
            ));
        }
        // A new key for everyone who is left, the new recovery member included.
        let new_epoch = Epoch(self.need_circle()?.state().epoch.0 + 1);
        let key = random32();
        let sealed_keys = self
            .need_circle()?
            .state()
            .members
            .iter()
            .filter(|(_, m)| !m.is_removed())
            .map(|(d, m)| Ok((*d, seal_to(&m.agreement, &key)?)))
            .collect::<Result<_, Error>>()?;
        let rot = Control::Rotate {
            new_epoch,
            sealed_keys,
            check: Some(self.check_of(new_epoch, &key)?),
        };
        let e = self.write_entry(EntryClass::Control, rot.kind(), &rot.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::Refused(why));
        }
        self.rotation_keys.insert(e.id, key);
        self.opened_boxes.insert(e.id);
        self.learn_key(new_epoch, key)?;
        Ok(phrase)
    }

    /// The directories in a store a sync must list: one per epoch key held, and
    /// the recovery pointer's. For a driver that has to list before it fetches.
    pub fn sync_prefixes(&self) -> Result<Vec<String>, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let mut out: Vec<String> = self
            .keys
            .values()
            .map(|k| format!("{}/", kibiina_sync::circle_tag(&suite.hasher, k, &c.id())))
            .collect();
        if c.state().genesis.is_some() {
            out.push(format!(
                "{}/",
                kibiina_sync::recovery_tag(&suite.hasher, &self.recovery_public()?)
            ));
        }
        let held = self
            .store
            .kv_get("held")?
            .and_then(|v| v.get(..4).and_then(|b| b.try_into().ok()))
            .map_or(0, u32::from_be_bytes);
        if self.wants_drop(held) {
            out.push(format!("{}/", self.my_drop_tag()?));
        }
        Ok(out)
    }

    /// Of the names a store lists, those worth fetching: segment names not
    /// dealt with yet.
    pub fn sync_wanted(&self, names: &[String]) -> Result<Vec<String>, Error> {
        let seen: std::collections::BTreeSet<String> = self.store.seen_all()?.into_iter().collect();
        let drops = format!("{}/", self.my_drop_tag()?);
        Ok(names
            .iter()
            .filter(|n| {
                (!seen.contains(*n) && kibiina_sync::SegmentName::parse(n).is_ok())
                    || (n.starts_with(&drops) && n.ends_with(".ptr"))
            })
            .cloned()
            .collect())
    }

    /// Seal a photograph or other file for a record. Returns its reference, to
    /// keep in the app's own entry, and the sealed chunks `(hash, bytes)` to
    /// store under [`Profile::blob_dir`]. Uses the newest epoch key.
    pub fn blob_seal(
        &self,
        bytes: &[u8],
    ) -> Result<(crate::blob::BlobRef, crate::blob::SealedChunks), Error> {
        let suite = Suite::default();
        let (epoch, key) = self.writing_key()?;
        crate::blob::seal_blob(&suite.hasher, &suite.aead, &key, epoch, bytes)
    }

    /// Open a file from its reference and its sealed chunks, checking every piece.
    pub fn blob_open(
        &self,
        blob: &crate::blob::BlobRef,
        sealed: &[Vec<u8>],
    ) -> Result<Vec<u8>, Error> {
        let suite = Suite::default();
        // An epoch can have more than one key (ADR-0030): try each.
        let mut last = Error::MissingKey("this device does not hold the key for that picture");
        for key in self.keys.all(&blob.epoch) {
            match crate::blob::open_blob(&suite.hasher, &suite.aead, key, blob, sealed) {
                Ok(bytes) => return Ok(bytes),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// The directory in the store that holds an epoch's blob chunks.
    pub fn blob_dir(&self, epoch: kibiina_core::ids::Epoch) -> Result<String, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let key = if epoch == c.state().epoch {
            self.writing_key()?.1
        } else {
            *self
                .keys
                .get(&epoch)
                .ok_or(Error::MissingKey("this device does not hold that key"))?
        };
        Ok(crate::blob::blob_dir(&suite.hasher, &key, &c.id()))
    }

    /// How many epoch keys this device holds. A sync that raises it must be
    /// followed by another, which lists the new key's directory.
    pub fn key_count(&self) -> usize {
        self.keys.count()
    }

    /// What `publish_pointer` would write, in a few words: the pointer's name and
    /// how many replaced recovery members need a tombstone. When this has not
    /// changed since the store last had it, there is nothing to send (G-155).
    /// `None` before the genesis has arrived.
    pub(crate) fn pointer_state(&self) -> Result<Option<String>, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let Some(newest) = self.keys.newest() else {
            return Ok(None);
        };
        if c.state().genesis.is_none() {
            return Ok(None);
        }
        let name = kibiina_sync::pointer_name(
            &kibiina_sync::recovery_tag(&suite.hasher, &self.recovery_public()?),
            newest,
        );
        let replaced = c
            .state()
            .members
            .values()
            .filter(|m| m.recovery && m.is_removed())
            .count();
        Ok(Some(format!("{name}+{replaced}")))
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
        .map_err(|e| Error::Storage(e.to_string()))?;
        // Words that were replaced say so where they would look.
        for m in c
            .state()
            .members
            .values()
            .filter(|m| m.recovery && m.is_removed())
        {
            kibiina_sync::publish_tombstone(
                store,
                &suite.hasher,
                &suite.boxes,
                &m.agreement,
                &c.id(),
                &OsEntropy,
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
        }
        Ok(())
    }

    /// Take a member out: remove it with a pin, then change the epoch key and
    /// seal the new one to everyone who is left. `who` is the start of its id.
    pub fn remove(&mut self, who: &str) -> Result<DeviceId, Error> {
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
            return Err(Error::Refused(if hits.is_empty() {
                "no member starts with that"
            } else {
                "more than one member starts with that: type more of it"
            }));
        };
        let pin = c.log().head_seq(&target);
        let new_epoch = Epoch(c.state().epoch.0 + 1);
        let remaining: Vec<(DeviceId, Vec<u8>)> = c
            .state()
            .members
            .iter()
            .filter(|(d, m)| **d != target && !m.is_removed())
            .map(|(d, m)| (*d, m.agreement.clone()))
            .collect();
        let new_key = random32();
        let rm = Control::Remove {
            device: target,
            pin,
            new_epoch,
        };
        let e = self.write_entry(EntryClass::Control, rm.kind(), &rm.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::Refused(why));
        }
        let rot = Control::Rotate {
            new_epoch,
            check: Some(self.check_of(new_epoch, &new_key)?),
            sealed_keys: remaining
                .iter()
                .map(|(d, agreement)| Ok((*d, seal_to(agreement, &new_key)?)))
                .collect::<Result<_, Error>>()?,
        };
        let e = self.write_entry(EntryClass::Control, rot.kind(), &rot.encode())?;
        if let Some(Status::Invalid(why)) = self.need_circle()?.status(&e.id) {
            return Err(Error::Refused(why));
        }
        self.rotation_keys.insert(e.id, new_key);
        self.opened_boxes.insert(e.id);
        self.learn_key(new_epoch, new_key)?;
        self.expect_member(target, false)?;
        Ok(target)
    }

    /// Work out from the words where the recovery pointer lives and hold the
    /// recovery member's keys for the rest of the restore. Takes a second or so:
    /// this is where the Argon2id cost is paid.
    pub fn restore_plan(&self, phrase: &str) -> Result<RestorePlan, Error> {
        let note = self.restore_note()?;
        if note == LOST {
            return Err(Error::Refused(TURN_LOST));
        }
        // A restore that broke part way may be run again (G-323).
        if self.circle.is_some() && note.is_empty() {
            return Err(Error::Refused(
                "this device already has a circle: restore on a blank one",
            ));
        }
        let suite = Suite::default();
        let entropy = words::decode(phrase).map_err(|e| Error::Storage(e.to_string()))?;
        let rk = recovery::derive(&entropy, self.argon);
        let public = suite.boxes.agreement_public(&rk.agreement_secret);
        Ok(RestorePlan {
            signer: Ed25519Signer::from_seed(rk.signing_seed),
            secret: rk.agreement_secret,
            prefix: format!("{}/", kibiina_sync::recovery_tag(&suite.hasher, &public)),
            public,
        })
    }

    /// Open the pointer in the store and take the circle id and the epoch keys.
    pub fn restore_adopt(
        &mut self,
        plan: &RestorePlan,
        store: &dyn BlindStore,
    ) -> Result<(), Error> {
        let suite = Suite::default();
        let found = kibiina_sync::find_pointer(
            store,
            &suite.hasher,
            &suite.boxes,
            &plan.secret,
            &plan.public,
        )
        .map_err(|e| Error::Storage(e.to_string()))?;
        // A wrong word, a wrong folder and a missing pointer look the same, and
        // reveal nothing about which it is (S25).
        let (circle, keys) = match found {
            Some(kibiina_sync::Pointer::Circle(circle, keys)) => (circle, keys),
            Some(kibiina_sync::Pointer::Replaced) => return Err(Error::OldWords),
            None => {
                return Err(Error::Refused(
                    "these words open nothing in that folder: check each word and its order, and that it is the right folder",
                ));
            }
        };
        match &self.circle {
            Some(c) if c.id() != circle => {
                return Err(Error::Refused(
                    "these words open another circle than the one this restore began with",
                ));
            }
            Some(_) => {}
            None => {
                self.store.kv_set(RESTORE_NOTE, ADOPTED.as_bytes())?;
                self.store.kv_set("circle", &circle.0)?;
                self.circle = Some(Circle::new(circle));
            }
        }
        for (e, k) in &keys {
            self.learn_key(*e, *k)?;
        }
        Ok(())
    }

    /// Read the whole log from a store, following key changes. No file is
    /// written to the store.
    fn pull_everything(&mut self, store: &dyn BlindStore) -> Result<(), Error> {
        let suite = Suite::default();
        // What an earlier try that stopped part way already kept is not
        // fetched again.
        let mut seen: std::collections::BTreeSet<String> =
            self.store.seen_all()?.into_iter().collect();
        let keys = self.keys.clone();
        let pulled = self.pull_keeping(store, &keys, &suite.crypto(), &mut seen, false)?;
        // Keep what arrived even if the link broke part way (G-150).
        self.persist_new()?;
        self.store.seen_add(&seen.into_iter().collect::<Vec<_>>())?;
        pulled.map_err(|e| Error::Storage(e.to_string()))?;
        while self.refresh_keys()? {
            let keys = self.keys.clone();
            let pulled = self.pull_keeping(
                store,
                &keys,
                &suite.crypto(),
                &mut std::collections::BTreeSet::new(),
                false,
            )?;
            self.persist_new()?;
            pulled.map_err(|e| Error::Storage(e.to_string()))?;
        }
        Ok(())
    }

    /// Fetch everything a blank device needs from the words and a store: the
    /// pointer, then the log. No file is written to the store.
    fn fetch_from_words(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RestorePlan, Error> {
        let plan = self.restore_plan(phrase)?;
        self.restore_adopt(&plan, store)?;
        self.restore_read(&plan, store)?;
        Ok(plan)
    }

    /// Read the whole log from the store, then check that these words are the
    /// circle's *current* recovery words. A card that was replaced reads the
    /// circle but is refused here, so a passing restore test always means the
    /// newest card works.
    pub fn restore_read(
        &mut self,
        plan: &RestorePlan,
        store: &dyn BlindStore,
    ) -> Result<(), Error> {
        self.pull_everything(store)?;
        self.restore_check(plan)
    }

    /// Are these the circle's current recovery words, going by the log held now?
    pub fn restore_check(&self, plan: &RestorePlan) -> Result<(), Error> {
        let current = self
            .need_circle()?
            .state()
            .members
            .get(&plan.signer.device_id())
            .is_some_and(|m| m.recovery && !m.is_removed());
        if current {
            Ok(())
        } else {
            Err(Error::OldWords)
        }
    }

    /// Ask to be the next device to restore. The recovery member signs one
    /// `member.add` per restoring device, and two devices signing at the same
    /// seq would fork its log and shut it out (G-030). So each takes a numbered
    /// claim from the store first, with put-if-absent, which only one can win.
    /// Returns the claim to put, or `None` when another device holds a fresh
    /// claim for this seq: wait, read the log again and ask again. A claim that
    /// is older than 15 minutes with no entry behind it is abandoned, and
    /// after [`Profile::take_over_restore_turn`], one older than 2 minutes.
    pub fn restore_claim(
        &mut self,
        plan: &RestorePlan,
        store: &dyn BlindStore,
        now: u64,
    ) -> Result<Option<(String, Vec<u8>)>, Error> {
        let next = self.need_circle()?.log().head_seq(&plan.signer.device_id()) + 1;
        let stem = format!("{}claim-{next:08x}-", plan.prefix);
        let io = |e: kibiina_sync::StoreError| Error::Storage(e.to_string());
        let mut newest: Option<(u32, String)> = None;
        for name in store.list(&stem).map_err(io)? {
            let attempt = name
                .strip_prefix(&stem)
                .and_then(|r| r.strip_suffix(".claim"))
                .and_then(|a| u32::from_str_radix(a, 16).ok());
            if let Some(a) = attempt {
                if newest.as_ref().is_none_or(|(b, _)| a > *b) {
                    newest = Some((a, name));
                }
            }
        }
        let attempt = match newest {
            None => 0,
            Some((a, name)) => {
                let made = store
                    .get(&name)
                    .map_err(io)?
                    .and_then(|b| b.get(..8).and_then(|x| <[u8; 8]>::try_from(x).ok()))
                    .map_or(0, u64::from_be_bytes);
                // A person who says the holder has stopped is believed after a
                // short while, whichever way the holder's clock was wrong.
                let taken_over = self.take_over_turn && now.abs_diff(made) > TAKE_OVER_MS;
                if !taken_over && now.saturating_sub(made) <= self.claim_stale_ms {
                    return Ok(None);
                }
                a + 1
            }
        };
        let mut body = now.to_be_bytes().to_vec();
        body.extend_from_slice(&random32()[..8]);
        let name = format!("{stem}{attempt:04x}.claim");
        self.asked_claim = Some(name.clone());
        Ok(Some((name, body)))
    }

    /// The person says the device that holds the restore turn has stopped.
    /// Taking over from one that has not stopped is safe: it finds it was
    /// overtaken and sends nothing (ADR-0041).
    pub fn take_over_restore_turn(&mut self) {
        self.take_over_turn = true;
    }

    fn restore_note(&self) -> Result<String, Error> {
        Ok(self
            .store
            .kv_get(RESTORE_NOTE)?
            .and_then(|v| String::from_utf8(v).ok())
            .unwrap_or_default())
    }

    pub(crate) fn restore_over(&mut self) -> Result<(), Error> {
        self.store.kv_set(RESTORE_NOTE, b"")
    }

    /// Did an earlier try sign this device's entry and not finish sending it?
    /// A sync then finishes the restore.
    pub fn restore_waits_to_send(&self) -> Result<bool, Error> {
        Ok(self.restore_note()?.ends_with(".claim") && self.is_member())
    }

    fn is_member(&self) -> bool {
        self.circle
            .as_ref()
            .is_some_and(|c| c.state().members.contains_key(&self.device_id()))
    }

    /// Before anything written as the recovery member is sent: has another
    /// device taken the same seq? Its claim has the same stem and a higher
    /// attempt. If so this restore is dead, for good (G-324).
    pub(crate) fn restore_turn(&mut self, store: &dyn BlindStore) -> Result<Turn, Error> {
        let note = self.restore_note()?;
        if note == LOST {
            return Err(Error::Refused(TURN_LOST));
        }
        let parsed = note
            .strip_suffix(".claim")
            .and_then(|r| r.rsplit_once('-'))
            .and_then(|(stem, a)| Some((format!("{stem}-"), u32::from_str_radix(a, 16).ok()?)));
        let Some((stem, mine)) = parsed else {
            return Ok(Turn::Free);
        };
        let claims = store
            .list(&stem)
            .map_err(|e| Error::Storage(e.to_string()))?;
        let overtaken = claims.iter().any(|n| {
            n.strip_prefix(&stem)
                .and_then(|r| r.strip_suffix(".claim"))
                .and_then(|a| u32::from_str_radix(a, 16).ok())
                .is_some_and(|a| a > mine)
        });
        if overtaken {
            self.store.kv_set(RESTORE_NOTE, LOST.as_bytes())?;
            return Err(Error::Refused(TURN_LOST));
        }
        Ok(if claims.contains(&note) {
            Turn::Mine
        } else {
            Turn::Elsewhere
        })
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
        let plan = self.restore_plan(phrase)?;
        self.restore_run(plan, store)
    }

    /// Like [`Profile::restore`], for a road that needs a key before it will
    /// answer. A hub on the secure road talks only to devices on its roster, and
    /// a blank device is not on it. The recovery member is, so the road is
    /// opened with the recovery member's channel key, which the words give (the
    /// X25519 half of its newest-suite agreement key). `open` is called once,
    /// with that secret, after the words are worked out.
    pub fn restore_with(
        &mut self,
        phrase: &str,
        open: impl FnOnce(&[u8; 32]) -> Box<dyn BlindStore>,
    ) -> Result<RestoreReport, Error> {
        let plan = self.restore_plan(phrase)?;
        let channel = kibiina_crypto::hubkey::secret_for_suite(
            &plan.secret,
            plan.public.first().copied().unwrap_or(0),
        )
        .unwrap_or(plan.secret);
        let store = open(&channel);
        self.restore_run(plan, store.as_ref())
    }

    fn restore_run(
        &mut self,
        plan: RestorePlan,
        store: &dyn BlindStore,
    ) -> Result<RestoreReport, Error> {
        self.restore_adopt(&plan, store)?;
        // An earlier try got as far as signing: only the sending is left. The
        // sync looks at the turn before it reads or writes anything.
        if self.restore_waits_to_send()? {
            self.sync_with(store)?;
            self.restore_over()?;
            return self.report();
        }
        self.restore_read(&plan, store)?;
        // Take a turn at the recovery member's log before writing to it (G-030).
        for _ in 0..CLAIM_TRIES {
            match self.restore_claim(&plan, store, now_ms())? {
                Some((name, body))
                    if store
                        .put_if_absent(&name, &body)
                        .map_err(|e| Error::Storage(e.to_string()))? =>
                {
                    let report = self.restore_finish(&plan)?;
                    // Send our own news, the recovery member's entry and our
                    // pointer, so the circle is whole again.
                    self.sync_with(store)?;
                    self.restore_over()?;
                    return Ok(report);
                }
                // Another device is restoring at this moment. Let it finish,
                // read what it wrote, and ask again.
                _ => {
                    #[cfg(feature = "native")]
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    self.pull_everything(store)?;
                }
            }
        }
        Err(Error::Refused(TURN_BUSY))
    }

    /// The last step of a restore, once the log has been read: the recovery
    /// member signs a `member.add` for this new device (admin if there is room,
    /// writer if not). Nothing is uploaded here; the next sync sends it.
    pub fn restore_finish(&mut self, plan: &RestorePlan) -> Result<RestoreReport, Error> {
        let report = self.report()?;
        let rec_id = plan.signer.device_id();
        let is_recovery = self
            .need_circle()?
            .state()
            .members
            .get(&rec_id)
            .is_some_and(|m| m.recovery && !m.is_removed());
        if !is_recovery {
            return Err(Error::OldWords);
        }
        if self.is_member() {
            return Ok(report);
        }
        // Noted before the entry is written, so a stop in between cannot leave
        // a signed entry that nothing holds back.
        if let Some(claim) = self.asked_claim.take() {
            self.store.kv_set(RESTORE_NOTE, claim.as_bytes())?;
        }
        for role in [Role::Admin, Role::Writer] {
            let held: Vec<(Epoch, [u8; 32])> = self.keys.iter().map(|(e, k)| (*e, *k)).collect();
            let (sealed, checks) = self.seal_keys(&self.device.agreement, &held)?;
            let add = Control::Add {
                device: self.device_id(),
                agreement: self.device.agreement.clone(),
                role,
                label: self.label.clone(),
                allowed_kinds: Vec::new(),
                sealed_keys: sealed,
                checks,
            };
            let e =
                self.write_entry_as(&plan.signer, EntryClass::Control, add.kind(), &add.encode())?;
            if self.need_circle()?.status(&e.id) == Some(Status::Valid) {
                break;
            }
            // An invalid add stays as evidence and never counts. Try the next role.
        }
        Ok(report)
    }

    /// Prove that the words and the store rebuild this circle, on a throwaway
    /// device, writing nothing to the store. Run a sync first, so the live
    /// device has sent everything it holds. The result is recorded for health.
    ///
    /// Others write to the store while this runs. The live device takes in what
    /// is there after the throwaway one has read it, so their newest records
    /// are not counted against the words (G-558). A difference counts only if a
    /// second look finds one too.
    pub fn restore_test(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RestoreTest, Error> {
        let started = now_ms();
        let mut result = self.compare_restore(phrase, store)?;
        if !result.equal {
            result = self.compare_restore(phrase, store)?;
        }
        result.seconds = now_ms().saturating_sub(started) as f64 / 1000.0;
        if result.equal {
            self.store.kv_set("restore_test", &now_ms().to_be_bytes())?;
        }
        Ok(result)
    }

    fn compare_restore(
        &mut self,
        phrase: &str,
        store: &dyn BlindStore,
    ) -> Result<RestoreTest, Error> {
        // A throwaway device that lives only in memory: nothing on disk to clean up.
        let outcome = (|| {
            let (seed, secret) = Profile::new_device_secrets();
            let mut blank = Profile::from_parts(
                seed,
                secret,
                Box::new(kibiina_store::MemPersist::new()),
                PathBuf::new(),
                "restore test",
            )?;
            blank.argon = self.argon;
            let _ = blank.fetch_from_words(phrase, store)?;
            // After the throwaway device, so it has seen at least as much.
            self.take_in(store)?;
            let live = self
                .need_circle()
                .map(|c| c.log().replay().iter().map(|e| e.id).collect::<Vec<_>>());
            let got = blank
                .need_circle()
                .map(|c| c.log().replay().iter().map(|e| e.id).collect::<Vec<_>>());
            Ok::<_, Error>((live, got, blank.state_hash(), self.state_hash()))
        })();
        let (live, got, got_hash, live_hash) = outcome?;
        let (live, got) = (live?, got?);
        let set: std::collections::BTreeSet<_> = got.iter().collect();
        let missing = live.iter().filter(|i| !set.contains(i)).count();
        let live_set: std::collections::BTreeSet<_> = live.iter().collect();
        let extra = got.iter().filter(|i| !live_set.contains(i)).count();
        Ok(RestoreTest {
            equal: got_hash? == live_hash?,
            live_entries: live.len(),
            restored_entries: got.len(),
            missing,
            extra,
            seconds: 0.0,
        })
    }

    /// Come back from nothing with the words and a carried `.circle` file: the
    /// one restore road that needs no server and no folder (ADR-0065).
    ///
    /// Returns the report and the bytes to keep in place of the old file. They
    /// hold everything the old file held, and this new device. There is no
    /// shared place to take a turn in, so that file is what stops the next
    /// restore from signing at the same seq (G-841).
    pub fn restore_from_bundle(
        &mut self,
        phrase: &str,
        bytes: &[u8],
    ) -> Result<(RestoreReport, Vec<u8>), Error> {
        let mut files = decode_bundle(bytes)?;
        // Said before the slow work on the words, and apart from "wrong words".
        if !files.iter().any(|(n, _)| is_recovery_pointer(n)) {
            return Err(Error::Refused(
                "this file was made by an older version and the eight words cannot open it: make a new one with `kibiina export` on a device that still has the records",
            ));
        }
        let mem = MemBlindStore::new();
        for (name, data) in &files {
            mem.put_if_absent(name, data)
                .map_err(|_| Error::BadEncoding("the file has a bad name inside"))?;
        }
        let report = self.restore(phrase, &mem).map_err(|e| match e {
            Error::Refused(why) if why.starts_with("these words open nothing") => Error::Refused(
                "these words do not open this file: check each word and its order, and that it is this circle's file",
            ),
            other => other,
        })?;
        #[cfg(feature = "native")]
        self.take_pieces(&files)?;
        // Nothing has left this device, so it has not synced.
        self.store.kv_set("last_sync", &[])?;
        let held: std::collections::BTreeSet<String> =
            files.iter().map(|(n, _)| n.clone()).collect();
        files.extend(
            decode_bundle(&self.export()?)?
                .into_iter()
                .filter(|(n, _)| !held.contains(n)),
        );
        Ok((report, encode_bundle(&files)))
    }

    /// Restore from a plain folder path, for the command line.
    #[cfg(feature = "native")]
    pub fn restore_from_folder(
        &mut self,
        phrase: &str,
        folder: &Path,
    ) -> Result<RestoreReport, Error> {
        self.set_folder(folder)?;
        self.restore(phrase, &DirBlindStore::new(PathBuf::from(folder)))
    }
}

/// Is this the recovery pointer's name, `<32 hex>/<epoch as 8 hex>.ptr`? Keys
/// left for one member (ADR-0039) end in `.ptr` too, with a longer name.
fn is_recovery_pointer(name: &str) -> bool {
    name.strip_suffix(".ptr")
        .and_then(|n| n.split_once('/'))
        .is_some_and(|(tag, epoch)| tag.len() == 32 && epoch.len() == 8)
}

/// What a restore holds between its steps. The signing key is the recovery
/// member's, derived from the words, and is never stored.
pub struct RestorePlan {
    signer: Ed25519Signer,
    secret: [u8; 32],
    public: Vec<u8>,
    /// The directory in the store to list for the recovery pointer.
    pub prefix: String,
}

/// Hash helper used by cards and checkpoints.
pub(crate) fn h(label: &str, parts: &[&[u8]]) -> [u8; 32] {
    Suite::default().hasher.hash(label, parts)
}
