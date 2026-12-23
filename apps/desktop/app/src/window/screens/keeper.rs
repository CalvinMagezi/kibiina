//! Making this device the keeper, or using one
//! (`apps/design/screens/08-keeper.md`).

use chrono::Local;
use eframe::egui::Ui;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::words::Secret;
use super::{Job, flag, list, no_params, number, text, texts, write_private};

#[derive(Default)]
struct State {
    on: bool,
    address: String,
    used: u64,
    limit: u64,
    seen: Vec<(String, u64, Option<u64>)>,
    warnings: Vec<String>,
}

#[derive(Default)]
pub struct Keeper {
    state: Option<State>,
    stopping: bool,
    link: Secret,
    linked: Option<bool>,
    job: Job,
    link_job: Job,
}

impl Keeper {
    fn start(&mut self, cx: &mut Cx) {
        // Asking again with the same choice gives the line again without a
        // restart.
        let limit = self.state.as_ref().map_or(0, |s| s.limit);
        let params = Json::obj([
            ("lan", Json::Bool(true)),
            ("limit_bytes", Json::Int(i64::try_from(limit).unwrap_or(0))),
        ]);
        self.job.start(cx, "start", "keeper.start", params);
    }

    fn on(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let Some(s) = &self.state else { return };
        widgets::line(ui, &cx.say("screen.keeper.on"));
        widgets::card(ui, |ui| {
            widgets::fact(ui, &cx.say("screen.keeper.address"), &s.address);
            let used = format::size(s.used);
            widgets::note(ui, &cx.say_with("screen.keeper.space", &[("size", &used)]));
            if s.limit > 0 {
                let limit = format::size(s.limit);
                widgets::note(ui, &cx.say_with("screen.keeper.limit", &[("size", &limit)]));
                if s.used >= s.limit / 10 * 9 {
                    widgets::error(ui, Some(cx.say("screen.keeper.nearly_full")));
                }
            }
        });
        for code in &s.warnings {
            widgets::error(ui, Some(cx.say(&format!("screen.keeper.warn_{code}"))));
        }
        if s.seen.is_empty() {
            widgets::note(ui, &cx.say("screen.keeper.nobody"));
        } else {
            widgets::line(ui, &cx.say("screen.keeper.seen"));
            for (name, _, last) in &s.seen {
                let when = last.and_then(|ms| format::when(ms, Local::now()));
                widgets::note(ui, &format!("{name} {}", when.unwrap_or_default()));
            }
        }
        widgets::note(ui, &cx.say("screen.keeper.far_away"));
        if !self.job.running() && widgets::main_button(ui, &cx.say("screen.keeper.show_code")) {
            self.start(cx);
        }
        if widgets::quiet_button(ui, &cx.say("screen.keeper.turn_off")) {
            self.stopping = true;
        }
        if self.stopping {
            match widgets::ask(
                ui.ctx(),
                &cx.say("screen.keeper.off_title"),
                Some(&cx.say("screen.keeper.off_body")),
                &cx.say("screen.common.cancel"),
                Some(&cx.say("screen.keeper.turn_off")),
            ) {
                Some(true) => self.stopping = false,
                Some(false) => {
                    self.stopping = false;
                    self.job.start(cx, "stop", "keeper.stop", no_params());
                }
                None => {}
            }
        }
    }

    /// Point this device at a keeper.
    fn link(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.link.title"));
        widgets::line(ui, &cx.say("screen.link.about"));
        widgets::field(ui, &cx.say("screen.link.paste"), &mut self.link, 2048);
        match self.linked {
            Some(true) => widgets::line(ui, &cx.say_with("screen.link.done", &[("name", "")])),
            Some(false) => widgets::line(ui, &cx.say("screen.link.saved_later")),
            None => {}
        }
        if self.link_job.running() {
            widgets::busy(ui, &cx.say("screen.link.checking"));
        }
        widgets::error(ui, self.link_job.error.as_ref().map(|e| cx.failed(e)));
        if !self.link_job.running()
            && widgets::main_button_if(
                ui,
                !self.link.trim().is_empty(),
                &cx.say("screen.common.continue"),
            )
        {
            self.linked = None;
            let params = Json::obj([("link", Json::str(self.link.trim()))]);
            self.link_job.start(cx, "link", "link.set", params);
        }
    }
}

impl Screen for Keeper {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("status", "keeper.status", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        match what {
            "status" => match answer {
                Ok(v) => {
                    self.state = Some(State {
                        on: flag(&v, "on"),
                        address: text(&v, "address"),
                        used: number(&v, "used_bytes"),
                        limit: number(&v, "limit_bytes"),
                        seen: list(&v, "devices")
                            .iter()
                            .map(|d| {
                                (
                                    text(d, "name"),
                                    number(d, "used_bytes"),
                                    d.get("last_seen_ms").map(|_| number(d, "last_seen_ms")),
                                )
                            })
                            .collect(),
                        warnings: list(&v, "warnings")
                            .iter()
                            .map(|w| text(w, "code"))
                            .collect(),
                    });
                }
                Err(e) => self.job.error = Some(e),
            },
            "start" => {
                if let Some(v) = self.job.end(answer) {
                    cx.push(Code {
                        link: Secret::new(text(&v, "link")),
                        rows: texts(&v, "qr_rows"),
                        address: text(&v, "address"),
                        error: None,
                    });
                    cx.refresh_status();
                }
            }
            "stop" => {
                if self.job.end(answer).is_some() {
                    cx.ask("status", "keeper.status", no_params());
                    cx.refresh_status();
                }
            }
            _ => {
                if let Some(v) = self.link_job.end(answer) {
                    self.linked = Some(flag(&v, "reachable"));
                    self.link = Secret::default();
                    cx.refresh_status();
                }
            }
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        self.link_job.event(name, params);
        if matches!(name, "status.changed" | "peer.seen") && !cx.waiting("status") {
            cx.ask("status", "keeper.status", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.keeper.title"));
        self.job.show(cx, ui);
        let Some(on) = self.state.as_ref().map(|s| s.on) else {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        };
        if on {
            self.on(cx, ui);
            return;
        }
        widgets::line(ui, &cx.say("screen.keeper.about"));
        if cx.is_admin() {
            if !self.job.running() && widgets::main_button(ui, &cx.say("screen.keeper.turn_on")) {
                self.start(cx);
            }
        } else {
            widgets::note(ui, &cx.say("screen.keeper.admins_only"));
        }
        widgets::note(ui, &cx.say("screen.keeper.far_away"));
        ui.separator();
        self.link(cx, ui);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

/// The line others use to reach this keeper.
struct Code {
    link: Secret,
    rows: Vec<String>,
    address: String,
    error: Option<String>,
}

impl Screen for Code {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.keeper.show_code"));
        widgets::line(ui, &cx.say("screen.keeper.code_about"));
        // No picture yet from the engine (G-507); the line goes by file.
        widgets::qr(ui, &self.rows);
        widgets::note(ui, &self.address);
        widgets::note(ui, &cx.say("screen.keeper.code_secret"));
        widgets::error(ui, self.error.clone());
        if widgets::main_button(ui, &cx.say("screen.carry.save")) {
            let title = cx.say("screen.keeper.show_code");
            if let Some(path) = cx.picker.save_file(&title, "keeper-address.txt")
                && write_private(&path, self.link.as_bytes()).is_err()
            {
                self.error = Some(cx.say("error.file.not_allowed"));
            }
        }
    }

    fn leave(&mut self, _: &mut Cx) {
        self.link = Secret::default();
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }

    fn secret(&self) -> bool {
        true
    }
}
