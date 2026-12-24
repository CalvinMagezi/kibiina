//! "Are my records safe?" as one sentence and one button, the same in the tray
//! menu and on Home (`apps/design/screens/04-home.md`).

use std::collections::BTreeSet;

use kibiina_engine::json::Json;

const DAY_MS: u64 = 86_400_000;

/// What `circle.status` says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub has_circle: bool,
    pub safe: bool,
    pub paused: bool,
    pub unsent: u64,
    pub copies: u64,
    pub places: u64,
    pub words_checked: bool,
    pub data_today_bytes: u64,
    pub circle_name: String,
    pub device_name: String,
    pub device_id: String,
    pub role: String,
    pub last_sync_ms: Option<u64>,
    pub words_tested_ms: Option<u64>,
    pub keeper_linked: bool,
    pub keeper_reachable: bool,
    pub reasons: BTreeSet<String>,
}

impl Status {
    pub fn read(v: &Json) -> Self {
        let flag = |v: &Json, k: &str| v.get(k).and_then(Json::as_bool).unwrap_or(false);
        let num = |k: &str| {
            v.get(k)
                .and_then(Json::as_int)
                .and_then(|n| u64::try_from(n).ok())
        };
        let text = |k: &str| {
            v.get(k)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let keeper = v.get("keeper");
        Self {
            has_circle: flag(v, "has_circle"),
            safe: flag(v, "safe"),
            paused: flag(v, "paused"),
            unsent: num("unsent").unwrap_or(0),
            copies: num("copies").unwrap_or(0),
            places: num("places").unwrap_or(0),
            words_checked: flag(v, "words_checked"),
            data_today_bytes: num("data_today_bytes").unwrap_or(0),
            circle_name: text("circle_name"),
            device_name: text("device_name"),
            device_id: text("device_id"),
            role: text("role"),
            last_sync_ms: num("last_sync_ms"),
            words_tested_ms: num("words_tested_ms"),
            keeper_linked: keeper.is_some_and(|k| flag(k, "linked")),
            keeper_reachable: keeper.is_some_and(|k| flag(k, "reachable")),
            reasons: match v.get("reasons") {
                Some(Json::Arr(a)) => a
                    .iter()
                    .filter_map(|r| r.as_str().map(str::to_string))
                    .collect(),
                _ => BTreeSet::new(),
            },
        }
    }
}

/// The shape beside the words, so colour is never the only sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Fine,
    Waiting,
    Look,
    Act,
}

/// What the button under the sentence does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fix {
    CheckDevice,
    FreeSpace,
    AddDevice,
    SendNow,
    How,
    SayPlaces,
    CheckWords,
}

impl Fix {
    pub fn key(self) -> &'static str {
        match self {
            Fix::CheckDevice => "screen.home.check_device",
            Fix::FreeSpace => "screen.home.free_space",
            Fix::AddDevice => "screen.home.add_device",
            Fix::SendNow => "screen.home.send_now",
            Fix::How => "screen.home.how",
            Fix::SayPlaces => "screen.home.say_places",
            Fix::CheckWords => "screen.home.check_words",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sentence {
    pub mark: Mark,
    pub key: &'static str,
    pub fix: Option<Fix>,
}

const fn row(mark: Mark, key: &'static str, fix: Fix) -> Sentence {
    Sentence {
        mark,
        key,
        fix: Some(fix),
    }
}

/// Everything that is wrong, the worst first. Empty only when all is well.
///
/// `raised` holds attention codes the engine sent as events, which
/// `circle.status` may not repeat. `waiting_since_ms` is when the app first saw
/// something wait, which the engine does not keep.
pub fn problems(
    s: &Status,
    raised: &BTreeSet<String>,
    waiting_since_ms: Option<u64>,
    now_ms: u64,
) -> Vec<Sentence> {
    let has = |code: &str| s.reasons.contains(code) || raised.contains(code);
    let unsent = s.unsent > 0 || has("unsent_records") || has("unsent_pictures");
    let days = |since: u64| now_ms.saturating_sub(since) / DAY_MS;
    let words_very_old = s.role == "admin" && s.words_tested_ms.is_some_and(|t| days(t) >= 90);
    let mut out = Vec::new();
    let mut add = |yes: bool, sentence: Sentence| {
        if yes {
            out.push(sentence);
        }
    };
    add(
        has("storage_damaged"),
        row(Mark::Act, "screen.home.damaged", Fix::CheckDevice),
    );
    add(
        has("disk_low"),
        row(Mark::Act, "screen.home.full", Fix::FreeSpace),
    );
    add(
        s.copies <= 1,
        row(Mark::Act, "screen.home.only_copy", Fix::AddDevice),
    );
    let long = unsent && waiting_since_ms.is_some_and(|t| days(t) >= 7);
    add(
        long,
        row(Mark::Act, "screen.home.waiting_long", Fix::SendNow),
    );
    add(
        has("key_change_pending"),
        row(Mark::Look, "screen.home.closed_records", Fix::How),
    );
    add(
        has("clock_wrong"),
        row(Mark::Look, "screen.home.clock", Fix::How),
    );
    add(
        unsent && !long,
        row(Mark::Waiting, "screen.home.waiting", Fix::SendNow),
    );
    add(
        has("one_place"),
        row(Mark::Act, "screen.home.one_place", Fix::SayPlaces),
    );
    add(
        words_very_old,
        row(Mark::Act, "screen.home.words_very_old", Fix::CheckWords),
    );
    add(
        has("few_copies") && s.copies > 1,
        row(Mark::Look, "screen.home.few_copies", Fix::AddDevice),
    );
    add(
        !words_very_old
            && (has("words_unchecked") || has("words_untested") || has("words_test_old")),
        row(Mark::Look, "screen.home.words_check", Fix::CheckWords),
    );
    // The engine's word on "safe" is final: never show it against the engine.
    if out.is_empty() && !s.safe {
        out.push(row(Mark::Waiting, "screen.home.waiting", Fix::SendNow));
    }
    out
}

/// The one sentence to show.
pub fn headline(
    s: &Status,
    raised: &BTreeSet<String>,
    waiting_since_ms: Option<u64>,
    now_ms: u64,
) -> Sentence {
    problems(s, raised, waiting_since_ms, now_ms)
        .into_iter()
        .next()
        .unwrap_or(Sentence {
            mark: Mark::Fine,
            key: "screen.home.safe",
            fix: None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words;

    fn well() -> Status {
        Status {
            has_circle: true,
            safe: true,
            copies: 3,
            places: 2,
            role: "admin".into(),
            ..Status::default()
        }
    }

    fn key(s: &Status, since: Option<u64>, now: u64) -> &'static str {
        headline(s, &BTreeSet::new(), since, now).key
    }

    #[test]
    fn safe_only_when_the_engine_says_so_and_nothing_waits() {
        assert_eq!(key(&well(), None, 0), "screen.home.safe");
        let unsent = Status {
            unsent: 2,
            ..well()
        };
        assert_eq!(key(&unsent, None, 0), "screen.home.waiting");
        assert_eq!(
            key(&unsent, Some(0), 8 * DAY_MS),
            "screen.home.waiting_long"
        );
        let unsafe_somehow = Status {
            safe: false,
            ..well()
        };
        assert_eq!(key(&unsafe_somehow, None, 0), "screen.home.waiting");
    }

    #[test]
    fn the_worst_comes_first_and_every_sentence_has_words() {
        let mut bad = well();
        bad.copies = 1;
        bad.unsent = 1;
        bad.words_tested_ms = Some(0);
        bad.reasons = [
            "disk_low",
            "one_place",
            "few_copies",
            "clock_wrong",
            "key_change_pending",
            "words_unchecked",
        ]
        .map(String::from)
        .into();
        let raised = BTreeSet::from(["storage_damaged".to_string()]);
        let all = problems(&bad, &raised, Some(0), 100 * DAY_MS);
        assert_eq!(all[0].key, "screen.home.damaged");
        assert_eq!(all[1].key, "screen.home.full");
        assert_eq!(all[2].key, "screen.home.only_copy");
        for s in all {
            assert!(words::has(s.key), "{}", s.key);
            assert!(words::has(s.fix.unwrap().key()));
        }
    }
}
