//! Settings and the rarer jobs (`apps/design/screens/10-more.md`). The app
//! lock is not built yet.

use eframe::egui::{self, Ui};
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::apps::Apps;
use super::carry::Carry;
use super::files::FreeSpace;
use super::first_run::languages;
use super::keeper::Keeper;
use super::words::{Secret, WordsMenu};
use super::{Job, People, Updates, Welcome, flag, list, no_params, number, text, write_private};

pub struct More;

impl Screen for More {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.more.title"));
        if widgets::quiet_button(ui, &cx.say("screen.more.apps")) {
            cx.push(Apps::default());
        }
        for (group, rows) in [
            (
                "screen.more.group_data",
                &["language", "data", "keeper", "carry", "export"][..],
            ),
            ("screen.more.group_safety", &["words"][..]),
            (
                "screen.more.group_device",
                &["updates", "leave", "delete"][..],
            ),
            ("screen.more.group_help", &["doctor", "about"][..]),
        ] {
            widgets::note(ui, &cx.say(group));
            for row in rows {
                if widgets::quiet_button(ui, &cx.say(&format!("screen.more.{row}"))) {
                    match *row {
                        "language" => cx.push(Language),
                        "data" => cx.push(Data::default()),
                        "keeper" => cx.push(Keeper::default()),
                        "carry" => cx.push(Carry::default()),
                        "export" => cx.push(Export::default()),
                        "words" => cx.push(WordsMenu::new()),
                        "updates" => cx.push(Updates::default()),
                        "leave" => cx.push(Leave::default()),
                        "delete" => cx.push(Delete::default()),
                        "doctor" => cx.push(Doctor::default()),
                        _ => cx.push(About),
                    }
                }
            }
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

/// Language, and whether the app starts with the computer.
struct Language;

impl Screen for Language {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.more.language"));
        languages(cx, ui);
        if cx.told.may_autostart {
            let mut on = cx.told.autostart;
            let label = cx.say("screen.keep_running.start_at_login");
            if ui.checkbox(&mut on, label).changed() {
                cx.told.autostart = on;
                cx.tell("set_autostart", vec![("on", Json::Bool(on))]);
            }
            widgets::note(ui, &cx.say("screen.keep_running.start_at_login_about"));
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

#[derive(Default, Clone, Copy)]
struct Settings {
    wifi_only: bool,
    daily_limit_bytes: u64,
    paused: bool,
}

#[derive(Default)]
struct Data {
    settings: Option<Settings>,
    job: Job,
}

/// The daily limits offered, 0 for none.
const LIMITS: [u64; 4] = [0, 10_000_000, 50_000_000, 200_000_000];

impl Screen for Data {
    fn enter(&mut self, cx: &mut Cx) {
        self.job.start(cx, "get", "settings.get", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        match what {
            "pause" => {
                self.job.start(cx, "get", "settings.get", no_params());
                cx.refresh_status();
            }
            _ => {
                self.settings = Some(Settings {
                    wifi_only: flag(&v, "wifi_only"),
                    daily_limit_bytes: number(&v, "daily_limit_bytes"),
                    paused: flag(&v, "paused"),
                });
            }
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.more.data"));
        widgets::error(ui, self.job.error.as_ref().map(|e| cx.failed(e)));
        let Some(s) = self.settings else {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        };
        if let Some(today) = cx.status.as_ref().map(|s| s.data_today_bytes) {
            let size = format::size(today);
            widgets::line(
                ui,
                &cx.say_with("screen.data.used_today", &[("size", &size)]),
            );
        }
        let mut wifi_only = s.wifi_only;
        if ui
            .checkbox(&mut wifi_only, cx.say("screen.data.wifi_only"))
            .changed()
        {
            let params = Json::obj([("wifi_only", Json::Bool(wifi_only))]);
            self.job.start(cx, "set", "settings.set", params);
        }
        for limit in LIMITS {
            let label = if limit == 0 {
                cx.say("screen.data.limit_none")
            } else {
                let size = format::size(limit);
                cx.say_with("screen.data.limit", &[("size", &size)])
            };
            if ui.radio(s.daily_limit_bytes == limit, label).clicked()
                && s.daily_limit_bytes != limit
            {
                let limit = Json::Int(i64::try_from(limit).unwrap_or(0));
                let params = Json::obj([("daily_limit_bytes", limit)]);
                self.job.start(cx, "set", "settings.set", params);
            }
        }
        let (key, cmd) = if s.paused {
            ("screen.data.resume", "sync.resume")
        } else {
            ("screen.data.pause", "sync.pause")
        };
        if widgets::quiet_button(ui, &cx.say(key)) {
            self.job.start(cx, "pause", cmd, no_params());
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

/// One line of the check.
struct Check {
    code: String,
    ok: bool,
    fix: Option<String>,
}

#[derive(Default)]
pub struct Doctor {
    checks: Vec<Check>,
    job: Job,
}

impl Doctor {
    fn run(&mut self, cx: &mut Cx, keeper: bool) {
        let params = Json::obj([("keeper", Json::Bool(keeper))]);
        self.job.start(cx, "run", "doctor.run", params);
    }
}

/// Where the app can put a problem right.
fn fix(cx: &mut Cx, code: &str) {
    match code {
        "link_keeper" | "check_wifi" => cx.push(Keeper::default()),
        "add_device" => cx.reset(People::default()),
        "test_words" => cx.push(WordsMenu::new()),
        "free_space" => cx.push(FreeSpace::default()),
        _ => {}
    }
}

/// Fixes that have a screen; the others are only said.
fn has_screen(code: &str) -> bool {
    matches!(
        code,
        "link_keeper" | "check_wifi" | "add_device" | "test_words" | "free_space"
    )
}

impl Screen for Doctor {
    fn enter(&mut self, cx: &mut Cx) {
        self.run(cx, false);
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.checks = list(&v, "checks")
                .iter()
                .map(|c| Check {
                    code: text(c, "code"),
                    ok: flag(c, "ok"),
                    fix: c.get("fix").and_then(Json::as_str).map(String::from),
                })
                .collect();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.more.doctor"));
        self.job.show(cx, ui);
        if self.job.running() {
            widgets::note(ui, &cx.say("screen.doctor.checking"));
            return;
        }
        if !self.checks.is_empty() {
            let fine = self.checks.iter().all(|c| c.ok);
            let key = if fine {
                "screen.doctor.fine"
            } else {
                "screen.doctor.problems"
            };
            widgets::line(ui, &cx.say(key));
        }
        let mut chosen = None;
        for c in &self.checks {
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::state_icon(
                        ui,
                        if c.ok {
                            kibiina_desktop_core::sentence::Mark::Fine
                        } else {
                            kibiina_desktop_core::sentence::Mark::Act
                        },
                    );
                    widgets::line(ui, &cx.say(&format!("check.{}", c.code)));
                });
                if let Some(code) = c.fix.as_ref().filter(|_| !c.ok) {
                    let label = cx.say(&format!("fix.{code}"));
                    if !has_screen(code) {
                        widgets::note(ui, &label);
                    } else if widgets::quiet_button(ui, &label) {
                        chosen = Some(code.clone());
                    }
                }
            });
        }
        if let Some(code) = chosen {
            fix(cx, &code);
        }
        if widgets::quiet_button(ui, &cx.say("screen.doctor.ask_keeper")) {
            self.run(cx, true);
        }
        if widgets::quiet_button(ui, &cx.say("screen.doctor.report")) {
            cx.push(Report::default());
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

/// The whole report, shown before anything leaves.
#[derive(Default)]
struct Report {
    text: Secret,
    job: Job,
}

impl Screen for Report {
    fn enter(&mut self, cx: &mut Cx) {
        self.job.start(cx, "report", "report.build", no_params());
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.text = Secret::new(text(&v, "text"));
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.report.title"));
        widgets::line(ui, &cx.say("screen.report.about"));
        self.job.show(cx, ui);
        if self.text.is_empty() {
            return;
        }
        widgets::card(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(self.text.as_str()).monospace()).wrap());
        });
        if widgets::main_button(ui, &cx.say("screen.report.share")) {
            let title = cx.say("screen.report.share");
            if let Some(path) = cx.picker.save_file(&title, "kibiina-report.txt")
                && write_private(&path, self.text.as_bytes()).is_err()
            {
                self.job.error = Some(super::super::app::Failed {
                    code: "file.not_allowed".into(),
                    params: no_params(),
                });
            }
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

#[derive(Default)]
struct Export {
    into: String,
    done: bool,
    job: Job,
}

impl Screen for Export {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.export.title"));
        widgets::line(ui, &cx.say("screen.export.warning"));
        self.job.show(cx, ui);
        if self.done {
            widgets::line(
                ui,
                &cx.say_with("screen.export.done", &[("name", &self.into)]),
            );
            return;
        }
        if widgets::quiet_button(ui, &cx.say("screen.export.choose")) {
            let title = cx.say("screen.export.choose");
            if let Some(folder) = cx.picker.folder(&title) {
                // A folder of its own, so nothing there is mixed in.
                let name = format!("kibiina-export-{}", chrono::Local::now().format("%Y-%m-%d"));
                self.into = folder.join(name).to_string_lossy().into_owned();
            }
        }
        if !self.into.is_empty() {
            widgets::note(ui, &self.into);
        }
        if !self.job.running()
            && widgets::main_button_if(ui, !self.into.is_empty(), &cx.say("screen.export.do"))
        {
            let params = Json::obj([("to", Json::str(&self.into))]);
            self.job.start(cx, "export", "transfer.readable", params);
        }
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if self.job.end(answer).is_some() {
            self.done = true;
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

#[derive(Default)]
pub struct Leave {
    preview: Option<(bool, u64)>,
    still_listed: bool,
    job: Job,
}

impl Screen for Leave {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("preview", "circle.delete_preview", no_params());
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let circle = cx
            .status
            .as_ref()
            .map(|s| s.circle_name.clone())
            .unwrap_or_default();
        widgets::title(
            ui,
            &cx.say_with("screen.leave.title", &[("circle", &circle)]),
        );
        if self.still_listed {
            widgets::line(ui, &cx.say("screen.leave.still_listed"));
            if widgets::main_button(ui, &cx.say("screen.common.close")) {
                cx.reset(Welcome);
            }
            return;
        }
        widgets::line(ui, &cx.say("screen.leave.body"));
        self.job.show(cx, ui);
        let Some((last_copy, unsent)) = self.preview else {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        };
        if unsent > 0 {
            let count = unsent.to_string();
            widgets::error(
                ui,
                Some(cx.say_with("screen.leave.unsent", &[("count", &count)])),
            );
        }
        if last_copy {
            widgets::error(ui, Some(cx.say("screen.leave.only_copy")));
            return;
        }
        if !self.job.running() && widgets::danger_button(ui, &cx.say("screen.leave.do")) {
            let params = Json::obj([("confirm", Json::Bool(true))]);
            self.job.start(cx, "leave", "circle.leave", params);
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "preview" {
            if let Some(v) = self.job.end(answer) {
                self.preview = Some((flag(&v, "last_copy"), number(&v, "unsent")));
            }
        } else if let Some(v) = self.job.end(answer) {
            cx.set_step(None);
            if flag(&v, "still_listed") {
                self.still_listed = true;
            } else {
                cx.reset(Welcome);
            }
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        // No side list while leaving or saying goodbye, so the news that
        // the circle is gone does not take the screen away first.
        (!self.still_listed && !self.job.running()).then_some(Tab::More)
    }
}

#[derive(Default)]
struct Delete {
    preview: Option<(bool, u64)>,
    typed: String,
    job: Job,
}

impl Screen for Delete {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("preview", "circle.delete_preview", no_params());
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.delete.title"));
        widgets::line(ui, &cx.say("screen.delete.body"));
        self.job.show(cx, ui);
        let Some((last_copy, unsent)) = self.preview else {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        };
        if last_copy {
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::state_icon(ui, kibiina_desktop_core::sentence::Mark::Act);
                    widgets::line(ui, &cx.say("screen.delete.last_copy"));
                });
            });
        }
        if unsent > 0 {
            let count = unsent.to_string();
            widgets::error(
                ui,
                Some(cx.say_with("screen.leave.unsent", &[("count", &count)])),
            );
        }
        let circle = cx
            .status
            .as_ref()
            .map(|s| s.circle_name.clone())
            .unwrap_or_default();
        let label = cx.say_with("screen.delete.type_name", &[("circle", &circle)]);
        widgets::field(ui, &label, &mut self.typed, 80);
        let named = !circle.is_empty() && self.typed.trim() == circle;
        if !self.job.running() && named && widgets::danger_button(ui, &cx.say("screen.delete.do")) {
            let params = Json::obj([("confirm", Json::Bool(true))]);
            self.job.start(cx, "delete", "circle.delete_local", params);
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "preview" {
            self.preview = Some((flag(&v, "last_copy"), number(&v, "unsent")));
        } else {
            cx.set_step(None);
            cx.draft.clear();
            cx.refresh_status();
            cx.reset(Welcome);
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

struct About;

impl Screen for About {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.about.title"));
        widgets::logo(ui);
        widgets::line(ui, &cx.say("screen.about.what"));
        let version = env!("CARGO_PKG_VERSION");
        widgets::note(
            ui,
            &cx.say_with("screen.about.version", &[("version", version)]),
        );
        widgets::note(ui, &cx.say("screen.about.licences"));
        widgets::note(ui, "MIT OR Apache-2.0");
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}
