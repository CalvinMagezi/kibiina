//! Updates (`apps/design/screens/10-more.md`): what waits, a file that came by
//! another road, and going back one version.

use eframe::egui::Ui;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::{Job, flag, no_params, number, text};

/// What `update.status` said.
struct Found {
    build: u64,
    state: String,
    bytes: u64,
    failed: bool,
}

#[derive(Default)]
pub struct Updates {
    found: Option<Found>,
    /// Ask again on the next frame.
    stale: bool,
    /// Whether an opened file also goes to the circle; unset follows whether
    /// there is one.
    pass_on: Option<bool>,
    installing: bool,
    /// The words for what opening a file did.
    opened: Vec<&'static str>,
    asking_to_go_back: bool,
    look: Job,
    job: Job,
}

impl Updates {
    fn look(&mut self, cx: &mut Cx) {
        self.stale = false;
        self.look.start(cx, "look", "update.status", no_params());
    }

    fn newer(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let Some(found) = &self.found else {
            return;
        };
        let size = format::size(found.bytes);
        let args = [("size", size.as_str())];
        match found.state.as_str() {
            "off" => widgets::line(ui, &cx.say("screen.updates.off")),
            "found" => {
                widgets::line(ui, &cx.say_with("screen.updates.found", &args));
                let bytes = i64::try_from(found.bytes).unwrap_or(i64::MAX);
                if !self.job.running()
                    && widgets::main_button(ui, &cx.say_with("screen.updates.download", &args))
                {
                    // The size is on the button: pressing it agrees to it.
                    let params = Json::obj([("agreed_bytes", Json::Int(bytes))]);
                    self.job.start(cx, "download", "update.download", params);
                }
            }
            "ready" => {
                widgets::line(ui, &cx.say_with("screen.updates.ready", &args));
                if self.installing {
                    widgets::busy(ui, &cx.say("screen.updates.installing"));
                } else if widgets::main_button(ui, &cx.say("screen.updates.install")) {
                    // The tray puts it in place: this window closes with it.
                    self.installing = true;
                    cx.install_failed = false;
                    cx.tell("update_now", Vec::new());
                }
            }
            _ => widgets::line(ui, &cx.say("screen.updates.current")),
        }
        if found.failed {
            widgets::note(ui, &cx.say("attention.update_rolled_back"));
        }
    }

    fn file(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let in_circle = cx.status.as_ref().is_some_and(|s| s.has_circle);
        let mut pass_on = in_circle && self.pass_on.unwrap_or(true);
        if in_circle {
            let label = cx.say("screen.updates.pass_on");
            if ui.checkbox(&mut pass_on, label).changed() {
                self.pass_on = Some(pass_on);
            }
        }
        if !self.job.running()
            && widgets::quiet_button(ui, &cx.say("screen.updates.open_file"))
            && let Some(path) = cx.picker.open_file(&cx.say("screen.updates.open_file"))
        {
            self.opened.clear();
            let params = Json::obj([
                ("path", Json::str(path.to_string_lossy().into_owned())),
                ("pass_on", Json::Bool(pass_on)),
            ]);
            self.job.start(cx, "open", "update.open", params);
        }
        for key in &self.opened {
            widgets::note(ui, &cx.say(key));
        }
    }

    fn go_back(&mut self, cx: &mut Cx, ui: &mut Ui) {
        if !cx.told.can_go_back {
            return;
        }
        ui.separator();
        if !self.asking_to_go_back {
            if widgets::quiet_button(ui, &cx.say("screen.updates.go_back")) {
                self.asking_to_go_back = true;
            }
            return;
        }
        widgets::line(ui, &cx.say("screen.updates.go_back_body"));
        if widgets::danger_button(ui, &cx.say("screen.updates.go_back")) {
            cx.tell("go_back", Vec::new());
        }
        if widgets::quiet_button(ui, &cx.say("screen.updates.not_now")) {
            self.asking_to_go_back = false;
        }
    }
}

impl Screen for Updates {
    fn enter(&mut self, cx: &mut Cx) {
        self.look(cx);
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        if self.stale && !self.look.running() {
            self.look(cx);
        }
        widgets::title(ui, &cx.say("screen.more.updates"));
        if let Some(found) = &self.found {
            let version = found.build.to_string();
            widgets::note(
                ui,
                &cx.say_with("screen.updates.version", &[("version", &version)]),
            );
        }
        if cx.install_failed {
            self.installing = false;
            widgets::error(ui, Some(cx.say("screen.updates.install_failed")));
        }
        self.job.show(cx, ui);
        widgets::error(ui, self.look.error.as_ref().map(|e| cx.failed(e)));
        self.newer(cx, ui);
        if self.found.as_ref().is_some_and(|f| f.state != "off") {
            self.file(cx, ui);
        }
        self.go_back(cx, ui);
    }

    fn reply(&mut self, _: &mut Cx, what: &'static str, answer: Answer) {
        if what == "look" {
            if let Some(v) = self.look.end(answer) {
                self.found = Some(Found {
                    build: number(&v, "build"),
                    state: text(&v, "state"),
                    bytes: number(&v, "bytes"),
                    failed: v.get("failed_version").is_some(),
                });
            }
            return;
        }
        // What waits may have changed, whether or not it worked: a download
        // over a paid road may ask for a new size.
        self.stale = true;
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "open" {
            let mine = flag(&v, "for_this_device");
            if flag(&v, "passed_on") {
                self.opened.push("screen.updates.passed_on");
            }
            if !mine && !flag(&v, "passed_on") {
                self.opened.push("screen.updates.other_device");
            }
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        if name == "status.changed" {
            self.stale = true;
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}
