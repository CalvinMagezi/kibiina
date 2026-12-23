//! Joining a circle and letting others in (`apps/design/screens/02-adding.md`).
//! A computer has no camera to scan with, so a code is pasted or goes by file.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use eframe::egui::{self, Ui};
use kibiina_desktop_core::prefs::Step;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Failed, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::words::Secret;
use super::{Job, People, Place, no_params, number, role_choices, text, texts, write_private};

/// The most a code file may hold.
const CODE_BYTES: u64 = 64 * 1024;
/// Longer than any code the app takes.
const CODE_CHARS: usize = 8 * 1024;
/// After this long the joiner is offered to start again.
const LONG_MS: u64 = 10 * 60 * 1000;

/// A code from a file a person picked: small, and text.
fn read_code(path: &Path) -> Result<Secret, Failed> {
    let failed = |code: &str| Failed {
        code: code.into(),
        params: no_params(),
    };
    let file = std::fs::File::open(path).map_err(|_| failed("file.not_found"))?;
    let mut text = String::new();
    file.take(CODE_BYTES)
        .read_to_string(&mut text)
        .map_err(|_| failed("code.damaged"))?;
    Ok(Secret::new(text.trim().to_string()))
}

/// Write a code where the person chose.
fn save_code(cx: &mut Cx, title: &str, name: &str, code: &str) -> Option<Result<(), Failed>> {
    let path = cx.picker.save_file(title, name)?;
    Some(write_private(&path, code.as_bytes()).map_err(|_| Failed {
        code: "file.not_allowed".into(),
        params: no_params(),
    }))
}

fn big_number(ui: &mut Ui, number: &str) {
    ui.label(egui::RichText::new(number).size(40.0));
}

/// Two equal buttons with no default, so nobody says yes by habit.
fn match_or_differ(cx: &Cx, ui: &mut Ui) -> Option<bool> {
    let mut answer = None;
    ui.columns(2, |cols| {
        if widgets::quiet_button(&mut cols[0], &cx.say("screen.check_number.match")) {
            answer = Some(true);
        }
        if widgets::quiet_button(&mut cols[1], &cx.say("screen.check_number.differ")) {
            answer = Some(false);
        }
    });
    answer
}

/// How to join: by a pasted code where the engine can pair, or by file.
pub struct Choose {
    device: String,
}

impl Choose {
    pub fn new(device: String) -> Self {
        Self { device }
    }
}

impl Screen for Choose {
    fn enter(&mut self, cx: &mut Cx) {
        if !cx.has("pairing") {
            cx.replace(JoinFile::new(std::mem::take(&mut self.device)));
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.welcome.join"));
        if widgets::choice(ui, &cx.say("screen.scan.paste"), "", false) {
            cx.push(JoinCode::new(self.device.clone()));
        }
        if widgets::choice(ui, &cx.say("screen.join_file.title"), "", false) {
            cx.push(JoinFile::new(self.device.clone()));
        }
    }
}

/// Join with the code the other screen shows, pasted here.
pub struct JoinCode {
    device: String,
    ticket: Secret,
    check: Option<String>,
    confirmed: bool,
    since_ms: u64,
    job: Job,
}

impl JoinCode {
    fn new(device: String) -> Self {
        Self {
            device,
            ticket: Secret::default(),
            check: None,
            confirmed: false,
            since_ms: 0,
            job: Job::default(),
        }
    }
}

impl Screen for JoinCode {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.welcome.join"));
        if let Some(number) = self.check.clone().filter(|_| self.job.running()) {
            if self.confirmed {
                widgets::title(ui, &cx.say("screen.waiting.title"));
                widgets::line(ui, &cx.say("screen.waiting.ask"));
                big_number(ui, &number);
                self.job.show(cx, ui);
                if format::now_ms().saturating_sub(self.since_ms) > LONG_MS {
                    widgets::note(ui, &cx.say("screen.waiting.long"));
                }
                if widgets::quiet_button(ui, &cx.say("screen.waiting.cancel")) {
                    cx.back();
                }
            } else {
                widgets::line(ui, &cx.say("screen.check_number.title"));
                big_number(ui, &number);
                widgets::line(ui, &cx.say("screen.check_number.joiner"));
                if let (Some(same), Some(target)) = (match_or_differ(cx, ui), self.job.request) {
                    let params =
                        Json::obj([("target", Json::Int(target)), ("same", Json::Bool(same))]);
                    cx.ask("confirm", "join.confirm", params);
                    self.confirmed = same;
                    self.since_ms = format::now_ms();
                    if !same {
                        self.check = None;
                    }
                }
            }
            return;
        }
        widgets::field(
            ui,
            &cx.say("screen.scan.paste"),
            &mut self.ticket,
            CODE_CHARS,
        );
        if !self.job.running() && widgets::quiet_button(ui, &cx.say("screen.scan.file")) {
            let title = cx.say("screen.scan.file");
            if let Some(path) = cx.picker.open_file(&title) {
                match read_code(&path) {
                    Ok(code) => self.ticket = code,
                    Err(e) => self.job.error = Some(e),
                }
            }
        }
        self.job.show(cx, ui);
        if !self.job.running()
            && widgets::main_button_if(
                ui,
                !self.ticket.trim().is_empty(),
                &cx.say("screen.common.continue"),
            )
        {
            let params = Json::obj([
                ("ticket", Json::str(self.ticket.trim())),
                ("device_name", Json::str(&self.device)),
            ]);
            self.job.start(cx, "join", "join.start", params);
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "join"
            && let Some(v) = self.job.end(answer)
        {
            cx.refresh_status();
            cx.reset(Joined::new(text(&v, "circle_name")));
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        if name == "pair.check_number"
            && params.get("for").and_then(Json::as_int) == self.job.request
        {
            self.check = Some(text(params, "check_number"));
        }
    }

    fn leave(&mut self, cx: &mut Cx) {
        if self.job.running() {
            cx.ask("cancel", "join.cancel", no_params());
        }
        self.ticket = Secret::default();
    }

    fn secret(&self) -> bool {
        true
    }
}

/// The long road: a request file goes out, an invite file comes back.
pub struct JoinFile {
    device: String,
    request: Option<(Secret, String)>,
    pasted: Secret,
    saved: bool,
    job: Job,
}

impl JoinFile {
    pub fn new(device: String) -> Self {
        Self {
            device,
            request: None,
            pasted: Secret::default(),
            saved: false,
            job: Job::default(),
        }
    }

    fn open_invite(&mut self, cx: &mut Cx, code: &str) {
        let params = Json::obj([("invite_code", Json::str(code))]);
        self.job.start(cx, "invite", "join.with_invite", params);
    }
}

impl Screen for JoinFile {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.join_file.title"));
        if let Some((code, number)) = &self.request {
            widgets::line(ui, &cx.say("screen.join_file.step_request"));
            let (code, number) = (code.clone(), number.clone());
            widgets::note(ui, &cx.say("screen.join_file.your_number"));
            big_number(ui, &number);
            if widgets::quiet_button(ui, &cx.say("screen.join_file.share_request")) {
                let title = cx.say("screen.join_file.share_request");
                match save_code(cx, &title, "join-request.txt", &code) {
                    Some(Ok(())) => self.saved = true,
                    Some(Err(e)) => self.job.error = Some(e),
                    None => {}
                }
            }
            widgets::line(ui, &cx.say("screen.join_file.step_invite"));
            if widgets::main_button(ui, &cx.say("screen.join_file.open_invite")) {
                let title = cx.say("screen.join_file.open_invite");
                if let Some(path) = cx.picker.open_file(&title) {
                    match read_code(&path) {
                        Ok(code) => self.open_invite(cx, &code),
                        Err(e) => self.job.error = Some(e),
                    }
                }
            }
            widgets::field(
                ui,
                &cx.say("screen.join_file.paste"),
                &mut self.pasted,
                CODE_CHARS,
            );
            if !self.pasted.trim().is_empty()
                && widgets::quiet_button(ui, &cx.say("screen.common.continue"))
            {
                let code = Secret::new(self.pasted.trim().to_string());
                self.open_invite(cx, &code);
            }
        } else if !self.job.running()
            && widgets::main_button(ui, &cx.say("screen.join_file.step_request"))
        {
            let params = Json::obj([("device_name", Json::str(&self.device))]);
            self.job.start(cx, "request", "join.request_code", params);
        }
        self.job.show(cx, ui);
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "request" {
            self.request = Some((Secret::new(text(&v, "join_code")), text(&v, "check_number")));
        } else {
            cx.refresh_status();
            cx.reset(Joined::new(text(&v, "circle_name")));
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn leave(&mut self, _: &mut Cx) {
        self.request = None;
        self.pasted = Secret::default();
    }

    fn secret(&self) -> bool {
        true
    }
}

pub struct Joined {
    circle: String,
}

impl Joined {
    fn new(circle: String) -> Self {
        Self { circle }
    }
}

impl Screen for Joined {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::state_icon(ui, kibiina_desktop_core::sentence::Mark::Fine);
        widgets::title(
            ui,
            &cx.say_with("screen.joined.title", &[("circle", &self.circle)]),
        );
        if let Some(role) = cx.status.as_ref().map(|s| s.role.clone()) {
            let role = cx.say(&format!("screen.role.{role}"));
            widgets::line(ui, &cx.say_with("screen.joined.role", &[("role", &role)]));
        }
        widgets::line(ui, &cx.say("screen.joined.done"));
        if widgets::main_button(ui, &cx.say("screen.common.continue")) {
            cx.set_step(Some(Step::Place));
            cx.reset(Place::default());
        }
    }

    fn can_go_back(&self) -> bool {
        false
    }
}

/// Let a device in from its request file.
pub struct InviteFile {
    request: Secret,
    name: String,
    number: String,
    role: &'static str,
    invite: Secret,
    admins_full: bool,
    job: Job,
}

impl InviteFile {
    pub fn new(admins_full: bool) -> Self {
        Self {
            request: Secret::default(),
            name: String::new(),
            number: String::new(),
            role: "writer",
            invite: Secret::default(),
            admins_full,
            job: Job::default(),
        }
    }
}

impl Screen for InviteFile {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.join_file.inviter_title"));
        if !self.invite.is_empty() {
            widgets::line(ui, &cx.say("screen.join_file.to_them_only"));
            if widgets::main_button(ui, &cx.say("screen.join_file.share_invite")) {
                let title = cx.say("screen.join_file.share_invite");
                if let Some(Err(e)) = save_code(cx, &title, "invite.txt", &self.invite) {
                    self.job.error = Some(e);
                }
            }
            if widgets::quiet_button(ui, &cx.say("screen.common.close")) {
                cx.reset(People::default());
            }
            self.job.show(cx, ui);
            return;
        }
        if self.number.is_empty() {
            if !self.job.running()
                && widgets::main_button(ui, &cx.say("screen.join_file.open_request"))
            {
                let title = cx.say("screen.join_file.open_request");
                if let Some(path) = cx.picker.open_file(&title) {
                    match read_code(&path) {
                        Ok(code) => {
                            let params = Json::obj([("join_code", Json::str(code.as_str()))]);
                            self.request = code;
                            self.job.start(cx, "check", "invite.check_code", params);
                        }
                        Err(e) => self.job.error = Some(e),
                    }
                }
            }
        } else {
            widgets::line(
                ui,
                &cx.say_with("screen.check_number.asking", &[("name", &self.name)]),
            );
            big_number(ui, &self.number);
            widgets::line(ui, &cx.say("screen.check_number.inviter"));
            widgets::line(ui, &cx.say("screen.invite.role"));
            role_choices(cx, ui, &mut self.role, self.admins_full);
            if !self.job.running() {
                match match_or_differ(cx, ui) {
                    Some(true) => {
                        let params = Json::obj([
                            ("join_code", Json::str(self.request.as_str())),
                            ("role", Json::str(self.role)),
                            ("check_number", Json::str(&self.number)),
                        ]);
                        self.job.start(cx, "invite", "invite.with_code", params);
                    }
                    Some(false) => {
                        self.number.clear();
                        self.request = Secret::default();
                        self.job.error = Some(Failed {
                            code: "code.wrong_number".into(),
                            params: no_params(),
                        });
                    }
                    None => {}
                }
            }
        }
        self.job.show(cx, ui);
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "check" {
            self.name = text(&v, "device_name");
            self.number = text(&v, "check_number");
        } else {
            self.invite = Secret::new(text(&v, "invite_code"));
            cx.refresh_status();
        }
    }

    fn leave(&mut self, _: &mut Cx) {
        self.request = Secret::default();
        self.invite = Secret::default();
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }

    fn secret(&self) -> bool {
        true
    }
}

/// Show a pairing code for a new device to take.
pub struct Invite {
    role: &'static str,
    admins_full: bool,
    invite_id: String,
    ticket: Secret,
    rows: Vec<String>,
    expires_ms: u64,
    /// Why the last code closed with nobody in.
    ended: Option<&'static str>,
    job: Job,
}

impl Invite {
    pub fn new(admins_full: bool) -> Self {
        Self {
            role: "writer",
            admins_full,
            invite_id: String::new(),
            ticket: Secret::default(),
            rows: Vec::new(),
            expires_ms: 0,
            ended: None,
            job: Job::default(),
        }
    }

    fn show_code(&mut self, cx: &mut Cx) {
        self.invite_id.clear();
        self.ended = None;
        let params = Json::obj([("role", Json::str(self.role))]);
        self.job.start(cx, "start", "invite.start", params);
    }
}

impl Screen for Invite {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.invite.title"));
        self.job.show(cx, ui);
        if self.invite_id.is_empty() {
            widgets::error(ui, self.ended.map(|key| cx.say(key)));
            widgets::line(ui, &cx.say("screen.invite.role"));
            role_choices(cx, ui, &mut self.role, self.admins_full);
            if !self.job.running() && widgets::main_button(ui, &cx.say("screen.invite.show")) {
                self.show_code(cx);
            }
        } else {
            let left = self.expires_ms.saturating_sub(format::now_ms()) / 1000;
            if left == 0 {
                widgets::line(ui, &cx.say("screen.invite.expired"));
                if widgets::main_button(ui, &cx.say("screen.invite.new_code")) {
                    self.show_code(cx);
                }
            } else {
                widgets::line(ui, &cx.say("screen.invite.scan_this"));
                widgets::qr(ui, &self.rows);
                let time = format!("{}:{:02}", left / 60, left % 60);
                widgets::note(
                    ui,
                    &cx.say_with("screen.invite.time_left", &[("time", &time)]),
                );
                widgets::note(ui, &cx.say("screen.invite.same_network"));
                if !self.ticket.is_empty()
                    && widgets::quiet_button(ui, &cx.say("screen.carry.share"))
                {
                    let title = cx.say("screen.invite.title");
                    if let Some(Err(e)) = save_code(cx, &title, "pairing-code.txt", &self.ticket) {
                        self.job.error = Some(e);
                    }
                }
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            }
            if widgets::quiet_button(ui, &cx.say("screen.invite.cancel")) {
                cx.back();
            }
        }
        if widgets::quiet_button(ui, &cx.say("screen.invite.by_file")) {
            cx.push(InviteFile::new(self.admins_full));
        }
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.invite_id = text(&v, "invite_id");
            self.ticket = Secret::new(text(&v, "ticket"));
            self.rows = texts(&v, "qr_rows");
            self.expires_ms = number(&v, "expires_ms");
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
        // The engine closed the code without anyone joining (ADR-0053).
        if name == "pair.ended" && text(params, "invite_id") == self.invite_id {
            self.invite_id.clear();
            self.ticket = Secret::default();
            self.ended = Some(match text(params, "why").as_str() {
                "expired" => "screen.invite.expired",
                "too_many" => "screen.invite.too_many",
                "wrong_number" => "error.code.wrong_number",
                _ => "error.code.refused",
            });
        }
        if name == "pair.request" && text(params, "invite_id") == self.invite_id {
            cx.push(CheckInvite {
                request: text(params, "request_id"),
                name: text(params, "device_name"),
                number: text(params, "check_number"),
                job: Job::default(),
            });
        }
    }

    fn leave(&mut self, cx: &mut Cx) {
        if !self.invite_id.is_empty() {
            let params = Json::obj([("invite_id", Json::str(&self.invite_id))]);
            cx.ask("cancel", "invite.cancel", params);
        }
        self.ticket = Secret::default();
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }

    fn secret(&self) -> bool {
        true
    }
}

/// The inviter's half of the number check.
struct CheckInvite {
    request: String,
    name: String,
    number: String,
    job: Job,
}

impl Screen for CheckInvite {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.check_number.title"));
        widgets::line(
            ui,
            &cx.say_with("screen.check_number.asking", &[("name", &self.name)]),
        );
        big_number(ui, &self.number);
        widgets::line(ui, &cx.say("screen.check_number.inviter"));
        self.job.show(cx, ui);
        if self.job.running() {
            return;
        }
        let params = Json::obj([("request_id", Json::str(&self.request))]);
        match match_or_differ(cx, ui) {
            Some(true) => self.job.start(cx, "approve", "invite.approve", params),
            Some(false) => {
                cx.ask("refuse", "invite.refuse", params);
                self.job.error = Some(Failed {
                    code: "code.wrong_number".into(),
                    params: no_params(),
                });
            }
            None => {}
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        if what == "approve" && self.job.end(answer).is_some() {
            cx.refresh_status();
            cx.reset(People::default());
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::People)
    }
}
