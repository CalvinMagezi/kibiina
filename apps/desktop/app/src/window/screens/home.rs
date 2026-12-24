//! Home: are my records safe? One sentence, one button, then the facts
//! (`apps/design/screens/04-home.md`).

use chrono::Local;
use eframe::egui::{self, Ui};
use kibiina_desktop_core::sentence::{self, Fix, Mark, Status};
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format::{self, now_ms};
use super::super::theme::{self, Palette};
use super::super::widgets;
use super::apps::{self, OneApp};
use super::files::FreeSpace;
use super::keeper::Keeper;
use super::more::Doctor;
use super::words::WordsMenu;
use super::{Job, People, Updates, no_params};

#[derive(Default)]
pub struct Home {
    send: Job,
    /// Circle apps added on this computer, one button each.
    apps: Vec<String>,
}

impl Screen for Home {
    fn enter(&mut self, cx: &mut Cx) {
        cx.refresh_status();
        cx.ask("apps", "apps.list", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "apps" {
            // With no list there are no buttons; the Apps screen says why.
            self.apps = answer.map(|v| apps::added(&v)).unwrap_or_default();
            return;
        }
        self.send.end(answer);
        cx.refresh_status();
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.send.event(name, params);
        if name == "records.changed" && !cx.waiting("apps") {
            cx.ask("apps", "apps.list", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let p = Palette::now(ui);
        if cx.told.key_lost {
            let failed = super::super::app::Failed {
                code: "engine.bad_key".into(),
                params: no_params(),
            };
            state(ui, Mark::Act, &cx.failed(&failed));
            return;
        }
        let Some(status) = cx.status.clone() else {
            ui.label(egui::RichText::new(cx.say("screen.common.checking")).color(p.muted));
            if let Some(failed) = cx.status_error.clone() {
                state(ui, Mark::Act, &cx.failed(&failed));
                if widgets::main_button(ui, &cx.say("screen.common.try_again")) {
                    cx.refresh_status();
                }
            }
            return;
        };
        if !status.has_circle {
            widgets::logo(ui);
            return;
        }
        widgets::title(ui, &status.circle_name);
        if status.paused {
            widgets::card(ui, |ui| {
                ui.label(cx.say("screen.home.paused"));
                if widgets::quiet_button(ui, &cx.say("screen.home.resume")) {
                    cx.ask("resume", "sync.resume", no_params());
                }
            });
        }
        let problems = sentence::problems(&status, &cx.raised, cx.told.unsent_since_ms, now_ms());
        let headline = sentence::headline(&status, &cx.raised, cx.told.unsent_since_ms, now_ms());
        state(ui, headline.mark, &cx.say(headline.key));
        if let Some(fix) = headline.fix
            && !(fix == Fix::SendNow && self.send.running())
            && widgets::main_button(ui, &cx.say(fix.key()))
        {
            self.fix(cx, fix);
        }
        if problems.len() > 1 && widgets::quiet_button(ui, &cx.say("screen.home.more_problems")) {
            cx.push(Problems);
        }
        self.send.show(cx, ui);
        for name in &self.apps {
            let open = cx.say_with("screen.apps.open_named", &[("name", name)]);
            if widgets::quiet_button(ui, &open) {
                cx.push(OneApp::opening(name.clone()));
            }
        }
        if status.reasons.contains("update_ready")
            && widgets::quiet_button(ui, &cx.say("screen.more.updates"))
        {
            cx.push(Updates::default());
        }
        facts(cx, ui, &status);
        if !self.send.running()
            && headline.fix != Some(Fix::SendNow)
            && widgets::quiet_button(ui, &cx.say(Fix::SendNow.key()))
        {
            self.fix(cx, Fix::SendNow);
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Home)
    }
}

impl Home {
    fn fix(&mut self, cx: &mut Cx, fix: Fix) {
        match fix {
            Fix::SendNow => self.send.start(cx, "send", "sync.now", no_params()),
            other => open(cx, other),
        }
    }
}

/// The screen that puts a problem right.
fn open(cx: &mut Cx, fix: Fix) {
    match fix {
        Fix::CheckDevice | Fix::How => cx.push(Doctor::default()),
        Fix::FreeSpace => cx.push(FreeSpace::default()),
        Fix::AddDevice | Fix::SayPlaces => cx.reset(People::default()),
        Fix::CheckWords => cx.push(WordsMenu::new()),
        Fix::SendNow => {
            cx.ask("send", "sync.now", no_params());
        }
    }
}

/// Everything that needs a look, not only the worst.
struct Problems;

impl Screen for Problems {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.home.more_problems"));
        let Some(status) = cx.status.clone() else {
            return;
        };
        let mut chosen = None;
        for problem in sentence::problems(&status, &cx.raised, cx.told.unsent_since_ms, now_ms()) {
            state(ui, problem.mark, &cx.say(problem.key));
            if let Some(fix) = problem.fix
                && widgets::quiet_button(ui, &cx.say(fix.key()))
            {
                chosen = Some(fix);
            }
        }
        if let Some(fix) = chosen {
            open(cx, fix);
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Home)
    }
}

fn state(ui: &mut Ui, mark: Mark, sentence: &str) {
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            widgets::state_icon(ui, mark);
            ui.add(egui::Label::new(egui::RichText::new(sentence).size(theme::HEADING)).wrap());
        });
    });
}

/// The facts, and a way to where each can be changed.
fn facts(cx: &mut Cx, ui: &mut Ui, s: &Status) {
    let mut keeper_row = false;
    widgets::card(ui, |ui| {
        let last = s
            .last_sync_ms
            .and_then(|ms| format::when(ms, Local::now()))
            .unwrap_or_else(|| cx.say("screen.common.never"));
        widgets::fact(ui, &cx.say("screen.home.last_sent"), &last);
        let waiting = if s.unsent == 0 {
            cx.say("screen.home.none_waiting")
        } else {
            s.unsent.to_string()
        };
        widgets::fact(ui, &cx.say("screen.home.waiting_count"), &waiting);
        let copies = cx.say_with(
            "screen.home.copies_value",
            &[
                ("copies", &s.copies.to_string()),
                ("places", &s.places.to_string()),
            ],
        );
        widgets::fact(ui, &cx.say("screen.home.copies"), &copies);
        if s.role == "admin" {
            let tested = s
                .words_tested_ms
                .and_then(|ms| format::when(ms, Local::now()))
                .unwrap_or_else(|| cx.say("screen.common.never"));
            widgets::fact(ui, &cx.say("screen.home.words_tested"), &tested);
        }
        // The engine does not yet say the keeper's name (G-581), so the words
        // go without it.
        let keeper = if !s.keeper_linked {
            cx.say("screen.home.keeper_none")
        } else {
            let key = if s.keeper_reachable {
                "screen.home.keeper_ok"
            } else {
                "screen.home.keeper_away"
            };
            capital(
                cx.say_with(key, &[("name", "")])
                    .trim_start_matches([',', ' ']),
            )
        };
        widgets::fact(ui, &cx.say("screen.home.keeper"), &keeper);
        widgets::fact(
            ui,
            &cx.say("screen.home.data_today"),
            &format::size(s.data_today_bytes),
        );
        keeper_row = !s.keeper_linked;
    });
    if keeper_row && widgets::quiet_button(ui, &cx.say("screen.keeper.title")) {
        cx.push(Keeper::default());
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
