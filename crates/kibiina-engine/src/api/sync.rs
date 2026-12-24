//! Exchanging records, by itself or when asked, and the choices about data.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use kibiina_core::ids::DeviceId;
use kibiina_node::Profile;

use super::{Cx, flag, nothing, number, status, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::home::{self, now_ms};
use crate::hub;
use crate::json::Json;
use crate::road::{self, Road, Watched};
use crate::schedule::{self, Network};
use crate::serve::{Message, Worker, held};

/// What one round moved.
pub(crate) struct Round {
    pub sent: u64,
    pub received: u64,
}

/// Sync over every road this device has. A road that fails is skipped as long
/// as one of them works.
pub(crate) fn round(
    w: &mut Worker,
    stop: &AtomicBool,
    step: &dyn Fn(&'static str),
) -> Result<Round, Failure> {
    let started = now_ms();
    let home = w.home();
    let shared = std::sync::Arc::clone(&w.shared);
    // Kept across rounds, so a keeper is not greeted anew each time.
    let kept = w.roads.take();
    let prof = w.profile()?;
    if prof.circle().is_none() {
        return Err(Failure::new("circle.none"));
    }
    let key = road_key(prof, &home);
    let roads = match kept {
        Some((was, roads)) if was == key => roads,
        _ => road::roads(prof, &home),
    };
    if roads.is_empty() {
        return Err(Failure::new("keeper.unreachable"));
    }
    let seen = |p: &kibiina_node::Profile| -> BTreeMap<DeviceId, u64> {
        p.people()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|d| Some((d.device, d.last_seen_ms.filter(|_| !d.me)?)))
            .collect()
    };
    // What others wrote, as far as this device holds it.
    let theirs = |p: &kibiina_node::Profile| -> u64 {
        let me = p.device_id();
        p.circle().map_or(0, |c| {
            let log = c.log();
            let others = log.authors().filter(|a| **a != me);
            others.map(|a| log.head_seq(a)).sum()
        })
    };
    let before_seen = seen(prof);
    let before_theirs = theirs(prof);
    let unsent_before = prof.unsent().map_err(|e| fail::of(&e))?;
    let (mut worked, mut received, mut used) = (0, 0, 0);
    let mut failed = None;
    let mut keeper_heard = false;
    for road in &roads {
        let moved = road::moved(road);
        let watched = Watched {
            inner: road.store.as_ref(),
            stop,
            step,
        };
        let result = prof.sync_with(&watched).and_then(|r| {
            received += r.stored as u64;
            // Pieces of kept files follow the entries.
            prof.keep_send_chunks(&watched)
        });
        let ok = match result {
            Ok(_) => {
                worked += 1;
                true
            }
            Err(e) => {
                eprintln!("kibiina-engine: a sync road failed: {e}");
                failed = Some(fail::of(&e));
                false
            }
        };
        used += road::moved(road) - moved;
        if road.stats.is_some() {
            keeper_heard |= ok;
            shared.keeper_down.store(!ok, Ordering::SeqCst);
            if ok {
                shared.keeper_ok_ms.store(now_ms(), Ordering::SeqCst);
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
    }
    // Counted and said however the round ends: a link that broke, or a round
    // that was stopped, may have moved bytes and let records in first (G-511).
    if theirs(prof) > before_theirs {
        // An admin may have stopped or withdrawn an app (ADR-0058).
        super::apps::settle_all(prof, &shared.apps);
        shared.event("records.changed", nothing());
        shared.event("files.changed", nothing());
    }
    if used > 0 {
        shared.update_state(|s| s.add_used(used));
        let s = held(&shared.state).clone();
        shared.event(
            "data.used",
            Json::obj([
                ("today_bytes", uint(s.used_today())),
                ("total_bytes", uint(s.total_bytes)),
            ]),
        );
    }
    if stop.load(Ordering::SeqCst) {
        return Err(Failure::new("cancelled"));
    }
    after(prof, &home, &roads, keeper_heard);
    let unsent_after = prof.unsent().map_err(|e| fail::of(&e))?;
    let after_seen = seen(prof);
    if worked == 0 {
        return Err(failed.unwrap_or_else(|| Failure::new("keeper.unreachable")));
    }
    for (d, ms) in &after_seen {
        if before_seen.get(d) != Some(ms) {
            shared.event(
                "peer.seen",
                Json::obj([("device_id", Json::str(d.to_hex())), ("ms", uint(*ms))]),
            );
        }
    }
    let sent = unsent_before.saturating_sub(unsent_after);
    w.roads = Some((key, roads));
    shared.event(
        "sync.done",
        Json::obj([
            ("sent", uint(sent)),
            ("received", uint(received)),
            ("ms", uint(now_ms().saturating_sub(started))),
        ]),
    );
    Ok(Round { sent, received })
}

/// What the roads were made from. When it changes they are made again.
pub(crate) type RoadKey = (Option<String>, Option<PathBuf>, Option<String>);

fn road_key(p: &Profile, home: &Path) -> RoadKey {
    (
        p.hub().map(str::to_string),
        p.folder().map(Path::to_path_buf),
        hub::secret::newest(home),
    )
}

/// What follows a round: the keeper learns who the circle has and its new
/// secret, and this device takes a new one (ADR-0043).
fn after(p: &Profile, home: &Path, roads: &[Road], keeper_heard: bool) {
    if keeper_heard {
        for road in roads {
            road.settle(home);
        }
        for note in [hub::push_roster(p, home), hub::secret::send(p, home)]
            .into_iter()
            .flatten()
        {
            eprintln!("kibiina-engine: {note}");
        }
    }
    if let Some(note) = hub::secret::follow(p, home) {
        eprintln!("kibiina-engine: {note}");
    }
    hub::usage::save(home);
}

/// Tell the app to ask again, and sync soon.
pub(crate) fn changed(w: &mut Worker, records: bool, files: bool) {
    if records {
        w.shared.event("records.changed", nothing());
    }
    if files {
        w.shared.event("files.changed", nothing());
    }
    w.shared.event("status.changed", nothing());
    let _ = status::attention(w);
    let _ = w.nudge.send(Message::Nudge);
}

/// Whether a round found something new: it sets how long to wait.
pub(crate) enum Outcome {
    Changed,
    Quiet,
}

/// The round the engine runs by itself.
pub(crate) fn by_itself(w: &mut Worker) -> Outcome {
    if w.shared.locked() || !w.has_circle().unwrap_or(false) {
        return Outcome::Quiet;
    }
    let host = *held(&w.shared.host);
    let state = held(&w.shared.state).clone();
    if let Some(why) = schedule::hold(&host, &state.choices, state.used_today()) {
        if why == schedule::Hold::DataLimit
            && held(&w.shared.attention).insert("data_limit_reached")
        {
            w.shared.event(
                "attention.raised",
                Json::obj([("code", Json::str("data_limit_reached"))]),
            );
        }
        return Outcome::Quiet;
    }
    let shared = std::sync::Arc::clone(&w.shared);
    let r = round(w, &shared.quiet_stop, &|_| {});
    let _ = status::attention(w);
    match r {
        Ok(r) if r.sent > 0 || r.received > 0 => {
            w.shared.event("status.changed", nothing());
            Outcome::Changed
        }
        _ => Outcome::Quiet,
    }
}

pub(crate) fn now(w: &mut Worker, cx: &Cx) -> Result<Json, Failure> {
    let host = *held(&w.shared.host);
    if host.network == Network::None {
        return Err(Failure::new("network.none"));
    }
    let state = held(&w.shared.state).clone();
    let limit = state.choices.daily_limit_bytes;
    if limit > 0 && state.used_today() >= limit {
        return Err(Failure::with("data.limit", "limit_bytes", uint(limit)));
    }
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    if let Some((sent, received)) = super::keeper::own_round(w)? {
        let _ = status::attention(w);
        w.shared.event("status.changed", nothing());
        return Ok(Json::obj([
            ("sent", uint(sent)),
            ("received", uint(received)),
        ]));
    }
    cx.progress("connect");
    let said = std::cell::Cell::new("connect");
    let r = round(w, cx.stop, &|s| {
        if said.replace(s) != s {
            cx.progress(s);
        }
    });
    let _ = status::attention(w);
    let r = r?;
    w.shared.event("status.changed", nothing());
    Ok(Json::obj([
        ("sent", uint(r.sent)),
        ("received", uint(r.received)),
    ]))
}

pub(crate) fn pause(w: &mut Worker, paused: bool) -> Result<Json, Failure> {
    w.shared.update_state(|s| s.choices.paused = paused);
    w.shared.event("status.changed", nothing());
    let _ = w.nudge.send(Message::Nudge);
    Ok(nothing())
}

pub(crate) fn host_state(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let network = match text(p, "network") {
        "wifi" => Network::Wifi,
        "mobile" => Network::Mobile,
        "none" => Network::None,
        _ => Network::Other,
    };
    let host = schedule::Host {
        network,
        metered: flag(p, "metered").unwrap_or(false),
        on_battery: flag(p, "on_battery").unwrap_or(false),
        foreground: flag(p, "foreground").unwrap_or(true),
        battery_percent: number(p, "battery_percent"),
    };
    let before = std::mem::replace(&mut *held(&w.shared.host), host);
    // A network that came back, or a person who opened the app, is worth a
    // round now.
    if before.network != host.network || (host.foreground && !before.foreground) {
        let _ = w.nudge.send(Message::Nudge);
    }
    Ok(nothing())
}

pub(crate) fn settings(w: &mut Worker) -> Result<Json, Failure> {
    let c = held(&w.shared.state).choices;
    Ok(Json::obj([
        ("wifi_only", Json::Bool(c.wifi_only)),
        ("daily_limit_bytes", uint(c.daily_limit_bytes)),
        ("paused", Json::Bool(c.paused)),
    ]))
}

pub(crate) fn set_settings(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    w.shared.update_state(|s: &mut home::State| {
        if let Some(on) = flag(p, "wifi_only") {
            s.choices.wifi_only = on;
        }
        if let Some(n) = number(p, "daily_limit_bytes") {
            s.choices.daily_limit_bytes = n;
        }
    });
    let _ = w.nudge.send(Message::Nudge);
    settings(w)
}
