//! Kept folders and files (`apps/design/screens/06-files.md`).

use std::path::PathBuf;

use chrono::Local;
use eframe::egui::Ui;
use kibiina_desktop_core::sentence::Mark;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::{Job, list, no_params, number, text, texts};

/// Kept unless the person picks otherwise.
const KEEP: u64 = 3;
const DAYS: u64 = 90;

struct File {
    path: String,
    bytes: u64,
    state: String,
}

/// Names and reasons of what a command left out.
fn skipped(v: &Json) -> Vec<(String, String)> {
    list(v, "skipped")
        .iter()
        .map(|s| (text(s, "path"), text(s, "why")))
        .collect()
}

fn show_skipped(cx: &Cx, ui: &mut Ui, skipped: &[(String, String)]) {
    if skipped.is_empty() {
        return;
    }
    let count = skipped.len().to_string();
    widgets::line(
        ui,
        &cx.say_with("screen.files.skipped", &[("count", &count)]),
    );
    for (path, why) in skipped {
        widgets::note(ui, &format!("{path}: {}", cx.say(&format!("skip.{why}"))));
    }
}

#[derive(Default)]
pub struct Files {
    folders: Vec<String>,
    files: Vec<File>,
    loaded: bool,
    left_out: Vec<(String, String)>,
    job: Job,
}

impl Files {
    fn keep(&mut self, cx: &mut Cx) {
        let title = cx.say("screen.files.keep_folder");
        if let Some(folder) = cx.picker.folder(&title) {
            let params = Json::obj([("folder", Json::str(folder.to_string_lossy()))]);
            self.left_out.clear();
            self.job.start(cx, "keep", "files.keep", params);
        }
    }
}

impl Screen for Files {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("list", "files.list", no_params());
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        match what {
            "list" => match answer {
                Ok(v) => {
                    self.folders = texts(&v, "folders");
                    self.files = list(&v, "files")
                        .iter()
                        .map(|f| File {
                            path: text(f, "path"),
                            bytes: number(f, "bytes"),
                            state: text(f, "state"),
                        })
                        .collect();
                    self.loaded = true;
                }
                Err(e) => self.job.error = Some(e),
            },
            _ => {
                if let Some(v) = self.job.end(answer) {
                    self.left_out = skipped(&v);
                    cx.ask("list", "files.list", no_params());
                    cx.refresh_status();
                }
            }
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        if name == "files.changed" {
            cx.ask("list", "files.list", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.nav.files"));
        self.job.show(cx, ui);
        if !self.job.running() && widgets::main_button(ui, &cx.say("screen.files.keep_folder")) {
            self.keep(cx);
        }
        show_skipped(cx, ui, &self.left_out);
        if !self.loaded {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        }
        if self.folders.is_empty() && self.files.is_empty() {
            widgets::line(ui, &cx.say("screen.files.empty"));
            widgets::note(ui, &cx.say("screen.files.empty_about"));
        }
        for folder in self.folders.clone() {
            widgets::card(ui, |ui| {
                widgets::line(ui, &folder);
                if !PathBuf::from(&folder).is_dir() {
                    widgets::error(ui, Some(cx.say("screen.files.folder_gone")));
                    if widgets::quiet_button(ui, &cx.say("fix.check_folder")) {
                        self.keep(cx);
                    }
                }
            });
        }
        let waiting: u64 = self
            .files
            .iter()
            .filter(|f| f.state == "not_sent")
            .map(|f| f.bytes)
            .sum();
        if waiting > 0 {
            let size = format::size(waiting);
            widgets::card(ui, |ui| {
                ui.horizontal(|ui| {
                    widgets::state_icon(ui, Mark::Waiting);
                    widgets::line(ui, &cx.say_with("screen.files.waiting", &[("size", &size)]));
                });
            });
        }
        for file in &self.files {
            let mut about = format::size(file.bytes);
            if file.state == "changed_twice" {
                about = format!("{about}. {}", cx.say("screen.versions.two_changes"));
            }
            if widgets::choice(ui, &file.path, &about, false) {
                cx.push(Versions::new(file.path.clone()));
            }
        }
        if !self.files.is_empty() {
            if widgets::quiet_button(ui, &cx.say("screen.fetch.title")) {
                cx.push(Fetch::default());
            }
            if widgets::quiet_button(ui, &cx.say("screen.free_space.title")) {
                cx.push(FreeSpace::default());
            }
            if widgets::quiet_button(ui, &cx.say("screen.sweep.title")) {
                cx.push(Sweep::default());
            }
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Files)
    }
}

struct Plan {
    files: u64,
    bytes: u64,
    free: Option<u64>,
}

#[derive(Default)]
struct Fetch {
    folder: String,
    plan: Option<Plan>,
    /// The engine asked before using this much mobile data.
    confirm_bytes: Option<u64>,
    done: Option<(u64, Vec<(String, String)>)>,
    job: Job,
}

impl Fetch {
    fn fetch(&mut self, cx: &mut Cx, agreed: u64) {
        let params = Json::obj([
            ("folder", Json::str(&self.folder)),
            (
                "agreed_bytes",
                Json::Int(i64::try_from(agreed).unwrap_or(i64::MAX)),
            ),
        ]);
        self.job.start(cx, "fetch", "files.fetch", params);
    }
}

impl Screen for Fetch {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.fetch.title"));
        if let Some((files, left_out)) = &self.done {
            let count = files.to_string();
            widgets::line(ui, &cx.say_with("screen.fetch.done", &[("count", &count)]));
            show_skipped(cx, ui, left_out);
            return;
        }
        self.job.show(cx, ui);
        if self.job.running() {
            widgets::note(ui, &cx.say("screen.common.safe_to_leave"));
            if widgets::quiet_button(ui, &cx.say("screen.common.cancel"))
                && let Some(id) = self.job.request
            {
                cx.cancel(id);
            }
            return;
        }
        if widgets::quiet_button(ui, &cx.say("screen.fetch.into")) {
            let title = cx.say("screen.fetch.into");
            if let Some(folder) = cx.picker.folder(&title) {
                self.folder = folder.to_string_lossy().into_owned();
                self.plan = None;
                let params = Json::obj([("folder", Json::str(&self.folder))]);
                self.job.start(cx, "plan", "files.fetch_plan", params);
            }
        }
        if !self.folder.is_empty() {
            widgets::note(ui, &self.folder);
        }
        if let Some(plan) = &self.plan {
            let size = format::size(plan.bytes);
            widgets::line(ui, &cx.say_with("screen.fetch.size", &[("size", &size)]));
            if let Some(free) = plan.free {
                let size = format::size(free);
                widgets::line(ui, &cx.say_with("screen.fetch.free", &[("size", &size)]));
                if free < plan.bytes {
                    widgets::error(ui, Some(cx.say("screen.fetch.no_room")));
                }
            }
            let bytes = plan.bytes;
            if plan.files > 0 && widgets::main_button(ui, &cx.say("screen.fetch.title")) {
                self.fetch(cx, bytes);
            }
        }
        if let Some(bytes) = self.confirm_bytes {
            let size = format::size(bytes);
            match widgets::ask(
                ui.ctx(),
                &cx.say_with("screen.joined.big", &[("size", &size)]),
                None,
                &cx.say("screen.joined.big_wifi"),
                Some(&cx.say("screen.joined.big_now")),
            ) {
                Some(true) => self.confirm_bytes = None,
                Some(false) => {
                    self.confirm_bytes = None;
                    self.fetch(cx, bytes);
                }
                None => {}
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if let Err(e) = &answer
            && e.code == "confirm.needed"
        {
            self.job.request = None;
            self.confirm_bytes = Some(number(&e.params, "bytes"));
            return;
        }
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "plan" {
            self.plan = Some(Plan {
                files: number(&v, "files"),
                bytes: number(&v, "bytes"),
                free: v.get("free_bytes").map(|_| number(&v, "free_bytes")),
            });
        } else {
            self.done = Some((number(&v, "files"), skipped(&v)));
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Files)
    }
}

struct Version {
    version: String,
    ms: u64,
    bytes: u64,
    device: String,
}

struct Versions {
    path: String,
    versions: Vec<Version>,
    saved_as: Option<String>,
    job: Job,
}

impl Versions {
    fn new(path: String) -> Self {
        Self {
            path,
            versions: Vec::new(),
            saved_as: None,
            job: Job::default(),
        }
    }
}

/// A new name beside the old one, so nothing is written over.
fn older_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} (older).{ext}"),
        _ => format!("{name} (older)"),
    }
}

impl Screen for Versions {
    fn enter(&mut self, cx: &mut Cx) {
        let params = Json::obj([("path", Json::str(&self.path))]);
        self.job.start(cx, "list", "files.versions", params);
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.versions.title"));
        widgets::line(ui, &self.path);
        if let Some(name) = &self.saved_as {
            widgets::line(
                ui,
                &cx.say_with("screen.versions.saved_as", &[("name", name)]),
            );
        }
        self.job.show(cx, ui);
        let mut bring = None;
        for (i, v) in self.versions.iter().enumerate() {
            widgets::card(ui, |ui| {
                if i == 0 {
                    widgets::note(ui, &cx.say("screen.versions.current"));
                }
                let when = format::when(v.ms, Local::now()).unwrap_or_default();
                let line = format!("{when}, {}, {}", v.device, format::size(v.bytes));
                widgets::line(ui, &line);
                if !self.job.running()
                    && widgets::quiet_button(ui, &cx.say("screen.versions.bring_back"))
                {
                    bring = Some(v.version.clone());
                }
            });
        }
        if let Some(version) = bring {
            let title = cx.say("screen.versions.bring_back");
            if let Some(to) = cx.picker.save_file(&title, &older_name(&self.path)) {
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                self.saved_as = None;
                let params = Json::obj([
                    ("path", Json::str(&self.path)),
                    ("version", Json::str(version)),
                    ("to", Json::str(to.to_string_lossy())),
                ]);
                self.job.start(cx, "bring", "files.bring_back", params);
                self.saved_as = Some(name.into_owned());
            }
        }
    }

    fn reply(&mut self, _: &mut Cx, what: &'static str, answer: Answer) {
        match (what, self.job.end(answer)) {
            ("list", Some(v)) => {
                self.versions = list(&v, "versions")
                    .iter()
                    .map(|x| Version {
                        version: text(x, "version"),
                        ms: number(x, "ms"),
                        bytes: number(x, "bytes"),
                        device: text(x, "device_name"),
                    })
                    .collect();
            }
            ("bring", None) => self.saved_as = None,
            _ => {}
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Files)
    }
}

#[derive(Default)]
pub struct FreeSpace {
    plan: Option<(u64, u64)>,
    freed: Option<u64>,
    job: Job,
}

impl Screen for FreeSpace {
    fn enter(&mut self, cx: &mut Cx) {
        self.job.start(cx, "plan", "files.tidy_plan", no_params());
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.free_space.title"));
        widgets::line(ui, &cx.say("screen.free_space.about"));
        self.job.show(cx, ui);
        if let Some(bytes) = self.freed {
            let size = format::size(bytes);
            widgets::line(
                ui,
                &cx.say_with("screen.free_space.done", &[("size", &size)]),
            );
            return;
        }
        let Some((bytes, unsent)) = self.plan else {
            return;
        };
        if unsent > 0 {
            let size = format::size(unsent);
            widgets::note(
                ui,
                &cx.say_with("screen.free_space.not_sent", &[("size", &size)]),
            );
        }
        if bytes == 0 {
            widgets::line(ui, &cx.say("screen.free_space.nothing"));
            return;
        }
        let size = format::size(bytes);
        widgets::line(
            ui,
            &cx.say_with("screen.free_space.can_free", &[("size", &size)]),
        );
        if !self.job.running() && widgets::main_button(ui, &cx.say("screen.free_space.do")) {
            self.job.start(cx, "tidy", "files.tidy", no_params());
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "plan" {
            self.plan = Some((number(&v, "bytes"), number(&v, "unsent")));
        } else {
            self.freed = Some(number(&v, "freed_bytes"));
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Files)
    }
}

struct SweepPlan {
    id: String,
    versions: u64,
    bytes: u64,
}

struct Sweep {
    keep: u64,
    days: u64,
    plan: Option<SweepPlan>,
    confirming: bool,
    freed: Option<u64>,
    job: Job,
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            keep: KEEP,
            days: DAYS,
            plan: None,
            confirming: false,
            freed: None,
            job: Job::default(),
        }
    }
}

/// A number with less and more buttons, big enough to hit.
fn stepper(ui: &mut Ui, label: &str, value: &mut u64, step: u64, least: u64) -> bool {
    let before = *value;
    ui.horizontal_wrapped(|ui| {
        if ui.button(" - ").clicked() {
            *value = value.saturating_sub(step).max(least);
        }
        ui.label(label);
        if ui.button(" + ").clicked() {
            *value = value.saturating_add(step);
        }
    });
    *value != before
}

impl Screen for Sweep {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.sweep.title"));
        widgets::line(ui, &cx.say("screen.sweep.about"));
        if let Some(bytes) = self.freed {
            let size = format::size(bytes);
            widgets::line(ui, &cx.say_with("screen.sweep.done", &[("size", &size)]));
            return;
        }
        let count = self.keep.to_string();
        let keep = cx.say_with("screen.sweep.keep_n", &[("count", &count)]);
        let count = self.days.to_string();
        let days = cx.say_with("screen.sweep.older_than", &[("days", &count)]);
        let changed =
            stepper(ui, &keep, &mut self.keep, 1, 1) | stepper(ui, &days, &mut self.days, 30, 0);
        if changed {
            self.plan = None;
        }
        self.job.show(cx, ui);
        if self.job.running() {
            return;
        }
        let Some(plan) = &self.plan else {
            if widgets::main_button(ui, &cx.say("screen.common.continue")) {
                let int = |n: u64| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
                let params = Json::obj([("keep", int(self.keep)), ("days", int(self.days))]);
                self.job.start(cx, "plan", "files.sweep_plan", params);
            }
            return;
        };
        let count = plan.versions.to_string();
        let size = format::size(plan.bytes);
        widgets::line(
            ui,
            &cx.say_with(
                "screen.sweep.preview",
                &[("count", &count), ("size", &size)],
            ),
        );
        let id = plan.id.clone();
        if plan.versions > 0 && widgets::danger_button(ui, &cx.say("screen.sweep.confirm")) {
            self.confirming = true;
        }
        if self.confirming {
            match widgets::ask(
                ui.ctx(),
                &cx.say("screen.sweep.confirm_title"),
                Some(&cx.say("screen.sweep.confirm_body")),
                &cx.say("screen.common.cancel"),
                Some(&cx.say("screen.sweep.confirm")),
            ) {
                Some(true) => self.confirming = false,
                Some(false) => {
                    self.confirming = false;
                    let params =
                        Json::obj([("plan_id", Json::str(id)), ("confirm", Json::Bool(true))]);
                    self.job.start(cx, "sweep", "files.sweep", params);
                }
                None => {}
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            self.plan = None;
            return;
        };
        if what == "plan" {
            self.plan = Some(SweepPlan {
                id: text(&v, "plan_id"),
                versions: number(&v, "versions"),
                bytes: number(&v, "bytes"),
            });
        } else {
            self.freed = Some(number(&v, "freed_bytes"));
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Files)
    }
}
