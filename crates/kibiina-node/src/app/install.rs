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
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_crypto::Suite;

use super::keys::{Identity, KeyChange, follow};
use super::release::{Carried, FileEntry, Opened, SignedRelease, check_app_name, show_fingerprint};
use super::trial::Verdict;
use crate::blob::content_hash;
use crate::keep::write_atomic;

/// Why a release was not taken. Each says what a person should do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// This device has no publisher pinned and none was given.
    NoPin,
    /// The circle's admins name different publishers (ADR-0067).
    PinsDiffer,
    /// Not made by the publisher this device trusts.
    WrongPublisher { want: [u8; 32], got: [u8; 32] },
    /// Signed with a key the publisher has since replaced (ADR-0044).
    ReplacedKey,
    /// A signature did not verify, or the release list is not valid.
    Damaged(String),
    /// Older than what this device already ran.
    OlderThanSeen { have: u64, got: u64 },
    /// The same version number, but not the same release.
    SameNumberOtherRelease { version: u64 },
    /// The person went back from this version. Wait for a newer one.
    WentBackFrom { version: u64 },
    /// Already the current one.
    AlreadyCurrent,
    /// A file's bytes do not match the signed list.
    FileMismatch(String),
    /// Files are not here yet.
    MissingFiles(usize),
    /// Another app's release.
    OtherApp { want: String, got: String },
    /// Nothing to go back to.
    NothingBefore,
    /// Another app is served on that port.
    PortTaken(u16, String),
    /// The hub or the folder could not be read.
    Road(String),
    /// The disk said no.
    Disk(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPin => write!(
                f,
                "this device does not know who may publish this app yet. Give the publisher's fingerprint with --pin"
            ),
            Self::PinsDiffer => write!(
                f,
                "the people looking after this circle name different publishers for this app. Ask them, then give the right fingerprint with --pin"
            ),
            Self::WrongPublisher { want, got } => write!(
                f,
                "this was not made by the publisher this device trusts (trusted {}, this one {})",
                show_fingerprint(want),
                show_fingerprint(got)
            ),
            Self::ReplacedKey => write!(
                f,
                "this was signed with a key the publisher has since replaced. Nothing new is taken from it"
            ),
            Self::Damaged(why) => write!(f, "the release is damaged or forged: {why}"),
            Self::OlderThanSeen { have, got } => write!(
                f,
                "version {got} is older than version {have}, which this device already had. Older versions are never installed again"
            ),
            Self::SameNumberOtherRelease { version } => write!(
                f,
                "two different releases both say version {version}. Neither is taken: ask the publisher"
            ),
            Self::WentBackFrom { version } => write!(
                f,
                "version {version} was put aside on this device. A newer version will be taken when it comes"
            ),
            Self::AlreadyCurrent => write!(f, "this version is already the current one"),
            Self::FileMismatch(p) => write!(f, "the file {p} does not match the signed list"),
            Self::MissingFiles(n) => write!(f, "{n} file(s) have not arrived yet"),
            Self::OtherApp { want, got } => write!(f, "this is the app '{got}', not '{want}'"),
            Self::NothingBefore => write!(
                f,
                "there is no earlier version on this device to go back to"
            ),
            Self::PortTaken(port, app) => write!(
                f,
                "port {port} belongs to the app '{app}'. A browser would mix their pages and records: use another port"
            ),
            Self::Road(e) => write!(f, "could not fetch from the hub or the folder: {e}"),
            Self::Disk(e) => write!(f, "the disk refused: {e}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<std::io::Error> for Refusal {
    fn from(e: std::io::Error) -> Self {
        Self::Disk(e.to_string())
    }
}

/// A release that passed every check that needs no files: signatures, publisher,
/// version rules. Holds what `stage` and `activate` need.
#[derive(Debug, Clone)]
pub struct Checked {
    pub signed: SignedRelease,
    pub opened: Opened,
    /// True when this was the first release and the pin was only just given.
    pub new_pin: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct State {
    highest: u64,
    pub(super) current: Option<[u8; 32]>,
    pub(super) previous: Option<[u8; 32]>,
    put_aside: BTreeSet<u64>,
    /// The publisher this device trusts. It is in this file, not one of its
    /// own, so a key change lands in one step with what it removes.
    pin: Option<[u8; 32]>,
    /// Keys the publisher replaced, each with the highest version of its that
    /// this device may still run.
    retired: Vec<([u8; 32], u64)>,
    /// A version a key change took out, until the next update.
    pub(super) taken_out: Option<u64>,
}

impl State {
    pub(super) fn aside_above(&self, version: u64) -> bool {
        self.put_aside.iter().any(|v| *v > version)
    }

    /// May a release by this publisher, at this version, run here?
    fn trusts(&self, fingerprint: [u8; 32], version: u64) -> bool {
        self.pin == Some(fingerprint)
            || self
                .retired
                .iter()
                .any(|(k, last_good)| *k == fingerprint && version <= *last_good)
    }

    fn encode(&self) -> String {
        let id = |o: &Option<[u8; 32]>| o.map_or("-".to_string(), |i| hex::encode(&i));
        let aside: Vec<String> = self.put_aside.iter().map(u64::to_string).collect();
        let mut out = format!(
            "highest {}\ncurrent {}\nprevious {}\naside {}\npin {}\n",
            self.highest,
            id(&self.current),
            id(&self.previous),
            aside.join(" "),
            id(&self.pin),
        );
        for (key, last_good) in &self.retired {
            out.push_str(&format!("retired {} {last_good}\n", hex::encode(key)));
        }
        if let Some(v) = self.taken_out {
            out.push_str(&format!("taken-out {v}\n"));
        }
        out
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        let id = |s: &str| -> Option<Option<[u8; 32]>> {
            if s == "-" {
                Some(None)
            } else {
                hex::decode_array::<32>(s).ok().map(Some)
            }
        };
        let highest = field("highest")?.parse().ok()?;
        let current = id(field("current")?)?;
        let previous = id(field("previous")?)?;
        let aside_text = lines.next()?.strip_prefix("aside")?.trim();
        let mut put_aside = BTreeSet::new();
        for n in aside_text.split_whitespace() {
            put_aside.insert(n.parse().ok()?);
        }
        let mut pin = None;
        let mut retired = Vec::new();
        let mut taken_out = None;
        for line in lines {
            let (name, rest) = line.split_once(' ')?;
            match name {
                "pin" => pin = id(rest)?,
                "retired" => {
                    let (key, last_good) = rest.split_once(' ')?;
                    retired.push((id(key)??, last_good.parse().ok()?));
                }
                "taken-out" => taken_out = Some(rest.parse().ok()?),
                _ => return None,
            }
        }
        Some(Self {
            highest,
            current,
            previous,
            put_aside,
            pin,
            retired,
            taken_out,
        })
    }
}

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

/// A device that followed the publisher to a new key (ADR-0044).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    pub to: [u8; 32],
    /// The highest version of the old key that still counts.
    pub last_good: u64,
    /// A version that ran here and was taken out, because it was above that.
    pub took_out: Option<u64>,
    /// The version that runs now, if any.
    pub runs: Option<u64>,
}

/// What [`Installer::apply_changes`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    pub moved: Option<Moved>,
    /// The publisher's spare signed two different changes. Neither was taken.
    pub forked: bool,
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
        })
    }

    pub fn app(&self) -> &str {
        &self.app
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
                s.put_aside.insert(t.version);
                s.current = s.previous.take();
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
        self.state_on_disk()
            .is_ok_and(|s| s.retired.iter().any(|(k, _)| *k == fingerprint))
    }

    /// Follow the publisher to a new key, if these changes lead on from the one
    /// this device trusts (ADR-0044). No person is asked: the pin named the
    /// spare from the start, and only the spare can sign the change. In one
    /// step the pin moves, the highest version becomes the last good one (so a
    /// huge number from a stolen key is forgotten) and any version of the old
    /// key above it stops running. A device with no pin yet has nothing to
    /// move: see [`follow`] for the fingerprint it was given.
    pub fn apply_changes(&self, changes: &[KeyChange]) -> Result<Applied, Refusal> {
        let mut s = self.state()?;
        let Some(pin) = s.pin else {
            return Ok(Applied::default());
        };
        let followed = follow(pin, &self.app, changes);
        let Some(&(_, last_good)) = followed.steps.last() else {
            return Ok(Applied {
                moved: None,
                forked: followed.forked,
            });
        };
        for &(old, good) in &followed.steps {
            // A later change can only narrow what an earlier key may still run.
            for (_, was) in &mut s.retired {
                *was = (*was).min(good);
            }
            s.retired.push((old, good));
        }
        s.pin = Some(followed.pin);
        s.highest = last_good;
        s.put_aside.retain(|v| *v <= last_good);
        let ran = self.load_under(&s, s.current);
        let lost = s.current.filter(|_| ran.is_none());
        let took_out = lost
            .and_then(|id| self.signed_release(id))
            .map(|o| o.manifest.version);
        if self.load_under(&s, s.previous).is_none() {
            s.previous = None;
        }
        if lost.is_some() {
            s.current = s.previous.take();
            s.taken_out = took_out;
        }
        self.save_state(&s)?;
        let runs = self.load(s.current).map(|i| i.opened.manifest.version);
        let _ = self.clean();
        Ok(Applied {
            moved: Some(Moved {
                to: followed.pin,
                last_good,
                took_out,
                runs,
            }),
            forked: followed.forked,
        })
    }

    /// The version a key change took out, until another is installed.
    pub fn taken_out(&self) -> Option<u64> {
        self.state_on_disk().ok()?.taken_out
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
            .map_err(|e| Refusal::Damaged(format!("{e:?}")))?
            .ok_or_else(|| Refusal::Damaged("a signature does not verify".into()))?;
        if opened.manifest.app != self.app {
            return Err(Refusal::OtherApp {
                want: self.app.clone(),
                got: opened.manifest.app,
            });
        }
        let kept = self.pin();
        let want = kept.or(pin).ok_or(Refusal::NoPin)?;
        let got = opened.identity.fingerprint();
        if want != got && self.replaced(got) {
            return Err(Refusal::ReplacedKey);
        }
        if want != got {
            return Err(Refusal::WrongPublisher { want, got });
        }
        let s = self.state()?;
        let v = opened.manifest.version;
        if s.put_aside.contains(&v) {
            return Err(Refusal::WentBackFrom { version: v });
        }
        if v < s.highest {
            return Err(Refusal::OlderThanSeen {
                have: s.highest,
                got: v,
            });
        }
        if v == s.highest && s.highest != 0 {
            return Err(if s.current == Some(opened.id) {
                Refusal::AlreadyCurrent
            } else {
                Refusal::SameNumberOtherRelease { version: v }
            });
        }
        Ok(Checked {
            signed: signed.clone(),
            opened,
            new_pin: kept.is_none(),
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
        let hasher = Suite::default().hasher;
        if bytes.len() as u64 != f.size || content_hash(&hasher, bytes) != f.hash {
            return Err(Refusal::FileMismatch(f.path.clone()));
        }
        write_atomic(&self.object(&f.hash), bytes).map_err(|e| Refusal::Disk(format!("{e:?}")))
    }

    /// Make the release the current one. Every file is read back and hashed
    /// first, so a file damaged on the disk since it arrived stops the switch.
    pub fn activate(&self, c: &Checked) -> Result<Switched, Refusal> {
        let hasher = Suite::default().hasher;
        let mut missing = 0;
        for f in &c.opened.manifest.files {
            match fs::read(self.object(&f.hash)) {
                Ok(b) if b.len() as u64 == f.size && content_hash(&hasher, &b) == f.hash => {}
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
        // A pin is written once, and only with a release that passed it. After
        // that only a key change moves it.
        if c.new_pin {
            s.pin = Some(c.opened.identity.fingerprint());
        }
        s.taken_out = None;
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
        if !keep_older {
            s.previous = s.current;
        }
        s.current = Some(c.opened.id);
        s.highest = s.highest.max(c.opened.manifest.version);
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
        s.put_aside.insert(left);
        s.current = Some(prev);
        s.previous = None;
        self.save_state(&s)?;
        Ok(Switched {
            version: back.opened.manifest.version,
            was: Some(left),
            missed: false,
        })
    }

    /// One file of the running version, read from the disk and hashed again
    /// before it is returned. `None` if the path is not in the signed list.
    pub fn read(&self, inst: &Installed, path: &str) -> Result<Option<Vec<u8>>, Refusal> {
        let Some(f) = inst.opened.manifest.files.iter().find(|f| f.path == path) else {
            return Ok(None);
        };
        let bytes = fs::read(self.object(&f.hash))?;
        let hasher = Suite::default().hasher;
        if bytes.len() as u64 != f.size || content_hash(&hasher, &bytes) != f.hash {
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
