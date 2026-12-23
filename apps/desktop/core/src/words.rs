//! The app's words, from `apps/strings`, built into the program.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use kibiina_engine::json::Json;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Lg,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Lg => "lg",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Lang::En),
            "lg" => Some(Lang::Lg),
            _ => None,
        }
    }

    /// From a locale name such as `lg_UG.UTF-8`.
    pub fn from_locale(locale: &str) -> Self {
        let first = locale.split(['_', '-', '.']).next().unwrap_or_default();
        Self::from_code(&first.to_ascii_lowercase()).unwrap_or_default()
    }
}

type Table = BTreeMap<String, String>;

fn load(text: &str) -> Table {
    match Json::parse(text) {
        Ok(Json::Obj(pairs)) => pairs
            .into_iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .filter_map(|(k, v)| Some((k, v.as_str()?.to_string())))
            .collect(),
        // The files are checked by `apps/strings/check.py` and by a test.
        _ => Table::new(),
    }
}

/// The words, with the computer's own lines laid over the phone's.
fn merged(base: &str, computer: &str) -> Table {
    let mut t = load(base);
    t.extend(load(computer));
    t
}

fn table(lang: Lang) -> &'static Table {
    static EN: OnceLock<Table> = OnceLock::new();
    static LG: OnceLock<Table> = OnceLock::new();
    match lang {
        Lang::En => EN.get_or_init(|| {
            merged(
                include_str!("../../../strings/en.json"),
                include_str!("../../../strings/computer.en.json"),
            )
        }),
        Lang::Lg => LG.get_or_init(|| {
            merged(
                include_str!("../../../strings/lg.json"),
                include_str!("../../../strings/computer.lg.json"),
            )
        }),
    }
}

/// Whether there are words under `key`.
pub fn has(key: &str) -> bool {
    table(Lang::En).contains_key(key)
}

/// The words for `key`, with `{name}` places filled from `args`. A key that is
/// not there shows as itself, so it is seen and fixed.
pub fn say(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let found = table(lang).get(key).or_else(|| table(Lang::En).get(key));
    let Some(text) = found else {
        return key.to_string();
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    // One pass, so a name that holds braces is not filled a second time.
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let filled = rest.find('}').and_then(|close| {
            let name = &rest[1..close];
            let (_, value) = args.iter().find(|(n, _)| *n == name)?;
            Some((close, value))
        });
        match filled {
            Some((close, value)) => {
                out.push_str(value);
                rest = &rest[close + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The words for an error code of the engine.
pub fn error(lang: Lang, code: &str, args: &[(&str, &str)]) -> String {
    let key = format!("error.{code}");
    if has(&key) {
        say(lang, &key, args)
    } else {
        say(lang, "error.internal", &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_filled_once_and_unknown_codes_are_general() {
        assert_eq!(
            say(
                Lang::En,
                "screen.common.progress",
                &[("done", "{total}"), ("total", "4")]
            ),
            "{total} of 4"
        );
        assert_eq!(say(Lang::En, "no.such.key", &[]), "no.such.key");
        assert_eq!(
            error(Lang::En, "never_heard", &[]),
            say(Lang::En, "error.internal", &[])
        );
        assert_ne!(say(Lang::Lg, "screen.tray.quit", &[]), "");
        assert_eq!(Lang::from_locale("lg_UG.UTF-8"), Lang::Lg);
        assert_eq!(Lang::from_locale("C"), Lang::En);
        assert_eq!(table(Lang::En).len(), table(Lang::Lg).len());
        assert!(say(Lang::En, "screen.home.only_copy", &[]).starts_with("Only this computer"));
    }
}
