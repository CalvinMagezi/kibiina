//! What the tray process decides. It takes what happened and says what to do,
//! with no window, engine or clock of its own, so all of it can be tested.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use kibiina_engine::json::Json;

use crate::keys::WrapKey;
use crate::prefs::{Prefs, Step};
use crate::relay::{self, FromWindow, TRAY_IDS, To, WINDOW_SPAN};
use crate::sentence::{self, Mark, Status};
use crate::words::{self, Lang};

const HOUR_MS: u64 = 3_600_000;
/// How often a stopped engine is started again before the app gives up.
const RESTARTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// Fetch and install the newer build.
    Update,
    Open,
    SendNow,
    PauseResume,
    Quit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A line from the engine, or `None` when it has ended.
    Engine(Option<String>),
    /// A line from window number `generation`, or `None` when it has ended.
    Window {
        generation: i64,
        line: Option<String>,
    },
    /// The window could not be started.
    WindowFailed,
    Menu(Menu),
    /// An install did not happen and the app carries on. `bad` when the build
    /// itself failed, so it is not offered again.
    InstallFailed {
        version: u64,
        bad: bool,
    },
    /// The app was started again.
    OpenRequested,
    /// An install is taking this app's place: end now.
    Replaced,
    /// About once a minute. `woke` when the computer has been asleep.
    Tick {
        woke: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    ToEngine(String),
    ToWindow(String),
    /// Start a window process that numbers its requests from `id_base`.
    OpenWindow {
        generation: i64,
        id_base: i64,
    },
    /// Ask the window to close, by ending its input.
    CloseWindow,
    Tray(TrayView),
    /// Put the checked files in place (`crate::update::apply`).
    Install {
        folder: PathBuf,
        file: String,
        version: u64,
    },
    /// The engine answered: a build on trial works.
    Healthy,
    /// The engine heard that a version did not work.
    Reported,
    /// Put the build from before back (`crate::update::leave`).
    GoBack,
    SetAutostart(bool),
    SavePrefs(Prefs),
    RestartEngine,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIcon {
    Fine,
    Attention,
    Paused,
}

/// What the icon and its menu show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    pub icon: TrayIcon,
    pub status: String,
    pub send: String,
    pub open: String,
    pub pause: String,
    pub quit: String,
    pub can_send: bool,
    /// The update line of the menu, when there is one, and whether it can be
    /// chosen.
    pub update: Option<(String, bool)>,
}

/// A newer build, as `update.status` last said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Newer {
    version: u64,
    bytes: u64,
    /// Checked and kept on this computer already.
    here: bool,
}

/// What the tray knows when it starts.
pub struct Setup {
    pub prefs: Prefs,
    pub wrap: WrapKey,
    /// From the system's language, until the person picks one.
    pub system_lang: Lang,
    pub autostart_on: bool,
    /// The program may be started at sign in from where it is.
    pub may_autostart: bool,
    pub has_tray: bool,
    /// The build from before is kept and can be put back.
    pub can_go_back: bool,
    pub home: PathBuf,
}

enum Asked {
    Status,
    Unlock,
    UpdateStatus,
    Download,
    Prepare,
    Report,
    Other,
}

#[derive(Debug)]
struct Window {
    generation: i64,
    /// Something to show as soon as it is up.
    screen: Option<&'static str>,
    ready: bool,
}

pub struct Supervisor {
    setup: Setup,
    /// The kind of build this is and its number. `None` for a build that does
    /// not update itself.
    build: Option<(&'static str, u64)>,
    newer: Option<Newer>,
    installing: bool,
    /// The last try did not put the new build in place, and it may work later.
    stuck: bool,
    /// A version no longer wanted, not yet told to the engine, and whether the
    /// person chose that.
    report: Option<(u64, bool)>,
    proved: bool,
    status: Status,
    /// The engine has answered once. Until then nothing is claimed.
    heard: bool,
    raised: BTreeSet<String>,
    /// The engine cannot use the home: another program has it, or its key is
    /// lost.
    broken: Option<String>,
    window: Option<Window>,
    generation: i64,
    next_id: i64,
    asked: BTreeMap<i64, Asked>,
    status_again: bool,
    last_status_ms: u64,
    quit_asked: bool,
    quitting: bool,
    restarts: u32,
}

impl Supervisor {
    pub fn new(setup: Setup) -> Self {
        Self {
            setup,
            build: None,
            newer: None,
            installing: false,
            stuck: false,
            report: None,
            proved: false,
            status: Status::default(),
            heard: false,
            raised: BTreeSet::new(),
            broken: None,
            window: None,
            generation: 0,
            next_id: TRAY_IDS,
            asked: BTreeMap::new(),
            status_again: false,
            last_status_ms: 0,
            quit_asked: false,
            quitting: false,
            restarts: 0,
        }
    }

    pub fn lang(&self) -> Lang {
        self.setup.prefs.lang.unwrap_or(self.setup.system_lang)
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Say what build this is, so that it can update itself. Before `start`.
    #[must_use]
    pub fn built_as(mut self, kind: &'static str, build: u64) -> Self {
        self.build = Some((kind, build));
        self
    }

    /// A newer version was tried and undone: tell the engine once it is up.
    pub fn report_failed(&mut self, version: u64) {
        self.report = Some((version, false));
    }

    /// The person went back from a version: tell the engine once it is up.
    pub fn report_left(&mut self, version: u64) {
        self.report = Some((version, true));
    }

    /// What to do once the engine is up.
    pub fn start(&mut self, now_ms: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        let mut hello = vec![
            ("protocol", Json::Int(kibiina_engine::contract::PROTOCOL)),
            ("app_version", Json::str(env!("CARGO_PKG_VERSION"))),
        ];
        if let Some((kind, build)) = self.build {
            hello.push(("app_kind", Json::str(kind)));
            hello.push(("app_build", number(build)));
        }
        let hello = Json::Obj(hello.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        self.ask(&mut out, "engine.hello", hello, Asked::Other);
        match &self.setup.wrap {
            WrapKey::Use(key) => {
                let params = Json::obj([("wrap_key", Json::str(key.clone()))]);
                self.ask(&mut out, "engine.unlock", params, Asked::Unlock);
            }
            WrapKey::Lost(_) => self.broken = Some("engine.bad_key".into()),
            WrapKey::Unsealed(_) => {}
        }
        if let Some((version, chosen)) = self.report {
            let params = Json::obj([("version", number(version)), ("chosen", Json::Bool(chosen))]);
            self.ask(&mut out, "update.failed", params, Asked::Report);
        }
        self.host_state(&mut out, "other");
        self.ask_status(&mut out, now_ms);
        out.push(Effect::Tray(self.view(now_ms)));
        out
    }

    pub fn handle(&mut self, event: Event, now_ms: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        match event {
            Event::Engine(Some(line)) => self.engine_said(&mut out, &line, now_ms),
            Event::Engine(None) => self.engine_ended(&mut out, now_ms),
            Event::Window { generation, line } => {
                if self
                    .window
                    .as_ref()
                    .is_some_and(|w| w.generation == generation)
                {
                    match line {
                        Some(line) => self.window_said(&mut out, &line, now_ms),
                        None => self.window_gone(&mut out),
                    }
                }
            }
            Event::WindowFailed => self.window_gone(&mut out),
            Event::Menu(Menu::Open) | Event::OpenRequested => self.open(&mut out, None),
            Event::Menu(Menu::SendNow) => {
                self.ask(&mut out, "sync.now", Json::Obj(Vec::new()), Asked::Other);
            }
            Event::Menu(Menu::PauseResume) => {
                let cmd = if self.status.paused {
                    "sync.resume"
                } else {
                    "sync.pause"
                };
                self.ask(&mut out, cmd, Json::Obj(Vec::new()), Asked::Other);
            }
            Event::Menu(Menu::Quit) => self.quit_wanted(&mut out),
            Event::Replaced => self.quit(&mut out),
            Event::Menu(Menu::Update) => self.update_wanted(&mut out, now_ms),
            Event::InstallFailed { version, bad } => {
                self.installing = false;
                self.stuck = !bad;
                if bad {
                    let params = Json::obj([("version", number(version))]);
                    self.ask(&mut out, "update.failed", params, Asked::Other);
                }
                self.tell_window_not_installed(&mut out);
                self.ask_status(&mut out, now_ms);
                out.push(Effect::Tray(self.view(now_ms)));
            }
            Event::Tick { woke } => {
                if woke {
                    // A change of network makes the engine try at once.
                    self.host_state(&mut out, "none");
                    self.host_state(&mut out, "other");
                }
                if woke || now_ms.saturating_sub(self.last_status_ms) >= HOUR_MS {
                    self.ask_status(&mut out, now_ms);
                }
            }
        }
        out
    }

    /// The person chose the update line: fetch what is missing, then install.
    /// Choosing it, with the size on it, is the agreement to the download.
    fn update_wanted(&mut self, out: &mut Vec<Effect>, now_ms: u64) {
        let Some(newer) = self.newer else { return };
        if self.installing {
            return;
        }
        self.installing = true;
        self.stuck = false;
        if newer.here {
            self.ask(out, "update.prepare", Json::Obj(Vec::new()), Asked::Prepare);
        } else {
            let params = Json::obj([("agreed_bytes", number(newer.bytes))]);
            self.ask(out, "update.download", params, Asked::Download);
        }
        out.push(Effect::Tray(self.view(now_ms)));
    }

    /// The window's "Update now": the build is checked and kept already.
    fn install_ready(&mut self, out: &mut Vec<Effect>, now_ms: u64) {
        if self.installing || self.build.is_none() {
            return;
        }
        self.installing = true;
        self.stuck = false;
        self.ask(out, "update.prepare", Json::Obj(Vec::new()), Asked::Prepare);
        out.push(Effect::Tray(self.view(now_ms)));
    }

    fn tell_window_not_installed(&self, out: &mut Vec<Effect>) {
        if self.window.as_ref().is_some_and(|w| w.ready) {
            let line = Json::obj([("host", Json::str("install_failed"))]);
            out.push(Effect::ToWindow(line.to_string()));
        }
    }

    fn got_update(&mut self, result: Option<&Json>) {
        let Some(r) = result else { return };
        let num = |k: &str| {
            r.get(k)
                .and_then(Json::as_int)
                .and_then(|n| u64::try_from(n).ok())
        };
        let state = r.get("state").and_then(Json::as_str).unwrap_or_default();
        self.newer = match (state, num("version")) {
            ("found" | "ready", Some(version)) => Some(Newer {
                version,
                bytes: num("bytes").unwrap_or(0),
                here: state == "ready",
            }),
            _ => None,
        };
    }

    fn ask_update(&mut self, out: &mut Vec<Effect>) {
        let asking = self
            .asked
            .values()
            .any(|a| matches!(a, Asked::UpdateStatus));
        if self.build.is_some() && !asking {
            self.ask(
                out,
                "update.status",
                Json::Obj(Vec::new()),
                Asked::UpdateStatus,
            );
        }
    }

    fn quit_wanted(&mut self, out: &mut Vec<Effect>) {
        // Quit asks once. A second Quit, or one when no window will come,
        // goes at once: a person can always get out.
        if self.quit_asked || !self.status.has_circle {
            self.quit(out);
        } else {
            self.quit_asked = true;
            self.open(out, Some("quit"));
        }
    }

    fn quit(&mut self, out: &mut Vec<Effect>) {
        self.quitting = true;
        if self.window.take().is_some() {
            out.push(Effect::CloseWindow);
        }
        out.push(Effect::Quit);
    }

    fn open(&mut self, out: &mut Vec<Effect>, screen: Option<&'static str>) {
        match &mut self.window {
            Some(w) if w.ready => out.push(Effect::ToWindow(show(screen))),
            Some(w) => w.screen = screen.or(w.screen),
            None => {
                self.generation += 1;
                self.window = Some(Window {
                    generation: self.generation,
                    screen,
                    ready: false,
                });
                out.push(Effect::OpenWindow {
                    generation: self.generation,
                    id_base: self.generation * WINDOW_SPAN,
                });
                self.host_state(out, "other");
            }
        }
    }

    fn window_gone(&mut self, out: &mut Vec<Effect>) {
        if self.window.take().is_some() {
            self.quit_asked = false;
            self.host_state(out, "other");
        }
    }

    /// What the window needs to know that the engine does not.
    fn hello_window(&self) -> String {
        let p = &self.setup.prefs;
        let lost = matches!(self.setup.wrap, WrapKey::Lost(_));
        let mut fields = vec![
            ("host", Json::str("prefs")),
            ("lang", Json::str(self.lang().code())),
            ("picked_lang", Json::Bool(p.lang.is_some())),
            ("autostart", Json::Bool(self.setup.autostart_on)),
            ("may_autostart", Json::Bool(self.setup.may_autostart)),
            ("has_tray", Json::Bool(self.setup.has_tray)),
            ("told_still_running", Json::Bool(p.told_still_running)),
            ("home", Json::str(self.setup.home.to_string_lossy())),
            ("key_lost", Json::Bool(lost)),
            ("can_go_back", Json::Bool(self.setup.can_go_back)),
        ];
        if let Some(ms) = p.unsent_since_ms {
            fields.push((
                "unsent_since_ms",
                Json::Int(i64::try_from(ms).unwrap_or(i64::MAX)),
            ));
        }
        if let Some(step) = p.step {
            fields.push(("step", Json::str(step.code())));
        }
        relay::object(fields).to_string()
    }

    fn window_said(&mut self, out: &mut Vec<Effect>, line: &str, now_ms: u64) {
        match relay::from_window(line) {
            FromWindow::Engine => out.push(Effect::ToEngine(line.to_string())),
            FromWindow::Refused(reply) => out.push(Effect::ToWindow(reply)),
            FromWindow::Noise => {}
            FromWindow::Host(v) => {
                let text = |k: &str| v.get(k).and_then(Json::as_str);
                match text("host") {
                    Some("ready") => {
                        out.push(Effect::ToWindow(self.hello_window()));
                        if let Some(w) = &mut self.window {
                            w.ready = true;
                            if let Some(screen) = w.screen.take() {
                                out.push(Effect::ToWindow(show(Some(screen))));
                            }
                        }
                    }
                    Some("quit") => self.quit(out),
                    Some("update_now") => self.install_ready(out, now_ms),
                    Some("go_back") if self.setup.can_go_back && !self.installing => {
                        out.push(Effect::GoBack);
                    }
                    Some("cancel_quit") => self.quit_asked = false,
                    Some("set_lang") => {
                        if let Some(l) = text("lang").and_then(Lang::from_code) {
                            self.setup.prefs.lang = Some(l);
                            out.push(Effect::SavePrefs(self.setup.prefs.clone()));
                            out.push(Effect::Tray(self.view(now_ms)));
                        }
                    }
                    Some("set_autostart") => {
                        if let Some(on) = v.get("on").and_then(Json::as_bool) {
                            self.autostart(out, on);
                        }
                    }
                    Some("set_step") => {
                        // No step, or one this version does not know, is done.
                        self.setup.prefs.step = text("step").and_then(Step::from_code);
                        out.push(Effect::SavePrefs(self.setup.prefs.clone()));
                    }
                    Some("told_still_running") => {
                        self.setup.prefs.told_still_running = true;
                        out.push(Effect::SavePrefs(self.setup.prefs.clone()));
                    }
                    _ => {}
                }
            }
        }
    }

    fn autostart(&mut self, out: &mut Vec<Effect>, on: bool) {
        let on = on && self.setup.may_autostart;
        self.setup.autostart_on = on;
        self.setup.prefs.set_autostart = true;
        out.push(Effect::SetAutostart(on));
        out.push(Effect::SavePrefs(self.setup.prefs.clone()));
    }

    fn engine_said(&mut self, out: &mut Vec<Effect>, line: &str, now_ms: u64) {
        let Ok(v) = Json::parse(line) else { return };
        let to = relay::route(&v);
        if to != To::Tray && self.window.is_some() {
            out.push(Effect::ToWindow(line.to_string()));
        }
        if to == To::Window {
            return;
        }
        let code_of = |v: &Json| {
            v.get("error")
                .and_then(|e| e.get("code"))
                .and_then(Json::as_str)
                .map(str::to_string)
        };
        if let Some(id) = v.get("re").and_then(Json::as_int) {
            let ok = v.get("ok").and_then(Json::as_bool) == Some(true);
            match self.asked.remove(&id) {
                Some(Asked::Status) => {
                    if ok {
                        self.got_status(out, v.get("result"), now_ms);
                    } else {
                        self.broken = code_of(&v);
                    }
                    if std::mem::take(&mut self.status_again) {
                        self.ask_status(out, now_ms);
                    }
                    out.push(Effect::Tray(self.view(now_ms)));
                }
                Some(Asked::Unlock) if !ok => {
                    self.broken = code_of(&v);
                    out.push(Effect::Tray(self.view(now_ms)));
                }
                Some(Asked::UpdateStatus) => {
                    self.got_update(if ok { v.get("result") } else { None });
                    out.push(Effect::Tray(self.view(now_ms)));
                }
                Some(Asked::Download) if ok => {
                    self.ask(out, "update.prepare", Json::Obj(Vec::new()), Asked::Prepare);
                }
                Some(Asked::Prepare) if ok => {
                    let r = v.get("result");
                    let text = |k: &str| r.and_then(|r| r.get(k)).and_then(Json::as_str);
                    let version = r
                        .and_then(|r| r.get("version"))
                        .and_then(Json::as_int)
                        .and_then(|n| u64::try_from(n).ok());
                    match (text("folder"), text("file"), version) {
                        (Some(folder), Some(file), Some(version)) => out.push(Effect::Install {
                            folder: PathBuf::from(folder),
                            file: file.to_string(),
                            version,
                        }),
                        _ => self.installing = false,
                    }
                }
                Some(Asked::Download | Asked::Prepare) => {
                    self.installing = false;
                    self.tell_window_not_installed(out);
                    self.ask_update(out);
                    out.push(Effect::Tray(self.view(now_ms)));
                }
                Some(Asked::Report) if ok => {
                    self.report = None;
                    out.push(Effect::Reported);
                }
                _ => {}
            }
            return;
        }
        let params = v.get("params");
        let code = params
            .and_then(|p| p.get("code"))
            .and_then(Json::as_str)
            .map(str::to_string);
        match (v.get("event").and_then(Json::as_str), code) {
            (Some("attention.raised"), Some(code)) => {
                self.raised.insert(code);
                out.push(Effect::Tray(self.view(now_ms)));
            }
            (Some("attention.cleared"), Some(code)) => {
                self.raised.remove(&code);
                out.push(Effect::Tray(self.view(now_ms)));
            }
            (Some("status.changed" | "sync.done" | "records.changed"), _) => {
                self.ask_status(out, now_ms);
            }
            _ => {}
        }
    }

    fn got_status(&mut self, out: &mut Vec<Effect>, result: Option<&Json>, now_ms: u64) {
        let Some(result) = result else { return };
        self.status = Status::read(result);
        self.heard = true;
        self.broken = None;
        self.restarts = 0;
        if !self.proved {
            self.proved = true;
            out.push(Effect::Healthy);
        }
        if self.status.reasons.contains("update_ready") || self.newer.is_some() {
            self.ask_update(out);
        }
        let waiting = self.status.unsent > 0;
        let since = self.setup.prefs.unsent_since_ms;
        if waiting != since.is_some() {
            self.setup.prefs.unsent_since_ms = waiting.then_some(now_ms);
            out.push(Effect::SavePrefs(self.setup.prefs.clone()));
        }
        // Start at sign in is on unless the person turns it off, from the
        // moment there is something to keep up to date.
        if self.status.has_circle && !self.setup.prefs.set_autostart && self.setup.may_autostart {
            self.autostart(out, true);
        }
    }

    fn engine_ended(&mut self, out: &mut Vec<Effect>, now_ms: u64) {
        if self.quitting {
            return;
        }
        self.asked.clear();
        self.status_again = false;
        self.installing = false;
        if self.restarts >= RESTARTS {
            self.broken = Some("internal".into());
            out.push(Effect::Tray(self.view(now_ms)));
            return;
        }
        self.restarts += 1;
        // A window's requests died with the engine: start it afresh.
        if self.window.take().is_some() {
            out.push(Effect::CloseWindow);
        }
        out.push(Effect::RestartEngine);
        out.extend(self.start(now_ms));
    }

    fn ask(&mut self, out: &mut Vec<Effect>, cmd: &str, params: Json, asked: Asked) {
        self.next_id += 1;
        self.asked.insert(self.next_id, asked);
        out.push(Effect::ToEngine(relay::request(self.next_id, cmd, params)));
    }

    /// One status question at a time: many changes make one more, not many.
    fn ask_status(&mut self, out: &mut Vec<Effect>, now_ms: u64) {
        self.last_status_ms = now_ms;
        if self.asked.values().any(|a| matches!(a, Asked::Status)) {
            self.status_again = true;
        } else {
            self.ask(out, "circle.status", Json::Obj(Vec::new()), Asked::Status);
        }
    }

    /// The desktop knows little about network and battery, and says only what
    /// it knows.
    fn host_state(&mut self, out: &mut Vec<Effect>, network: &str) {
        let params = Json::obj([
            ("network", Json::str(network)),
            ("metered", Json::Bool(false)),
            ("on_battery", Json::Bool(false)),
            ("foreground", Json::Bool(self.window.is_some())),
        ]);
        self.ask(out, "host.state", params, Asked::Other);
    }

    pub fn view(&self, now_ms: u64) -> TrayView {
        let lang = self.lang();
        let say = |key: &str| words::say(lang, key, &[]);
        let (icon, status) = if let Some(code) = &self.broken {
            (TrayIcon::Attention, words::error(lang, code, &[]))
        } else if !self.heard {
            (TrayIcon::Fine, say("screen.common.starting"))
        } else if !self.status.has_circle {
            (TrayIcon::Fine, say("screen.welcome.line"))
        } else {
            let s = sentence::headline(
                &self.status,
                &self.raised,
                self.setup.prefs.unsent_since_ms,
                now_ms,
            );
            let icon = match s.mark {
                _ if self.status.paused => TrayIcon::Paused,
                Mark::Look | Mark::Act => TrayIcon::Attention,
                Mark::Fine | Mark::Waiting => TrayIcon::Fine,
            };
            (icon, say(s.key))
        };
        TrayView {
            icon,
            status,
            send: say("screen.tray.send_now"),
            open: say("screen.tray.open"),
            pause: say(if self.status.paused {
                "screen.tray.resume"
            } else {
                "screen.tray.pause"
            }),
            quit: say("screen.tray.quit"),
            can_send: self.status.has_circle && self.broken.is_none(),
            update: self.newer.map(|n| {
                if self.installing {
                    (say("screen.updates.installing"), false)
                } else if self.stuck {
                    // Choosing it tries again.
                    (say("screen.updates.install_failed"), true)
                } else {
                    let size = megabytes(n.bytes);
                    let line = words::say(lang, "screen.tray.update", &[("size", size.as_str())]);
                    (line, true)
                }
            }),
        }
    }
}

fn number(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// A size as a person reads it, one figure after the point.
fn megabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_add(99_999) / 100_000;
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

fn show(screen: Option<&str>) -> String {
    let mut fields = vec![("host", Json::str("show"))];
    if let Some(s) = screen {
        fields.push(("screen", Json::str(s)));
    }
    relay::object(fields).to_string()
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
