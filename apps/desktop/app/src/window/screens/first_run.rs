//! Language, welcome, names, where it lives and keeping it running
//! (`apps/design/screens/01-first-run.md`).

use eframe::egui::Ui;
use kibiina_desktop_core::prefs::Step;
use kibiina_desktop_core::words::{self, Lang};
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen};
use super::super::widgets;
use super::{Job, join, restore, text, words as words_screens};

/// The longest device or circle name the app takes.
const NAME: usize = 40;

pub struct Language;

/// The two language buttons, each in its own language.
pub fn languages(cx: &mut Cx, ui: &mut Ui) {
    for (lang, key) in [
        (Lang::En, "screen.language.english"),
        (Lang::Lg, "screen.language.luganda"),
    ] {
        let title = words::say(lang, key, &[]);
        if widgets::choice(ui, &title, "", cx.told.lang == lang) {
            cx.told.lang = lang;
            cx.told.picked_lang = true;
            cx.tell("set_lang", vec![("lang", Json::str(lang.code()))]);
        }
    }
}

impl Screen for Language {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::logo(ui);
        widgets::title(ui, &cx.say("screen.language.title"));
        languages(cx, ui);
        ui.add_space(8.0);
        if widgets::main_button(ui, &cx.say("screen.common.continue")) {
            cx.told.picked_lang = true;
            let code = cx.told.lang.code();
            cx.tell("set_lang", vec![("lang", Json::str(code))]);
            cx.reset(Welcome);
        }
    }
}

pub struct Welcome;

impl Screen for Welcome {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::logo(ui);
        widgets::title(ui, &cx.say("screen.welcome.line"));
        for (purpose, key) in [
            (Purpose::Create, "screen.welcome.new"),
            (Purpose::Join, "screen.welcome.join"),
            (Purpose::Restore, "screen.welcome.restore"),
        ] {
            let about = cx.say(&format!("{key}_about"));
            if widgets::choice(ui, &cx.say(key), &about, false) {
                cx.push(NameDevice::new(purpose));
            }
        }
    }
}

/// What the device name is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Create,
    Join,
    Restore,
}

pub struct NameDevice {
    purpose: Purpose,
    name: String,
}

impl NameDevice {
    pub fn new(purpose: Purpose) -> Self {
        // Windows says the computer's name; never "this device" (G-290).
        let name = std::env::var("COMPUTERNAME").unwrap_or_default();
        Self {
            purpose,
            name: name.chars().take(NAME).collect(),
        }
    }
}

impl Screen for NameDevice {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.name_device.title"));
        widgets::line(ui, &cx.say("screen.name_device.why"));
        widgets::field(
            ui,
            &cx.say("screen.name_device.label"),
            &mut self.name,
            NAME,
        );
        if self.name.chars().count() >= NAME {
            widgets::note(ui, &cx.say("screen.name_device.too_long"));
        }
        widgets::note(ui, &cx.say("screen.name_device.fixed"));
        let name = self.name.trim().to_string();
        if name.is_empty() {
            widgets::note(ui, &cx.say("screen.name_device.empty"));
        }
        if widgets::main_button_if(ui, !name.is_empty(), &cx.say("screen.common.continue")) {
            match self.purpose {
                Purpose::Create => cx.push(NameCircle::new(name)),
                Purpose::Join => cx.push(join::Choose::new(name)),
                Purpose::Restore => cx.push(restore::Words::new(name)),
            }
        }
    }
}

pub struct NameCircle {
    device: String,
    name: String,
    job: Job,
}

impl NameCircle {
    fn new(device: String) -> Self {
        Self {
            device,
            name: String::new(),
            job: Job::default(),
        }
    }
}

impl Screen for NameCircle {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.name_circle.title"));
        widgets::field(
            ui,
            &cx.say("screen.name_circle.label"),
            &mut self.name,
            NAME,
        );
        ui.horizontal_wrapped(|ui| {
            for key in ["example_farm", "example_family", "example_business"] {
                let example = cx.say(&format!("screen.name_circle.{key}"));
                if ui.button(&example).clicked() {
                    self.name = example;
                }
            }
        });
        let name = self.name.trim().to_string();
        if self.job.running() {
            widgets::busy(ui, &cx.say("screen.name_circle.making"));
        } else if widgets::main_button_if(ui, !name.is_empty(), &cx.say("screen.common.continue")) {
            let params = Json::obj([
                ("device_name", Json::str(&self.device)),
                ("circle_name", Json::str(name)),
            ]);
            self.job.start(cx, "create", "circle.create", params);
        }
        widgets::error(ui, self.job.error.as_ref().map(|e| cx.failed(e)));
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            cx.set_step(Some(Step::Words));
            cx.refresh_status();
            cx.reset(words_screens::WordsShow::first(super::texts(&v, "words")));
        }
    }

    fn can_go_back(&self) -> bool {
        !self.job.running()
    }
}

/// Where this device lives, so the app knows when copies are apart.
#[derive(Default)]
pub struct Place {
    chosen: Option<&'static str>,
    other: String,
    chosen_place: String,
    job: Job,
}

impl Place {
    fn next(cx: &mut Cx) {
        cx.set_step(Some(Step::Keep));
        cx.reset(KeepRunning::default());
    }
}

/// The place rows and the box for another place.
pub fn places(cx: &Cx, ui: &mut Ui, chosen: &mut Option<&'static str>, other: &mut String) {
    for key in ["home", "farm", "work", "other"] {
        let title = cx.say(&format!("screen.place.{key}"));
        if widgets::choice(ui, &title, "", *chosen == Some(key)) {
            *chosen = Some(key);
        }
    }
    if *chosen == Some("other") {
        widgets::field(ui, &cx.say("screen.place.other_label"), other, NAME);
    }
}

/// The words to keep for a choice.
pub fn place_name(cx: &Cx, chosen: Option<&str>, other: &str) -> Option<String> {
    let name = match chosen? {
        "other" => other.trim().to_string(),
        key => cx.say(&format!("screen.place.{key}")),
    };
    (!name.is_empty()).then_some(name)
}

impl Screen for Place {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.place.title"));
        widgets::line(ui, &cx.say("screen.place.why"));
        places(cx, ui, &mut self.chosen, &mut self.other);
        let name = place_name(cx, self.chosen, &self.other);
        ui.add_space(8.0);
        self.job.show(cx, ui);
        if !self.job.running()
            && widgets::main_button_if(ui, name.is_some(), &cx.say("screen.common.continue"))
            && let Some(place) = name
        {
            self.job
                .start(cx, "status", "circle.status", super::no_params());
            self.chosen_place = place;
        }
        if widgets::quiet_button(ui, &cx.say("screen.place.not_now")) {
            Self::next(cx);
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "status" {
            // This device's id, then the note about it.
            let params = Json::obj([
                ("device_id", Json::str(text(&v, "device_id"))),
                ("place", Json::str(&self.chosen_place)),
            ]);
            self.job.start(cx, "place", "devices.set_place", params);
        } else {
            Self::next(cx);
        }
    }

    fn can_go_back(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub struct KeepRunning {
    off: bool,
}

impl KeepRunning {
    fn done(cx: &mut Cx) {
        cx.set_step(None);
        cx.reset(super::Home::default());
    }
}

impl Screen for KeepRunning {
    fn enter(&mut self, cx: &mut Cx) {
        if !cx.told.may_autostart {
            Self::done(cx);
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.keep_running.title"));
        widgets::line(ui, &cx.say("screen.keep_running.why"));
        let mut on = !self.off;
        ui.checkbox(&mut on, cx.say("screen.keep_running.start_at_login"));
        self.off = !on;
        widgets::note(ui, &cx.say("screen.keep_running.start_at_login_about"));
        if self.off {
            widgets::note(ui, &cx.say("screen.keep_running.refused"));
        }
        if widgets::main_button(ui, &cx.say("screen.common.continue")) {
            cx.told.autostart = on;
            cx.tell("set_autostart", vec![("on", Json::Bool(on))]);
            Self::done(cx);
        }
    }

    fn can_go_back(&self) -> bool {
        false
    }
}
