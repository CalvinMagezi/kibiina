//! The rules a device applies to a release, with no files in them: who may
//! publish, which version may run, and what a key change takes out. The native
//! installer and the browser guard both use these, so they cannot drift.

use std::collections::BTreeSet;
use std::fmt;

use kibiina_core::error::Error;
use kibiina_core::hex;

use crate::keys::{KeyChange, follow};
use crate::release::{NOT_APPROVED, Opened, show_fingerprint};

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
    /// Signed by the publisher, but not by enough witnesses yet (ADR-0063).
    NotApproved,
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
    /// A web page offered where a sealed app runs (ADR-0068).
    Unsealed,
    /// Nothing to go back to.
    NothingBefore,
    /// Another app is served on that port.
    PortTaken(u16, String),
    /// The hub or the folder could not be read.
    Road(String),
    /// The disk said no.
    Disk(String),
}

impl Refusal {
    /// A short stable word for this refusal, for a screen that writes its own
    /// sentence.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoPin => "no-pin",
            Self::PinsDiffer => "pins-differ",
            Self::WrongPublisher { .. } => "wrong-publisher",
            Self::ReplacedKey => "replaced-key",
            Self::Damaged(_) => "damaged",
            Self::NotApproved => "not-approved",
            Self::OlderThanSeen { .. } => "older",
            Self::SameNumberOtherRelease { .. } => "same-number",
            Self::WentBackFrom { .. } => "went-back",
            Self::AlreadyCurrent => "current",
            Self::FileMismatch(_) => "file-mismatch",
            Self::MissingFiles(_) => "missing-files",
            Self::OtherApp { .. } => "other-app",
            Self::Unsealed => "unsealed",
            Self::NothingBefore => "nothing-before",
            Self::PortTaken(..) => "port-taken",
            Self::Road(_) => "road",
            Self::Disk(_) => "disk",
        }
    }
}

impl Refusal {
    /// What [`SignedRelease::open`](crate::release::SignedRelease::open)
    /// failing means.
    pub fn not_opened(e: Error) -> Self {
        match e {
            Error::Refused(why) if why == NOT_APPROVED => Self::NotApproved,
            other => Self::Damaged(format!("{other:?}")),
        }
    }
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
            Self::NotApproved => write!(f, "{NOT_APPROVED}"),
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
            Self::Unsealed => write!(
                f,
                "this version is a web page, which could send your records out, and the version here cannot. It is not taken. Ask the publisher for a sealed build, or remove the app and add it again if you trust them"
            ),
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct State {
    pub highest: u64,
    pub current: Option<[u8; 32]>,
    pub previous: Option<[u8; 32]>,
    pub put_aside: BTreeSet<u64>,
    /// The publisher this device trusts. It is in this file, not one of its
    /// own, so a key change lands in one step with what it removes.
    pub pin: Option<[u8; 32]>,
    /// Keys the publisher replaced, each with the highest version of its that
    /// this device may still run.
    pub retired: Vec<([u8; 32], u64)>,
    /// A version a key change took out, until the next update.
    pub taken_out: Option<u64>,
}

impl State {
    pub fn aside_above(&self, version: u64) -> bool {
        self.put_aside.iter().any(|v| *v > version)
    }

    /// May a release by this publisher, at this version, run here?
    pub fn trusts(&self, fingerprint: [u8; 32], version: u64) -> bool {
        self.pin == Some(fingerprint)
            || self
                .retired
                .iter()
                .any(|(k, last_good)| *k == fingerprint && version <= *last_good)
    }

    /// Was this a key of the publisher that a change has since replaced?
    pub fn replaced(&self, fingerprint: [u8; 32]) -> bool {
        self.retired.iter().any(|(k, _)| *k == fingerprint)
    }

    /// Everything checked about a release before any of its files is fetched:
    /// the publisher and the version rules. `offered` is the fingerprint the
    /// person gave, used only when the device has no pin yet. True when this
    /// is the first release and the pin is to be kept. The signatures were
    /// checked when `opened` was made.
    pub fn judge(
        &self,
        app: &str,
        opened: &Opened,
        offered: Option<[u8; 32]>,
    ) -> Result<bool, Refusal> {
        if opened.manifest.app != app {
            return Err(Refusal::OtherApp {
                want: app.to_string(),
                got: opened.manifest.app.clone(),
            });
        }
        let want = self.pin.or(offered).ok_or(Refusal::NoPin)?;
        let got = opened.identity.fingerprint();
        if want != got && self.replaced(got) {
            return Err(Refusal::ReplacedKey);
        }
        if want != got {
            return Err(Refusal::WrongPublisher { want, got });
        }
        let v = opened.manifest.version;
        if self.put_aside.contains(&v) {
            return Err(Refusal::WentBackFrom { version: v });
        }
        if v < self.highest {
            return Err(Refusal::OlderThanSeen {
                have: self.highest,
                got: v,
            });
        }
        if v == self.highest && self.highest != 0 {
            return Err(if self.current == Some(opened.id) {
                Refusal::AlreadyCurrent
            } else {
                Refusal::SameNumberOtherRelease { version: v }
            });
        }
        Ok(self.pin.is_none())
    }

    /// Make `opened` the version that runs. `keep_older` leaves the version to
    /// go back to as it is, because the running one never showed it starts
    /// (ADR-0048).
    pub fn switch_to(&mut self, opened: &Opened, new_pin: bool, keep_older: bool) {
        // A pin is written once, and only with a release that passed it. After
        // that only a key change moves it.
        if new_pin {
            self.pin = Some(opened.identity.fingerprint());
        }
        self.taken_out = None;
        if !keep_older {
            self.previous = self.current;
        }
        self.current = Some(opened.id);
        self.highest = self.highest.max(opened.manifest.version);
    }

    /// Go back to the version before and put aside the one left, `left`.
    pub fn go_back(&mut self, left: u64) {
        self.put_aside.insert(left);
        self.current = self.previous.take();
    }

    /// Follow the publisher to a new key, if these changes lead on from the one
    /// this device trusts (ADR-0044). No person is asked: the pin named the
    /// spare from the start, and only the spare can sign the change. In one
    /// step the pin moves, the highest version becomes the last good one (so a
    /// huge number from a stolen key is forgotten) and any version of the old
    /// key above it stops running. A device with no pin yet has nothing to
    /// move: see [`follow`] for the fingerprint it was given. `kept` reads a
    /// stored release, signatures checked.
    pub fn apply_changes(
        &mut self,
        app: &str,
        changes: &[KeyChange],
        kept: impl Fn(&[u8; 32]) -> Option<Opened>,
    ) -> Applied {
        let Some(pin) = self.pin else {
            return Applied::default();
        };
        let followed = follow(pin, app, changes);
        let Some(&(_, last_good)) = followed.steps.last() else {
            return Applied {
                moved: None,
                forked: followed.forked,
            };
        };
        for &(old, good) in &followed.steps {
            // A later change can only narrow what an earlier key may still run.
            for (_, was) in &mut self.retired {
                *was = (*was).min(good);
            }
            self.retired.push((old, good));
        }
        self.pin = Some(followed.pin);
        self.highest = last_good;
        self.put_aside.retain(|v| *v <= last_good);
        let runs_here = |s: &State, id: Option<[u8; 32]>| {
            id.and_then(|id| kept(&id))
                .filter(|o| s.trusts(o.identity.fingerprint(), o.manifest.version))
        };
        let lost = self
            .current
            .filter(|_| runs_here(self, self.current).is_none());
        let took_out = lost.and_then(|id| kept(&id)).map(|o| o.manifest.version);
        if runs_here(self, self.previous).is_none() {
            self.previous = None;
        }
        if lost.is_some() {
            self.current = self.previous.take();
            self.taken_out = took_out;
        }
        let runs = runs_here(self, self.current).map(|o| o.manifest.version);
        Applied {
            moved: Some(Moved {
                to: followed.pin,
                last_good,
                took_out,
                runs,
            }),
            forked: followed.forked,
        }
    }

    pub fn encode(&self) -> String {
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

    pub fn decode(text: &str) -> Option<Self> {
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
