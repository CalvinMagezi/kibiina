//! The circle as a road for releases (ADR-0034): a release goes into the circle
//! as one entry, its files as blobs, and every device that holds the circle
//! can pass it on. Passing it on needs no trust: a device that installs checks
//! the publisher's signatures, not who carried the release.
//!
//! ```text
//! app.release   [ "kibiina-app-entry/1", signed release bytes,
//!                 [ [epoch, size, content hash, [chunk hash ...]] ... ] ]
//! app.key       a publisher's key change, as `keys.rs` encodes it
//! app.pin       [ "kibiina-app-pin/1", app name, publisher fingerprint ]
//!               counted only from an admin (ADR-0067)
//! ```
//!
//! The blob references are in manifest order and carry no signature. They say
//! where the bytes are, not what they are: the signed list names the bytes, and
//! every file is hashed against it, so a wrong reference costs a fetch, never
//! a bad install. When the circle's key changes, the entry is written again
//! with fresh references and the publisher is not needed.

use std::collections::{BTreeMap, BTreeSet};

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::entry::EntryClass;
use kibiina_core::error::Error;
use kibiina_core::ids::{DeviceId, Epoch};
use kibiina_core::role::Role;
use kibiina_crypto::Suite;
use kibiina_sync::BlindStore;

use super::install::{Checked, Installer, Refusal};
use crate::blob::{BlobRef, CHUNK_BYTES, MAX_BLOB_BYTES, chunk_size};
use crate::keep::{Needed, SentPieces, write_atomic};
use crate::profile::{Profile, io};
use kibiina_release::keys::{KeyChange, MAX_CHANGES, follow};
use kibiina_release::release::{Carried, MAX_APP_NAME, Manifest, SignedRelease};

pub const KIND_RELEASE: &str = "app.release";
/// A publisher's key change (ADR-0044). Like a release, carrying it proves
/// nothing: it proves itself against each phone's pin.
pub const KIND_KEY_CHANGE: &str = "app.key";
/// An admin's word on who may publish an app, so that a device that joins need
/// not be told by hand (ADR-0067, G-230).
pub const KIND_PIN: &str = "app.pin";
const MAGIC: &str = "kibiina-app-entry/1";
const PIN_MAGIC: &str = "kibiina-app-pin/1";
/// Entries are at most 1 MiB (spec 03). A release leaves room for the signatures.
const MAX_PAYLOAD: usize = 900 << 10;

type Candidates = Vec<(Checked, Vec<BlobRef>)>;

/// The releases of the highest version a device would take, with the file
/// references each was carried with, and why others were passed over.
struct Found {
    /// The version, and each copy of it with its file references.
    newest: Option<(u64, Candidates)>,
    reasons: Vec<String>,
    /// The publisher to check against came from an admin of the circle.
    pin_from_circle: bool,
    /// An admin names another publisher than this device trusts.
    circle_names_another: bool,
}

/// A release found in the circle.
#[derive(Debug, Clone)]
pub struct Offer {
    pub release: SignedRelease,
    pub author: DeviceId,
    pub seq: u64,
    /// File references, in manifest order.
    pub blobs: Vec<BlobRef>,
}

fn bad(why: &'static str) -> Error {
    Error::BadEncoding(why)
}

/// What the circle's admins say about who publishes an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CirclePin {
    /// No admin has said.
    None,
    /// Every admin who has said names this publisher.
    Is([u8; 32]),
    /// Admins name different publishers. A device takes neither.
    Differ,
}

pub(crate) fn encode_pin(app: &str, pin: &[u8; 32]) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(3).text(PIN_MAGIC).text(app).bytes(pin);
    e.finish()
}

pub(crate) fn decode_pin(data: &[u8]) -> Result<(String, [u8; 32]), Error> {
    let mut d = Dec::new(data);
    if d.array()? != 3 || d.text(32)? != PIN_MAGIC {
        return Err(bad("not a publisher entry"));
    }
    let app = d.text(MAX_APP_NAME)?.to_string();
    let pin = d.bytes_exact::<32>()?;
    d.end()?;
    Ok((app, pin))
}

pub(crate) fn encode(release: &SignedRelease, blobs: &[BlobRef]) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(3)
        .text(MAGIC)
        .bytes(&release.encode())
        .array(blobs.len() as u64);
    for b in blobs {
        e.array(4)
            .uint(u64::from(b.epoch.0))
            .uint(b.size)
            .bytes(&b.content)
            .array(b.chunks.len() as u64);
        for c in &b.chunks {
            e.bytes(c);
        }
    }
    e.finish()
}

pub(crate) fn decode(payload: &[u8]) -> Result<(SignedRelease, Vec<BlobRef>), Error> {
    let mut d = Dec::new(payload);
    if d.array()? != 3 || d.text(32)? != MAGIC {
        return Err(bad("not an app entry this version reads"));
    }
    let release = SignedRelease::decode(d.bytes(payload.len())?)?;
    let n = d.array()?;
    if n > kibiina_release::release::MAX_FILES as u64 {
        return Err(bad("too many files"));
    }
    let mut blobs = Vec::with_capacity(n as usize);
    for _ in 0..n {
        if d.array()? != 4 {
            return Err(bad("a file reference is four items"));
        }
        let epoch = u32::try_from(d.uint()?).map_err(|_| bad("epoch out of range"))?;
        let size = d.uint()?;
        if size > MAX_BLOB_BYTES as u64 {
            return Err(bad("a file is bigger than 32 MiB"));
        }
        let content = d.bytes_exact::<32>()?;
        let count = d.array()?;
        let now = (size as usize).div_ceil(chunk_size(size as usize));
        let before = (size as usize).div_ceil(CHUNK_BYTES);
        if count != now as u64 && count != before as u64 {
            return Err(bad("the pieces do not fit the size"));
        }
        let mut chunks = Vec::with_capacity(count as usize);
        for _ in 0..count {
            chunks.push(d.bytes_exact::<32>()?);
        }
        blobs.push(BlobRef {
            epoch: Epoch(epoch),
            size,
            content,
            chunks,
        });
    }
    d.end()?;
    Ok((release, blobs))
}

/// What one `update` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing newer is in the circle.
    UpToDate,
    /// A newer version was installed and is now current.
    Updated { from: Option<u64>, to: u64 },
    /// A newer version is known, but some files have not reached this device.
    Waiting { version: u64, files: usize },
    /// The person said no to the size. Nothing was fetched or changed.
    Declined { version: u64 },
}

/// A report a person can read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReport {
    pub outcome: Outcome,
    /// Plain bytes of files fetched for this update.
    pub fetched_bytes: u64,
    /// Plain bytes of files already here, not fetched again.
    pub reused_bytes: u64,
    /// Releases in the circle that were passed over, with the reason.
    pub passed_over: Vec<String>,
    /// The installed release does not follow the one this device had (G-244).
    pub missed: bool,
    /// The publisher to check against came from an admin of the circle, since
    /// this device had none (ADR-0067).
    pub pin_from_circle: bool,
    /// An admin of the circle names another publisher than this device trusts.
    pub circle_names_another: bool,
}

/// A newer release this device could take, checked but not yet fetched.
#[derive(Debug, Clone)]
pub struct Next {
    pub version: u64,
    /// Plain bytes of the files this device does not hold yet.
    pub bytes: u64,
    /// The publisher's fingerprint.
    pub publisher: [u8; 32],
}

/// One publisher's newest release of one app, as the circle carries it. The
/// signatures verify. Whether this device trusts the publisher is another
/// matter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub version: u64,
    pub publisher: [u8; 32],
    /// Plain bytes of all its files.
    pub bytes: u64,
    /// A sealed app (ADR-0068): it cannot reach the network.
    pub sealed: bool,
}

/// Signature checks one member's releases may fail before the rest of theirs
/// are not looked at (G-238). An honest device never fails one.
const BAD_SIGNATURES_PER_AUTHOR: usize = 4;
/// Copies of one release from one member that are tried. An honest device
/// writes a fresh one after a key change, so the newest are kept (G-659).
const COPIES_PER_AUTHOR: usize = 4;

/// Say each reason once, with how often, so junk cannot fill the screen.
fn tally(reasons: &[String]) -> Vec<String> {
    let mut seen: Vec<(&str, usize)> = Vec::new();
    for r in reasons {
        match seen.iter_mut().find(|(s, _)| *s == r.as_str()) {
            Some((_, n)) => *n += 1,
            None => seen.push((r, 1)),
        }
    }
    let more = seen.len().saturating_sub(5);
    let mut out: Vec<String> = seen
        .into_iter()
        .take(5)
        .map(|(r, n)| match n {
            1 => r.to_string(),
            _ => format!("{r} ({n} times)"),
        })
        .collect();
    if more > 0 {
        out.push(format!("and {more} other reasons"));
    }
    out
}

impl Profile {
    /// Where this device keeps its installed apps.
    pub fn apps_dir(&self) -> std::path::PathBuf {
        self.dir.join("apps")
    }

    /// Put a carried release into the circle. It must verify first: a device
    /// does not pass on a release it can see is broken. Whether the publisher
    /// is the right one is each phone's check, not this device's.
    pub fn app_put(&mut self, carried: &Carried) -> Result<(), Error> {
        let opened = carried
            .release
            .open()?
            .ok_or(bad("a signature of the release does not verify"))?;
        carried
            .check_files(&opened)
            .map_err(|_| bad("a file does not match the signed list"))?;
        for change in &carried.changes {
            self.app_put_change(change)?;
        }
        let mut blobs = Vec::with_capacity(carried.files.len());
        for bytes in &carried.files {
            if bytes.is_empty() {
                blobs.push(BlobRef {
                    epoch: self.need_circle()?.state().epoch,
                    size: 0,
                    content: crate::blob::content_hash(&Suite::default().hasher, bytes),
                    chunks: Vec::new(),
                });
                continue;
            }
            let (blob, chunks) = self.blob_seal(bytes)?;
            let dir = self.stash_dir(blob.epoch);
            std::fs::create_dir_all(&dir).map_err(io)?;
            for (hash, sealed) in &chunks {
                let at = dir.join(kibiina_core::hex::encode(hash));
                if !at.exists() {
                    write_atomic(&at, sealed)?;
                }
            }
            blobs.push(blob);
        }
        let payload = encode(&carried.release, &blobs);
        if payload.len() > MAX_PAYLOAD {
            return Err(bad("the release has too many files for one entry"));
        }
        self.write_entry(EntryClass::Data, KIND_RELEASE, &payload)?;
        Ok(())
    }

    /// Put a publisher's key change into the circle, once.
    pub fn app_put_change(&mut self, change: &KeyChange) -> Result<(), Error> {
        if !change.verify() {
            return Err(bad("a signature of the key change does not verify"));
        }
        if self.app_changes()?.contains(change) {
            return Ok(());
        }
        self.write_entry(EntryClass::Data, KIND_KEY_CHANGE, &change.encode())?;
        Ok(())
    }

    /// The key changes the circle carries, not yet checked. No device can add
    /// more than a handful, so junk cannot bury a real one.
    pub fn app_changes(&self) -> Result<Vec<KeyChange>, Error> {
        let c = self.need_circle()?;
        let mut by: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut out: Vec<KeyChange> = Vec::new();
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_KEY_CHANGE {
                continue;
            }
            let count = by.entry(e.header.author).or_default();
            if *count >= MAX_CHANGES {
                continue;
            }
            let Some(change) = c
                .log()
                .payload(&e.id)
                .and_then(|p| KeyChange::decode(p).ok())
            else {
                continue;
            };
            *count += 1;
            if !out.contains(&change) {
                out.push(change);
            }
        }
        Ok(out)
    }

    /// Tell the circle who publishes `inst`'s app: the publisher this device
    /// trusts. Only an admin's word counts, so only an admin may give it.
    /// Returns the fingerprint given.
    pub fn app_share_pin(&mut self, inst: &Installer) -> Result<[u8; 32], Error> {
        let pin = inst.pin().ok_or(bad(
            "this device does not trust a publisher for this app yet. Install it here first",
        ))?;
        let c = self.need_circle()?;
        let me = self.device_id();
        let admin = c
            .state()
            .members
            .get(&me)
            .is_some_and(|m| !m.is_removed() && m.current_role() == Role::Admin);
        if !admin {
            return Err(bad(
                "only someone looking after the circle (an admin) can tell it who publishes an app",
            ));
        }
        if self.app_circle_pin(inst.app(), &self.app_changes()?)? != CirclePin::Is(pin) {
            self.write_entry(EntryClass::Data, KIND_PIN, &encode_pin(inst.app(), &pin))?;
        }
        Ok(pin)
    }

    /// Who the circle's admins say publishes `app`, following the publisher's
    /// key changes. Each admin's newest word counts, and only while they are
    /// still an admin.
    pub fn app_circle_pin(&self, app: &str, changes: &[KeyChange]) -> Result<CirclePin, Error> {
        let c = self.need_circle()?;
        let mut said: BTreeMap<DeviceId, [u8; 32]> = BTreeMap::new();
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_PIN {
                continue;
            }
            let admin_then_and_now = c.state().members.get(&e.header.author).is_some_and(|m| {
                !m.is_removed()
                    && m.current_role() == Role::Admin
                    && m.role_at(e.header.seq) == Some(Role::Admin)
            });
            if !admin_then_and_now {
                continue;
            }
            let Some(Ok((name, pin))) = c.log().payload(&e.id).map(decode_pin) else {
                continue;
            };
            if name == app {
                said.insert(e.header.author, follow(pin, app, changes).pin);
            }
        }
        let mut pins = said.values();
        Ok(match pins.next() {
            None => CirclePin::None,
            Some(first) if pins.all(|p| p == first) => CirclePin::Is(*first),
            Some(_) => CirclePin::Differ,
        })
    }

    /// Every release the circle carries, in replay order. Entries that do not
    /// read are counted by `unreadable`, never trusted.
    pub fn app_offers(&self) -> Result<(Vec<Offer>, usize), Error> {
        let c = self.need_circle()?;
        let mut out = Vec::new();
        let mut unreadable = 0;
        for e in c.valid_replay() {
            if e.header.class != EntryClass::Data || e.header.kind != KIND_RELEASE {
                continue;
            }
            let Some(payload) = c.log().payload(&e.id) else {
                continue; // the key has not arrived yet
            };
            match decode(payload) {
                Ok((release, blobs)) => out.push(Offer {
                    release,
                    author: e.header.author,
                    seq: e.header.seq,
                    blobs,
                }),
                Err(_) => unreadable += 1,
            }
        }
        Ok((out, unreadable))
    }

    /// Every app the circle carries, with each publisher's newest release.
    pub fn app_publishers(&self) -> Result<BTreeMap<String, Vec<Offered>>, Error> {
        let (offers, _) = self.app_offers()?;
        let mut seen = BTreeSet::new();
        let mut bad: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut out: BTreeMap<String, Vec<Offered>> = BTreeMap::new();
        for o in offers {
            if bad.get(&o.author).copied().unwrap_or(0) >= BAD_SIGNATURES_PER_AUTHOR
                || !seen.insert(o.release.encode())
            {
                continue;
            }
            let Ok(Some(opened)) = o.release.open() else {
                *bad.entry(o.author).or_default() += 1;
                continue;
            };
            let m = &opened.manifest;
            let offered = Offered {
                version: m.version,
                publisher: opened.identity.fingerprint(),
                bytes: m.total_bytes(),
                sealed: m.sealed(),
            };
            let list = out.entry(m.app.clone()).or_default();
            match list.iter_mut().find(|x| x.publisher == offered.publisher) {
                Some(x) if x.version < offered.version => *x = offered,
                Some(_) => {}
                None => list.push(offered),
            }
        }
        Ok(out)
    }

    /// Send the file pieces held here to the store (same pieces as `keep`).
    pub fn app_send_chunks(&self, store: &dyn BlindStore) -> Result<SentPieces, Error> {
        self.keep_send_chunks(store)
    }

    /// Take the newest valid release for the installer's app, fetching only the
    /// files this device does not already hold. Nothing changes on this device
    /// until every file is here and has been checked, and then it changes in one
    /// step. `pin` is used only on the first install (see [`Installer::check`]).
    /// A version an admin stopped is never taken, and a device that runs one
    /// goes back first (ADR-0058).
    pub fn app_update(
        &self,
        inst: &Installer,
        store: Option<&dyn BlindStore>,
        pin: Option<[u8; 32]>,
    ) -> Result<UpdateReport, Refusal> {
        self.app_update_asking(inst, store, pin, &mut |_| true)
    }

    /// [`Profile::app_update`], saying first how much is to be read from
    /// `store` (G-386). `ask` is called once, before the first piece, with the
    /// files that are not all here and about how many bytes they still need.
    pub fn app_update_asking(
        &self,
        inst: &Installer,
        store: Option<&dyn BlindStore>,
        pin: Option<[u8; 32]>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<UpdateReport, Refusal> {
        self.app_settle(inst)?;
        let stopped = self.app_stopped(inst)?;
        self.app_update_from(inst, store.as_slice(), pin, &stopped, ask)
    }

    /// The update of Kibiina's own builds (ADR-0057): several places to look
    /// for the pieces, tried in order, so put the ones that cost no data first.
    /// An admin's say on circle apps does not reach these builds.
    pub fn app_update_over(
        &self,
        inst: &Installer,
        stores: &[&dyn BlindStore],
        pin: Option<[u8; 32]>,
    ) -> Result<UpdateReport, Refusal> {
        self.app_update_from(inst, stores, pin, &BTreeSet::new(), &mut |_| true)
    }

    fn app_update_from(
        &self,
        inst: &Installer,
        stores: &[&dyn BlindStore],
        pin: Option<[u8; 32]>,
        stopped: &BTreeSet<u64>,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<UpdateReport, Refusal> {
        let Found {
            newest,
            mut reasons,
            pin_from_circle,
            circle_names_another,
        } = self.app_newest(inst, pin, stopped)?;
        let mut report = UpdateReport {
            outcome: Outcome::UpToDate,
            fetched_bytes: 0,
            reused_bytes: 0,
            passed_over: Vec::new(),
            missed: false,
            pin_from_circle,
            circle_names_another,
        };
        let Some((_, candidates)) = newest else {
            report.passed_over = tally(&reasons);
            return Ok(report);
        };
        // The same release may be in the circle more than once, carried by
        // different devices. One with wrong references must not block another,
        // and nor must one that points at pieces no place holds (G-658).
        let mut last = None;
        let mut waiting: Option<(usize, UpdateReport)> = None;
        for (checked, blobs) in candidates {
            match self.app_fetch(inst, stores, &checked, &blobs, &mut report, ask) {
                Ok(()) => {
                    if let Outcome::Waiting { files, .. } = report.outcome {
                        if waiting.as_ref().is_none_or(|(n, _)| files < *n) {
                            waiting = Some((files, report.clone()));
                        }
                        report.outcome = Outcome::UpToDate;
                        continue;
                    }
                    report.passed_over = tally(&reasons);
                    return Ok(report);
                }
                Err(e) => {
                    reasons.push(e.to_string());
                    // A store that cannot be read is what the person needs to
                    // hear, whatever a later copy of the release says.
                    if !matches!(last, Some(Refusal::Road(_))) {
                        last = Some(e);
                    }
                }
            }
        }
        match waiting {
            // A place that could not be read may be why the pieces were not
            // found: that is what the person needs to hear.
            Some((_, mut waiting)) if !matches!(last, Some(Refusal::Road(_))) => {
                waiting.passed_over = tally(&reasons);
                Ok(waiting)
            }
            _ => Err(last.unwrap_or(Refusal::MissingFiles(0))),
        }
    }

    /// The newest release in the circle that this device would take, without
    /// fetching anything: its number, and the plain bytes of the files not here
    /// yet. `None` when there is nothing newer.
    pub fn app_peek(
        &self,
        inst: &Installer,
        pin: Option<[u8; 32]>,
    ) -> Result<Option<(u64, u64)>, Refusal> {
        let next = self.app_first(inst, pin, &BTreeSet::new())?;
        Ok(next.map(|n| (n.version, n.bytes)))
    }

    /// [`Profile::app_peek`] for a circle app: never a version an admin stopped.
    pub fn app_next(
        &self,
        inst: &Installer,
        pin: Option<[u8; 32]>,
    ) -> Result<Option<Next>, Refusal> {
        self.app_settle(inst)?;
        self.app_first(inst, pin, &self.app_stopped(inst)?)
    }

    fn app_first(
        &self,
        inst: &Installer,
        pin: Option<[u8; 32]>,
        stopped: &BTreeSet<u64>,
    ) -> Result<Option<Next>, Refusal> {
        let found = self.app_newest(inst, pin, stopped)?;
        Ok(found.newest.and_then(|(version, c)| {
            let (checked, _) = c.first()?;
            Some(Next {
                version,
                bytes: inst.missing(checked).iter().map(|f| f.size).sum(),
                publisher: checked.opened.identity.fingerprint(),
            })
        }))
    }

    /// The versions of this app that the circle's admins stopped.
    fn app_stopped(&self, inst: &Installer) -> Result<BTreeSet<u64>, Refusal> {
        let mut choices = self
            .app_choices()
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?;
        Ok(choices
            .remove(inst.app())
            .map(|c| c.stopped)
            .unwrap_or_default())
    }

    /// The publisher's key changes applied, and a version an admin stopped
    /// gone back from. Both only ever narrow what may run.
    pub fn app_settle(&self, inst: &Installer) -> Result<(), Refusal> {
        let changes = self
            .app_changes()
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?;
        inst.apply_changes(&changes)?;
        let stopped = self.app_stopped(inst)?;
        let is_stopped = |i: Option<super::install::Installed>| {
            i.is_some_and(|i| stopped.contains(&i.opened.manifest.version))
        };
        if is_stopped(inst.current()?) && !is_stopped(inst.previous()?) {
            match inst.rollback() {
                Ok(_) | Err(Refusal::NothingBefore) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// The releases of the highest version this device would take, leaving out
    /// the `stopped` ones.
    fn app_newest(
        &self,
        inst: &Installer,
        pin: Option<[u8; 32]>,
        stopped: &BTreeSet<u64>,
    ) -> Result<Found, Refusal> {
        // A key change comes first: it decides which releases count.
        let changes = self
            .app_changes()
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?;
        inst.apply_changes(&changes)?;
        let mut pin = pin.map(|p| follow(p, inst.app(), &changes).pin);
        let said = self
            .app_circle_pin(inst.app(), &changes)
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?;
        // A publisher given by hand, or one already trusted, is never replaced
        // by the circle's word.
        let mut from_circle = false;
        let mut differs = false;
        match (inst.pin().or(pin), said) {
            (None, CirclePin::Is(theirs)) => {
                pin = Some(theirs);
                from_circle = true;
            }
            (None, CirclePin::Differ) => return Err(Refusal::PinsDiffer),
            (Some(mine), CirclePin::Is(theirs)) => differs = mine != theirs,
            _ => {}
        }
        let (offers, unreadable) = self
            .app_offers()
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?;
        let mut reasons = Vec::new();
        if unreadable > 0 {
            reasons.push(format!("{unreadable} entries that are not valid releases"));
        }
        // Newest version first. The order the entries were written in does not
        // matter: a writer cannot make an older release win (ADR-0033).
        let trusted = inst.pin().or(pin);
        let mut no_pin = false;
        let mut bad: BTreeMap<DeviceId, usize> = BTreeMap::new();
        let mut checked_before: BTreeMap<Vec<u8>, Result<Checked, Refusal>> = BTreeMap::new();
        let mut found: BTreeMap<u64, Candidates> = BTreeMap::new();
        let mut ids: BTreeMap<u64, [u8; 32]> = BTreeMap::new();
        let mut two_releases: BTreeSet<u64> = BTreeSet::new();
        let mut copies: BTreeMap<(DeviceId, u64), usize> = BTreeMap::new();
        for o in offers.into_iter().rev() {
            // Cheap checks before the costly ones: which app, then whose keys.
            // Both are read unchecked here and checked again with the
            // signatures, so a lie only gets the entry passed over.
            let Ok(manifest) = Manifest::decode(&o.release.manifest_bytes) else {
                reasons.push("an entry that is not a valid release".to_string());
                continue;
            };
            if manifest.app != inst.app() {
                continue;
            }
            if let Some(want) = trusted {
                let got = o.release.identity(&manifest).fingerprint();
                if want != got && inst.replaced(got) {
                    continue; // left behind by a key change, not junk
                }
                if want != got {
                    reasons.push(Refusal::WrongPublisher { want, got }.to_string());
                    continue;
                }
            }
            if bad.get(&o.author).copied().unwrap_or(0) >= BAD_SIGNATURES_PER_AUTHOR {
                reasons.push("more from a device whose releases did not verify".to_string());
                continue;
            }
            // The same release carried twice is checked once.
            let result = checked_before
                .entry(o.release.encode())
                .or_insert_with(|| inst.check(&o.release, pin))
                .clone();
            match result {
                Ok(c) if stopped.contains(&c.opened.manifest.version) => {
                    reasons.push(format!(
                        "version {} was stopped by the circle's admin",
                        c.opened.manifest.version
                    ));
                }
                Ok(c) => {
                    let version = c.opened.manifest.version;
                    if *ids.entry(version).or_insert(c.opened.id) != c.opened.id {
                        two_releases.insert(version);
                    }
                    let n = copies.entry((o.author, version)).or_default();
                    *n += 1;
                    if *n <= COPIES_PER_AUTHOR {
                        found.entry(version).or_default().push((c, o.blobs));
                    }
                }
                Err(Refusal::AlreadyCurrent | Refusal::OlderThanSeen { .. }) => {}
                Err(Refusal::NoPin) => no_pin = true,
                Err(other) => {
                    if matches!(other, Refusal::Damaged(_)) {
                        *bad.entry(o.author).or_default() += 1;
                    }
                    reasons.push(other.to_string());
                }
            }
        }
        if found.is_empty() && no_pin {
            // Releases are here but this device has no publisher to check them
            // against: say so, never "up to date".
            return Err(Refusal::NoPin);
        }
        let Some((version, mut candidates)) = found.into_iter().next_back() else {
            return Ok(Found {
                newest: None,
                reasons,
                pin_from_circle: from_circle,
                circle_names_another: differs,
            });
        };
        // Two different releases under one number: the publisher made a mistake
        // or its key is in two hands. Take neither and say so.
        if two_releases.contains(&version) {
            reasons.push(Refusal::SameNumberOtherRelease { version }.to_string());
            return Ok(Found {
                newest: None,
                reasons,
                pin_from_circle: from_circle,
                circle_names_another: differs,
            });
        }
        // Oldest copy first: a copy made to mislead is made after the real one.
        candidates.reverse();
        Ok(Found {
            newest: Some((version, candidates)),
            reasons,
            pin_from_circle: from_circle,
            circle_names_another: differs,
        })
    }

    /// About how much of `need` is not on this device yet, so would be read
    /// from a store. A file with some pieces here counts for the rest.
    fn app_needs(&self, m: &Manifest, blobs: &[BlobRef], need: &BTreeSet<[u8; 32]>) -> Needed {
        let mut size = Needed { files: 0, bytes: 0 };
        for (file, blob) in m.files.iter().zip(blobs) {
            if !need.contains(&file.hash) || blob.chunks.is_empty() {
                continue;
            }
            let stash = self.stash_dir(blob.epoch);
            let gone = blob
                .chunks
                .iter()
                .filter(|h| !stash.join(kibiina_core::hex::encode(*h)).exists())
                .count() as u64;
            if gone > 0 {
                let of = blob.chunks.len() as u64;
                size.files += 1;
                size.bytes += file.size.saturating_mul(gone).div_ceil(of);
            }
        }
        size
    }

    /// Fetch what is missing for one candidate and switch to it if all is here.
    fn app_fetch(
        &self,
        inst: &Installer,
        stores: &[&dyn BlindStore],
        checked: &Checked,
        blobs: &[BlobRef],
        report: &mut UpdateReport,
        ask: &mut dyn FnMut(&Needed) -> bool,
    ) -> Result<(), Refusal> {
        let version = checked.opened.manifest.version;
        let manifest = &checked.opened.manifest;
        if blobs.len() != manifest.files.len() {
            return Err(Refusal::Damaged(
                "the file references do not fit the list".into(),
            ));
        }
        report.fetched_bytes = 0;
        report.reused_bytes = 0;
        let need: BTreeSet<[u8; 32]> = inst.missing(checked).into_iter().map(|f| f.hash).collect();
        if !stores.is_empty() {
            let size = self.app_needs(manifest, blobs, &need);
            if size.bytes > 0 && !ask(&size) {
                report.outcome = Outcome::Declined { version };
                return Ok(());
            }
        }
        let mut waiting = 0;
        for (file, blob) in manifest.files.iter().zip(blobs) {
            if !need.contains(&file.hash) {
                report.reused_bytes += file.size;
                continue;
            }
            if blob.content != file.hash || blob.size != file.size {
                return Err(Refusal::FileMismatch(file.path.clone()));
            }
            let bytes = if blob.chunks.is_empty() {
                Vec::new()
            } else {
                match self.keep_pieces(blob, stores).map_err(|e| match e {
                    Error::Storage(why) => Refusal::Road(why),
                    other => Refusal::Damaged(format!("{other:?}")),
                })? {
                    Some(p) => self
                        .blob_open(blob, &p)
                        .map_err(|e| Refusal::Damaged(format!("{e:?}")))?,
                    None => {
                        waiting += 1;
                        continue;
                    }
                }
            };
            inst.put_object(file, &bytes)?;
            report.fetched_bytes += file.size;
        }
        if waiting > 0 {
            report.outcome = Outcome::Waiting {
                version,
                files: waiting,
            };
            return Ok(());
        }
        let s = inst.activate(checked)?;
        report.missed = s.missed;
        report.outcome = Outcome::Updated {
            from: s.was,
            to: s.version,
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "circle_tests.rs"]
mod tests;
