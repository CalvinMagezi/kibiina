//! How safe the records are, as the Home screen shows it, and the things a
//! person should know.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use kibiina_backup::{Level, RESTORE_AMBER_DAYS, WANTED_COPIES, WANTED_LOCATIONS};
use kibiina_node::Profile;
use kibiina_node::health::Report;

use super::{size, uint};
use crate::contract::Failure;
use crate::fail;
use crate::home::State;
use crate::json::Json;
use crate::road;
use crate::serve::{Worker, held};

const DAY_MS: u64 = 86_400_000;

/// The codes of `circle.status` reasons and attention events that hold now.
pub(crate) fn reasons(
    report: &Report,
    state: &State,
    unsent: u64,
    keeper_down: bool,
) -> Vec<&'static str> {
    let h = &report.health;
    let mut out = Vec::new();
    let mut add = |yes: bool, code: &'static str| {
        if yes {
            out.push(code);
        }
    };
    add(h.fresh_copies < WANTED_COPIES, "few_copies");
    add(h.locations < WANTED_LOCATIONS, "one_place");
    add(state.words_unchecked, "words_unchecked");
    if report.tests_restore {
        add(report.last_restore_ms.is_none(), "words_untested");
        add(
            report
                .last_restore_ms
                .is_some_and(|t| report.now_ms.saturating_sub(t) / DAY_MS > RESTORE_AMBER_DAYS),
            "words_test_old",
        );
    }
    add(unsent > 0, "unsent_records");
    add(h.waiting.pieces > 0, "unsent_pictures");
    add(keeper_down, "keeper_unreachable");
    add(
        h.reasons
            .iter()
            .any(|r| r.contains("dated more than a day ahead")),
        "clock_wrong",
    );
    out
}

/// The report, with what waits to be sent counted in.
fn report(p: &mut Profile, home: &std::path::Path) -> Result<Report, Failure> {
    // Pieces of kept files that no free place holds yet (G-044).
    let waiting = road::roads(p, home)
        .iter()
        .filter(|r| r.stats.is_none())
        .find_map(|r| p.keep_waiting(r.store.as_ref()).ok());
    if let Some(w) = waiting {
        p.set_waiting(w);
    }
    p.status().map_err(|e| fail::of(&e))
}

/// Say what changed in what a person should know.
pub(crate) fn attention(w: &mut Worker) -> Result<(), Failure> {
    if !w.has_circle()? {
        return Ok(());
    }
    let home = w.home();
    let state = held(&w.shared.state).clone();
    let down = w.shared.keeper_down.load(Ordering::SeqCst);
    let p = w.profile()?;
    let r = report(p, &home)?;
    let unsent = p.unsent().map_err(|e| fail::of(&e))?;
    let mut now: BTreeSet<&'static str> = reasons(&r, &state, unsent, down).into_iter().collect();
    // Said once each, never cleared: who joined or left (G-850).
    let comings = w.profile()?.comings().map_err(|e| fail::of(&e))?;
    for (code, devices) in [
        ("device_added", &comings.joined),
        ("device_removed", &comings.left),
    ] {
        for (device, name) in devices {
            w.shared.event(
                "attention.raised",
                Json::obj([
                    ("code", Json::str(code)),
                    ("device_id", Json::str(device.to_hex())),
                    ("device_name", Json::str(name.clone())),
                ]),
            );
        }
    }
    now.extend(super::update::codes(w));
    let before = std::mem::replace(&mut *held(&w.shared.attention), now.clone());
    for code in now.difference(&before) {
        w.shared
            .event("attention.raised", Json::obj([("code", Json::str(*code))]));
    }
    for code in before.difference(&now) {
        w.shared
            .event("attention.cleared", Json::obj([("code", Json::str(*code))]));
    }
    Ok(())
}

pub(crate) fn status(w: &mut Worker) -> Result<Json, Failure> {
    let state = held(&w.shared.state).clone();
    let down = w.shared.keeper_down.load(Ordering::SeqCst);
    let ok_ms = w.shared.keeper_ok_ms.load(Ordering::SeqCst);
    let home = w.home();
    let has = w.has_circle()?;
    let updates = if has {
        super::update::codes(w)
    } else {
        Vec::new()
    };
    let p = w.profile()?;
    let mut keeper = vec![
        ("linked".to_string(), Json::Bool(p.hub().is_some())),
        (
            "reachable".to_string(),
            Json::Bool(p.hub().is_some() && !down && ok_ms > 0),
        ),
    ];
    if ok_ms > 0 {
        keeper.push(("last_ok_ms".to_string(), uint(ok_ms)));
    }
    let mut out = vec![
        ("has_circle".to_string(), Json::Bool(has)),
        ("device_id".to_string(), Json::str(p.device_id().to_hex())),
        ("data_today_bytes".to_string(), uint(state.used_today())),
        ("paused".to_string(), Json::Bool(state.choices.paused)),
        ("keeper".to_string(), Json::Obj(keeper)),
    ];
    let mut push = |k: &str, v: Json| out.push((k.to_string(), v));
    if !has {
        push("safe", Json::Bool(false));
        push("reasons", Json::Arr(Vec::new()));
        push("unsent", Json::Int(0));
        push("copies", Json::Int(0));
        push("places", Json::Int(0));
        push("words_checked", Json::Bool(false));
        return Ok(Json::Obj(out));
    }
    let r = report(p, &home)?;
    let unsent = p.unsent().map_err(|e| fail::of(&e))?;
    let mine = r.rows.iter().find(|row| row.is_me);
    if let Some(c) = p.circle() {
        push(
            "circle_name",
            Json::str(c.state().tag.clone().unwrap_or_default()),
        );
    }
    push("device_name", Json::str(p.label()));
    if let Some(m) = mine {
        push("role", Json::str(m.role.clone()));
    }
    let health = match r.health.level {
        Level::Green => "green",
        Level::Amber => "amber",
        Level::Red => "red",
    };
    push("health", Json::str(health));
    // Never "safe" while records wait to leave this device.
    push(
        "safe",
        Json::Bool(unsent == 0 && r.health.level != Level::Red),
    );
    let mut why = reasons(&r, &state, unsent, down);
    why.extend(updates);
    push(
        "reasons",
        Json::Arr(why.into_iter().map(Json::str).collect()),
    );
    push("unsent", uint(unsent));
    push("copies", size(r.health.fresh_copies));
    push("places", size(r.health.locations));
    push("words_checked", Json::Bool(!state.words_unchecked));
    if let Some(ms) = p.last_sync_ms().map_err(|e| fail::of(&e))? {
        push("last_sync_ms", uint(ms));
    }
    if let Some(ms) = r.last_restore_ms {
        push("words_tested_ms", uint(ms));
    }
    Ok(Json::Obj(out))
}
