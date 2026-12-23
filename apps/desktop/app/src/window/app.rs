//! The window apart from its pipes: what it knows, the screens it has open and
//! how the answers to their questions find their way back. Tests drive it with
//! no window at all.

use std::collections::{BTreeSet, VecDeque};

use eframe::egui::{self, Event, Id, Ui, ViewportCommand};
use kibiina_desktop_core::client::{Client, Incoming};
use kibiina_desktop_core::prefs::Step;
use kibiina_desktop_core::relay;
use kibiina_desktop_core::sentence::Status;
use kibiina_desktop_core::words::{self, Lang};
use kibiina_engine::json::Json;

use super::format;
use super::picker::Picker;
use super::screens;
use super::theme::{self, Palette};
use super::widgets;

/// Questions the window asks for itself, not for one screen.
const APP: u64 = 0;

/// Who asked and what for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tag {
    screen: u64,
    what: &'static str,
}

/// The engine said no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    pub code: String,
    pub params: Json,
}

pub type Answer = Result<Json, Failed>;

/// The five places of the side list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Records,
    Files,
    People,
    More,
}

pub trait Screen {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui);
    /// Shown for the first time, or come back to.
    fn enter(&mut self, _cx: &mut Cx) {}
    fn reply(&mut self, _cx: &mut Cx, _what: &'static str, _answer: Answer) {}
    fn event(&mut self, _cx: &mut Cx, _name: &str, _params: &Json) {}
    /// Closed for good: forget secrets and stop what waits.
    fn leave(&mut self, _cx: &mut Cx) {}
    /// Which place of the side list this belongs to. `None` hides the list,
    /// as on first run.
    fn tab(&self) -> Option<Tab> {
        None
    }
    /// Shows or takes a secret: no copying out, hidden from screen capture.
    fn secret(&self) -> bool {
        false
    }
    fn can_go_back(&self) -> bool {
        true
    }
}

enum Nav {
    Push(Box<dyn Screen>),
    Replace(Box<dyn Screen>),
    Back,
    Reset(Box<dyn Screen>),
}

/// What the tray told the window at the start.
#[derive(Default)]
pub struct Told {
    pub lang: Lang,
    pub picked_lang: bool,
    pub autostart: bool,
    pub may_autostart: bool,
    pub has_tray: bool,
    pub told_still_running: bool,
    pub key_lost: bool,
    /// The build from before the last update can be put back.
    pub can_go_back: bool,
    pub unsent_since_ms: Option<u64>,
    pub step: Option<Step>,
}

/// What every screen can see and do.
pub struct Cx {
    client: Client<Tag>,
    /// Lines for the tray, written out by whoever owns the pipe.
    pub out: Vec<String>,
    pub told: Told,
    /// The tray could not put the new build in place.
    pub install_failed: bool,
    /// `None` until the first answer.
    pub status: Option<Status>,
    /// Why the last status question failed.
    pub status_error: Option<Failed>,
    pub features: BTreeSet<String>,
    /// The words the eight are picked from, once asked for.
    pub word_list: Vec<String>,
    /// Attention codes raised since the window opened.
    pub raised: BTreeSet<String>,
    pub picker: Box<dyn Picker>,
    /// The note being written, kept while the window is open.
    pub draft: String,
    /// Said once on the screen that comes next.
    pub flash: Option<String>,
    /// Text fields whose memory must go.
    pub forget: Vec<Id>,
    nav: VecDeque<Nav>,
    current: u64,
}

impl Cx {
    pub fn say(&self, key: &str) -> String {
        words::say(self.told.lang, key, &[])
    }

    pub fn say_with(&self, key: &str, args: &[(&str, &str)]) -> String {
        words::say(self.told.lang, key, args)
    }

    /// The sentence for an error, with sizes written as sizes.
    pub fn failed(&self, failed: &Failed) -> String {
        let filled = match &failed.params {
            Json::Obj(pairs) => pairs
                .iter()
                .map(|(name, v)| {
                    let text = match v {
                        Json::Int(n) if name.ends_with("_bytes") => {
                            format::size(u64::try_from(*n).unwrap_or(0))
                        }
                        Json::Int(n) => n.to_string(),
                        Json::Str(s) => s.clone(),
                        _ => String::new(),
                    };
                    (name.as_str(), text)
                })
                .collect(),
            _ => Vec::new(),
        };
        let args: Vec<(&str, &str)> = filled.iter().map(|(n, v)| (*n, v.as_str())).collect();
        words::error(self.told.lang, &failed.code, &args)
    }

    /// Ask the engine for this screen. The id lets it be cancelled.
    pub fn ask(&mut self, what: &'static str, cmd: &str, params: Json) -> i64 {
        self.ask_as(self.current, what, cmd, params)
    }

    fn ask_as(&mut self, screen: u64, what: &'static str, cmd: &str, params: Json) -> i64 {
        let (id, line) = self.client.request(cmd, params, Tag { screen, what });
        self.out.push(line);
        id
    }

    /// Is this screen still waiting for that answer?
    pub fn waiting(&self, what: &'static str) -> bool {
        self.client.is_waiting_for(&Tag {
            screen: self.current,
            what,
        })
    }

    /// Stop a running command. Its own answer says it was cancelled.
    pub fn cancel(&mut self, id: i64) {
        self.ask_as(
            APP,
            "cancel",
            "engine.cancel",
            Json::obj([("target", Json::Int(id))]),
        );
    }

    fn ask_app(&mut self, what: &'static str, cmd: &str, params: Json) {
        if !self.client.is_waiting_for(&Tag { screen: APP, what }) {
            self.ask_as(APP, what, cmd, params);
        }
    }

    pub fn refresh_status(&mut self) {
        self.ask_app("status", "circle.status", Json::Obj(Vec::new()));
    }

    pub fn need_word_list(&mut self) {
        if self.word_list.is_empty() {
            self.ask_app("words", "words.list", Json::Obj(Vec::new()));
        }
    }

    /// A word to the tray itself.
    pub fn tell(&mut self, host: &str, mut fields: Vec<(&str, Json)>) {
        fields.insert(0, ("host", Json::str(host)));
        self.out.push(relay::object(fields).to_string());
    }

    /// Remember where first run is, so a closed window comes back to it.
    pub fn set_step(&mut self, step: Option<Step>) {
        self.told.step = step;
        let fields = step.map(|s| ("step", Json::str(s.code())));
        self.tell("set_step", fields.into_iter().collect());
    }

    pub fn push(&mut self, screen: impl Screen + 'static) {
        self.nav.push_back(Nav::Push(Box::new(screen)));
    }

    pub fn replace(&mut self, screen: impl Screen + 'static) {
        self.nav.push_back(Nav::Replace(Box::new(screen)));
    }

    pub fn back(&mut self) {
        self.nav.push_back(Nav::Back);
    }

    /// Start over from one screen, with nothing to go back to.
    pub fn reset(&mut self, screen: impl Screen + 'static) {
        self.nav.push_back(Nav::Reset(Box::new(screen)));
    }

    pub fn is_admin(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.role == "admin")
    }

    pub fn has(&self, feature: &str) -> bool {
        self.features.contains(feature)
    }
}

/// A question over whatever is showing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sheet {
    Quit,
    StillRunning,
    KeepRunning,
}

pub struct App {
    pub cx: Cx,
    stack: Vec<(u64, Box<dyn Screen>)>,
    next_screen: u64,
    sheet: Option<Sheet>,
    /// The tray has said its piece.
    heard_tray: bool,
    /// The first screen has been chosen.
    routed: bool,
    protected: bool,
    pub closing: bool,
}

impl App {
    pub fn new(id_base: i64, picker: Box<dyn Picker>) -> Self {
        let mut app = Self {
            cx: Cx {
                client: Client::new(id_base),
                out: Vec::new(),
                told: Told::default(),
                install_failed: false,
                status: None,
                status_error: None,
                features: BTreeSet::new(),
                word_list: Vec::new(),
                raised: BTreeSet::new(),
                picker,
                draft: String::new(),
                flash: None,
                forget: Vec::new(),
                nav: VecDeque::new(),
                current: APP,
            },
            stack: vec![(1, Box::new(screens::Starting))],
            next_screen: 1,
            sheet: None,
            heard_tray: false,
            routed: false,
            protected: false,
            closing: false,
        };
        app.cx.tell("ready", Vec::new());
        app.cx.ask_app(
            "hello",
            "engine.hello",
            Json::obj([
                ("protocol", Json::Int(1)),
                ("app_version", Json::str(env!("CARGO_PKG_VERSION"))),
            ]),
        );
        app.cx.refresh_status();
        app
    }

    /// Run `f` on one open screen, then act on where it asked to go.
    fn call(&mut self, index: usize, f: impl FnOnce(&mut dyn Screen, &mut Cx)) {
        if let Some((id, screen)) = self.stack.get_mut(index) {
            self.cx.current = *id;
            f(screen.as_mut(), &mut self.cx);
            self.cx.current = APP;
        }
    }

    fn open(&mut self, screen: Box<dyn Screen>) {
        self.next_screen += 1;
        self.stack.push((self.next_screen, screen));
        self.call(self.stack.len() - 1, |s, cx| s.enter(cx));
    }

    fn close_top(&mut self) {
        if let Some((id, mut screen)) = self.stack.pop() {
            self.cx.current = id;
            screen.leave(&mut self.cx);
            self.cx.current = APP;
        }
    }

    fn go(&mut self) {
        while let Some(nav) = self.cx.nav.pop_front() {
            match nav {
                Nav::Push(s) => self.open(s),
                Nav::Replace(s) => {
                    self.close_top();
                    self.open(s);
                }
                Nav::Back => {
                    if self.stack.len() > 1 {
                        self.close_top();
                        self.call(self.stack.len() - 1, |s, cx| s.enter(cx));
                    }
                }
                Nav::Reset(s) => {
                    while !self.stack.is_empty() {
                        self.close_top();
                    }
                    self.open(s);
                }
            }
        }
    }

    /// Choose the first screen, once both the tray and the engine have spoken.
    fn route(&mut self) {
        if self.routed || !self.heard_tray {
            return;
        }
        let cx = &mut self.cx;
        if cx.told.key_lost || cx.status_error.is_some() {
            cx.reset(screens::Home::default());
        } else {
            let Some(status) = &cx.status else { return };
            match (status.has_circle, cx.told.step) {
                (false, _) if !cx.told.picked_lang => cx.reset(screens::Language),
                (false, _) => cx.reset(screens::Welcome),
                // The window closed before the words were checked: they are
                // gone from memory, so a new set is made.
                (true, Some(Step::Words)) if status.role == "admin" => {
                    cx.reset(screens::WordsShow::again())
                }
                (true, Some(Step::NewWords)) if status.role == "admin" => {
                    cx.reset(screens::Home::default());
                    cx.push(screens::WordsShow::renewed_again())
                }
                (true, Some(Step::Place)) => cx.reset(screens::Place::default()),
                (true, Some(Step::Keep)) => cx.reset(screens::KeepRunning::default()),
                (true, _) => cx.reset(screens::Home::default()),
            }
        }
        self.routed = true;
        self.go();
    }

    /// One line from the tray.
    pub fn receive(&mut self, ctx: &egui::Context, line: &str) {
        match self.cx.client.take(line) {
            Some(Incoming::Host(v)) => self.tray_said(ctx, &v),
            Some(Incoming::Reply { tag, result, .. }) => {
                let answer = result.map_err(|(code, params)| Failed { code, params });
                if tag.screen == APP {
                    self.answered(tag.what, answer);
                } else if let Some(i) = self.stack.iter().position(|(id, _)| *id == tag.screen) {
                    self.call(i, |s, cx| s.reply(cx, tag.what, answer));
                }
            }
            Some(Incoming::Event { name, params, .. }) => {
                if matches!(
                    name.as_str(),
                    "status.changed"
                        | "sync.done"
                        | "records.changed"
                        | "files.changed"
                        | "data.used"
                ) {
                    self.cx.refresh_status();
                }
                if let Some(code) = params.get("code").and_then(Json::as_str) {
                    match name.as_str() {
                        "attention.raised" => {
                            self.cx.raised.insert(code.to_string());
                        }
                        "attention.cleared" => {
                            self.cx.raised.remove(code);
                        }
                        _ => {}
                    }
                }
                for i in 0..self.stack.len() {
                    self.call(i, |s, cx| s.event(cx, &name, &params));
                }
            }
            None => {}
        }
        self.go();
        self.route();
    }

    fn answered(&mut self, what: &'static str, answer: Answer) {
        match (what, answer) {
            ("status", Ok(v)) => {
                let status = Status::read(&v);
                // Left or deleted: back to the start.
                let gone = self.routed && !status.has_circle;
                let in_circle = self.stack.last().is_some_and(|(_, s)| s.tab().is_some());
                self.cx.status = Some(status);
                self.cx.status_error = None;
                if gone && in_circle {
                    self.cx.reset(screens::Welcome);
                }
            }
            ("status", Err(failed)) => self.cx.status_error = Some(failed),
            ("hello", Ok(v)) => {
                if let Some(Json::Arr(features)) = v.get("features") {
                    self.cx.features = features
                        .iter()
                        .filter_map(|f| f.as_str().map(str::to_string))
                        .collect();
                }
            }
            ("words", Ok(v)) => {
                if let Some(Json::Arr(list)) = v.get("words") {
                    self.cx.word_list = list
                        .iter()
                        .filter_map(|f| f.as_str().map(str::to_string))
                        .collect();
                }
            }
            _ => {}
        }
    }

    fn tray_said(&mut self, ctx: &egui::Context, v: &Json) {
        let text = |k: &str| v.get(k).and_then(Json::as_str);
        let flag = |k: &str| v.get(k).and_then(Json::as_bool).unwrap_or(false);
        match text("host") {
            Some("prefs") => {
                self.heard_tray = true;
                self.cx.told = Told {
                    lang: text("lang").and_then(Lang::from_code).unwrap_or_default(),
                    picked_lang: flag("picked_lang"),
                    autostart: flag("autostart"),
                    may_autostart: flag("may_autostart"),
                    has_tray: flag("has_tray"),
                    told_still_running: flag("told_still_running"),
                    key_lost: flag("key_lost"),
                    can_go_back: flag("can_go_back"),
                    unsent_since_ms: v
                        .get("unsent_since_ms")
                        .and_then(Json::as_int)
                        .and_then(|n| u64::try_from(n).ok()),
                    step: text("step").and_then(Step::from_code),
                };
            }
            Some("install_failed") => self.cx.install_failed = true,
            Some("show") => {
                if text("screen") == Some("quit") {
                    self.sheet = Some(Sheet::Quit);
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
            _ => {}
        }
    }

    /// The person pressed the window's close button. `true` lets it close.
    pub fn close_wanted(&mut self) -> bool {
        if self.closing {
            return true;
        }
        let ask = match self.sheet {
            Some(Sheet::Quit) => {
                self.cx.tell("cancel_quit", Vec::new());
                None
            }
            Some(_) => None,
            None if !self.cx.told.has_tray => Some(Sheet::KeepRunning),
            None if !self.cx.told.told_still_running => Some(Sheet::StillRunning),
            None => None,
        };
        match ask {
            Some(sheet) => {
                self.sheet = Some(sheet);
                false
            }
            None => {
                self.closing = true;
                true
            }
        }
    }

    fn close(&mut self, ctx: &egui::Context) {
        self.closing = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn sheet(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.sheet else { return };
        let (title, main, quiet) = match sheet {
            Sheet::Quit => (
                "screen.tray.quit_body",
                "screen.tray.quit",
                Some("screen.common.cancel"),
            ),
            Sheet::StillRunning => ("screen.tray.still_running", "screen.common.close", None),
            Sheet::KeepRunning => (
                "screen.tray.keep_running",
                "screen.common.continue",
                Some("screen.tray.quit"),
            ),
        };
        let (title, main, quiet) = (
            self.cx.say(title),
            self.cx.say(main),
            quiet.map(|q| self.cx.say(q)),
        );
        let Some(yes) = widgets::ask(ctx, &title, None, &main, quiet.as_deref()) else {
            return;
        };
        self.sheet = None;
        match (sheet, yes) {
            (Sheet::Quit, true) | (Sheet::KeepRunning, false) => self.cx.tell("quit", Vec::new()),
            (Sheet::Quit, false) => self.cx.tell("cancel_quit", Vec::new()),
            (Sheet::StillRunning, _) => {
                self.cx.told.told_still_running = true;
                self.cx.tell("told_still_running", Vec::new());
                self.close(ctx);
            }
            (Sheet::KeepRunning, true) => self.close(ctx),
        }
    }

    /// The whole of the window.
    pub fn draw(&mut self, ui: &mut Ui) {
        self.go();
        let Some((id, top)) = self.stack.last() else {
            return;
        };
        let (id, secret, tab, back) = (
            *id,
            top.secret(),
            top.tab(),
            top.can_go_back() && self.stack.len() > 1,
        );
        let ctx = ui.ctx().clone();
        if secret {
            // The app never puts a secret on the clipboard.
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Copy | Event::Cut)));
        }
        if secret != self.protected {
            self.protected = secret;
            ctx.send_viewport_cmd(ViewportCommand::ContentProtected(secret));
        }
        let p = Palette::now(ui);
        egui::Frame::new()
            .fill(p.bg)
            .inner_margin(16.0)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.horizontal_top(|ui| {
                    let in_circle = self.cx.status.as_ref().is_some_and(|s| s.has_circle);
                    if let Some(tab) = tab
                        && in_circle
                    {
                        self.side(ui, tab);
                        ui.separator();
                    }
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(id)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                widgets::column(ui, |ui| {
                                    if back
                                        && ui.button(self.cx.say("screen.common.back")).clicked()
                                    {
                                        self.cx.back();
                                    }
                                    let top = self.stack.len() - 1;
                                    self.call(top, |s, cx| s.ui(cx, ui));
                                });
                            });
                    });
                });
            });
        self.sheet(&ctx);
        self.go();
        for field in self.cx.forget.drain(..) {
            ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(field));
        }
    }

    /// The five places, down the left side.
    fn side(&mut self, ui: &mut Ui, current: Tab) {
        ui.vertical(|ui| {
            ui.set_width(96.0);
            for (tab, key) in [
                (Tab::Home, "screen.nav.home"),
                (Tab::Records, "screen.nav.records"),
                (Tab::Files, "screen.nav.files"),
                (Tab::People, "screen.nav.people"),
                (Tab::More, "screen.nav.more"),
            ] {
                let button = egui::Button::selectable(
                    tab == current,
                    egui::RichText::new(self.cx.say(key)).size(theme::SMALL),
                )
                .min_size(egui::vec2(96.0, theme::TOUCH));
                if ui.add(button).clicked() {
                    match tab {
                        Tab::Home => self.cx.reset(screens::Home::default()),
                        Tab::Records => self.cx.reset(screens::Records::default()),
                        Tab::Files => self.cx.reset(screens::Files::default()),
                        Tab::People => self.cx.reset(screens::People::default()),
                        Tab::More => self.cx.reset(screens::More),
                    }
                }
            }
        });
    }
}
