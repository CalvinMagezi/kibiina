//! Circle apps: what the circle offers, adding and updating one, running it in
//! its box, and the calls its page makes (ADR-0058).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use kibiina_core::Error;
use kibiina_core::ids::EntryId;
use kibiina_node::app::serve::{Server, choose_port, remember_port};
use kibiina_node::app::{
    Bridge, Carried, Choice, Chosen, Installer, Offered, Outcome, Refusal, Sandbox, check_app_name,
    parse_fingerprint, show_fingerprint,
};
use kibiina_node::{DATA_MARK, NoteFilter, Profile, split_record};
use kibiina_sync::BlindStore;

use super::{Cx, confirmed, nothing, size, sync, text, text_opt, uint};
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::road::{self, Watched};
use crate::schedule::Network;
use crate::serve::{Message, Worker, held};
use crate::update::is_own_release;

/// The largest `.kibapp` file read: every file of a release at its limit, and
/// room for the signatures and key changes.
const MAX_APP_FILE: u64 = 80 << 20;
/// The longest words and data of one record from a circle app, together.
const MAX_RECORD: usize = 16 * 1024;
/// The longest last part of an app's record kind.
const MAX_THING: usize = 32;
/// Records a circle app may write at once, then one a second.
const BURST: f64 = 60.0;
/// Bytes it may write at once, then as much again every two hours.
const BYTE_BURST: f64 = (512 * 1024) as f64;
const BYTES_A_SECOND: f64 = BYTE_BURST / 7200.0;
/// How long a page's call waits for the engine.
const CALL_WAIT: Duration = Duration::from_secs(20);
/// Records one call returns.
const PAGE: usize = 100;

/// An app being served.
pub(crate) struct Open {
    server: Server,
    sandbox: Arc<Sandbox>,
}

/// The kinds an app's records have. Nothing else is its to read or write.
fn prefix(app: &str) -> String {
    format!("web.{app}.")
}

fn refusal(e: &Refusal) -> Failure {
    let code = match e {
        Refusal::NoPin | Refusal::PinsDiffer => "app.needs_publisher",
        Refusal::WrongPublisher { .. } | Refusal::ReplacedKey => "app.other_publisher",
        Refusal::Damaged(_)
        | Refusal::NotApproved
        | Refusal::FileMismatch(_)
        | Refusal::SameNumberOtherRelease { .. } => "app.damaged",
        Refusal::OlderThanSeen { .. } | Refusal::WentBackFrom { .. } => "app.older",
        Refusal::Unsealed => "app.unsealed",
        Refusal::MissingFiles(n) => {
            return Failure::with("app.waiting", "files", size(*n));
        }
        Refusal::NothingBefore => "app.none_before",
        Refusal::OtherApp { .. } | Refusal::AlreadyCurrent => "app.unknown",
        Refusal::Road(_) => "keeper.unreachable",
        Refusal::PortTaken(..) | Refusal::Disk(_) => "internal",
    };
    if code == "internal" || code == "app.damaged" {
        eprintln!("kibiina-engine: an app: {e}");
    }
    Failure::new(code)
}

fn circle(w: &mut Worker) -> Result<&mut Profile, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    w.profile()
}

fn app_name(p: &Json) -> Result<String, Failure> {
    let name = text(p, "app");
    // Our own builds travel through a circle like any release (ADR-0057), but
    // they are not apps to run inside it.
    if is_own_release(name) {
        return Err(Failure::new("app.unknown"));
    }
    check_app_name(name)
        .map(|()| name.to_string())
        .map_err(|_| Failure::new("app.unknown"))
}

/// The names of the apps with a folder on this device.
fn folders(prof: &Profile) -> BTreeSet<String> {
    let Ok(dir) = std::fs::read_dir(prof.apps_dir()) else {
        return BTreeSet::new();
    };
    dir.flatten()
        .filter_map(|d| d.file_name().into_string().ok())
        .filter(|n| check_app_name(n).is_ok())
        .collect()
}

/// The installer of an app that is on this device, without making a folder for
/// one that is not.
fn installed(prof: &Profile, app: &str) -> Result<Option<Installer>, Failure> {
    if !prof.apps_dir().join(app).join("state").is_file() {
        return Ok(None);
    }
    Installer::open(&prof.apps_dir(), app)
        .map(Some)
        .map_err(|e| refusal(&e))
}

fn withdrawn(chosen: Option<&Chosen>) -> bool {
    chosen.is_some_and(|c| c.publisher.is_none())
}

fn stopped(chosen: Option<&Chosen>, version: u64) -> bool {
    chosen.is_some_and(|c| c.stopped.contains(&version))
}

/// One line of `apps.list`.
struct Line {
    app: String,
    state: &'static str,
    version: Option<u64>,
    new: Option<(u64, u64)>,
    publisher: [u8; 32],
    vouched: bool,
    can_go_back: bool,
    sealed: bool,
}

impl Line {
    fn json(self) -> Json {
        let mut out = vec![
            ("app".to_string(), Json::str(self.app)),
            ("state".into(), Json::str(self.state)),
            (
                "publisher".into(),
                Json::str(show_fingerprint(&self.publisher)),
            ),
            ("can_go_back".into(), Json::Bool(self.can_go_back)),
            ("vouched".into(), Json::Bool(self.vouched)),
            ("sealed".into(), Json::Bool(self.sealed)),
        ];
        if let Some(v) = self.version {
            out.push(("version".into(), uint(v)));
        }
        if let Some((v, bytes)) = self.new {
            out.push(("new_version".into(), uint(v)));
            out.push(("bytes".into(), uint(bytes)));
        }
        Json::Obj(out)
    }
}

fn line(
    prof: &Profile,
    app: &str,
    offers: &[Offered],
    chosen: Option<&Chosen>,
) -> Result<Option<Line>, Failure> {
    let newest = offers.iter().max_by_key(|o| o.version);
    // An admin of this circle named this very publisher.
    let named = prof
        .app_named_publisher(app, chosen)
        .map_err(|e| fail::of(&e))?;
    let vouched = |publisher: [u8; 32]| named == Some(publisher);
    let inst = installed(prof, app)?;
    if let Some(inst) = &inst {
        if prof.app_settle(inst).is_err() || inst.current().is_err() {
            let publisher = inst.pin().unwrap_or_default();
            return Ok(Some(Line {
                app: app.to_string(),
                state: "problem",
                version: None,
                new: None,
                publisher,
                vouched: vouched(publisher),
                can_go_back: false,
                sealed: inst.was_sealed(),
            }));
        }
        if let Some(current) = inst.current().map_err(|e| refusal(&e))? {
            let publisher = inst.pin().unwrap_or_default();
            let version = current.opened.manifest.version;
            let next = prof.app_next(inst, None).unwrap_or(None);
            let state = if withdrawn(chosen) {
                "withdrawn"
            } else if next.is_some() {
                "update"
            } else if stopped(chosen, version) {
                "stopped"
            } else {
                "ready"
            };
            return Ok(Some(Line {
                app: app.to_string(),
                state,
                version: Some(version),
                new: next
                    .filter(|_| !withdrawn(chosen))
                    .map(|n| (n.version, n.bytes)),
                publisher,
                vouched: vouched(publisher),
                sealed: current.opened.manifest.sealed(),
                can_go_back: inst
                    .previous()
                    .map_err(|e| refusal(&e))?
                    .is_some_and(|p| !stopped(chosen, p.opened.manifest.version)),
            }));
        }
    }
    // Not on this device yet.
    if withdrawn(chosen) {
        return Ok(None);
    }
    let trusted = inst.as_ref().and_then(Installer::pin).or(named);
    let known = trusted.and_then(|t| offers.iter().find(|o| o.publisher == t));
    let Some(offer) = known.or(newest) else {
        return Ok(None);
    };
    Ok(Some(Line {
        app: app.to_string(),
        state: if known.is_some() {
            "new"
        } else {
            "unknown_publisher"
        },
        version: None,
        new: Some((offer.version, offer.bytes)),
        publisher: offer.publisher,
        vouched: vouched(offer.publisher),
        can_go_back: false,
        sealed: offer.sealed,
    }))
}

pub(crate) fn list(w: &mut Worker) -> Result<Json, Failure> {
    let prof = circle(w)?;
    let offers = prof.app_publishers().map_err(|e| fail::of(&e))?;
    let choices = prof.app_choices().map_err(|e| fail::of(&e))?;
    let mut all = folders(prof);
    all.extend(offers.keys().cloned());
    all.retain(|app| !is_own_release(app));
    let mut apps = Vec::new();
    for app in all {
        let none = Vec::new();
        let found = line(
            prof,
            &app,
            offers.get(&app).unwrap_or(&none),
            choices.get(&app),
        )?;
        apps.extend(found.map(Line::json));
    }
    Ok(Json::obj([
        ("apps", Json::Arr(apps)),
        ("admin", Json::Bool(prof.is_admin())),
    ]))
}

/// Fetch and switch, over every road: the folder first, which costs nothing.
fn take(w: &mut Worker, cx: &Cx, app: &str, pin: Option<[u8; 32]>) -> Result<Outcome, Failure> {
    let host = *held(&w.shared.host);
    let state = held(&w.shared.state).clone();
    let limit = state.choices.daily_limit_bytes;
    let over_limit = limit > 0 && state.used_today() >= limit;
    let home = w.home();
    let shared = Arc::clone(&w.shared);
    let prof = circle(w)?;
    let inst = Installer::open(&prof.apps_dir(), app).map_err(|e| refusal(&e))?;
    let mut roads = road::roads(prof, &home);
    let had_paid = roads.iter().any(|r| r.stats.is_some());
    // A road that costs data is left alone with no network or past the limit.
    roads.retain(|r| r.stats.is_none() || (!over_limit && host.network != Network::None));
    let left_out = had_paid && !roads.iter().any(|r| r.stats.is_some());
    roads.sort_by_key(|r| r.stats.is_some());
    let step = |s: &'static str| {
        if s == "fetch" {
            cx.progress(s);
        }
    };
    let mut used = 0;
    let mut result = None;
    for road in &roads {
        let watched = Watched {
            inner: road.store.as_ref(),
            stop: cx.stop,
            step: &step,
        };
        let before = road::moved(road);
        let got = prof.app_update(&inst, Some(&watched as &dyn BlindStore), pin);
        used += road::moved(road) - before;
        let again = matches!(&got, Err(Refusal::Road(_)))
            || matches!(&got, Ok(r) if matches!(r.outcome, Outcome::Waiting { .. }));
        result = Some(got);
        if !again || cx.check().is_err() {
            break;
        }
    }
    if used > 0 {
        shared.update_state(|s| s.add_used(used));
    }
    cx.check()?;
    let report = match result {
        Some(got) => got,
        None => prof.app_update(&inst, None, pin),
    }
    .map_err(|e| refusal(&e))?;
    match report.outcome {
        // Only `app_update_asking` declines, and this is not it.
        Outcome::Declined { .. } => Err(Failure::new("cancelled")),
        Outcome::Waiting { .. } if left_out && over_limit => {
            Err(Failure::with("data.limit", "limit_bytes", uint(limit)))
        }
        Outcome::Waiting { .. } if left_out => Err(Failure::new("network.none")),
        Outcome::Waiting { files, .. } => Err(Failure::with("app.waiting", "files", size(files))),
        outcome => {
            for why in &report.passed_over {
                eprintln!("kibiina-engine: an app: passed over: {why}");
            }
            Ok(outcome)
        }
    }
}

fn typed_pin(p: &Json) -> Result<Option<[u8; 32]>, Failure> {
    match text_opt(p, "pin") {
        None => Ok(None),
        Some(t) => parse_fingerprint(t)
            .map(Some)
            .map_err(|_| Failure::new("app.bad_publisher")),
    }
}

fn current_version(prof: &Profile, app: &str) -> Result<Option<u64>, Failure> {
    let Some(inst) = installed(prof, app)? else {
        return Ok(None);
    };
    Ok(inst
        .current()
        .map_err(|e| refusal(&e))?
        .map(|i| i.opened.manifest.version))
}

pub(crate) fn install(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let typed = typed_pin(p)?;
    let prof = circle(w)?;
    let chosen = prof.app_choices().map_err(|e| fail::of(&e))?.remove(&app);
    if withdrawn(chosen.as_ref()) {
        return Err(Failure::new("app.withdrawn"));
    }
    let have = installed(prof, &app)?.and_then(|i| i.pin());
    // What the person typed must be the pin already held: a pin is never
    // replaced here (ADR-0033 point 4).
    if typed.is_some() && have.is_some() && typed != have {
        return Err(Failure::new("app.other_publisher"));
    }
    let named = prof
        .app_named_publisher(&app, chosen.as_ref())
        .map_err(|e| fail::of(&e))?;
    let pin = have.or(typed).or(named);
    let Some(pin) = pin else {
        return Err(Failure::new("app.needs_publisher"));
    };
    let offers = prof.app_publishers().map_err(|e| fail::of(&e))?;
    let Some(offered) = offers.get(&app) else {
        return Err(Failure::new("app.unknown"));
    };
    if have.is_none() && !offered.iter().any(|o| o.publisher == pin) {
        return Err(Failure::new("app.other_publisher"));
    }
    take(w, cx, &app, Some(pin))?;
    let version = current_version(w.profile()?, &app)?.ok_or(Failure::new("app.stopped"))?;
    Ok(Json::obj([("version", uint(version))]))
}

pub(crate) fn update(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let prof = circle(w)?;
    let chosen = prof.app_choices().map_err(|e| fail::of(&e))?.remove(&app);
    if withdrawn(chosen.as_ref()) {
        return Err(Failure::new("app.withdrawn"));
    }
    if current_version(prof, &app)?.is_none() {
        return Err(Failure::new("app.unknown"));
    }
    let outcome = take(w, cx, &app, None)?;
    let version = current_version(w.profile()?, &app)?.ok_or(Failure::new("app.unknown"))?;
    Ok(Json::obj([
        ("version", uint(version)),
        (
            "changed",
            Json::Bool(matches!(outcome, Outcome::Updated { .. })),
        ),
    ]))
}

pub(crate) fn rollback(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let prof = circle(w)?;
    let chosen = prof.app_choices().map_err(|e| fail::of(&e))?.remove(&app);
    let inst = installed(prof, &app)?.ok_or(Failure::new("app.unknown"))?;
    let back = inst.previous().map_err(|e| refusal(&e))?;
    if back.is_some_and(|b| stopped(chosen.as_ref(), b.opened.manifest.version)) {
        return Err(Failure::new("app.stopped"));
    }
    let s = inst.rollback().map_err(|e| refusal(&e))?;
    Ok(Json::obj([("version", uint(s.version))]))
}

pub(crate) fn remove(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    confirmed(p)?;
    held(&w.shared.apps).remove(&app);
    let prof = circle(w)?;
    let inst = installed(prof, &app)?.ok_or(Failure::new("app.unknown"))?;
    inst.remove().map_err(|e| refusal(&e))?;
    Ok(nothing())
}

pub(crate) fn add_file(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let path = std::path::PathBuf::from(text(p, "path"));
    if !path.is_absolute() {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("path"),
        ));
    }
    let meta = std::fs::metadata(&path).map_err(|e| fail::file(&e))?;
    if !meta.is_file() {
        return Err(Failure::new("file.not_found"));
    }
    if meta.len() > MAX_APP_FILE {
        return Err(Failure::new("file.too_large"));
    }
    cx.progress("check");
    let bytes = std::fs::read(&path).map_err(|e| fail::file(&e))?;
    let carried = Carried::decode(&bytes).map_err(|_| Failure::new("app.damaged"))?;
    let opened = carried
        .release
        .open()
        .map_err(|_| Failure::new("app.damaged"))?
        .ok_or(Failure::new("app.damaged"))?;
    carried
        .check_files(&opened)
        .map_err(|_| Failure::new("app.damaged"))?;
    let prof = circle(w)?;
    // An entry the circle would not count must not look shared.
    if !prof.may_write(kibiina_node::app::KIND_RELEASE) {
        return Err(Failure::new("role.not_allowed"));
    }
    cx.progress("write");
    prof.app_put(&carried).map_err(|e| fail::of(&e))?;
    sync::changed(w, false, false);
    Ok(Json::obj([
        ("app", Json::str(opened.manifest.app.clone())),
        ("version", uint(opened.manifest.version)),
        (
            "publisher",
            Json::str(show_fingerprint(&opened.identity.fingerprint())),
        ),
        ("sealed", Json::Bool(opened.manifest.sealed())),
    ]))
}

/// What an admin says about an app for the whole circle.
fn choose(
    w: &mut Worker,
    app: &str,
    make: impl FnOnce(&Profile, Option<Chosen>) -> Result<Choice, Failure>,
) -> Result<Json, Failure> {
    let shared = Arc::clone(&w.shared);
    let prof = circle(w)?;
    if !prof.is_admin() {
        return Err(Failure::new("role.not_allowed"));
    }
    let chosen = prof.app_choices().map_err(|e| fail::of(&e))?.remove(app);
    let choice = make(prof, chosen)?;
    let made = match prof.app_choose(&choice) {
        // Another process wrote at the same moment: read it and try once more.
        Err(Error::Fork { .. }) => {
            prof.catch_up().map_err(|e| fail::of(&e))?;
            prof.app_choose(&choice)
        }
        r => r,
    };
    made.map_err(|e| fail::of(&e))?;
    if let Some(inst) = installed(prof, app)? {
        settle(prof, &inst, &shared.apps).map_err(|e| refusal(&e))?;
    }
    sync::changed(w, false, false);
    Ok(nothing())
}

/// The publisher the circle goes by: the one named, or else the one this admin
/// pinned.
fn publisher_of(prof: &Profile, app: &str, chosen: Option<&Chosen>) -> Result<[u8; 32], Failure> {
    let named = prof
        .app_named_publisher(app, chosen)
        .map_err(|e| fail::of(&e))?;
    installed(prof, app)?
        .and_then(|i| i.pin())
        .or(named)
        .ok_or(Failure::new("app.needs_publisher"))
}

pub(crate) fn vouch(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let name = app.clone();
    choose(w, &app, move |prof, _| {
        // Only what this admin checked and runs: never what the circle offers.
        let publisher = installed(prof, &name)?
            .and_then(|i| i.pin())
            .ok_or(Failure::new("app.needs_publisher"))?;
        Ok(Choice {
            app: name,
            publisher: Some(publisher),
            stopped: BTreeSet::new(),
        })
    })
}

pub(crate) fn stop(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let version = super::number(p, "version").ok_or(Failure::new("app.unknown"))?;
    let name = app.clone();
    choose(w, &app, move |prof, chosen| {
        let publisher = publisher_of(prof, &name, chosen.as_ref())?;
        Ok(Choice {
            app: name,
            publisher: Some(publisher),
            stopped: [version].into(),
        })
    })
}

pub(crate) fn withdraw(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    confirmed(p)?;
    held(&w.shared.apps).remove(&app);
    let name = app.clone();
    choose(w, &app, move |_, _| {
        Ok(Choice {
            app: name,
            publisher: None,
            stopped: BTreeSet::new(),
        })
    })
}

/// After records arrive: go back from any version an admin has stopped, and
/// close any app that was withdrawn.
pub(crate) fn settle_all(prof: &Profile, apps: &Mutex<BTreeMap<String, Open>>) {
    let names = folders(prof);
    if names.is_empty() {
        return;
    }
    let choices = prof.app_choices().unwrap_or_default();
    for app in names {
        if withdrawn(choices.get(&app)) {
            apps.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&app);
        }
        if let Ok(Some(inst)) = installed(prof, &app) {
            if let Err(e) = settle(prof, &inst, apps) {
                eprintln!("kibiina-engine: an app: {e}");
            }
        }
    }
}

/// [`Profile::app_settle`], and when that changes what runs, a page left open
/// in a browser loses its key: a stopped version must not go on working.
fn settle(
    prof: &Profile,
    inst: &Installer,
    apps: &Mutex<BTreeMap<String, Open>>,
) -> Result<(), Refusal> {
    let running = || -> Result<Option<u64>, Refusal> {
        Ok(inst.current()?.map(|i| i.opened.manifest.version))
    };
    let before = running()?;
    prof.app_settle(inst)?;
    let after = running()?;
    let chosen = prof
        .app_choices()
        .ok()
        .and_then(|mut c| c.remove(inst.app()));
    let mut apps = apps.lock().unwrap_or_else(PoisonError::into_inner);
    if after.is_some_and(|v| stopped(chosen.as_ref(), v)) {
        apps.remove(inst.app());
    } else if before != after
        && let Some(open) = apps.get(inst.app())
    {
        open.sandbox.shut();
    }
    Ok(())
}

pub(crate) fn open(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    let shared = Arc::clone(&w.shared);
    let front = held(&shared.front)
        .clone()
        .ok_or(Failure::new("internal"))?;
    let prof = circle(w)?;
    let chosen = prof.app_choices().map_err(|e| fail::of(&e))?.remove(&app);
    if withdrawn(chosen.as_ref()) {
        held(&shared.apps).remove(&app);
        return Err(Failure::new("app.withdrawn"));
    }
    let inst = installed(prof, &app)?.ok_or(Failure::new("app.unknown"))?;
    settle(prof, &inst, &shared.apps).map_err(|e| refusal(&e))?;
    let version = inst
        .current()
        .map_err(|e| refusal(&e))?
        .ok_or(Failure::new("app.unknown"))?
        .opened
        .manifest
        .version;
    if stopped(chosen.as_ref(), version) {
        held(&shared.apps).remove(&app);
        return Err(Failure::new("app.stopped"));
    }
    let root = prof.apps_dir();
    let mut apps = held(&shared.apps);
    let running = match apps.get(&app) {
        Some(running) => running,
        None => {
            let sandbox = Sandbox::new(Box::new(Door {
                app: app.clone(),
                front,
                budget: Mutex::new(Budget::new()),
            }));
            let server = serve(&root, &app, &sandbox)?;
            apps.entry(app.clone()).or_insert(Open { server, sandbox })
        }
    };
    let url = format!(
        "http://127.0.0.1:{}/#kibiina={}",
        running.server.addr().port(),
        running.sandbox.ticket()
    );
    Ok(Json::obj([
        ("url", Json::str(url)),
        ("version", uint(version)),
    ]))
}

/// Serve on the app's own port. If another program took it, move to a new one:
/// the app's records are in the circle, so only what the page kept in the
/// browser is lost.
fn serve(root: &std::path::Path, app: &str, sandbox: &Arc<Sandbox>) -> Result<Server, Failure> {
    let first = choose_port(root, app, None).map_err(|e| refusal(&e))?;
    let server = Server::start_sandboxed(root.to_path_buf(), app, first, Arc::clone(sandbox))
        .or_else(|_| Server::start_sandboxed(root.to_path_buf(), app, 0, Arc::clone(sandbox)))
        .map_err(|e| {
            eprintln!("kibiina-engine: could not serve an app: {e}");
            Failure::new("internal")
        })?;
    remember_port(root, app, server.addr().port()).map_err(|e| refusal(&e))?;
    Ok(server)
}

pub(crate) fn close(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let app = app_name(p)?;
    held(&w.shared.apps).remove(&app);
    Ok(nothing())
}

// ---- what a page may ask ----

/// How much an app may still write.
struct Budget {
    records: f64,
    bytes: f64,
    at: Instant,
}

impl Budget {
    fn new() -> Self {
        Self {
            records: BURST,
            bytes: BYTE_BURST,
            at: Instant::now(),
        }
    }

    fn spend(&mut self, bytes: usize) -> bool {
        let passed = self.at.elapsed().as_secs_f64();
        self.at = Instant::now();
        self.records = (self.records + passed).min(BURST);
        self.bytes = (self.bytes + passed * BYTES_A_SECOND).min(BYTE_BURST);
        if self.records < 1.0 || self.bytes < bytes as f64 {
            return false;
        }
        self.records -= 1.0;
        self.bytes -= bytes as f64;
        true
    }
}

/// The server's end of one app's calls: each goes to the front worker.
struct Door {
    app: String,
    front: Sender<Message>,
    budget: Mutex<Budget>,
}

fn coded(status: u16, code: &str) -> (u16, String) {
    (status, Json::obj([("code", Json::str(code))]).to_string())
}

impl Bridge for Door {
    fn call(&self, call: &str, body: &[u8]) -> (u16, String) {
        let body = match std::str::from_utf8(body) {
            Ok(t) if t.trim().is_empty() => Json::Obj(Vec::new()),
            Ok(t) => match Json::parse(t) {
                Ok(v @ Json::Obj(_)) => v,
                _ => return coded(400, "request.bad"),
            },
            Err(_) => return coded(400, "request.bad"),
        };
        if call == "add" {
            let bytes = ["text", "data"]
                .iter()
                .filter_map(|k| body.get(k).and_then(Json::as_str))
                .map(str::len)
                .sum::<usize>();
            if bytes > MAX_RECORD {
                return coded(413, "file.too_large");
            }
            let mut budget = self.budget.lock().unwrap_or_else(PoisonError::into_inner);
            if !budget.spend(bytes) {
                return coded(429, "app.too_many");
            }
        }
        let (reply, answer) = channel();
        let sent = self.front.send(Message::Bridge {
            app: self.app.clone(),
            call: call.to_string(),
            body,
            reply,
        });
        if sent.is_err() {
            return coded(503, "app.closed");
        }
        answer
            .recv_timeout(CALL_WAIT)
            .unwrap_or_else(|_| coded(503, "engine.busy"))
    }
}

/// A call from the page of `app`, run by the front worker.
pub(crate) fn bridge(w: &mut Worker, app: &str, call: &str, body: &Json) -> (u16, String) {
    let done = if w.shared.locked() {
        Err(Failure::new("engine.locked"))
    } else {
        match call {
            "me" => me(w, app),
            "list" => records(w, app, body),
            "add" => add(w, app, body),
            _ => Err(Failure::new("app.unknown")),
        }
    };
    match done {
        Ok(v) => (200, v.to_string()),
        Err(f) => coded(
            if f.code == "role.not_allowed" {
                403
            } else {
                400
            },
            f.code,
        ),
    }
}

fn me(w: &mut Worker, app: &str) -> Result<Json, Failure> {
    let prof = circle(w)?;
    let names = prof.names().map_err(|e| fail::of(&e))?;
    let c = prof.circle().ok_or(Failure::new("circle.none"))?;
    let role = c
        .state()
        .members
        .get(&prof.device_id())
        .map_or("reader", |m| m.current_role().as_str());
    Ok(Json::obj([
        ("app", Json::str(app)),
        (
            "device_name",
            Json::str(names.get(&prof.device_id()).cloned().unwrap_or_default()),
        ),
        ("role", Json::str(role)),
    ]))
}

/// The last part of a kind: short, plain, safe to show and to allow by name.
fn thing(p: &Json) -> Result<Option<&str>, Failure> {
    let Some(t) = text_opt(p, "kind") else {
        return Ok(None);
    };
    let plain = !t.is_empty()
        && t.len() <= MAX_THING
        && t.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if plain {
        Ok(Some(t))
    } else {
        Err(Failure::new("request.bad_params"))
    }
}

fn records(w: &mut Worker, app: &str, p: &Json) -> Result<Json, Failure> {
    let prefix = prefix(app);
    let before = text_opt(p, "before")
        .map(|s| {
            kibiina_core::hex::decode_array::<32>(s)
                .map(EntryId)
                .map_err(|_| Failure::new("request.bad_params"))
        })
        .transpose()?;
    let filter = NoteFilter {
        before,
        kind_prefix: Some(prefix.clone()),
        kind: thing(p)?.map(|t| format!("{prefix}{t}")),
        ..NoteFilter::default()
    };
    let limit = super::number(p, "limit")
        .map_or(PAGE, |n| usize::try_from(n).unwrap_or(PAGE).clamp(1, PAGE));
    let prof = circle(w)?;
    let me = prof.device_id();
    let names = prof.names().map_err(|e| fail::of(&e))?;
    let page = prof.notes(&filter, limit).map_err(|e| fail::of(&e))?;
    let next = page.more.then(|| page.notes.last()).flatten().map(|n| n.id);
    let list = page
        .notes
        .into_iter()
        .map(|n| {
            let whole = n.text.unwrap_or_default();
            let (words, data) = split_record(&whole);
            let mut r = vec![
                (
                    "id".to_string(),
                    Json::str(kibiina_core::hex::encode(&n.id.0)),
                ),
                (
                    "kind".into(),
                    Json::str(n.kind.strip_prefix(&prefix).unwrap_or_default()),
                ),
                ("text".into(), Json::str(words)),
                (
                    "author_name".into(),
                    Json::str(names.get(&n.author).cloned().unwrap_or_default()),
                ),
                ("ms".into(), uint(n.ms)),
                ("mine".into(), Json::Bool(n.author == me)),
            ];
            if let Some(d) = data {
                r.push(("data".into(), Json::str(d)));
            }
            Json::Obj(r)
        })
        .collect();
    let mut out = vec![
        ("records".to_string(), Json::Arr(list)),
        ("total".into(), size(page.total)),
    ];
    if let Some(id) = next {
        out.push(("next".into(), Json::str(kibiina_core::hex::encode(&id.0))));
    }
    Ok(Json::Obj(out))
}

fn add(w: &mut Worker, app: &str, p: &Json) -> Result<Json, Failure> {
    let bad = || Failure::new("request.bad_params");
    let thing = thing(p)?.ok_or_else(bad)?;
    let words = text(p, "text");
    let data = match p.get("data") {
        None | Some(Json::Null) => None,
        Some(v) => Some(v.as_str().ok_or_else(bad)?),
    };
    if words.trim().is_empty() || words.contains(DATA_MARK) {
        return Err(bad());
    }
    let kind = format!("{}{thing}", prefix(app));
    let payload = match data {
        Some(d) => format!("{words}{DATA_MARK}{d}"),
        None => words.to_string(),
    };
    let prof = circle(w)?;
    // A record the circle would not count must not look saved (G-504).
    if !prof.may_write(&kind) {
        return Err(Failure::new("role.not_allowed"));
    }
    let entry = match prof.add(&kind, &payload) {
        Err(Error::Fork { .. }) => {
            prof.catch_up().map_err(|e| fail::of(&e))?;
            prof.add(&kind, &payload)
        }
        r => r,
    }
    .map_err(|e| fail::of(&e))?;
    sync::changed(w, true, false);
    Ok(Json::obj([(
        "id",
        Json::str(kibiina_core::hex::encode(&entry.id.0)),
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_cannot_write_in_a_loop() {
        let mut b = Budget::new();
        let mut taken = 0;
        while b.spend(10) && taken < 1000 {
            taken += 1;
        }
        assert!((60..=62).contains(&taken), "{taken}");
        let mut b = Budget::new();
        let mut taken = 0;
        while b.spend(MAX_RECORD) && taken < 1000 {
            taken += 1;
        }
        assert_eq!(taken, 32, "half a megabyte at once");
    }
}
