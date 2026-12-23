//! Did the new version start? (ADR-0048, G-233.) The record and the counting,
//! with no files: the native server and the browser guard each keep the record
//! their own way.

use kibiina_core::hex;

/// Both words must be in the first page: the script that lets it say it
/// started, and the attribute that asks to be held to it.
pub const START_SCRIPT: &str = "kibiina-start.js";
pub const START_PROMISE: &str = "data-confirms-start";
/// Openings a new version gets to say it started.
pub const STARTS_ALLOWED: u32 = 2;
/// Openings closer together than this count once, so a slow phone and a quick
/// finger on reload do not use up both.
pub const START_GAP_MS: u64 = 20_000;

/// True when this first page promises to say it has started.
pub fn promises_to_confirm(page: &[u8]) -> bool {
    let has = |w: &str| page.windows(w.len()).any(|x| x == w.as_bytes());
    has(START_SCRIPT) && has(START_PROMISE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Waiting,
    Started,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trial {
    pub release: [u8; 32],
    pub version: u64,
    pub starts: u32,
    pub last_ms: u64,
    pub verdict: Verdict,
}

impl Trial {
    pub fn encode(&self) -> String {
        format!(
            "release {}\nversion {}\nstarts {}\nlast {}\nresult {}\n",
            hex::encode(&self.release),
            self.version,
            self.starts,
            self.last_ms,
            match self.verdict {
                Verdict::Waiting => "waiting",
                Verdict::Started => "started",
                Verdict::Failed => "failed",
            }
        )
    }

    pub fn decode(text: &str) -> Option<Self> {
        let mut lines = text.strip_suffix('\n')?.split('\n');
        let mut field = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(' ');
        let release = hex::decode_array::<32>(field("release")?).ok()?;
        let version = field("version")?.parse().ok()?;
        let starts = field("starts")?.parse().ok()?;
        let last_ms = field("last")?.parse().ok()?;
        let verdict = match field("result")? {
            "waiting" => Verdict::Waiting,
            "started" => Verdict::Started,
            "failed" => Verdict::Failed,
            _ => return None,
        };
        lines.next().is_none().then_some(Self {
            release,
            version,
            starts,
            last_ms,
            verdict,
        })
    }
}

/// What one opening of the first page did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    /// Nothing to watch: no promise, no earlier version, or it already started.
    NotWatched,
    /// Counted, or too close to the last one to count.
    Watched,
    /// This version used up its openings. The one before runs now.
    WentBack,
}

/// A release still has to show that it starts when nothing says it did and it,
/// or the one before it, asked to be held to that (a release whose page is too
/// broken to carry the promise must not escape it).
pub fn unproven(
    trial: Option<&Trial>,
    current: [u8; 32],
    current_asks: bool,
    previous_asks: bool,
) -> bool {
    let started = trial.is_some_and(|t| t.release == current && t.verdict == Verdict::Started);
    !started && (current_asks || previous_asks)
}

/// The first page of `current` is being opened at `now_ms`, on a version that
/// is [`unproven`]. Returns the record to keep, if it changed.
pub fn count_opening(
    old: Option<Trial>,
    current: [u8; 32],
    version: u64,
    now_ms: u64,
) -> (Option<Trial>, Opening) {
    let mut t = match old {
        Some(t) if t.release == current => t,
        _ => Trial {
            release: current,
            version,
            starts: 0,
            last_ms: 0,
            verdict: Verdict::Waiting,
        },
    };
    // Either way round: a phone's clock can jump back.
    if t.starts > 0 && now_ms.abs_diff(t.last_ms) < START_GAP_MS {
        return (None, Opening::Watched);
    }
    if t.starts >= STARTS_ALLOWED {
        t.verdict = Verdict::Failed;
        return (Some(t), Opening::WentBack);
    }
    t.starts += 1;
    t.last_ms = now_ms;
    (Some(t), Opening::Watched)
}

/// The page of release `id` says it started. `None` when the record already
/// says so.
pub fn started(old: Option<Trial>, id: [u8; 32], version: u64) -> Option<Trial> {
    let t = old.filter(|t| t.release == id);
    if t.is_some_and(|t| t.verdict == Verdict::Started) {
        return None;
    }
    Some(Trial {
        release: id,
        version,
        starts: t.map_or(0, |t| t.starts),
        last_ms: t.map_or(0, |t| t.last_ms),
        verdict: Verdict::Started,
    })
}
