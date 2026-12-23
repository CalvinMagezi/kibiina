//! One file for each part of `apps/design/screens`.

mod carry;
mod files;
mod first_run;
mod home;
mod join;
mod keeper;
mod more;
mod people;
mod records;
mod restore;
mod words;

pub use files::Files;
pub use first_run::{KeepRunning, Language, Place, Welcome};
pub use home::Home;
pub use more::More;
pub use people::People;
pub use records::Records;
pub use words::WordsShow;

use eframe::egui::{self, Ui};
use kibiina_engine::json::Json;

use super::app::{Cx, Failed, Screen};
use super::widgets;

/// Until the tray and the engine have answered.
pub struct Starting;

impl Screen for Starting {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::logo(ui);
        widgets::note(ui, &cx.say("screen.common.starting"));
    }
}

/// Text from a result, or empty.
fn text(v: &Json, key: &str) -> String {
    v.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

fn number(v: &Json, key: &str) -> u64 {
    v.get(key)
        .and_then(Json::as_int)
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0)
}

fn flag(v: &Json, key: &str) -> bool {
    v.get(key).and_then(Json::as_bool).unwrap_or(false)
}

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    match v.get(key) {
        Some(Json::Arr(items)) => items,
        _ => &[],
    }
}

fn texts(v: &Json, key: &str) -> Vec<String> {
    list(v, key)
        .iter()
        .filter_map(|s| s.as_str().map(str::to_string))
        .collect()
}

/// Write a file that holds a secret, for this user's eyes only where the
/// system keeps such a setting. On Windows the person's folders already are.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(bytes)
}

fn no_params() -> Json {
    Json::Obj(Vec::new())
}

/// Where a long command has got to, in the person's words.
#[derive(Default)]
struct Progress {
    step: Option<String>,
    done: Option<u64>,
    total: Option<u64>,
}

impl Progress {
    fn event(&mut self, name: &str, params: &Json, request: Option<i64>) {
        if name == "progress" && params.get("for").and_then(Json::as_int) == request {
            self.step = params.get("step").and_then(Json::as_str).map(String::from);
            self.done = params.get("done").map(|_| number(params, "done"));
            self.total = params.get("total").map(|_| number(params, "total"));
        }
    }

    fn show(&self, cx: &Cx, ui: &mut Ui) {
        let step = self
            .step
            .as_ref()
            .map_or_else(|| "screen.common.checking".into(), |s| format!("step.{s}"));
        widgets::busy(ui, &cx.say(&step));
        if let (Some(done), Some(total)) = (self.done, self.total) {
            let line = cx.say_with(
                "screen.common.progress",
                &[("done", &done.to_string()), ("total", &total.to_string())],
            );
            let part = done as f32 / total.max(1) as f32;
            ui.add(egui::ProgressBar::new(part.min(1.0)).text(line));
        }
    }
}

/// One running command: what was asked, how far it got and why it stopped.
#[derive(Default)]
struct Job {
    request: Option<i64>,
    progress: Progress,
    error: Option<Failed>,
}

impl Job {
    fn start(&mut self, cx: &mut Cx, what: &'static str, cmd: &str, params: Json) {
        self.error = None;
        self.progress = Progress::default();
        self.request = Some(cx.ask(what, cmd, params));
    }

    fn running(&self) -> bool {
        self.request.is_some()
    }

    fn event(&mut self, name: &str, params: &Json) {
        self.progress.event(name, params, self.request);
    }

    /// Take the answer: the result, or nothing with the reason kept.
    fn end(&mut self, answer: Result<Json, Failed>) -> Option<Json> {
        self.request = None;
        match answer {
            Ok(v) => Some(v),
            Err(failed) => {
                self.error = Some(failed);
                None
            }
        }
    }

    fn show(&self, cx: &Cx, ui: &mut Ui) {
        if self.running() {
            self.progress.show(cx, ui);
        }
        widgets::error(ui, self.error.as_ref().map(|e| cx.failed(e)));
    }
}

/// The role rows, as the invite and device screens offer them.
fn role_choices(cx: &Cx, ui: &mut Ui, chosen: &mut &'static str, admins_full: bool) {
    for role in ["writer", "reader", "admin"] {
        let title = cx.say(&format!("screen.role.{role}"));
        if role == "admin" && admins_full {
            ui.add_enabled_ui(false, |ui| widgets::choice(ui, &title, "", false));
            widgets::note(ui, &cx.say("screen.invite.admins_full"));
        } else if widgets::choice(
            ui,
            &title,
            &cx.say(&format!("screen.role.{role}_about")),
            *chosen == role,
        ) {
            *chosen = role;
        }
    }
}
