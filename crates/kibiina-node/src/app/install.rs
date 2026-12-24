//! One app on one device (ADR-0034): verify, stage, switch, and go back.
//!
//! ```text
//! <root>/<app>/state            highest / current / previous / rolled back, the
//!                               publisher this device trusts and the keys it
//!                               left behind, as text
//! <root>/<app>/trial            did the current version start (ADR-0048, `trial.rs`)
//! <root>/<app>/newest           id of the newest release this device ran
//! <root>/<app>/port             the port it is served on (`serve.rs`)
//! <root>/<app>/releases/<id>    the signed release, kept for each version we may run
//! <root>/<app>/objects/<hash>   file bytes, named by their hash, shared by versions
//! ```
//!
//! An update writes only new objects, then one small file (`state`) is
//! replaced in one step. Until that step the old version runs unchanged, and a
//! cut at any moment leaves either the old or the new version, never a mix. A
//! file that is already here (same hash) is never fetched again, which is the
//! delta: the cost of an update is the files that changed.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_release::keys::{Identity, KeyChange, follow};
use kibiina_release::release::{Carried, FileEntry, Opened, SignedRelease, show_fingerprint};
pub use kibiina_release::rules::{Applied, Moved, Refusal, State};
use kibiina_release::trial::Verdict;
use kibiina_release::{check_app_name, file_hash};

use crate::keep::write_atomic;

/// A release that passed every check that needs no files: signatures, publisher,
/// version rules. Holds what `stage` and `activate` need.
#[derive(Debug, Clone)]
pub struct Checked {
    pub signed: SignedRelease,
    pub opened: Opened,
    /// True when this was the first release and the pin was only just given.
    pub new_pin: bool,
}

/// Left in an app's folder once a sealed version has run.
const SEALED_MARK: &str = "sealed";

/// What the installer knows about the running version.
#[derive(Debug, Clone)]
pub struct Installed {
    pub opened: Opened,
    pub signed: SignedRelease,
}

/// What `activate` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switched {
    pub version: u64,
    pub was: Option<u64>,
    /// This release does not follow the one this device had: at least one in
    /// between never arrived here (G-244).
    pub missed: bool,
}

/// Bytes freed by `clean`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    pub files: usize,
    pub bytes: u64,
}

/// One app's folder.
pub struct Installer {
    app: String,
    dir: PathBuf,
    /// The version that already runs outside this folder (the app's own build,
    /// ADR-0057). Nothing at or below it is taken.
    floor: u64,
}

impl Installer {
    /// `root` is the folder that holds every app (`<profile>/apps`).
    pub fn open(root: &Path, app: &str) -> Result<Self, Refusal> {
        check_app_name(app).map_err(|w| Refusal::Damaged(w.into()))?;
        let dir = root.join(app);
        for sub in ["releases", "objects"] {
            fs::create_dir_all(dir.join(sub))?;
        }
        Ok(Self {
            app: app.to_string(),
            dir,
            floor: 0,
        })
    }

    /// Refuse every release at or below `version`: it is what runs already,
    /// installed by some other road, and an update never goes back from it.
    #[must_use]
    pub fn above(mut self, version: u64) -> Self {
        self.floor = version;
        self
    }

    pub fn app(&self) -> &str {
        &self.app
    }

    /// Take the app off this device, pin and all. Its records stay in the
    /// circle. Adding it again is a first install.
    pub fn remove(self) -> Result<(), Refusal> {
        fs::remove_dir_all(&self.dir)?;
        Ok(())
    }

    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The state as it now stands: a version that did not start is already put
    /// aside and the one before runs (ADR-0048).
    pub(super) fn state(&self) -> Result<State, Refusal> {
        let mut s = self.state_on_disk()?;
        let failed = self
            .trial()
            .filter(|t| t.verdict == Verdict::Failed && s.current == Some(t.release));
        if let Some(t) = failed {
            if self.load(s.previous).is_some() {
                s.go_back(t.version);
            }
        }
        Ok(s)
    }

    pub(super) fn state_on_disk(&self) -> Result<State, Refusal> {
        match fs::read_to_string(self.dir.join("state")) {
            Ok(t) => State::decode(&t)
                .ok_or_else(|| Refusal::Disk("the state file is not valid".to_string())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn save_state(&self, s: &State) -> Result<(), Refusal> {
        write_atomic(&self.dir.join("state"), s.encode().as_bytes())
            .map_err(|e| Refusal::Disk(format!("{e:?}")))
    }

    /// The fingerprint this device trusts for the app, if any.
    pub fn pin(&self) -> Option<[u8; 32]> {
        self.state_on_disk().ok()?.pin
    }

    /// Was this a key of the publisher that a change has since replaced?
    pub(super) fn replaced(&self, fingerprint: [u8; 32]) -> bool {
        self.state_on_disk().is_ok_and(|s| s.replaced(fingerprint))
    }

    /// Keep the publisher a program was built to trust, so that a change of key
    /// learned before the first install is remembered (G-660). A pin that is
    /// there stays.
    pub fn seed_pin(&self, pin: [u8; 32]) -> Result<(), Refusal> {
        let mut s = self.state()?;
        if s.pin.is_none() {
            s.pin = Some(pin);
            self.save_state(&s)?;
        }
        Ok(())
    }

    /// Follow the publisher to a new key if these changes lead on from the
    /// pinned one (see [`State::apply_changes`]).
    pub fn apply_changes(&self, changes: &[KeyChange]) -> Result<Applied, Refusal> {
        let mut s = self.state()?;
        let out = s.apply_changes(&self.app, changes, |id| self.signed_release(*id));
        if out.moved.is_some() {
            self.save_state(&s)?;
            let _ = self.clean();
        }
        Ok(out)
    }

    /// The version a key change took out, until another is installed.
    pub fn taken_out(&self) -> Option<u64> {
        self.state_on_disk().ok()?.taken_out
    }

    /// Whether a sealed version has run here (ADR-0068). It lasts until the
    /// app is removed.
    pub fn was_sealed(&self) -> bool {
        self.dir.join(SEALED_MARK).exists()
    }

    /// The highest version number this device has ever run.
    pub fn highest(&self) -> Result<u64, Refusal> {
        Ok(self.state()?.highest)
    }

    /// Everything checked before any file is fetched. `pin` is used only when
    /// the device has none yet (first install): then it is what the person
    /// typed or scanned, and it is kept once the release is activated. A device
    /// that has a pin and is offered another never replaces it here (G-231).
    pub fn check(&self, signed: &SignedRelease, pin: Option<[u8; 32]>) -> Result<Checked, Refusal> {
        let opened = signed
            .open()
            .map_err(Refusal::not_opened)?
            .ok_or_else(|| Refusal::Damaged("a signature does not verify".into()))?;
        let mut s = self.state()?;
        if opened.manifest.app == self.app && self.floor > 0 {
            let v = opened.manifest.version;
            if v == self.floor {
                return Err(Refusal::AlreadyCurrent);
            }
            if v < self.floor {
                return Err(Refusal::OlderThanSeen {
                    have: self.floor,
                    got: v,
                });
            }
        }
        // The pin and the keys left behind are what is on the disk; the trial
        // only changes which version runs.
        let new_pin = {
            s.pin = self.pin();
            s.judge(&self.app, &opened, pin)?
        };
        // Once sealed, always sealed here (ADR-0068): a publisher cannot
        // quietly turn an app that could not send anything out into one that can.
        if !opened.manifest.sealed() && self.was_sealed() {
            return Err(Refusal::Unsealed);
        }
        Ok(Checked {
            signed: signed.clone(),
            opened,
            new_pin,
        })
    }

    fn object(&self, hash: &[u8; 32]) -> PathBuf {
        self.dir.join("objects").join(hex::encode(hash))
    }

    /// Files of the release that are not on this device (or are the wrong size).
    pub fn missing(&self, c: &Checked) -> Vec<FileEntry> {
        c.opened
            .manifest
            .files
            .iter()
            .filter(|f| fs::metadata(self.object(&f.hash)).map_or(true, |m| m.len() != f.size))
            .cloned()
            .collect()
    }

    /// Keep one file's bytes, if they are the bytes the list names.
    pub fn put_object(&self, f: &FileEntry, bytes: &[u8]) -> Result<(), Refusal> {
        if bytes.len() as u64 != f.size || file_hash(bytes) != f.hash {
            return Err(Refusal::FileMismatch(f.path.clone()));
        }
        write_atomic(&self.object(&f.hash), bytes).map_err(|e| Refusal::Disk(format!("{e:?}")))
    }

    /// Make the release the current one. Every file is read back and hashed
    /// first, so a file damaged on the disk since it arrived stops the switch.
    pub fn activate(&self, c: &Checked) -> Result<Switched, Refusal> {
        let mut missing = 0;
        for f in &c.opened.manifest.files {
            match fs::read(self.object(&f.hash)) {
                Ok(b) if b.len() as u64 == f.size && file_hash(&b) == f.hash => {}
                Ok(_) => {
                    let _ = fs::remove_file(self.object(&f.hash));
                    missing += 1;
                }
                Err(_) => missing += 1,
            }
        }
        if missing > 0 {
            return Err(Refusal::MissingFiles(missing));
        }
        write_atomic(
            &self.dir.join("releases").join(hex::encode(&c.opened.id)),
            &c.signed.encode(),
        )
        .map_err(|e| Refusal::Disk(format!("{e:?}")))?;
        let mut s = self.state()?;
        let was = self.load(s.current).map(|i| i.opened.manifest.version);
        let newest = fs::read_to_string(self.dir.join("newest"))
            .ok()
            .and_then(|t| hex::decode_array::<32>(t.trim()).ok());
        let missed = c
            .opened
            .manifest
            .prev
            .is_some_and(|p| s.current.is_some() && s.current != Some(p) && newest != Some(p));
        // A version that never showed it starts does not replace one that did.
        let keep_older = match (s.current, s.previous) {
            (Some(cur), Some(prev)) => self.unproven(cur, prev),
            _ => false,
        };
        s.switch_to(&c.opened, c.new_pin, keep_older);
        if c.opened.manifest.sealed() {
            // Written before the state, so a crash between the two leaves the
            // device stricter, never looser. No web page version is kept to
            // go back to.
            write_atomic(&self.dir.join(SEALED_MARK), b"sealed\n")
                .map_err(|e| Refusal::Disk(format!("{e:?}")))?;
            if self
                .load(s.previous)
                .is_some_and(|p| !p.opened.manifest.sealed())
            {
                s.previous = None;
            }
        }
        self.save_state(&s)?;
        // Neither of these is worth failing an update that has happened.
        let _ = write_atomic(
            &self.dir.join("newest"),
            hex::encode(&c.opened.id).as_bytes(),
        );
        // Old versions go at once: the phone's storage is small (G-247).
        let _ = self.clean();
        Ok(Switched {
            version: c.opened.manifest.version,
            was,
            missed,
        })
    }

    /// Install a release that arrived as a file, from start to end. Key changes
    /// in the file are applied first, and a fingerprint from before them still
    /// finds the publisher.
    pub fn install_carried(
        &self,
        carried: &Carried,
        pin: Option<[u8; 32]>,
    ) -> Result<Switched, Refusal> {
        self.apply_changes(&carried.changes)?;
        let pin = pin.map(|p| follow(p, &self.app, &carried.changes).pin);
        let c = self.check(&carried.release, pin)?;
        carried
            .check_files(&c.opened)
            .map_err(Refusal::FileMismatch)?;
        for (f, bytes) in c.opened.manifest.files.iter().zip(&carried.files) {
            if !self.object(&f.hash).exists() {
                self.put_object(f, bytes)?;
            }
        }
        self.activate(&c)
    }

    /// A kept release whose signatures verify, whoever made it.
    fn signed_release(&self, id: [u8; 32]) -> Option<Opened> {
        let bytes = fs::read(self.dir.join("releases").join(hex::encode(&id))).ok()?;
        let opened = SignedRelease::decode(&bytes).ok()?.open().ok()??;
        (opened.id == id).then_some(opened)
    }

    pub(super) fn load(&self, id: Option<[u8; 32]>) -> Option<Installed> {
        self.load_under(&self.state_on_disk().ok()?, id)
    }

    fn load_under(&self, s: &State, id: Option<[u8; 32]>) -> Option<Installed> {
        let id = id?;
        let bytes = fs::read(self.dir.join("releases").join(hex::encode(&id))).ok()?;
        let signed = SignedRelease::decode(&bytes).ok()?;
        let opened = signed.open().ok()??;
        // The publisher is checked again at every load, so a swapped file on
        // the disk is not taken for the publisher's release.
        if opened.id != id || !s.trusts(opened.identity.fingerprint(), opened.manifest.version) {
            return None;
        }
        Some(Installed { opened, signed })
    }

    /// The release that runs now, checked again against the pin.
    pub fn current(&self) -> Result<Option<Installed>, Refusal> {
        let s = self.state()?;
        match s.current {
            None => Ok(None),
            Some(id) => self
                .load(Some(id))
                .map(Some)
                .ok_or_else(|| Refusal::Damaged("the installed release does not check out".into())),
        }
    }

    /// The version before the current one, if this device still holds it.
    pub fn previous(&self) -> Result<Option<Installed>, Refusal> {
        Ok(self.load(self.state()?.previous))
    }

    /// Go back to the version before. Works with no signal. The version left is
    /// put aside, so an update does not bring it straight back, but a newer
    /// one will be taken (G-233).
    pub fn rollback(&self) -> Result<Switched, Refusal> {
        let mut s = self.state()?;
        let (Some(cur), Some(prev)) = (s.current, s.previous) else {
            return Err(Refusal::NothingBefore);
        };
        let back = self.load(Some(prev)).ok_or(Refusal::NothingBefore)?;
        // Its files must still be whole before we switch.
        let c = Checked {
            signed: back.signed.clone(),
            opened: back.opened.clone(),
            new_pin: false,
        };
        if !self.missing(&c).is_empty() {
            return Err(Refusal::NothingBefore);
        }
        let left = self
            .load(Some(cur))
            .map(|i| i.opened.manifest.version)
            .unwrap_or(0);
        s.go_back(left);
        self.save_state(&s)?;
        Ok(Switched {
            version: back.opened.manifest.version,
            was: Some(left),
            missed: false,
        })
    }

    /// Put one version aside, so it is not offered again. For a build that was
    /// installed by the system, not from this folder, and did not work
    /// (ADR-0057). A higher number is still taken.
    pub fn put_aside(&self, version: u64) -> Result<(), Refusal> {
        let mut s = self.state()?;
        let is_current = self
            .load(s.current)
            .is_some_and(|i| i.opened.manifest.version == version);
        if is_current {
            s.go_back(version);
        } else {
            s.put_aside.insert(version);
        }
        s.highest = s.highest.max(version);
        self.save_state(&s)
    }

    /// Whether this version was put aside here.
    pub fn is_put_aside(&self, version: u64) -> Result<bool, Refusal> {
        Ok(self.state()?.put_aside.contains(&version))
    }

    /// Write the files of a release into `to`, emptied first. Each is read back
    /// and hashed, so what is written is what the publisher signed.
    pub fn export(&self, inst: &Installed, to: &Path) -> Result<(), Refusal> {
        match fs::remove_dir_all(to) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        for f in &inst.opened.manifest.files {
            let bytes = self
                .read(inst, &f.path)?
                .ok_or_else(|| Refusal::FileMismatch(f.path.clone()))?;
            let at = to.join(&f.path);
            if let Some(dir) = at.parent() {
                fs::create_dir_all(dir)?;
            }
            write_atomic(&at, &bytes).map_err(|e| Refusal::Disk(format!("{e:?}")))?;
        }
        Ok(())
    }

    /// Delete the file bytes but keep what was learned: the pin, the highest
    /// version and what was put aside. For a phone with little room, once the
    /// version is installed.
    pub fn forget_files(&self) -> Result<(), Refusal> {
        for item in fs::read_dir(self.dir.join("objects"))? {
            fs::remove_file(item?.path())?;
        }
        Ok(())
    }

    /// One file of the running version, read from the disk and hashed again
    /// before it is returned. `None` if the path is not in the signed list.
    pub fn read(&self, inst: &Installed, path: &str) -> Result<Option<Vec<u8>>, Refusal> {
        let Some(f) = inst.opened.manifest.files.iter().find(|f| f.path == path) else {
            return Ok(None);
        };
        let bytes = fs::read(self.object(&f.hash))?;
        if bytes.len() as u64 != f.size || file_hash(&bytes) != f.hash {
            return Err(Refusal::FileMismatch(f.path.clone()));
        }
        Ok(Some(bytes))
    }

    /// Remove releases and files that neither the current nor the previous
    /// version needs. Keeps what a rollback and a restart need.
    pub fn clean(&self) -> Result<Cleaned, Refusal> {
        let s = self.state()?;
        // If what runs does not check out, remove nothing: a person may yet
        // need what is here.
        if s.current.is_some() && self.load(s.current).is_none() {
            return Ok(Cleaned::default());
        }
        let keep_ids: Vec<[u8; 32]> = [s.current, s.previous].into_iter().flatten().collect();
        let mut keep_objects = BTreeSet::new();
        for id in &keep_ids {
            if let Some(i) = self.load(Some(*id)) {
                for f in &i.opened.manifest.files {
                    keep_objects.insert(hex::encode(&f.hash));
                }
            }
        }
        let keep_names: BTreeSet<String> = keep_ids.iter().map(|i| hex::encode(i)).collect();
        let mut out = Cleaned::default();
        for (sub, keep) in [("releases", &keep_names), ("objects", &keep_objects)] {
            for item in fs::read_dir(self.dir.join(sub))? {
                let item = item?;
                let name = item.file_name().to_string_lossy().into_owned();
                // Half written files (a dot name) are ours to remove too.
                if keep.contains(&name) {
                    continue;
                }
                let len = item.metadata().map(|m| m.len()).unwrap_or(0);
                if fs::remove_file(item.path()).is_ok() {
                    out.files += 1;
                    out.bytes += len;
                }
            }
        }
        Ok(out)
    }
}

/// Who a release would be published by, for the screen.
pub fn describe(i: &Identity) -> String {
    show_fingerprint(&i.fingerprint())
}
