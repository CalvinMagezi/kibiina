//! This device as the keeper (a hub the circle's devices reach), and a link to
//! another device that keeps. The road itself is in [`crate::hub`].

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use kibiina_net::HubUrl;
use kibiina_node::Profile;
use kibiina_sync::DirBlindStore;

use super::{Cx, flag, nothing, number, size, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::home::{KeeperChoice, now_ms};
use crate::hub::{self, Fault, HubOpts, Started};
use crate::json::Json;
use crate::serve::{Message, Worker, held};

/// Below this the keeper says the disk is filling up.
const LOW_SPACE: u64 = 200 << 20;

/// A keeper that is running.
pub(crate) struct Running {
    hub: Started,
}

impl Running {
    pub(crate) fn dir(&self) -> PathBuf {
        self.hub.dir.clone()
    }

    fn link(&self) -> String {
        self.hub.line(&self.hub.secrets.newest())
    }

    fn address(&self) -> String {
        format!("{}:{}", self.hub.url.host, self.hub.url.port)
    }
}

/// Start serving what this device's choice says. The circle it is in decides
/// who may call.
fn begin(w: &mut Worker, choice: KeeperChoice) -> Result<Running, Failure> {
    let home = w.home();
    let listen = w.shared.keeper_listen.clone();
    let p = w.profile()?;
    let opts = HubOpts {
        lan: choice.lan,
        listen,
        max_bytes: (choice.limit_bytes > 0).then_some(choice.limit_bytes),
        ..HubOpts::default()
    };
    // What this device holds goes in first, so that a device that calls at
    // once finds the circle's history there (G-509).
    let folder = hub::store_dir(&home, &opts);
    if let Err(e) = p.sync_with(&DirBlindStore::new(folder)) {
        eprintln!("kibiina-engine: the keeper's own round failed: {e}");
    }
    let hub = hub::start(&home, &opts, true, |roster, secrets| {
        hub::follow_circle(p, roster);
        hub::secret::give_own_hub(p, &home, secrets);
    })
    .map_err(|why| {
        eprintln!("kibiina-engine: {why}");
        Failure::new(if why.contains("in use") || why.contains("cannot start") {
            "keeper.blocked"
        } else {
            "internal"
        })
    })?;
    Ok(Running { hub })
}

/// What the keeper does between requests: its own copy of the circle takes in
/// what others left, and the door follows who is in the circle now. Returns how
/// many records came in.
pub(crate) fn tick(w: &mut Worker) -> u64 {
    let Some(choice) = held(&w.shared.state).keeper else {
        return 0;
    };
    if w.shared.locked() || !w.has_circle().unwrap_or(false) {
        return 0;
    }
    if held(&w.shared.keeper).is_none() {
        match begin(w, choice) {
            Ok(running) => *held(&w.shared.keeper) = Some(running),
            Err(f) => {
                eprintln!("kibiina-engine: the keeper did not start: {}", f.code);
                return 0;
            }
        }
    }
    let home = w.home();
    let shared = std::sync::Arc::clone(&w.shared);
    let Ok(p) = w.profile() else { return 0 };
    let guard = held(&shared.keeper);
    let Some(running) = guard.as_ref() else {
        return 0;
    };
    let own = DirBlindStore::new(running.dir());
    let new = match p.sync_with(&own) {
        Ok(r) => r.stored,
        Err(e) => {
            eprintln!("kibiina-engine: the keeper's own round failed: {e}");
            0
        }
    };
    if let Err(e) = p.keep_send_chunks(&own) {
        eprintln!("kibiina-engine: the keeper's own pieces did not go: {e}");
    }
    hub::follow_circle(p, &running.hub.roster);
    hub::secret::give_own_hub(p, &home, &running.hub.secrets);
    drop(guard);
    if new > 0 {
        shared.event("records.changed", nothing());
        shared.event("files.changed", nothing());
        shared.event("status.changed", nothing());
    }
    new as u64
}

/// "Sync now" on the device that keeps and has no other place to sync with:
/// what it holds goes into its own store, where the others reach it. `None` on
/// any other device.
pub(crate) fn own_round(w: &mut Worker) -> Result<Option<(u64, u64)>, Failure> {
    if held(&w.shared.keeper).is_none() {
        return Ok(None);
    }
    let p = w.profile()?;
    if p.hub().is_some() || p.folder().is_some() {
        return Ok(None);
    }
    let before = p.unsent().map_err(|e| fail::of(&e))?;
    let received = tick(w);
    let after = w.profile()?.unsent().map_err(|e| fail::of(&e))?;
    Ok(Some((before.saturating_sub(after), received)))
}

/// The door follows who is in the circle now, without waiting for the next
/// tick: a device just let in is answered at once, and one just removed is
/// turned away at once (G-680).
pub(crate) fn follow(w: &mut Worker) {
    let shared = std::sync::Arc::clone(&w.shared);
    if held(&shared.keeper).is_none() {
        return;
    }
    let home = w.home();
    let Ok(p) = w.profile() else { return };
    if let Some(running) = held(&shared.keeper).as_ref() {
        hub::follow_circle(p, &running.hub.roster);
        hub::secret::give_own_hub(p, &home, &running.hub.secrets);
    }
}

/// Turn the keeper off, before its files go.
pub(crate) fn halt(w: &mut Worker) {
    if let Some(running) = held(&w.shared.keeper).take() {
        running.hub.handle.stop();
    }
}

/// The line as a picture to scan, or nothing when it is too long for one.
fn qr_of(line: &str) -> Json {
    let rows = kibiina_qr::encode(line).map(|q| q.rows());
    Json::Arr(rows.into_iter().flatten().map(Json::Str).collect())
}

/// The link line of the keeper this device is, while it is one.
pub(crate) fn line(shared: &crate::serve::Shared) -> Option<String> {
    held(&shared.keeper).as_ref().map(Running::link)
}

fn link_result(running: &Running) -> Json {
    Json::obj([
        ("link", Json::Str(running.link())),
        ("qr_rows", qr_of(&running.link())),
        ("address", Json::Str(running.address())),
    ])
}

pub(crate) fn start(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    if !w.profile()?.is_admin() {
        return Err(Failure::new("role.not_allowed"));
    }
    cx.progress("connect");
    let choice = KeeperChoice {
        lan: flag(p, "lan").unwrap_or(true),
        limit_bytes: number(p, "limit_bytes").unwrap_or(0),
    };
    // A new choice restarts it, so the limit and the reach are the ones asked.
    let same = held(&w.shared.state).keeper == Some(choice);
    if !same {
        halt(w);
    }
    if held(&w.shared.keeper).is_none() {
        let running = begin(w, choice)?;
        *held(&w.shared.keeper) = Some(running);
    }
    w.shared.update_state(|s| s.keeper = Some(choice));
    let out = held(&w.shared.keeper)
        .as_ref()
        .map(link_result)
        .ok_or_else(|| Failure::new("internal"))?;
    w.shared.event("status.changed", nothing());
    let _ = w.nudge.send(Message::Nudge);
    Ok(out)
}

pub(crate) fn stop(w: &mut Worker) -> Result<Json, Failure> {
    w.shared.update_state(|s| s.keeper = None);
    halt(w);
    w.shared.event("status.changed", nothing());
    Ok(nothing())
}

pub(crate) fn status(w: &mut Worker) -> Result<Json, Failure> {
    let home = w.home();
    let (others, channels) = if w.has_circle()? {
        let p = w.profile()?;
        let mut others = p.people().map_err(|e| fail::of(&e))?;
        others.retain(|d| !d.me && !d.removed);
        (others, p.channel_keys().map_err(|e| fail::of(&e))?)
    } else {
        (Vec::new(), Vec::new())
    };
    let seen = others.iter().filter(|d| d.last_seen_ms.is_some()).count();
    let host = *held(&w.shared.host);
    let guard = held(&w.shared.keeper);
    let mut warnings = Vec::new();
    let mut warn = |yes: bool, code: &str| {
        if yes {
            warnings.push(Json::obj([("code", Json::str(code))]));
        }
    };
    let on = guard.is_some();
    warn(on && host.on_battery, "unplugged");
    warn(
        on && host.battery_percent.is_some_and(|n| n < 20),
        "battery",
    );
    warn(
        on && super::files::free_bytes(&home).is_some_and(|n| n < LOW_SPACE),
        "disk",
    );
    let mut out = vec![("on".to_string(), Json::Bool(on))];
    if let Some(running) = guard.as_ref() {
        out.push(("address".to_string(), Json::Str(running.address())));
    }
    out.push(("devices_seen".to_string(), size(seen)));
    out.push((
        "used_bytes".to_string(),
        uint(guard.as_ref().map_or(0, |r| r.hub.handle.used())),
    ));
    out.push((
        "limit_bytes".to_string(),
        uint(guard.as_ref().map_or(0, |r| r.hub.limit_bytes)),
    ));
    // The other devices of the circle, with what the hub holds from each.
    let devices = guard.as_ref().map_or_else(Vec::new, |running| {
        others
            .iter()
            .filter_map(|d| {
                let (_, key) = channels.iter().find(|(id, _)| *id == d.device)?;
                let (used, share) = running.hub.handle.usage(key);
                let mut row = vec![
                    ("device_id".to_string(), Json::str(d.device.to_hex())),
                    ("name".to_string(), Json::str(d.name.clone())),
                    ("used_bytes".to_string(), uint(used)),
                ];
                if let Some(n) = share {
                    row.push(("share_bytes".to_string(), uint(n)));
                }
                if let Some(ms) = d.last_seen_ms {
                    row.push(("last_seen_ms".to_string(), uint(ms)));
                }
                Some(Json::Obj(row))
            })
            .collect()
    });
    out.push(("devices".to_string(), Json::Arr(devices)));
    out.push(("warnings".to_string(), Json::Arr(warnings)));
    Ok(Json::Obj(out))
}

/// Ask the keeper this device is linked to whether it answers and lets us in.
fn answers(w: &mut Worker, p_addr: &str) -> Result<bool, Failure> {
    let home = w.home();
    let secret = w.profile()?.channel_secret();
    let ok = match hub::ask(p_addr, &home, &secret) {
        Ok(()) => true,
        Err(why) => {
            eprintln!("kibiina-engine: the keeper did not answer: {why}");
            false
        }
    };
    w.shared.keeper_down.store(!ok, Ordering::SeqCst);
    if ok {
        w.shared.keeper_ok_ms.store(now_ms(), Ordering::SeqCst);
    }
    Ok(ok)
}

/// Point a profile at the keeper whose line this is.
pub(crate) fn use_line(
    prof: &mut Profile,
    home: &std::path::Path,
    line: &str,
) -> Result<(), Failure> {
    // Read on its own first, so a line that is not one changes nothing.
    HubUrl::parse(line).map_err(|_| Failure::new("code.damaged"))?;
    hub::link(prof, home, line).map(drop).map_err(|f| match f {
        Fault::Said(why) => {
            eprintln!("kibiina-engine: {why}");
            Failure::new("code.damaged")
        }
        Fault::Node(e) => fail::of(&e),
    })
}

pub(crate) fn link_set(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let line = text(p, "link").trim().to_string();
    let home = w.home();
    use_line(w.profile()?, &home, &line)?;
    cx.progress("connect");
    let address = w
        .profile()?
        .hub()
        .map(str::to_string)
        .ok_or_else(|| Failure::new("internal"))?;
    let reachable = answers(w, &address)?;
    w.shared.event("status.changed", nothing());
    let _ = w.nudge.send(Message::Nudge);
    Ok(Json::obj([("reachable", Json::Bool(reachable))]))
}

pub(crate) fn link_check(w: &mut Worker) -> Result<Json, Failure> {
    let address = w
        .profile()?
        .hub()
        .map(str::to_string)
        .ok_or_else(|| Failure::new("keeper.unreachable"))?;
    let reachable = answers(w, &address)?;
    w.shared.event("status.changed", nothing());
    Ok(Json::obj([("reachable", Json::Bool(reachable))]))
}
