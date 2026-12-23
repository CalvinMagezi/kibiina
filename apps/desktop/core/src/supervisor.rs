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
    /// The app was started again.
    OpenRequested,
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
    pub home: PathBuf,
}

enum Asked {
    Status,
    Unlock,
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

    /// What to do once the engine is up.
    pub fn start(&mut self, now_ms: u64) -> Vec<Effect> {
        let mut out = Vec::new();
        self.ask(
            &mut out,
            "engine.hello",
            Json::obj([
                ("protocol", Json::Int(kibiina_engine::contract::PROTOCOL)),
                ("app_version", Json::str(env!("CARGO_PKG_VERSION"))),
            ]),
            Asked::Other,
        );
        match &self.setup.wrap {
            WrapKey::Use(key) => {
                let params = Json::obj([("wrap_key", Json::str(key.clone()))]);
                self.ask(&mut out, "engine.unlock", params, Asked::Unlock);
            }
            WrapKey::Lost(_) => self.broken = Some("engine.bad_key".into()),
            WrapKey::Unsealed(_) => {}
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
        }
    }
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
