//! One device's state on disk, and what it does with it.
//!
//! A profile is a folder: `device.key` (the device's secrets, owner-only
//! permissions), `state.db` (SQLite: entries, epoch keys, settings) and, after
//! `init`, `recovery.secret`. The circle in memory is rebuilt from the entries
//! on every open, since the log is the truth (ADR-0008).

use std::collections::{BTreeMap, BTreeSet};
#[cfg(all(unix, feature = "native"))]
use std::fs;
#[cfg(feature = "native")]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use kibiina_core::circle::Circle;
use kibiina_core::crypto::{Entropy, KeyAgreement, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header};
use kibiina_core::error::Error;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::log::Crypto;
use kibiina_core::membership::{Control, Status};
use kibiina_core::role::Role;
use kibiina_core::seal::seal_entry;
use kibiina_crypto::{Ed25519Signer, OsEntropy, Suite};
use kibiina_store::Persist;
#[cfg(feature = "native")]
use kibiina_store::SqliteStore;
#[cfg(feature = "native")]
use kibiina_sync::private;
use kibiina_sync::{BlindStore, DirBlindStore, Keys, MemBlindStore, StoreError, SyncReport};

use crate::bundle::{Files, decode_bundle, encode_bundle};
use crate::code::{Invite, JoinRequest};
use crate::newer::own_kind;
use crate::recover::Turn;
use crate::snapshot::{
    self, Mark, NoteVerifier, OpenReport, SNAPSHOT_KEY, Snapshot, chain_start, chain_step,
};

/// A device's secrets. Never leave the profile folder.
pub(crate) struct Device {
    pub(crate) signer: Ed25519Signer,
    pub(crate) seed: [u8; 32],
    pub(crate) secret: [u8; 32],
    pub(crate) agreement: Vec<u8>,
}

/// Seal `plain` to a member's public agreement key, in the suite the key names.
/// Fails if the key is not one we can seal to.
pub(crate) fn seal_to(recipient: &[u8], plain: &[u8]) -> Result<Vec<u8>, Error> {
    Suite::default()
        .boxes
        .seal_to(recipient, plain, &OsEntropy)
        .ok_or(Error::BadEncoding(
            "a member's agreement key is not one we can seal to",
        ))
}

impl Device {
    pub(crate) fn from_secrets(seed: [u8; 32], secret: [u8; 32]) -> Self {
        Self {
            signer: Ed25519Signer::from_seed(seed),
            seed,
            secret,
            agreement: Suite::default().boxes.agreement_public(&secret),
        }
    }
}

#[cfg(feature = "native")]
pub(crate) fn io(e: std::io::Error) -> Error {
    Error::Storage(e.to_string())
}

/// A directory with at least this many segments we have dealt with is long enough
/// that asking each author for what is new beats listing it whole.
const DELTA_MIN_FILES: usize = 64;
/// How often a long directory is listed whole.
const FULL_LISTING_EVERY_MS: u64 = 86_400_000;
/// What is noted about each place a device syncs with, as `<what>/<place>`.
const PLACE_NOTES: [&str; 3] = ["last_full_listing", "pushed_through", "pointer_published"];

static CLOCK: std::sync::OnceLock<fn() -> u64> = std::sync::OnceLock::new();

/// Tell this library where time comes from, once. A browser build has no system
/// clock to read and must call this before anything else. Returns false if a
/// clock was already set.
pub fn set_clock(now: fn() -> u64) -> bool {
    CLOCK.set(now).is_ok()
}

pub(crate) fn now_ms() -> u64 {
    if let Some(f) = CLOCK.get() {
        return f();
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

pub(crate) fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    OsEntropy.fill(&mut b);
    b
}

/// Write a file only its owner can read, replacing one that is there. For the
/// recovery card and anything else that holds the words (G-133).
#[cfg(feature = "native")]
pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    // A card is often written to a stick. On Windows such a drive may have no
    // list of who may read, and the card must still be written there.
    #[cfg(windows)]
    let f = private::create_carried(path);
    #[cfg(not(windows))]
    let f = private::create(path);
    let mut f = f.map_err(io)?;
    f.write_all(bytes).map_err(io)?;
    f.sync_all().map_err(io)
}

/// Keep the database away from other people on a shared machine. It holds the
/// circle's keys (G-133). The folder was closed when it was made.
#[cfg(feature = "native")]
fn make_private(db: &Path) -> Result<(), Error> {
    // Make the file before SQLite does, so it is never open to others, even briefly.
    private::touch(db).map_err(io)?;
    // The files SQLite keeps beside it. On Windows they take the folder's list.
    #[cfg(unix)]
    for suffix in ["-wal", "-shm"] {
        use std::os::unix::fs::PermissionsExt;
        let mut name = db.as_os_str().to_owned();
        name.push(suffix);
        let p = PathBuf::from(name);
        if p.exists() {
            fs::set_permissions(&p, fs::Permissions::from_mode(0o600)).map_err(io)?;
        }
    }
    Ok(())
}

/// What `init` made, for the person to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub circle: CircleId,
    pub device: DeviceId,
    /// The recovery phrase. Shown once, never stored (spec 06).
    pub words: Vec<String>,
}

/// The devices a hub should serve, from the circle log (`Profile::hub_roster`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubRoster {
    pub version: u64,
    /// `(channel public key, is an admin)`.
    pub devices: Vec<([u8; 32], bool)>,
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
    pub(crate) dir: PathBuf,
    pub(crate) store: Box<dyn Persist>,
    pub(crate) device: Device,
    pub(crate) label: String,
    pub(crate) circle: Option<Circle>,
    pub(crate) keys: Keys,
    /// The key each rotation sealed to this device held, by the rotation's entry.
    /// What a record is sealed under comes from here, so that it is always a key
    /// a valid rotation gave (ADR-0030). Rebuilt when the profile opens.
    pub(crate) rotation_keys: BTreeMap<EntryId, [u8; 32]>,
    /// Control entries whose boxes this device has already opened.
    pub(crate) opened_boxes: BTreeSet<EntryId>,
    pub(crate) folder: Option<PathBuf>,
    /// The address of a hub (no token in it), when this device uses one.
    pub(crate) hub: Option<String>,
    /// Argon2 settings for the recovery phrase. Production unless a test says otherwise.
    pub(crate) argon: kibiina_crypto::recovery::Argon,
    /// How old a restore claim must be to count as abandoned.
    pub(crate) claim_stale_ms: u64,
    /// The person says the device holding the restore turn has stopped.
    pub(crate) take_over_turn: bool,
    /// The claim last asked for, kept until it is used (G-324).
    pub(crate) asked_claim: Option<String>,
    /// How far this device's own checks have got, per author (ADR-0022).
    pub(crate) marks: BTreeMap<DeviceId, Mark>,
    /// Who to tell how far a sync has got (G-092).
    pub(crate) progress: Option<Box<dyn FnMut(usize, usize) + Send>>,
    pub(crate) note_full_ms: u64,
    pub(crate) note_cursor: u64,
    /// What the last open did.
    pub(crate) opened: OpenReport,
    /// Pieces of pictures on this device and in no store (told by the app).
    pub(crate) waiting: kibiina_backup::Waiting,
}

impl Profile {
    /// Open a profile folder, making it and a new device key on first use.
    /// A key sealed by an app does not open here: see [`Profile::open_with`].
    #[cfg(feature = "native")]
    pub fn open(dir: &Path, label: &str) -> Result<Self, Error> {
        Self::open_with(dir, label, None)
    }

    /// Like [`Profile::open`], with the key an app keeps in the system's key
    /// store (ADR-0051). With it, a new device key is written sealed and a
    /// plain one is sealed in place. Without it, a sealed key is refused.
    #[cfg(feature = "native")]
    pub fn open_with(dir: &Path, label: &str, wrap: Option<&[u8; 32]>) -> Result<Self, Error> {
        private::make_dir(dir).map_err(io)?;
        let db_path = dir.join("state.db");
        make_private(&db_path)?;
        let (seed, secret) = crate::keyseal::load_or_make(dir, wrap)?;
        let store = SqliteStore::open(&db_path)?;
        // SQLite may have made the -wal and -shm files just now.
        make_private(&db_path)?;
        Self::from_parts(seed, secret, Box::new(store), dir.to_path_buf(), label)
    }

    /// Make a new device's secrets: a signing seed and an agreement secret.
    pub fn new_device_secrets() -> ([u8; 32], [u8; 32]) {
        (random32(), random32())
    }

    /// Build a profile from a device's secrets and somewhere to keep things.
    /// The browser build uses this with a memory store it journals to IndexedDB.
    pub fn from_parts(
        seed: [u8; 32],
        secret: [u8; 32],
        store: Box<dyn Persist>,
        dir: PathBuf,
        label: &str,
    ) -> Result<Self, Error> {
        let mut p = Self {
            dir,
            store,
            device: Device::from_secrets(seed, secret),
            label: label.to_string(),
            circle: None,
            keys: Keys::new(),
            rotation_keys: BTreeMap::new(),
            opened_boxes: BTreeSet::new(),
            folder: None,
            hub: None,
            argon: kibiina_crypto::recovery::PRODUCTION,
            claim_stale_ms: 15 * 60 * 1000,
            take_over_turn: false,
            asked_claim: None,
            marks: BTreeMap::new(),
            progress: None,
            note_full_ms: 0,
            note_cursor: 0,
            opened: OpenReport::none(),
            waiting: kibiina_backup::Waiting::default(),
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
        if let Some(h) = self.store.kv_get("hub")? {
            self.hub = Some(String::from_utf8_lossy(&h).into_owned());
        }
        if let Some(f) = self.store.kv_get("folder")? {
            self.folder = Some(PathBuf::from(String::from_utf8_lossy(&f).into_owned()));
        }
        self.load_keys()?;
        self.load_circle(true)?;
        if self.circle.is_some() {
            self.refresh_keys()?;
        }
        Ok(())
    }

    /// The circle keys kept in the database.
    fn load_keys(&mut self) -> Result<(), Error> {
        for (k, v) in self.store.kv_prefix("key/")? {
            // "key/3" is the first key of epoch 3, "key/3.1" a second one (ADR-0030).
            let name = &k["key/".len()..];
            let epoch: u32 = name
                .split('.')
                .next()
                .and_then(|n| n.parse().ok())
                .ok_or(Error::BadEncoding("key name"))?;
            self.keys.insert(
                Epoch(epoch),
                v.try_into()
                    .map_err(|_| Error::BadEncoding("stored key length"))?,
            );
        }
        Ok(())
    }

    /// The key that seals this device's note of what it has checked.
    fn note_key(&self) -> [u8; 32] {
        snapshot::note_key(
            &Suite::default().hasher,
            &self.device.seed,
            &self.device.secret,
        )
    }

    /// Build the circle from the stored entries. With `trust`, signatures the
    /// device's own sealed note vouches for are not checked again (ADR-0022).
    /// Without it, every one is.
    fn load_circle(&mut self, trust: bool) -> Result<(), Error> {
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
        let now = now_ms();
        let prior = if trust {
            self.store
                .kv_get(SNAPSHOT_KEY)?
                .and_then(|b| Snapshot::open(&suite.aead, &self.note_key(), &id, &b))
        } else {
            None
        };
        let plan = snapshot::plan(&suite.hasher, prior.as_ref(), &id, &all, now);
        let entries = all.len() as u64;
        let verifier = NoteVerifier::new(&suite.verifier, plan.trusted);
        let crypto = kibiina_core::log::Crypto {
            hasher: &suite.hasher,
            verifier: &verifier,
            aead: &suite.aead,
        };
        // Stored entries went through every check once. They go again, so a
        // damaged file is noticed rather than trusted. Control entries go first
        // and entries ahead of their chain are retried. The checks run in full
        // except for signatures the device's own note covers.
        let report = kibiina_sync::ingest_batch(&mut c, &crypto, now, all);
        if report.held > 0 || report.rejected_total() > 0 {
            return Err(Error::Storage(format!(
                "the stored log is damaged: {} entries refused, {} cannot be placed",
                report.rejected_total(),
                report.held
            )));
        }
        self.opened = OpenReport {
            entries,
            trusted: verifier.skipped(),
            checked: verifier.checked(),
            how: plan.how,
            changed_authors: plan.changed_authors,
            last_full_ms: plan.full_ms,
        };
        self.note_full_ms = plan.full_ms;
        self.note_cursor = plan.next_cursor;
        self.marks.clear();
        self.circle = Some(c);
        self.refresh_note()
    }

    /// Pick up what another command on this home has written since this
    /// profile was opened or last caught up, and say whether anything changed
    /// (G-271). A device that stays on (`sync --every`, `hub --every`) holds the
    /// circle in memory, while `add`, `invite`, `remove` and `link` run as other
    /// processes on the same database. Without this its copy goes stale: new
    /// records are never sent, and its next entry takes a sequence number a
    /// command already used. Cheap when nothing changed: one query for each
    /// author's newest entry and a few settings.
    ///
    /// Records added since are read on their own, so the cost follows what is
    /// new and not the length of the history (G-302). Anything else, such as
    /// another circle, hub or folder, or a log that no longer agrees with
    /// memory, reads it all again.
    pub fn catch_up(&mut self) -> Result<bool, Error> {
        if !self.disk_differs()? {
            return Ok(false);
        }
        if !self.read_what_is_new()? {
            self.load()?;
        }
        Ok(true)
    }

    /// Take in the entries added to the database since memory last agreed with
    /// it, each through all seven checks. False means memory could not be
    /// brought up to date this way and everything must be read again.
    fn read_what_is_new(&mut self) -> Result<bool, Error> {
        if !self.settings_match()? {
            return Ok(false);
        }
        let Some(c) = self.circle.as_ref() else {
            return Ok(false);
        };
        let mut new = Vec::new();
        for (author, (seq, _)) in self.store.heads().iter() {
            let chain = c.log().chain(author);
            let held = chain.len() as u64;
            if *seq <= held {
                continue;
            }
            // The entry both sides hold last must be the same one.
            if let Some(last) = chain.last()
                && self.store.range(author, held, held).first().map(|e| e.id) != Some(last.id)
            {
                return Ok(false);
            }
            new.extend(self.store.range(author, held + 1, *seq));
        }
        self.load_keys()?;
        let suite = Suite::default();
        let keys = self.keys.clone();
        let c = self.circle_mut()?;
        for (e, k) in &keys {
            c.add_epoch_key(&suite.aead, *e, *k);
        }
        let report = kibiina_sync::ingest_batch(c, &suite.crypto(), now_ms(), new);
        if report.held > 0 || report.rejected_total() > 0 {
            return Ok(false);
        }
        self.refresh_keys()?;
        // Whatever is still different (an entry that would not decode, an
        // author gone) is for the full read to find and say.
        if self.disk_differs()? {
            return Ok(false);
        }
        self.refresh_note()?;
        Ok(true)
    }

    /// Does the database hold something this profile's memory does not, or the
    /// other way round? Either way the database wins: it is what a restart
    /// would read, and what every other command has already acted on.
    fn disk_differs(&self) -> Result<bool, Error> {
        if !self.settings_match()? {
            return Ok(true);
        }
        let Some(c) = self.circle.as_ref() else {
            return Ok(false);
        };
        let stored = self.store.heads();
        let mut authors = 0;
        for (author, (seq, id)) in stored.iter() {
            authors += 1;
            if c.log().head_seq(author) != *seq
                || c.log().chain(author).last().map(|e| e.id) != Some(*id)
            {
                return Ok(true);
            }
        }
        // An entry only memory holds was never saved, so it is not real yet.
        let held = c
            .log()
            .authors()
            .filter(|a| c.log().head_seq(a) > 0)
            .count();
        Ok(held != authors)
    }

    /// Are the hub, the folder and the circle in the database the ones held?
    fn settings_match(&self) -> Result<bool, Error> {
        let text = |k: &str| -> Result<Option<String>, Error> {
            Ok(self
                .store
                .kv_get(k)?
                .map(|v| String::from_utf8_lossy(&v).into_owned()))
        };
        if text("hub")? != self.hub || text("folder")?.map(PathBuf::from) != self.folder {
            return Ok(false);
        }
        let stored = self.store.kv_get("circle")?;
        let held = self.circle.as_ref().map(|c| c.id().0);
        Ok(stored.as_deref() == held.as_ref().map(|id| id.as_slice()))
    }

    /// What the last open did: how many signatures it checked, how many it took
    /// from the note, and why it checked everything if it did.
    pub fn opened(&self) -> OpenReport {
        self.opened
    }

    /// Check every signature of every stored entry now, ignoring the note, and
    /// write a fresh note. For a person who wants to be sure (`kibiina check`),
    /// and the cure if anything looks wrong. Fails, and leaves the circle as it
    /// was, if the stored log does not pass.
    pub fn check_everything(&mut self) -> Result<OpenReport, Error> {
        let keep = self.circle.take();
        self.load_circle(false).inspect_err(|_| {
            self.circle = keep;
        })?;
        Ok(self.opened)
    }

    /// Bring the note up to date with the entries held, and keep it. Cheap: it
    /// hashes only what is newer than the note.
    fn refresh_note(&mut self) -> Result<(), Error> {
        let Some(c) = self.circle.take() else {
            return Ok(());
        };
        let noted = self.note_log(&c);
        self.circle = Some(c);
        noted
    }

    /// Write down what of `c`'s log has been checked (ADR-0022).
    fn note_log(&mut self, c: &Circle) -> Result<(), Error> {
        let h = Suite::default().hasher;
        for author in c.log().authors() {
            let chain = c.log().chain(author);
            let (from, mut digest) = match self.marks.get(author) {
                Some(m) if (m.seq as usize) <= chain.len() => (m.seq as usize, m.digest),
                _ => (0, chain_start(&h, author)),
            };
            if from == chain.len() && from > 0 {
                continue;
            }
            for e in &chain[from..] {
                digest = chain_step(&h, &digest, e);
            }
            if let Some(last) = chain.last() {
                self.marks.insert(
                    *author,
                    Mark {
                        seq: chain.len() as u64,
                        head: last.id,
                        digest,
                    },
                );
            }
        }
        if self.note_full_ms == 0 {
            // A circle made or joined here: everything in it was checked as it came in.
            self.note_full_ms = now_ms();
        }
        let note = Snapshot {
            rules: snapshot::RULES,
            circle: c.id(),
            written_ms: now_ms(),
            full_ms: self.note_full_ms,
            cursor: self.note_cursor,
            marks: self.marks.clone(),
        };
        let sealed = note.seal(&Suite::default().aead, &OsEntropy, &self.note_key());
        self.store.kv_set(SNAPSHOT_KEY, &sealed)
    }

    /// How old a restore claim must be to count as abandoned. A setting for tests.
    pub fn set_claim_stale_ms_for_tests(&mut self, ms: u64) {
        self.claim_stale_ms = ms;
    }

    /// Make the database file complete on its own, as before copying it.
    pub fn flush(&self) -> Result<(), Error> {
        self.store.flush()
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

    /// The hub this device syncs with, as `http://host:port` (never the token).
    pub fn hub(&self) -> Option<&str> {
        self.hub.as_deref()
    }

    pub fn set_hub(&mut self, address: &str) -> Result<(), Error> {
        self.store.kv_set("hub", address.as_bytes())?;
        self.forget_places("hub:")?;
        self.hub = Some(address.to_string());
        Ok(())
    }

    /// The name this device has now (before joining, the one it will join with).
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Change this device's name, but only while it is in no circle. Once it has
    /// joined, its name is part of the circle's history and does not change here.
    /// Returns whether the name was changed.
    pub fn rename_before_joining(&mut self, label: &str) -> Result<bool, Error> {
        if self.circle.is_some() || label == self.label {
            return Ok(false);
        }
        self.store.kv_set("label", label.as_bytes())?;
        self.label = label.to_string();
        Ok(true)
    }

    pub fn set_folder(&mut self, folder: &Path) -> Result<(), Error> {
        self.store
            .kv_set("folder", folder.to_string_lossy().as_bytes())?;
        self.forget_places("dir:")?;
        self.folder = Some(folder.to_path_buf());
        Ok(())
    }

    /// A different place holds different files: forget what we noted about
    /// the places of this kind (hubs or folders), and look at all of the new
    /// one next time.
    fn forget_places(&mut self, kind: &str) -> Result<(), Error> {
        for what in PLACE_NOTES {
            for (k, _) in self.store.kv_prefix(&format!("{what}/{kind}"))? {
                self.store.kv_set(&k, &[])?;
            }
        }
        Ok(())
    }

    pub(crate) fn need_circle(&self) -> Result<&Circle, Error> {
        self.circle.as_ref().ok_or(Error::NotInCircle)
    }

    /// Keep a key for an epoch. True if this device did not hold it yet. An epoch
    /// can have more than one key (ADR-0030), so a held epoch is not a held key.
    pub(crate) fn learn_key(&mut self, epoch: Epoch, key: [u8; 32]) -> Result<bool, Error> {
        if !self.keys.insert(epoch, key) {
            return Ok(false);
        }
        let n = self.keys.all(&epoch).len() - 1;
        let name = if n == 0 {
            format!("key/{}", epoch.0)
        } else {
            format!("key/{}.{n}", epoch.0)
        };
        self.store.kv_set(&name, &key)?;
        if let Some(c) = self.circle.as_mut() {
            c.add_epoch_key(&Suite::default().aead, epoch, key);
        }
        Ok(true)
    }

    /// The key new records are sealed under: one that a valid rotation of the
    /// current epoch gave this device, the smallest so that devices holding the
    /// same keys choose the same one. A key from a rotation that was later judged
    /// invalid is never chosen, since its writer may be a removed device. Before
    /// any rotation, or when the keys came only in an invite, the smallest held.
    pub(crate) fn writing_key(&self) -> Result<(Epoch, [u8; 32]), Error> {
        let epoch = self.need_circle()?.state().epoch;
        Ok((epoch, self.key_at(epoch)?))
    }

    /// The key to seal under for an epoch: see [`Profile::writing_key`].
    pub(crate) fn key_at(&self, epoch: Epoch) -> Result<[u8; 32], Error> {
        let st = self.need_circle()?.state();
        let chosen = st
            .rotations
            .get(&epoch)
            .and_then(|rs| {
                rs.iter()
                    .filter_map(|r| self.rotation_keys.get(&r.id))
                    .min()
            })
            .or_else(|| self.keys.get(&epoch));
        chosen.copied().ok_or(Error::MissingKey(
            "this device does not hold the current key",
        ))
    }

    /// Save every entry the circle holds that the database does not.
    pub(crate) fn persist_new(&mut self) -> Result<(), Error> {
        let Some(c) = self.circle.take() else {
            return Ok(());
        };
        let kept = self.persist_log(&c);
        self.circle = Some(c);
        kept
    }

    /// Keep the entries of `c`'s log that the database does not hold yet.
    fn persist_log(&mut self, c: &Circle) -> Result<(), Error> {
        let heads = self.store.heads();
        let mut new = Vec::new();
        for author in c.log().authors() {
            let (held, stored_head) = heads
                .get(author)
                .map_or((0, None), |(s, id)| (s as usize, Some(id)));
            // Another command may have used a sequence number this profile also
            // used. Skipping the stored count would lose our entry without a word
            // while the store went on to carry two entries at one number (G-271).
            // Compare the last place both sides reach: the other writer may be
            // several entries ahead (G-513).
            let mine = c.log().chain(author);
            let both = held.min(mine.len());
            if let Some(last) = both.checked_sub(1).and_then(|i| mine.get(i)) {
                let theirs = if both == held {
                    stored_head
                } else {
                    self.store
                        .range(author, both as u64, both as u64)
                        .first()
                        .map(|e| e.id)
                };
                if theirs != Some(last.id) {
                    return Err(Error::Fork {
                        author: *author,
                        seq: both as u64,
                    });
                }
            }
            new.extend(mine.iter().skip(held).cloned());
        }
        if !new.is_empty() {
            self.store.append_all(new)?;
            self.note_log(c)?;
        }
        Ok(())
    }

    /// Pull from a store, keeping what is checked as it goes (G-092): a first
    /// sync of thousands of entries is slow on a cheap phone, and a phone may
    /// stop the app part way. `delta` picks the shorter listing.
    pub(crate) fn pull_keeping(
        &mut self,
        store: &dyn BlindStore,
        keys: &Keys,
        crypto: &Crypto,
        seen: &mut BTreeSet<String>,
        delta: bool,
    ) -> Result<Result<SyncReport, StoreError>, Error> {
        let me = self.device_id();
        let mut c = self.circle.take().ok_or(Error::NotInCircle)?;
        let mut told = self.progress.take();
        let mut failed: Option<Error> = None;
        let mut step = |c: &Circle, finished: &[String], done: usize, total: usize| {
            if failed.is_none() {
                // Entries first, then the names (G-131).
                failed = self
                    .persist_log(c)
                    .and_then(|()| self.store.seen_add(finished))
                    .err();
            }
            if let Some(told) = told.as_mut() {
                told(done, total);
            }
        };
        let pulled = if delta {
            kibiina_sync::pull_delta_in_steps(
                &mut c,
                store,
                keys,
                crypto,
                now_ms(),
                seen,
                &me,
                &mut step,
            )
        } else {
            kibiina_sync::pull_in_steps(&mut c, store, keys, crypto, now_ms(), seen, &mut step)
        };
        self.progress = told;
        self.circle = Some(c);
        match failed {
            Some(e) => Err(e),
            None => Ok(pulled),
        }
    }

    /// Be told how far a sync or restore has got through what it fetched,
    /// for a count on the screen:
    /// `(checked, total)`, every [`kibiina_sync::STEP`] entries and at the end.
    pub fn on_progress(&mut self, told: impl FnMut(usize, usize) + Send + 'static) {
        self.progress = Some(Box::new(told));
    }

    pub(crate) fn circle_mut(&mut self) -> Result<&mut Circle, Error> {
        self.circle.as_mut().ok_or(Error::NotInCircle)
    }

    /// Write one entry as this device and keep it.
    pub(crate) fn write_entry(
        &mut self,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
    ) -> Result<Entry, Error> {
        let signer = Ed25519Signer::from_seed(self.device.seed);
        self.write_entry_as(&signer, class, kind, payload)
    }

    /// Write one entry signed by `signer` (this device, or the recovery member
    /// during a restore) and keep it.
    pub(crate) fn write_entry_as(
        &mut self,
        signer: &Ed25519Signer,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
    ) -> Result<Entry, Error> {
        self.write_entry_at(signer, class, kind, payload, None)
    }

    /// As [`Profile::write_entry_as`], sealed under the key of `sealed_at` when
    /// that is given, and under the current epoch's key when it is not. A rotation
    /// that must reach a device which holds only an older key is sealed at that
    /// older epoch (ADR-0030).
    pub(crate) fn write_entry_at(
        &mut self,
        signer: &Ed25519Signer,
        class: EntryClass,
        kind: &str,
        payload: &[u8],
        sealed_at: Option<Epoch>,
    ) -> Result<Entry, Error> {
        let mut written = self.write_entries(signer, class, kind, &[payload], sealed_at)?;
        written
            .pop()
            .ok_or(Error::Storage("nothing was written".into()))
    }

    /// Write one entry for each payload and keep them together: the history is
    /// looked at once however many there are (G-190).
    ///
    /// Another writer on this home (the app's other thread, or a command) may
    /// take the next number first. A record is then written again after it
    /// (G-513): what was not saved was never sent, so no number is used twice.
    /// A control entry is not, because what it says was worked out from a
    /// history that has since moved.
    fn write_entries(
        &mut self,
        signer: &Ed25519Signer,
        class: EntryClass,
        kind: &str,
        payloads: &[&[u8]],
        sealed_at: Option<Epoch>,
    ) -> Result<Vec<Entry>, Error> {
        let me = signer.device_id();
        let mut tries = 0;
        loop {
            match self.write_entries_once(signer, class, kind, payloads, sealed_at) {
                Err(Error::Fork { author, .. })
                    if author == me && class == EntryClass::Data && tries < 20 =>
                {
                    tries += 1;
                }
                done => return done,
            }
        }
    }

    fn write_entries_once(
        &mut self,
        signer: &Ed25519Signer,
        class: EntryClass,
        kind: &str,
        payloads: &[&[u8]],
        sealed_at: Option<Epoch>,
    ) -> Result<Vec<Entry>, Error> {
        let suite = Suite::default();
        let me = signer.device_id();
        // The next sequence number comes from the saved log, not from a copy
        // another command has already moved past (G-271).
        self.catch_up()?;
        let c = self.need_circle()?;
        let chain = c.log().chain(&me);
        let (mut seq, mut prev, last_hlc) = chain.last().map_or((1, None, None), |l| {
            (l.header.seq + 1, Some(l.id), Some(l.header.hlc))
        });
        let epoch = sealed_at.unwrap_or(c.state().epoch);
        let key = self.key_at(epoch)?;
        let head = newest_control(c);
        let wall = now_ms();
        let mut clock = last_hlc.map_or_else(HlcClock::new, HlcClock::from_last);
        // The clock is max(wall clock, the last stamp seen): what this device has
        // read counts, so its entry sorts after it even when its own clock runs
        // behind (spec 03, ADR-0031, G-201). A stamp more than a day ahead is
        // left out, so one bad clock cannot drag the rest forward.
        for author in c.log().authors() {
            if let Some(last) = c.log().chain(author).last() {
                clock.observe(wall, last.header.hlc);
            }
        }
        let circle = c.id();
        let mut entries = Vec::with_capacity(payloads.len());
        for payload in payloads {
            let header = Header {
                circle,
                author: me,
                seq,
                prev,
                epoch,
                class,
                hlc: clock.tick(wall),
                control_head: head,
                kind: kind.to_string(),
                schema: 1,
            };
            let entry = seal_entry(
                &suite.hasher,
                signer,
                &suite.aead,
                &OsEntropy,
                &key,
                header,
                payload,
            )?;
            seq += 1;
            prev = Some(entry.id);
            entries.push(entry);
        }
        let saved = entries
            .iter()
            .try_for_each(|e| {
                self.circle_mut()?
                    .ingest(&suite.crypto(), now_ms(), e.clone())
                    .map(drop)
            })
            .and_then(|()| self.persist_new());
        if let Err(e) = saved {
            // Lost a race with another command on this home: forget what was
            // not saved, so memory matches what is stored.
            let _ = self.load();
            return Err(e);
        }
        if me == self.device_id() {
            // This device's own clock, not the entry's stamp, which a wrong
            // date can leave far ahead for good (G-393). Only the heartbeat
            // reads it, so a failure here does not fail the write.
            let _ = self
                .store
                .kv_set(crate::health::LAST_WRITE, &wall.to_be_bytes());
        }
        Ok(entries)
    }

    /// Add a record of an app-defined kind. The text is the payload.
    pub fn add(&mut self, kind: &str, text: &str) -> Result<Entry, Error> {
        own_kind(kind)?;
        self.write_entry(EntryClass::Data, kind, text.as_bytes())
    }

    /// Add many records of one kind at once, for bringing in old records. The
    /// history is opened once, not once for each (G-190), and they are saved
    /// together: all of them or none.
    pub fn add_many(&mut self, kind: &str, texts: &[&str]) -> Result<usize, Error> {
        own_kind(kind)?;
        if texts.is_empty() {
            return Ok(0);
        }
        let signer = Ed25519Signer::from_seed(self.device.seed);
        let payloads: Vec<&[u8]> = texts.iter().map(|t| t.as_bytes()).collect();
        let written = self.write_entries(&signer, EntryClass::Data, kind, &payloads, None)?;
        Ok(written.len())
    }

    /// What a new device shows an admin, before it is in any circle.
    pub fn join_request(&self) -> JoinRequest {
        JoinRequest {
            device: self.device_id(),
            agreement: self.device.agreement.clone(),
            label: self.label.clone(),
        }
    }

    pub fn join_request_code(&self) -> String {
        self.join_request().to_code(&Suite::default().hasher)
    }

    /// The number to read to whoever lets this device in (spec 02).
    pub fn join_check_number(&self) -> String {
        self.join_request().check_number(&Suite::default().hasher)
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
        let held: Vec<(Epoch, [u8; 32])> = self.keys.iter().map(|(e, k)| (*e, *k)).collect();
        let (sealed, checks) = self.seal_keys(&req.agreement, &held)?;
        let add = Control::Add {
            device: req.device,
            agreement: req.agreement.clone(),
            role,
            label: req.label.clone(),
            allowed_kinds: kinds.to_vec(),
            sealed_keys: sealed.clone(),
            checks,
        };
        let e = self.write_entry(EntryClass::Control, add.kind(), &add.encode())?;
        match self.need_circle()?.status(&e.id) {
            Some(Status::Valid) => {}
            Some(Status::Invalid(why)) => {
                return Err(Error::Refused(why));
            }
            _ => return Err(Error::Refused("this device may not add members")),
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
            return Err(Error::AlreadyInCircle);
        }
        let suite = Suite::default();
        let inv = Invite::from_code(&suite.hasher, invite_code)?;
        let mut opened = Vec::new();
        for (epoch, sealed) in &inv.sealed_keys {
            let key = suite
                .boxes
                .open_sealed(&self.device.secret, sealed)
                .ok_or(Error::Refused("this invite was made for another device"))?;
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
        let folder = self.folder.clone().ok_or(Error::NoFolder)?;
        let store = DirBlindStore::new(folder);
        self.sync_with(&store)
    }

    /// Take in what `store` holds and do nothing else: no key work, no
    /// heartbeat, nothing written to it. For a device that reads a long history
    /// in parts, so that each part is saved before the next is fetched
    /// (G-092, G-353). A [`Profile::sync_with`] must follow.
    pub fn take_in(&mut self, store: &dyn BlindStore) -> Result<SyncReport, Error> {
        let suite = Suite::default();
        self.catch_up()?;
        let mut seen: BTreeSet<String> = self.store.seen_all()?.into_iter().collect();
        let before = seen.clone();
        let keys = self.keys.clone();
        let c = self.circle_mut()?;
        let pulled = kibiina_sync::pull(c, store, &keys, &suite.crypto(), now_ms(), &mut seen);
        let new_seen: Vec<String> = seen.difference(&before).cloned().collect();
        // Entries first, then the names, as in `sync_with` (G-131).
        self.persist_new()?;
        self.store.seen_add(&new_seen)?;
        self.refresh_keys()?;
        pulled.map_err(|e| Error::Storage(e.to_string()))
    }

    pub fn sync_with(&mut self, store: &dyn BlindStore) -> Result<SyncReport, Error> {
        let suite = Suite::default();
        let mut report = SyncReport::default();
        let me = self.device_id();
        // A device that stays on must see what other commands wrote (G-271).
        self.catch_up()?;
        // A restore that was overtaken must not send what it signed (G-324).
        self.restore_turn(store)?;
        // A long directory is listed whole only now and then; in between each
        // author's directory is asked for what comes after what we hold (G-151).
        // Each place a device syncs with has its own notes (G-413).
        let place = store.place();
        let delta = self.use_delta_listing(&place, store.answers_heads())?;
        // Keys left for this device by an admin, used to find folders (G-250).
        let mut hints = Keys::new();
        let mut looked = false;
        // A key change learned from one pull opens the next epoch's directory,
        // so pull again until nothing new is learned.
        for _ in 0..8 {
            let mut keys = self.keys.clone();
            for (e, k) in &hints {
                keys.insert(*e, *k);
            }
            let mut seen: BTreeSet<String> = self.store.seen_all()?.into_iter().collect();
            let before = seen.clone();
            let pulled = self.pull_keeping(store, &keys, &suite.crypto(), &mut seen, delta)?;
            // Keep what arrived even when the link broke part way (G-150): a
            // catch-up on a poor link must move forward on every try.
            let new_seen: Vec<String> = seen.difference(&before).cloned().collect();
            // Entries first, then the names. If this device stops in between, the
            // segments are fetched again. The other way round they would be marked
            // as dealt with and never fetched again (G-131).
            self.persist_new()?;
            self.store.seen_add(&new_seen)?;
            report.absorb(pulled.map_err(|e| Error::Storage(e.to_string()))?);
            let mut more = self.refresh_keys()?;
            more |= self.confirm_keys(&hints)?;
            if !looked && self.wants_drop(report.held) {
                looked = true;
                hints = self.read_drops(store)?;
                more |= !hints.is_empty();
            }
            if !more {
                break;
            }
        }
        self.store.kv_set("held", &report.held.to_be_bytes())?;
        // A member admitted while another admin changed the key lacks the keys of
        // the gap: hand them over first, so that a rotation below can be sealed
        // under a key everyone holds (ADR-0031).
        report.carried += u32::try_from(self.carry_missing_keys()?).unwrap_or(u32::MAX);
        // Two admins who removed someone at the same time wrote two keys, and a
        // removed device holds one of them (ADR-0030). One more rotation closes it.
        if self.heal_exposed_epoch()? {
            report.healed += 1;
        }
        // A removed device keeps the hub's link line: draw a new secret where
        // it cannot read it (ADR-0043). It goes out with this push.
        self.renew_hub_secret()?;
        self.note_heads_seen()?;
        self.maybe_heartbeat()?;
        let keys = self.keys.clone();
        let through = if delta {
            self.pushed_through(&place)?
        } else {
            0
        };
        let c = self.need_circle()?;
        // Our own log, and the recovery member's: a device restored from the
        // words writes as the recovery member once, and must carry that entry.
        let mut authors = vec![me];
        let recovery: Vec<DeviceId> = c
            .state()
            .members
            .iter()
            .filter(|(d, m)| m.recovery && **d != me && c.log().head_seq(d) > 0)
            .map(|(d, _)| *d)
            .collect();
        // Looked at again here, after the reads, which can take long.
        let turn = self.restore_turn(store)?;
        // While our own entry there waits to be sent, it goes only to the
        // store where the turn was taken, where a rival can be seen.
        if turn != Turn::Elsewhere {
            authors.extend(recovery);
        }
        let c = self.need_circle()?;
        let mut recovery_sent = 0;
        let mut now_in_store = 0;
        for author in authors {
            let known = if author == me { through } else { 0 };
            let pushed = kibiina_sync::push_after(
                c,
                &author,
                store,
                &keys,
                &suite.crypto(),
                &OsEntropy,
                known,
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
            if author == me {
                now_in_store = c.log().head_seq(&me);
            } else {
                recovery_sent += pushed.uploaded.len();
            }
            // We wrote these: no need to fetch them back on the next pull.
            self.store.seen_add(&pushed.uploaded)?;
            report.uploaded.extend(pushed.uploaded);
            report.store_forks.extend(pushed.store_forks);
        }
        // Seen in the store with nothing left to send: the restore is over. A
        // browser's store only records what to upload, so it takes two rounds.
        if turn == Turn::Mine && recovery_sent == 0 {
            self.restore_over()?;
        }
        if !delta {
            // At most once a day, with the whole listing: join our small segments,
            // so a new phone or a restore makes a few requests and not one per
            // sync we ever had (G-152). Each pass uploads the small ones again
            // inside a bigger one, so it is not done more often.
            let note = format!("last_compaction/{place}");
            // Joining segments only tidies. A store with no room for it, or a
            // link that drops, is no reason to fail a sync that sent the
            // records: it is tried again another time.
            if self.a_day_since(&note)? && self.compact_store(store).is_ok() {
                self.store.kv_set(&note, &now_ms().to_be_bytes())?;
            }
        }
        self.store.kv_set(
            &format!("pushed_through/{place}"),
            &now_in_store.to_be_bytes(),
        )?;
        if !delta {
            self.store.kv_set(
                &format!("last_full_listing/{place}"),
                &now_ms().to_be_bytes(),
            )?;
        }
        // The recovery pointer is a body of over a kilobyte that the store refuses
        // when it already has it. Send it when it is new, and once a day in case
        // the store was changed or lost it (G-155). The note is the time it was
        // sent, then what was sent.
        let want = self.pointer_state()?;
        let note = format!("pointer_published/{place}");
        let have = self
            .store
            .kv_get(&note)?
            .and_then(|v| String::from_utf8(v.get(8..)?.to_vec()).ok());
        if want != have || self.a_day_since(&note)? {
            self.publish_pointer(store)?;
            if let Some(w) = &want {
                let mut v = now_ms().to_be_bytes().to_vec();
                v.extend_from_slice(w.as_bytes());
                self.store.kv_set(&note, &v)?;
            }
        }
        self.leave_keys(store, false)?;
        self.store.kv_set("last_sync", &now_ms().to_be_bytes())?;
        Ok(report)
    }

    /// Join this device's small segments in the store into bigger ones, and say
    /// how many were written. The small ones stay (nothing is removed during a
    /// sync), and readers skip what a bigger one covers. A sync does this once a
    /// day by itself.
    pub fn compact_store(&self, store: &dyn BlindStore) -> Result<usize, Error> {
        let suite = Suite::default();
        let c = self.need_circle()?;
        kibiina_sync::compact(
            c,
            &self.device_id(),
            store,
            &self.keys,
            &suite.crypto(),
            &OsEntropy,
        )
        .map(|w| w.len())
        .map_err(|e| Error::Storage(e.to_string()))
    }

    /// The time a note starts with, if it has one.
    fn noted_ms(&self, note: &str) -> Result<Option<u64>, Error> {
        Ok(self
            .store
            .kv_get(note)?
            .and_then(|v| v.get(..8).and_then(|b| b.try_into().ok()))
            .map(u64::from_be_bytes))
    }

    /// True when `note` is missing or older than a day.
    fn a_day_since(&self, note: &str) -> Result<bool, Error> {
        Ok(self
            .noted_ms(note)?
            .is_none_or(|t| now_ms().saturating_sub(t) >= FULL_LISTING_EVERY_MS))
    }

    /// Whether this sync may ask `place` for names after what we hold, and not
    /// list whole directories. Only when that pays (a long directory, or a place
    /// that answers "what is newest" in one question), when we know how much of
    /// our own log the place holds, and when a whole listing was done within the
    /// last day (it finds a segment the store lost, and one that starts before
    /// what we hold). Anything that changes the place clears the notes this reads.
    fn use_delta_listing(&self, place: &str, cheap_heads: bool) -> Result<bool, Error> {
        if self.a_day_since(&format!("last_full_listing/{place}"))? {
            return Ok(false);
        }
        // Until the start of the history has arrived no other author is known,
        // so only a whole listing can find anything (G-509).
        if self
            .circle
            .as_ref()
            .is_some_and(|c| c.state().members.is_empty())
        {
            return Ok(false);
        }
        let me = self.device_id();
        let nothing_of_ours = self
            .circle
            .as_ref()
            .is_some_and(|c| c.log().head_seq(&me) == 0);
        if self.pushed_through(place)? == 0 && !nothing_of_ours {
            return Ok(false);
        }
        Ok(cheap_heads || self.store.seen_all()?.len() >= DELTA_MIN_FILES)
    }

    /// How much of our own log `place` held after the last whole listing or
    /// push. Zero when unknown.
    fn pushed_through(&self, place: &str) -> Result<u64, Error> {
        Ok(self
            .noted_ms(&format!("pushed_through/{place}"))?
            .unwrap_or(0))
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
        // A member that is owed a key finds it in the file too (ADR-0039).
        self.leave_keys(&mem, true)?;
        // And someone with only the words finds the way in, as in a store: the
        // carried file is the one restore road with no server (ADR-0065). It is
        // sealed to the recovery member, so the words are needed to open it.
        self.publish_pointer(&mem)?;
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
        let mut report = SyncReport::default();
        let mut hints = Keys::new();
        let mut looked = false;
        for _ in 0..8 {
            let mut keys = self.keys.clone();
            for (e, k) in &hints {
                keys.insert(*e, *k);
            }
            let c = self.circle_mut()?;
            let pulled = kibiina_sync::pull(
                c,
                &mem,
                &keys,
                &suite.crypto(),
                now_ms(),
                &mut BTreeSet::new(),
            )
            .map_err(|e| Error::Storage(e.to_string()))?;
            self.persist_new()?;
            let mut more = self.refresh_keys()?;
            more |= self.confirm_keys(&hints)?;
            // A later round meets again what an earlier one stored: only the
            // first round's duplicates are news.
            let duplicates = if report.stored > 0 {
                report.duplicates
            } else {
                pulled.duplicates
            };
            report.absorb(pulled);
            report.duplicates = duplicates;
            if !looked && self.wants_drop(report.held) {
                looked = true;
                hints = self.read_drops(&mem)?;
                more |= !hints.is_empty();
            }
            if !more {
                break;
            }
        }
        Ok(report)
    }

    /// The history that counts, oldest first, with text payloads shown as text.
    pub fn list(&self) -> Result<Vec<Row>, Error> {
        Ok(self.list_newest(usize::MAX)?.1)
    }

    /// The newest `n` rows of [`Profile::list`], oldest first, and how many
    /// there are in all.
    pub fn list_newest(&self, n: usize) -> Result<(usize, Vec<Row>), Error> {
        let c = self.need_circle()?;
        let (total, entries) = c.newest_valid(n, |e| {
            e.header.class == EntryClass::Data && !e.header.kind.starts_with("kibiina.")
        });
        let rows = entries
            .into_iter()
            .map(|e| Row {
                author: e.header.author,
                seq: e.header.seq,
                kind: e.header.kind.clone(),
                text: c.log().payload(&e.id).map_or_else(
                    || "(sealed: key not held yet)".to_string(),
                    |p| String::from_utf8_lossy(p).into_owned(),
                ),
            })
            .collect();
        Ok((total, rows))
    }

    /// This device's key on the hub road: the X25519 secret inside its
    /// agreement key, for the suite the circle records (ADR-0023). It stays on
    /// the device.
    pub fn channel_secret(&self) -> [u8; 32] {
        let suite = self.device.agreement.first().copied().unwrap_or(0);
        kibiina_crypto::hubkey::secret_for_suite(&self.device.secret, suite)
            .unwrap_or(self.device.secret)
    }

    /// The public half, which is the key inside the one the circle log lists.
    pub fn channel_public(&self) -> [u8; 32] {
        kibiina_crypto::hubkey::public_of(&self.channel_secret())
    }

    /// Who a hub should talk to, worked out from the control log: every member
    /// that has not been removed, with whether it is an admin. The recovery
    /// member is listed as an admin (ADR-0038). A blank device holding the
    /// eight words reaches the hub with its key to restore, and when it has
    /// restored it tells the hub about its own new key, which only an admin may
    /// do. The words already let their holder make a new admin of the circle,
    /// so this gives them nothing more. The version is the number
    /// of control entries held, which only grows, so a hub can tell a newer
    /// roster from an old one without a clock.
    pub fn hub_roster(&self) -> Result<HubRoster, Error> {
        let state = self.need_circle()?.state();
        let devices = state
            .members
            .values()
            .filter(|m| !m.is_removed())
            .filter_map(|m| {
                let key = kibiina_crypto::hubkey::public_in_agreement(&m.agreement)?;
                Some((key, m.recovery || m.current_role() == Role::Admin))
            })
            .collect();
        Ok(HubRoster {
            version: state.status.len() as u64,
            devices,
        })
    }

    /// Members as `(device, label, role words)`.
    pub fn members(&self) -> Result<Vec<(DeviceId, String, String)>, Error> {
        let c = self.need_circle()?;
        Ok(c.state()
            .members
            .iter()
            .map(|(d, m)| {
                let role = if m.is_removed() {
                    "removed".to_string()
                } else if m.recovery {
                    "recovery".to_string()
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
pub(crate) fn newest_control(c: &Circle) -> Option<EntryId> {
    // The last control entry in replay order. The state has judged every one of
    // them, so only they are looked at: this runs on every write (G-190).
    c.state()
        .status
        .keys()
        .filter_map(|id| c.log().get(id))
        .max_by_key(|e| e.order_key())
        .map(|e| e.id)
}
