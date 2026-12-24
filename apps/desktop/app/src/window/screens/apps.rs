//! Circle apps (`apps/design/screens/13-apps.md`, ADR-0058). On a computer an
//! app opens in the person's own web browser.

use eframe::egui::Ui;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Failed, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::{Job, flag, list, no_params, number, text};

/// One line of `apps.list`.
#[derive(Debug, Clone)]
struct Line {
    name: String,
    state: String,
    publisher: String,
    vouched: bool,
    can_go_back: bool,
    sealed: bool,
    version: Option<u64>,
    bytes: u64,
}

impl Line {
    fn read(v: &Json) -> Self {
        Self {
            name: text(v, "app"),
            state: text(v, "state"),
            publisher: text(v, "publisher"),
            vouched: flag(v, "vouched"),
            can_go_back: flag(v, "can_go_back"),
            sealed: flag(v, "sealed"),
            version: v.get("version").map(|_| number(v, "version")),
            bytes: number(v, "bytes"),
        }
    }

    /// What the person is told the app can do with their records (ADR-0068).
    fn box_words(&self) -> &'static str {
        if self.sealed {
            "screen.apps.box"
        } else {
            "screen.apps.box_page"
        }
    }

    fn runnable(&self) -> bool {
        self.state == "ready" || self.state == "update"
    }
}

fn lines(v: &Json) -> Vec<Line> {
    list(v, "apps").iter().map(Line::read).collect()
}

/// The apps that have a button on Home: added here and able to run.
pub(super) fn added(v: &Json) -> Vec<String> {
    lines(v)
        .into_iter()
        .filter(|a| a.version.is_some() && a.runnable())
        .map(|a| a.name)
        .collect()
}

#[derive(Default)]
pub struct Apps {
    lines: Option<Vec<Line>>,
    said: Option<String>,
    job: Job,
}

impl Screen for Apps {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("list", "apps.list", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "list" {
            match answer {
                Ok(v) => self.lines = Some(lines(&v)),
                Err(failed) => self.job.error = Some(failed),
            }
        } else if self.job.end(answer).is_some() {
            self.said = Some(cx.say("screen.apps.file_added"));
            cx.ask("list", "apps.list", no_params());
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        if matches!(name, "records.changed" | "sync.done") && !cx.waiting("list") {
            cx.ask("list", "apps.list", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.apps.title"));
        if let Some(said) = &self.said {
            widgets::line(ui, said);
        }
        self.job.show(cx, ui);
        if self.job.running() {
            return;
        }
        match &self.lines {
            None => widgets::note(ui, &cx.say("screen.common.checking")),
            Some(lines) if lines.is_empty() => widgets::line(ui, &cx.say("screen.apps.empty")),
            Some(lines) => {
                for app in lines {
                    let state = cx.say(&format!("screen.apps.state_{}", app.state));
                    if widgets::choice(ui, &app.name, &state, false) {
                        cx.push(OneApp::new(app.name.clone()));
                    }
                }
            }
        }
        if widgets::quiet_button(ui, &cx.say("screen.apps.add_file")) {
            let title = cx.say("screen.apps.add_file");
            if let Some(from) = cx.picker.open_file(&title) {
                self.said = None;
                let params = Json::obj([("path", Json::str(from.to_string_lossy()))]);
                self.job.start(cx, "add", "apps.add_file", params);
            }
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

/// What a person is asked before the app is told to do it.
#[derive(Debug, Clone, Copy)]
enum Sure {
    GoBack,
    Remove,
    Stop(u64),
    Withdraw,
}

impl Sure {
    /// The words: title, body and the button that does it.
    fn keys(self) -> [&'static str; 3] {
        match self {
            Self::GoBack => [
                "screen.apps.go_back_title",
                "screen.apps.go_back_body",
                "screen.apps.go_back",
            ],
            Self::Remove => [
                "screen.apps.remove_title",
                "screen.apps.remove_body",
                "screen.apps.remove",
            ],
            Self::Stop(_) => [
                "screen.apps.stop_title",
                "screen.apps.stop_body",
                "screen.apps.stop",
            ],
            Self::Withdraw => [
                "screen.apps.withdraw_title",
                "screen.apps.withdraw_body",
                "screen.apps.withdraw",
            ],
        }
    }
}

/// One app: add it, open it, update it, go back, and what an admin says.
pub struct OneApp {
    name: String,
    /// Opened from Home: start it at once, and go back there when it has.
    open_now: bool,
    from_home: bool,
    line: Option<Line>,
    listed: bool,
    admin: bool,
    said: Option<&'static str>,
    asking: Option<Sure>,
    job: Job,
}

impl OneApp {
    fn new(name: String) -> Self {
        Self {
            name,
            open_now: false,
            from_home: false,
            line: None,
            listed: false,
            admin: false,
            said: None,
            asking: None,
            job: Job::default(),
        }
    }

    pub(super) fn opening(name: String) -> Self {
        Self {
            open_now: true,
            from_home: true,
            ..Self::new(name)
        }
    }

    fn act(&mut self, cx: &mut Cx, what: &'static str, cmd: &str, more: Option<(&str, Json)>) {
        let mut params = vec![("app".to_string(), Json::str(&self.name))];
        params.extend(more.map(|(key, value)| (key.to_string(), value)));
        self.said = None;
        self.job.start(cx, what, cmd, Json::Obj(params));
    }

    fn open(&mut self, cx: &mut Cx) {
        self.act(cx, "open", "apps.open", None);
    }

    fn go_back_button(&mut self, cx: &mut Cx, ui: &mut Ui, app: &Line) {
        if app.can_go_back && widgets::quiet_button(ui, &cx.say("screen.apps.go_back")) {
            self.asking = Some(Sure::GoBack);
        }
    }

    fn remove_button(&mut self, cx: &mut Cx, ui: &mut Ui) {
        if widgets::quiet_button(ui, &cx.say("screen.apps.remove")) {
            self.asking = Some(Sure::Remove);
        }
    }

    fn body(&mut self, cx: &mut Cx, ui: &mut Ui, app: &Line) {
        let size = format::size(app.bytes);
        match app.state.as_str() {
            "new" if app.vouched => {
                widgets::line(ui, &cx.say("screen.apps.vouched"));
                widgets::line(ui, &cx.say(app.box_words()));
                if widgets::main_button(ui, &cx.say_with("screen.apps.add", &[("size", &size)])) {
                    self.act(cx, "install", "apps.install", None);
                }
            }
            "new" | "unknown_publisher" => {
                widgets::line(ui, &cx.say("screen.apps.compare"));
                widgets::card(ui, |ui| {
                    let groups: Vec<&str> = app.publisher.split(' ').collect();
                    for four in groups.chunks(4) {
                        ui.monospace(four.join("  "));
                    }
                });
                widgets::line(ui, &cx.say(app.box_words()));
                if widgets::main_button(ui, &cx.say("screen.apps.codes_match")) {
                    let pin = Json::str(&app.publisher);
                    self.act(cx, "install", "apps.install", Some(("pin", pin)));
                }
            }
            "ready" => {
                if widgets::main_button(ui, &cx.say("screen.apps.open")) {
                    self.open(cx);
                }
                self.go_back_button(cx, ui, app);
                self.remove_button(cx, ui);
            }
            "update" => {
                let update = cx.say_with("screen.apps.update", &[("size", &size)]);
                if widgets::main_button(ui, &update) {
                    self.act(cx, "update", "apps.update", None);
                }
                if widgets::quiet_button(ui, &cx.say("screen.apps.open")) {
                    self.open(cx);
                }
                self.go_back_button(cx, ui, app);
                self.remove_button(cx, ui);
            }
            state => {
                widgets::line(ui, &cx.say(&format!("screen.apps.{state}_body")));
                if state == "stopped" {
                    self.go_back_button(cx, ui, app);
                }
                if app.version.is_some() || state == "problem" {
                    self.remove_button(cx, ui);
                }
            }
        }
    }

    /// What only the person who looks after the circle may say.
    fn everyone(&mut self, cx: &mut Cx, ui: &mut Ui, app: &Line) {
        if app.state == "withdrawn" {
            return;
        }
        widgets::note(ui, &cx.say("screen.apps.everyone"));
        if app.runnable() && !app.vouched && widgets::quiet_button(ui, &cx.say("screen.apps.vouch"))
        {
            self.act(cx, "vouch", "apps.vouch", None);
        }
        if app.runnable()
            && let Some(version) = app.version
            && widgets::quiet_button(ui, &cx.say("screen.apps.stop"))
        {
            self.asking = Some(Sure::Stop(version));
        }
        if widgets::quiet_button(ui, &cx.say("screen.apps.withdraw")) {
            self.asking = Some(Sure::Withdraw);
        }
    }

    fn sheet(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let Some(sure) = self.asking else { return };
        let [title, body, yes] = sure.keys().map(|k| cx.say(k));
        let no = cx.say("screen.common.cancel");
        let ctx = ui.ctx().clone();
        let Some(answer) = widgets::ask(&ctx, &title, Some(&body), &yes, Some(&no)) else {
            return;
        };
        self.asking = None;
        if !answer {
            return;
        }
        let confirm = ("confirm", Json::Bool(true));
        match sure {
            Sure::GoBack => self.act(cx, "back", "apps.rollback", None),
            Sure::Remove => self.act(cx, "remove", "apps.remove", Some(confirm)),
            Sure::Stop(v) => {
                let version = Json::Int(i64::try_from(v).unwrap_or(i64::MAX));
                self.act(cx, "stop", "apps.stop", Some(("version", version)));
            }
            Sure::Withdraw => self.act(cx, "withdraw", "apps.withdraw", Some(confirm)),
        }
    }
}

impl Screen for OneApp {
    fn enter(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.open_now) {
            self.open(cx);
        }
        cx.ask("list", "apps.list", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "list" {
            self.listed = true;
            match answer {
                Ok(v) => {
                    self.admin = flag(&v, "admin");
                    self.line = lines(&v).into_iter().find(|a| a.name == self.name);
                }
                Err(failed) => self.job.error = Some(failed),
            }
            return;
        }
        let result = self.job.end(answer);
        if what == "open" {
            // The server stays up: the browser tab is still using it.
            let from_home = std::mem::take(&mut self.from_home);
            if let Some(v) = result {
                if !cx.picker.browse(&text(&v, "url")) {
                    self.job.error = Some(Failed {
                        code: "file.not_allowed".into(),
                        params: no_params(),
                    });
                } else if from_home {
                    cx.back();
                    return;
                }
            }
        } else if result.is_some() {
            self.said = match what {
                "update" => Some("screen.apps.updated"),
                "vouch" => Some("screen.apps.vouched_done"),
                _ => None,
            };
        }
        cx.ask("list", "apps.list", no_params());
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        if matches!(name, "records.changed" | "sync.done") && !cx.waiting("list") {
            cx.ask("list", "apps.list", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &self.name);
        if let Some(said) = self.said {
            widgets::line(ui, &cx.say(said));
        }
        self.job.show(cx, ui);
        if self.job.running() {
            widgets::note(ui, &cx.say("screen.apps.getting"));
            return;
        }
        let Some(app) = self.line.clone() else {
            if self.listed && self.job.error.is_none() {
                let gone = Failed {
                    code: "app.unknown".into(),
                    params: no_params(),
                };
                widgets::line(ui, &cx.failed(&gone));
            }
            return;
        };
        self.body(cx, ui, &app);
        if self.admin {
            self.everyone(cx, ui, &app);
        }
        self.sheet(cx, ui);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

#[cfg(test)]
mod tests {
    use kibiina_desktop_core::words;
    use kibiina_engine::contract::APP_STATES;

    #[test]
    fn every_state_has_words() {
        for state in APP_STATES {
            assert!(words::has(&format!("screen.apps.state_{state}")), "{state}");
        }
        for state in ["stopped", "withdrawn", "problem"] {
            assert!(words::has(&format!("screen.apps.{state}_body")), "{state}");
        }
    }
}
