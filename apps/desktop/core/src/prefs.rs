//! The app's own choices. The engine's settings (Wi-Fi only, limits, pause)
//! live with the engine; language and looks belong to the app.

use std::io;
use std::path::Path;

use kibiina_engine::json::Json;

use crate::words::Lang;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prefs {
    /// `None` until the person picks one.
    pub lang: Option<Lang>,
    /// The person has been told the app stays running when the window closes.
    pub told_still_running: bool,
    /// The app has turned start at sign in on once, as the default.
    pub set_autostart: bool,
    /// Since when something has waited to be sent.
    pub unsent_since_ms: Option<u64>,
    /// The first run step still to do, so a closed window comes back to it.
    pub step: Option<Step>,
}

/// The first run steps that follow making, joining or restoring a circle.
/// The words themselves are never written down here or anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Words,
    /// New words made later, not yet written down.
    NewWords,
    Place,
    Keep,
}

impl Step {
    pub fn code(self) -> &'static str {
        match self {
            Step::Words => "words",
            Step::NewWords => "new_words",
            Step::Place => "place",
            Step::Keep => "keep",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        [Step::Words, Step::NewWords, Step::Place, Step::Keep]
            .into_iter()
            .find(|s| s.code() == code)
    }
}

impl Prefs {
    /// A missing or damaged file is a fresh start: nothing in it matters to
    /// the records.
    pub fn read(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .map_or_else(Self::default, |t| Self::parse(&t))
    }

    pub fn parse(text: &str) -> Self {
        let Ok(v) = Json::parse(text) else {
            return Self::default();
        };
        let flag = |k: &str| v.get(k).and_then(Json::as_bool).unwrap_or(false);
        Self {
            lang: v
                .get("lang")
                .and_then(Json::as_str)
                .and_then(Lang::from_code),
            told_still_running: flag("told_still_running"),
            set_autostart: flag("set_autostart"),
            unsent_since_ms: v
                .get("unsent_since_ms")
                .and_then(Json::as_int)
                .and_then(|n| u64::try_from(n).ok()),
            step: v
                .get("step")
                .and_then(Json::as_str)
                .and_then(Step::from_code),
        }
    }

    pub fn to_json(&self) -> Json {
        let mut out = vec![
            ("told_still_running", Json::Bool(self.told_still_running)),
            ("set_autostart", Json::Bool(self.set_autostart)),
        ];
        if let Some(l) = self.lang {
            out.push(("lang", Json::str(l.code())));
        }
        if let Some(ms) = self.unsent_since_ms {
            out.push((
                "unsent_since_ms",
                Json::Int(i64::try_from(ms).unwrap_or(i64::MAX)),
            ));
        }
        if let Some(step) = self.step {
            out.push(("step", Json::str(step.code())));
        }
        crate::relay::object(out)
    }

    /// Write beside and rename, so a reader never sees half of it.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        // For this person only, and renamed past a scanner that holds the file
        // for a moment (ADR-0059).
        let mut file = kibiina_sync::private::create(&tmp)?;
        io::Write::write_all(&mut file, self.to_json().to_string().as_bytes())?;
        drop(file);
        kibiina_sync::place::replace(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_and_damage_is_a_fresh_start() {
        let p = Prefs {
            lang: Some(Lang::Lg),
            told_still_running: true,
            set_autostart: true,
            unsent_since_ms: Some(5),
            step: Some(Step::Words),
        };
        assert_eq!(Prefs::parse(&p.to_json().to_string()), p);
        assert_eq!(Prefs::parse("{half"), Prefs::default());
    }
}
