//! One device's state on disk, and what it does with it.
//!
//! A profile is a folder: `device.key` (the device's secrets, owner-only
//! permissions), `state.db` (SQLite: entries, epoch keys, settings) and, after
//! `init`, `recovery.secret`. The circle in memory is rebuilt from the entries
//! on every open, since the log is the truth (ADR-0008).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Entropy, Hasher, KeyAgreement, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header};
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::log::Ingested;
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;
use kibiina_core::seal::{circle_id_of, seal_entry};
use kibiina_crypto::{Ed25519Signer, OsEntropy, Suite};
use kibiina_store::{SqliteStore, Store};
use kibiina_sync::{BlindStore, DirBlindStore, Keys, MemBlindStore, SyncReport};

use crate::bundle::{Files, decode_bundle, encode_bundle};
use crate::code::{Invite, JoinRequest};

/// A device's secrets. Never leave the profile folder.
struct Device {
    signer: Ed25519Signer,
    seed: [u8; 32],
    secret: [u8; 32],
    agreement: [u8; 32],
}

impl Device {
    fn from_secrets(seed: [u8; 32], secret: [u8; 32]) -> Self {
        Self {
            signer: Ed25519Signer::from_seed(seed),
            seed,
            secret,
            agreement: Suite::default().boxes.agreement_public(&secret),
        }
    }
}

fn io(e: std::io::Error) -> Error {
    Error::Storage(e.to_string())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    OsEntropy.fill(&mut b);
    b
}

/// Write a secret file that only the owner can read.
fn write_secret(path: &Path, text: &str) -> Result<(), Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .map_err(io)?;
        f.write_all(text.as_bytes()).map_err(io)?;
        f.sync_all().map_err(io)
    }
    #[cfg(not(unix))]
    {
        fs::write(path, text).map_err(io)
    }
}

/// What `init` made, for the person to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub circle: CircleId,
    pub device: DeviceId,
    pub recovery_file: PathBuf,
}

/// One row of `list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub author: DeviceId,
    pub seq: u64,
    pub kind: String,
    pub text: String,
}

pub struct Profile {
    dir: PathBuf,
    store: SqliteStore,
    device: Device,
    label: String,
    circle: Option<Circle>,
    keys: Keys,
    folder: Option<PathBuf>,
}

impl Profile {
    /// Open a profile folder, making it and a new device key on first use.
    pub fn open(dir: &Path, label: &str) -> Result<Self, Error> {
        fs::create_dir_all(dir).map_err(io)?;
        let key_path = dir.join("device.key");
        let device = if key_path.exists() {
            let text = fs::read_to_string(&key_path).map_err(io)?;
            let (a, b) = text
                .trim()
                .split_once(' ')
                .ok_or(Error::BadEncoding("device.key is damaged"))?;
            Device::from_secrets(hex::decode_array::<32>(a)?, hex::decode_array::<32>(b)?)
        } else {
            let d = Device::from_secrets(random32(), random32());
            write_secret(
                &key_path,
                &format!("{} {}\n", hex::encode(&d.seed), hex::encode(&d.secret)),
            )?;
            d
        };
        let store = SqliteStore::open(&dir.join("state.db"))?;
        let mut p = Self {
            dir: dir.to_path_buf(),
            store,
            device,
            label: label.to_string(),
            circle: None,
            keys: Keys::new(),
            folder: None,
        };
        p.load()?;
        Ok(p)
    }

    /// Rebuild the circle from what is stored.
    fn load(&mut self) -> Result<(), Error> {
        if let Some(l) = self.store.kv_get("label")? {
            self.label = String::from_utf8_lossy(&l).into_owned();
        } else {
            self.store.kv_set("label", self.label.as_bytes())?;
        }
        if let Some(f) = self.store.kv_get("folder")? {
            self.folder = Some(PathBuf::from(String::from_utf8_lossy(&f).into_owned()));
        }
        for (k, v) in self.store.kv_prefix("key/")? {
            let epoch: u32 = k["key/".len()..]
                .parse()
                .map_err(|_| Error::BadEncoding("key name"))?;
            self.keys.insert(
                Epoch(epoch),
                v.try_into()
                    .map_err(|_| Error::BadEncoding("stored key length"))?,
            );
        }
        let Some(id) = self.store.kv_get("circle")? else {
            return Ok(());
        };
        let id = CircleId(
            id.try_into()
                .map_err(|_| Error::BadEncoding("stored circle id"))?,
        );
        let suite = Suite::default();
        let mut c = Circle::new(id);
        for (e, k) in &self.keys {
            c.add_epoch_key(&suite.aead, *e, *k);
        }
        let all = self.store.all_entries()?;
        // Stored entries went through every check once. They go again, so a
        // damaged file is noticed rather than trusted. Control entries go first
        // and entries ahead of their chain are retried.
        let report = kibiina_sync::ingest_batch(&mut c, &suite.crypto(), now_ms(), all);
        if report.held > 0 || report.rejected_total() > 0 {
            return Err(Error::Storage(format!(
                "the stored log is damaged: {} entries refused, {} cannot be placed",
                report.rejected_total(),
                report.held
            )));
        }
        self.circle = Some(c);
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn device_id(&self) -> DeviceId {
        self.device.signer.device_id()
    }

    pub fn circle(&self) -> Option<&Circle> {
        self.circle.as_ref()
    }

    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    pub fn set_folder(&mut self, folder: &Path) -> Result<(), Error> {
        self.store
            .kv_set("folder", folder.to_string_lossy().as_bytes())?;
        self.folder = Some(folder.to_path_buf());
        Ok(())
    }

    fn need_circle(&self) -> Result<&Circle, Error> {
        self.circle.as_ref().ok_or(Error::BadEncoding(
            "this device is not in a circle yet: run init or join first",
        ))
    }

    fn learn_key(&mut self, epoch: Epoch, key: [u8; 32]) -> Result<(), Error> {
        self.store.kv_set(&format!("key/{}", epoch.0), &key)?;
        self.keys.insert(epoch, key);
        if let Some(c) = self.circle.as_mut() {
            c.add_epoch_key(&Suite::default().aead, epoch, key);
        }
        Ok(())
    }

    /// Save every entry the circle holds that the database does not.
    fn persist_new(&mut self) -> Result<(), Error> {
        let Some(c) = self.circle.as_ref() else {
            return Ok(());
        };
        let heads = self.store.heads();
        for author in c.log().authors() {
            let held = heads.get(author).map_or(0, |(seq, _)| seq) as usize;
            for e in c.log().chain(author).iter().skip(held) {
                self.store.append(e.clone())?;
            }
        }
        Ok(())
    }

    /// Start a new circle with this device as its owner and admin.
    pub fn init(&mut self, tag: &str) -> Result<Created, Error> {
        if self.circle.is_some() {
            return Err(Error::BadEncoding("this device is already in a circle"));
        }
        let suite = Suite::default();
        let epoch_key = random32();
        // The recovery member. Recovery by words arrives in M4 (G-024): for now a
        // random secret in a file, to be kept somewhere safe.
        let recovery_seed = random32();
        let recovery_secret = suite
            .hasher
            .hash("circle/v0/recovery-keys", &[&recovery_seed]);
        let recovery = Device::from_secrets(recovery_seed, recovery_secret);
        let recovery_file = self.dir.join("recovery.secret");
        write_secret(
            &recovery_file,
            &format!(
                "{} {}\n",
                hex::encode(&recovery_seed),
                hex::encode(&recovery_secret)
            ),
        )?;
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
        let outcome = self
            .circle_mut()?
            .ingest(&suite.crypto(), now_ms(), genesis)?;
        debug_assert_eq!(outcome, Ingested::Stored);
        self.persist_new()?;
        Ok(Created {
            circle,
            device: self.device_id(),
            recovery_file,
        })
    }

    fn circle_mut(&mut self) -> Result<&mut Circle, Error> {
        self.circle.as_mut().ok_or(Error::BadEncoding(
            "this device is not in a circle yet: run init or join first",
        ))
    }

    /// Write one entry as this device and keep it.
    fn write_entry(
        &mut self,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
    ) -> Result<Entry, Error> {
        let suite = Suite::default();
        let me = self.device_id();
        let c = self.need_circle()?;
        let chain = c.log().chain(&me);
        let (seq, prev, last_hlc) = chain.last().map_or((1, None, None), |l| {
            (l.header.seq + 1, Some(l.id), Some(l.header.hlc))
        });
        let epoch = c.state().epoch;
        let key = *self.keys.get(&epoch).ok_or(Error::BadEncoding(
            "this device does not hold the current key",
        ))?;
        let head = newest_control(c);
        let mut clock = last_hlc.map_or_else(HlcClock::new, HlcClock::from_last);
        let header = Header {
            circle: c.id(),
            author: me,
            seq,
            prev,
            epoch,
            class,
            hlc: clock.tick(now_ms()),
            control_head: head,
            kind: kind.to_string(),
            schema: 1,
        };
        let entry = seal_entry(
            &suite.hasher,
            &self.device.signer,
            &suite.aead,
            &OsEntropy,
            &key,
            header,
            payload,
        )?;
        self.circle_mut()?
            .ingest(&suite.crypto(), now_ms(), entry.clone())?;
        self.persist_new()?;
        Ok(entry)
    }

    /// Add a record of an app-defined kind. The text is the payload.
    pub fn add(&mut self, kind: &str, text: &str) -> Result<Entry, Error> {
        self.write_entry(EntryClass::Data, kind, text.as_bytes())
    }

    /// What a new device shows an admin, before it is in any circle.
    pub fn join_request(&self) -> JoinRequest {
        JoinRequest {
            device: self.device_id(),
            agreement: self.device.agreement,
            label: self.label.clone(),
        }
    }

    pub fn join_request_code(&self) -> String {
        self.join_request().to_code(&Suite::default().hasher)
    }

    /// As an admin: let a device in, and make the invite that carries the keys.
    pub fn invite(
        &mut self,
        request_code: &str,
        role: Role,
        kinds: &[String],
    ) -> Result<String, Error> {
        let suite = Suite::default();
        let req = JoinRequest::from_code(&suite.hasher, request_code)?;
        let c = self.need_circle()?;
        let (circle, tag) = (c.id(), c.state().tag.clone().unwrap_or_default());
        let sealed: Vec<(Epoch, Vec<u8>)> = self
            .keys
            .iter()
            .map(|(e, k)| (*e, suite.boxes.seal_to(&req.agreement, k, &OsEntropy)))
            .collect();
        let add = Control::Add {
            device: req.device,
            agreement: req.agreement,
            role,
            label: req.label.clone(),
            allowed_kinds: kinds.to_vec(),
            sealed_keys: sealed.clone(),
        };
        let e = self.write_entry(EntryClass::Control, add.kind(), &add.encode())?;
        match self.need_circle()?.status(&e.id) {
            Some(Status::Valid) => {}
            Some(Status::Invalid(why)) => {
                return Err(Error::BadEncoding(why));
            }
            _ => return Err(Error::BadEncoding("this device may not add members")),
        }
        Ok(Invite {
            circle,
            tag,
            sealed_keys: sealed,
        }
        .to_code(&suite.hasher))
    }

    /// As a new device: take an invite, open the keys, remember the circle.
    pub fn join(&mut self, invite_code: &str, folder: Option<&Path>) -> Result<Invite, Error> {
        if self.circle.is_some() {
            return Err(Error::BadEncoding("this device is already in a circle"));
        }
        let suite = Suite::default();
        let inv = Invite::from_code(&suite.hasher, invite_code)?;
        let mut opened = Vec::new();
        for (epoch, sealed) in &inv.sealed_keys {
            let key =
                suite
                    .boxes
                    .open_sealed(&self.device.secret, sealed)
                    .ok_or(Error::BadEncoding(
                        "this invite was made for another device",
                    ))?;
            let key: [u8; 32] = key
                .try_into()
                .map_err(|_| Error::BadEncoding("key length"))?;
            opened.push((*epoch, key));
        }
        if opened.is_empty() {
            return Err(Error::BadEncoding("the invite carries no keys"));
        }
        self.store.kv_set("circle", &inv.circle.0)?;
        self.circle = Some(Circle::new(inv.circle));
        for (e, k) in opened {
            self.learn_key(e, k)?;
        }
        if let Some(f) = folder {
            self.set_folder(f)?;
        }
        Ok(inv)
    }

    /// Pull what others wrote, push what we wrote. Safe to repeat and to cut.
    pub fn sync(&mut self) -> Result<SyncReport, Error> {
        let folder = self
            .folder
            .clone()
            .ok_or(Error::BadEncoding("no shared folder is set: use --folder"))?;
        let store = DirBlindStore::new(folder);
        self.sync_with(&store)
    }

    pub fn sync_with(&mut self, store: &dyn BlindStore) -> Result<SyncReport, Error> {
        let suite = Suite::default();
        let keys = self.keys.clone();
        let mut seen: BTreeSet<String> = self.store.seen_all()?.into_iter().collect();
        let before = seen.clone();
        let me = self.device_id();
        let c = self.circle_mut()?;
        let mut report = kibiina_sync::pull(c, store, &keys, &suite.crypto(), now_ms(), &mut seen)
            .map_err(|e| Error::Storage(e.to_string()))?;
        let new_seen: Vec<String> = seen.difference(&before).cloned().collect();
        self.store.seen_add(&new_seen)?;
        self.persist_new()?;
        let c = self.need_circle()?;
        let pushed = kibiina_sync::push(c, &me, store, &keys, &suite.crypto(), &OsEntropy)
            .map_err(|e| Error::Storage(e.to_string()))?;
        report.uploaded = pushed.uploaded;
        report.store_forks = pushed.store_forks;
        Ok(report)
    }

    /// Write a bundle of everything this device holds, for sending by hand.
    pub fn export(&self) -> Result<Vec<u8>, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        let mem = MemBlindStore::new();
        let authors: Vec<DeviceId> = c.log().authors().copied().collect();
        for a in authors {
            kibiina_sync::push(c, &a, &mem, &self.keys, &suite.crypto(), &OsEntropy)
                .map_err(|e| Error::Storage(e.to_string()))?;
        }
        let files: Files = mem
            .names()
            .into_iter()
            .filter_map(|n| mem.get(&n).ok().flatten().map(|b| (n, b)))
            .collect();
        Ok(encode_bundle(&files))
    }

    /// Read a bundle. Everything in it goes through the same checks as a pull.
    pub fn import(&mut self, bytes: &[u8]) -> Result<SyncReport, Error> {
        let files = decode_bundle(bytes)?;
        let mem = MemBlindStore::new();
        for (name, data) in files {
            // A name that breaks the rules is a damaged bundle, not a crash.
            mem.put_if_absent(&name, &data)
                .map_err(|_| Error::BadEncoding("the bundle has a bad file name"))?;
        }
        let suite = Suite::default();
        let keys = self.keys.clone();
        let c = self.circle_mut()?;
        let report = kibiina_sync::pull(
            c,
            &mem,
            &keys,
            &suite.crypto(),
            now_ms(),
            &mut BTreeSet::new(),
        )
        .map_err(|e| Error::Storage(e.to_string()))?;
        self.persist_new()?;
        Ok(report)
    }

    /// The history that counts, oldest first, with text payloads shown as text.
    pub fn list(&self) -> Result<Vec<Row>, Error> {
        let c = self.need_circle()?;
        Ok(c.valid_replay()
            .into_iter()
            .filter(|e| e.header.class == EntryClass::Data)
            .map(|e| Row {
                author: e.header.author,
                seq: e.header.seq,
                kind: e.header.kind.clone(),
                text: c.log().payload(&e.id).map_or_else(
                    || "(sealed: key not held yet)".to_string(),
                    |p| String::from_utf8_lossy(p).into_owned(),
                ),
            })
            .collect())
    }

    /// Members as `(device, label, role words)`.
    pub fn members(&self) -> Result<Vec<(DeviceId, String, String)>, Error> {
        let c = self.need_circle()?;
        Ok(c.state()
            .members
            .iter()
            .map(|(d, m)| {
                let role = if m.recovery {
                    "recovery".to_string()
                } else if m.is_removed() {
                    "removed".to_string()
                } else {
                    m.current_role().as_str().to_string()
                };
                (*d, m.label.clone(), role)
            })
            .collect())
    }

    pub fn state_hash(&self) -> Result<[u8; 32], Error> {
        Ok(self.need_circle()?.state_hash(&Suite::default().hasher))
    }
}

/// The newest control entry we hold, in replay order.
fn newest_control(c: &Circle) -> Option<EntryId> {
    c.log()
        .replay()
        .into_iter()
        .rev()
        .find(|e| e.header.class == EntryClass::Control)
        .map(|e| e.id)
}
