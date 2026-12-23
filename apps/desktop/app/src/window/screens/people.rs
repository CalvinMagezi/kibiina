//! Who is in the circle, one device, removing one and a lost phone
//! (`apps/design/screens/07-people.md`).

use chrono::Local;
use eframe::egui::Ui;
use kibiina_desktop_core::prefs::Step;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::first_run::{place_name, places};
use super::join::{Invite, InviteFile};
use super::words::WordsShow;
use super::{Job, Place, flag, list, more, no_params, number, role_choices, text};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Not seen for longer than this is worth a look.
const STALE_DAYS: u64 = 14;
/// How many may look after a circle.
const ADMINS: usize = 3;
/// Fewer copies than this is not safe yet.
const COPIES: u64 = 3;

#[derive(Clone, Default)]
pub struct Device {
    id: String,
    name: String,
    role: String,
    me: bool,
    removed: bool,
    last_seen_ms: Option<u64>,
    place: String,
}

fn read(v: &Json) -> Vec<Device> {
    list(v, "devices")
        .iter()
        .map(|d| Device {
            id: text(d, "device_id"),
            name: text(d, "name"),
            role: text(d, "role"),
            me: flag(d, "me"),
            removed: flag(d, "removed"),
            last_seen_ms: d.get("last_seen_ms").map(|_| number(d, "last_seen_ms")),
            place: text(d, "place"),
        })
        .collect()
}

fn admins(devices: &[Device]) -> usize {
    devices
        .iter()
        .filter(|d| d.role == "admin" && !d.removed)
        .count()
}

fn seen(cx: &Cx, d: &Device) -> String {
    if d.me {
        return cx.say("screen.people.this_device");
    }
    let Some(ms) = d.last_seen_ms else {
        return cx.say("screen.people.never_seen");
    };
    let days = format::now_ms().saturating_sub(ms) / DAY_MS;
    if days >= STALE_DAYS {
        cx.say_with("screen.people.not_seen", &[("days", &days.to_string())])
    } else {
        let time = format::when(ms, Local::now()).unwrap_or_default();
        cx.say_with("screen.people.last_seen", &[("time", &time)])
    }
}

fn about(cx: &Cx, d: &Device) -> String {
    let place = if d.place.is_empty() {
        cx.say("screen.people.no_place")
    } else {
        d.place.clone()
    };
    format!(
        "{}. {place}. {}",
        cx.say(&format!("screen.role.{}", d.role)),
        seen(cx, d)
    )
}

#[derive(Default)]
pub struct People {
    devices: Vec<Device>,
    loaded: bool,
    show_removed: bool,
    job: Job,
}

impl Screen for People {
    fn enter(&mut self, cx: &mut Cx) {
        cx.ask("list", "devices.list", no_params());
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.devices = read(&v);
            self.loaded = true;
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, _: &Json) {
        if matches!(name, "status.changed" | "peer.seen") && !cx.waiting("list") {
            cx.ask("list", "devices.list", no_params());
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.nav.people"));
        self.job.show(cx, ui);
        if !self.loaded {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        }
        let admins_full = admins(&self.devices) >= ADMINS;
        if cx.is_admin() {
            if widgets::main_button(ui, &cx.say("screen.people.add")) {
                if cx.has("pairing") {
                    cx.push(Invite::new(admins_full));
                } else {
                    cx.push(InviteFile::new(admins_full));
                }
            }
        } else {
            widgets::note(ui, &cx.say("screen.people.ask_admin"));
        }
        if self.devices.iter().filter(|d| !d.removed).count() <= 1 {
            widgets::line(ui, &cx.say("screen.people.alone"));
        }
        let mut open = None;
        for d in self.devices.iter().filter(|d| !d.removed) {
            if widgets::choice(ui, &d.name, &about(cx, d), false) {
                open = Some(d.clone());
            }
        }
        if let Some(device) = open {
            cx.push(One::new(device, self.devices.clone()));
        }
        if self.devices.iter().any(|d| d.removed) {
            ui.checkbox(&mut self.show_removed, cx.say("screen.people.removed"));
            if self.show_removed {
                for d in self.devices.iter().filter(|d| d.removed) {
                    widgets::note(ui, &d.name);
                }
            }
        }
        if self.devices.len() > 1 && widgets::quiet_button(ui, &cx.say("screen.lost.title")) {
            cx.push(Lost::default());
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }
}

/// One device.
struct One {
    device: Device,
    all: Vec<Device>,
    place: Option<&'static str>,
    other: String,
    setting_place: bool,
    role: &'static str,
    setting_role: bool,
    confirm_role: bool,
    job: Job,
}

impl One {
    fn new(device: Device, all: Vec<Device>) -> Self {
        Self {
            device,
            all,
            place: None,
            other: String::new(),
            setting_place: false,
            role: "writer",
            setting_role: false,
            confirm_role: false,
            job: Job::default(),
        }
    }

    fn last_admin(&self) -> bool {
        self.device.role == "admin" && admins(&self.all) <= 1
    }
}

impl Screen for One {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let d = self.device.clone();
        widgets::title(ui, &d.name);
        widgets::line(ui, &cx.say(&format!("screen.role.{}", d.role)));
        widgets::note(ui, &cx.say(&format!("screen.role.{}_about", d.role)));
        widgets::line(ui, &seen(cx, &d));
        widgets::note(ui, &cx.say("screen.name_device.fixed"));
        self.job.show(cx, ui);
        let place = if d.place.is_empty() {
            cx.say("screen.people.no_place")
        } else {
            d.place.clone()
        };
        widgets::card(ui, |ui| {
            widgets::fact(ui, &cx.say("screen.device.place"), &place);
            widgets::note(ui, &cx.say("screen.device.place_local"));
        });
        if self.setting_place {
            places(cx, ui, &mut self.place, &mut self.other);
            let name = place_name(cx, self.place, &self.other);
            if widgets::main_button_if(ui, name.is_some(), &cx.say("screen.common.continue"))
                && let Some(name) = name
            {
                let params =
                    Json::obj([("device_id", Json::str(&d.id)), ("place", Json::str(&name))]);
                self.device.place = name;
                self.setting_place = false;
                self.job.start(cx, "place", "devices.set_place", params);
            }
        } else if widgets::quiet_button(ui, &cx.say("screen.device.place")) {
            self.setting_place = true;
        }
        if cx.is_admin() {
            if self.last_admin() {
                widgets::note(ui, &cx.say("screen.device.last_admin"));
            } else if self.setting_role {
                let full = admins(&self.all) >= ADMINS && d.role != "admin";
                role_choices(cx, ui, &mut self.role, full);
                if widgets::main_button_if(
                    ui,
                    self.role != d.role,
                    &cx.say("screen.common.continue"),
                ) {
                    self.confirm_role = true;
                }
            } else if widgets::quiet_button(ui, &cx.say("screen.device.change_role")) {
                self.setting_role = true;
            }
        }
        if self.confirm_role {
            let role = cx.say(&format!("screen.role.{}", self.role));
            match widgets::ask(
                ui.ctx(),
                &cx.say_with(
                    "screen.device.role_confirm",
                    &[("name", &d.name), ("role", &role)],
                ),
                None,
                &cx.say("screen.common.continue"),
                Some(&cx.say("screen.common.cancel")),
            ) {
                Some(true) => {
                    self.confirm_role = false;
                    self.setting_role = false;
                    let params = Json::obj([
                        ("device_id", Json::str(&d.id)),
                        ("role", Json::str(self.role)),
                    ]);
                    self.job.start(cx, "role", "devices.set_role", params);
                }
                Some(false) => self.confirm_role = false,
                None => {}
            }
        }
        if d.me {
            if widgets::quiet_button(ui, &cx.say("screen.device.leave")) {
                cx.push(more::Leave::default());
            }
        } else if cx.is_admin()
            && !self.last_admin()
            && widgets::danger_button(ui, &cx.say("screen.device.remove"))
        {
            cx.push(Remove::new(d));
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if self.job.end(answer).is_some() {
            if what == "role" {
                self.device.role = self.role.to_string();
                if let Some(x) = self.all.iter_mut().find(|x| x.id == self.device.id) {
                    x.role = self.device.role.clone();
                }
            }
            cx.refresh_status();
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }
}

/// Confirm, then take a device out.
struct Remove {
    device: Device,
    /// `Some(true)` when the new key has not reached everyone yet.
    done: Option<bool>,
    job: Job,
}

impl Remove {
    fn new(device: Device) -> Self {
        Self {
            device,
            done: None,
            job: Job::default(),
        }
    }
}

/// The words that go with a removal, and what still has to happen.
fn removed(cx: &Cx, ui: &mut Ui, pending: bool) {
    widgets::line(ui, &cx.say("screen.remove.done"));
    if pending {
        widgets::line(ui, &cx.say("screen.remove.send_soon"));
    }
    if cx.status.as_ref().is_some_and(|s| s.keeper_linked) {
        widgets::note(ui, &cx.say("screen.remove.keeper_secret"));
    }
}

fn remove_params(id: &str) -> Json {
    Json::obj([("device_id", Json::str(id)), ("confirm", Json::Bool(true))])
}

impl Screen for Remove {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let name = self.device.name.clone();
        widgets::title(ui, &cx.say_with("screen.remove.title", &[("name", &name)]));
        if let Some(pending) = self.done {
            removed(cx, ui, pending);
            if widgets::main_button(ui, &cx.say("screen.common.close")) {
                cx.reset(People::default());
            }
            return;
        }
        widgets::line(ui, &cx.say("screen.remove.will"));
        widgets::line(ui, &cx.say("screen.remove.will_not"));
        self.job.show(cx, ui);
        if self.job.running() {
            widgets::busy(ui, &cx.say("screen.remove.working"));
        } else if widgets::danger_button(ui, &cx.say("screen.remove.do")) {
            let params = remove_params(&self.device.id);
            self.job.start(cx, "remove", "devices.remove", params);
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.done = Some(text(&v, "key_change") == "pending");
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum LostStep {
    #[default]
    Which,
    Remove,
    Keeps,
    Words,
    Replace,
}

/// The guided way out of a lost phone.
#[derive(Default)]
pub struct Lost {
    devices: Vec<Device>,
    loaded: bool,
    lost: Option<Device>,
    step: LostStep,
    pending: bool,
    job: Job,
}

impl Lost {
    fn finish(cx: &mut Cx) {
        // After a restore, first run goes on.
        if cx.told.step == Some(Step::Place) {
            cx.reset(Place::default());
        } else {
            cx.reset(People::default());
        }
    }

    fn after_words(&mut self, cx: &mut Cx) {
        if cx.status.as_ref().is_some_and(|s| s.copies < COPIES) {
            self.step = LostStep::Replace;
        } else {
            Self::finish(cx);
        }
    }
}

impl Screen for Lost {
    fn enter(&mut self, cx: &mut Cx) {
        if !self.loaded {
            cx.ask("list", "devices.list", no_params());
        } else if self.step == LostStep::Words {
            // Back from new words.
            self.after_words(cx);
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "list" {
            self.devices = read(&v);
            self.loaded = true;
        } else {
            self.pending = text(&v, "key_change") == "pending";
            self.step = LostStep::Keeps;
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.lost.title"));
        self.job.show(cx, ui);
        match self.step {
            LostStep::Which => {
                widgets::line(ui, &cx.say("screen.lost.which"));
                for d in self.devices.iter().filter(|d| !d.me && !d.removed) {
                    if widgets::choice(ui, &d.name, &seen(cx, d), false) {
                        self.lost = Some(d.clone());
                        self.step = LostStep::Remove;
                    }
                }
            }
            LostStep::Remove => {
                let Some(d) = self.lost.clone() else { return };
                if !cx.is_admin() {
                    widgets::line(ui, &cx.say("screen.lost.ask_admin"));
                    widgets::note(ui, &about(cx, &d));
                    return;
                }
                widgets::line(
                    ui,
                    &cx.say_with("screen.remove.title", &[("name", &d.name)]),
                );
                widgets::line(ui, &cx.say("screen.remove.will"));
                widgets::line(ui, &cx.say("screen.remove.will_not"));
                if !self.job.running() && widgets::danger_button(ui, &cx.say("screen.remove.do")) {
                    let params = remove_params(&d.id);
                    self.job.start(cx, "remove", "devices.remove", params);
                }
            }
            LostStep::Keeps => {
                removed(cx, ui, self.pending);
                widgets::line(ui, &cx.say("screen.lost.keeps"));
                if widgets::main_button(ui, &cx.say("screen.common.continue")) {
                    self.step = LostStep::Words;
                }
            }
            LostStep::Words => {
                widgets::line(ui, &cx.say("screen.lost.words_question"));
                if widgets::main_button(ui, &cx.say("screen.lost.new_words")) {
                    cx.push(WordsShow::renewed());
                }
                if widgets::quiet_button(ui, &cx.say("screen.common.continue")) {
                    self.after_words(cx);
                }
            }
            LostStep::Replace => {
                widgets::line(ui, &cx.say("screen.lost.add_new"));
                if widgets::main_button(ui, &cx.say("screen.common.continue")) {
                    Self::finish(cx);
                }
            }
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }
}
