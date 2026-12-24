//! Records: the list, one record and a new note
//! (`apps/design/screens/05-records.md`). A picture opens in the computer's
//! own viewer. Pictures are added from a phone.

use chrono::Local;
use eframe::egui::{self, Ui};
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Failed, Screen, Tab};
use super::super::format;
use super::super::widgets;
use super::{Job, flag, list, number, text};

const PAGE: i64 = 50;
/// The longest record the engine takes, in bytes.
const MAX_TEXT: usize = 32 * 1024;
/// How much of a note the list shows.
const PREVIEW: usize = 200;

#[derive(Clone)]
struct Record {
    id: String,
    author_id: String,
    author_name: String,
    ms: u64,
    text: String,
    /// The record has a picture: the engine gives its tiny copy.
    picture: bool,
}

impl Record {
    fn read(v: &Json) -> Self {
        Self {
            id: text(v, "id"),
            author_id: text(v, "author_id"),
            author_name: text(v, "author_name"),
            ms: number(v, "ms"),
            text: text(v, "text"),
            picture: v.get("photo_path").is_some(),
        }
    }

    /// Who and when, with what is odd about either.
    fn byline(&self, cx: &Cx, removed: &[String]) -> String {
        let mut out = self.author_name.clone();
        if removed.contains(&self.author_id) {
            out = format!("{out} ({})", cx.say("screen.records.removed_person"));
        }
        if let Some(when) = format::when(self.ms, Local::now()) {
            out = format!("{out}, {when}");
        }
        if self.ms > format::now_ms() + 24 * 60 * 60 * 1000 {
            out = format!("{out}. {}", cx.say("screen.records.odd_date"));
        }
        out
    }
}

#[derive(Default)]
pub struct Records {
    records: Vec<Record>,
    next: Option<String>,
    loaded: bool,
    query: String,
    /// The person picked in the filter: id and name.
    author: Option<(String, String)>,
    people: Vec<(String, String)>,
    removed: Vec<String>,
    /// The filter changed while a page was on its way.
    again: bool,
    error: Option<Failed>,
    said: Option<String>,
}

impl Records {
    fn ask(&mut self, cx: &mut Cx, before: Option<String>) {
        let mut fields = vec![("limit".to_string(), Json::Int(PAGE))];
        if !self.query.trim().is_empty() {
            fields.push(("query".to_string(), Json::str(self.query.trim())));
        }
        if let Some((id, _)) = &self.author {
            fields.push(("author_id".to_string(), Json::str(id)));
        }
        let what = if let Some(before) = before {
            fields.push(("before".to_string(), Json::Str(before)));
            "more"
        } else {
            "records"
        };
        cx.ask(what, "records.list", Json::Obj(fields));
    }

    /// This computer's records that have not left it. The engine counts them
    /// but does not mark them (G-610), so they are taken to be its newest, as
    /// on the phone. A filtered list cannot say which those are.
    fn waiting_to_go(&self, cx: &Cx) -> Vec<&str> {
        let Some(status) = &cx.status else {
            return Vec::new();
        };
        let me = status.device_id.as_str();
        let others = self.author.as_ref().is_some_and(|(id, _)| id != me);
        if !self.query.trim().is_empty() || others {
            return Vec::new();
        }
        self.records
            .iter()
            .filter(|r| r.author_id == me)
            .take(usize::try_from(status.unsent).unwrap_or(usize::MAX))
            .map(|r| r.id.as_str())
            .collect()
    }

    fn reload(&mut self, cx: &mut Cx) {
        if cx.waiting("records") {
            self.again = true;
        } else {
            self.ask(cx, None);
        }
    }
}

impl Screen for Records {
    fn enter(&mut self, cx: &mut Cx) {
        self.said = cx.flash.take();
        self.reload(cx);
        cx.ask("people", "devices.list", Json::Obj(Vec::new()));
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        match answer {
            Err(e) => self.error = Some(e),
            Ok(v) if what == "people" => {
                let devices = list(&v, "devices");
                self.people = devices
                    .iter()
                    .map(|d| (text(d, "device_id"), text(d, "name")))
                    .collect();
                self.removed = devices
                    .iter()
                    .filter(|d| flag(d, "removed"))
                    .map(|d| text(d, "device_id"))
                    .collect();
            }
            Ok(v) => {
                let page = list(&v, "records").iter().map(Record::read);
                if what == "more" {
                    self.records.extend(page);
                } else {
                    self.records = page.collect();
                }
                self.next = v.get("next").and_then(Json::as_str).map(String::from);
                self.loaded = true;
                self.error = None;
                if std::mem::take(&mut self.again) {
                    self.ask(cx, None);
                }
            }
        }
    }

    fn event(&mut self, cx: &mut Cx, name: &str, _: &Json) {
        if name == "records.changed" {
            self.reload(cx);
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.nav.records"));
        if let Some(said) = &self.said {
            widgets::note(ui, said);
        }
        let filtered = !self.query.is_empty() || self.author.is_some();
        if !self.records.is_empty() || filtered {
            let label = cx.say("screen.records.filter_person");
            if widgets::field(ui, &cx.say("screen.records.search"), &mut self.query, 80).changed() {
                self.reload(cx);
            }
            let everyone = cx.say("screen.records.everyone");
            let chosen = self
                .author
                .as_ref()
                .map_or_else(|| everyone.clone(), |(_, name)| name.clone());
            let mut pick = None;
            egui::ComboBox::from_label(label)
                .selected_text(chosen)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.author.is_none(), everyone)
                        .clicked()
                    {
                        pick = Some(None);
                    }
                    for (id, name) in &self.people {
                        if ui.selectable_label(false, name).clicked() {
                            pick = Some(Some((id.clone(), name.clone())));
                        }
                    }
                });
            if let Some(pick) = pick {
                self.author = pick;
                self.reload(cx);
            }
        }
        widgets::error(ui, self.error.as_ref().map(|e| cx.failed(e)));
        let may_write = cx.status.as_ref().is_some_and(|s| s.role != "reader");
        if may_write {
            if widgets::main_button(ui, &cx.say("screen.records.add_note")) {
                cx.push(AddNote::default());
            }
        } else {
            widgets::note(ui, &cx.say("screen.records.look_only"));
        }
        if !self.loaded {
            widgets::note(ui, &cx.say("screen.common.checking"));
            return;
        }
        if self.records.is_empty() {
            if filtered {
                widgets::line(ui, &cx.say("screen.records.nothing_found"));
                if widgets::quiet_button(ui, &cx.say("screen.records.clear_search")) {
                    self.query.clear();
                    self.author = None;
                    self.reload(cx);
                }
            } else {
                widgets::line(ui, &cx.say("screen.records.empty"));
                widgets::note(ui, &cx.say("screen.records.empty_about"));
            }
            return;
        }
        let waiting = self.waiting_to_go(cx);
        let mut open = None;
        for record in &self.records {
            let mut preview: String = record.text.chars().take(PREVIEW).collect();
            if preview.len() < record.text.len() {
                preview.push_str("...");
            }
            let mut byline = record.byline(cx, &self.removed);
            if record.picture {
                byline = format!("{byline}. {}", cx.say("screen.add_photo.untitled"));
            }
            if waiting.contains(&record.id.as_str()) {
                byline = format!("{byline}. {}", cx.say("screen.records.not_sent"));
            }
            if widgets::choice(ui, &preview, &byline, false) {
                open = Some(record.clone());
            }
        }
        if let Some(record) = open {
            let byline = record.byline(cx, &self.removed);
            cx.push(RecordView {
                record,
                byline,
                job: Job::default(),
                later: false,
            });
        }
        if let Some(next) = self.next.clone()
            && !cx.waiting("more")
            && widgets::quiet_button(ui, &cx.say("screen.records.more"))
        {
            self.ask(cx, Some(next));
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Records)
    }
}

struct RecordView {
    record: Record,
    byline: String,
    /// Getting the picture.
    job: Job,
    /// The whole picture has not reached a shared place yet.
    later: bool,
}

impl Screen for RecordView {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::card(ui, |ui| widgets::line(ui, &self.record.text));
        widgets::note(ui, &self.byline);
        if self.record.picture {
            if self.later {
                widgets::note(ui, &cx.say("screen.records.photo_later"));
            }
            self.job.show(cx, ui);
            if !self.job.running()
                && widgets::quiet_button(ui, &cx.say("screen.record.fetch_photo"))
            {
                self.later = false;
                let params = Json::obj([("id", Json::str(self.record.id.clone()))]);
                self.job.start(cx, "photo", "records.photo", params);
            }
        }
        if cx.status.as_ref().is_some_and(|s| s.role != "reader")
            && widgets::quiet_button(ui, &cx.say("screen.record.correct"))
        {
            cx.replace(AddNote::correcting(self.record.clone()));
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            // Not there yet is not a fault.
            if self
                .job
                .error
                .as_ref()
                .is_some_and(|f| f.code == "file.not_found")
            {
                self.job.error = None;
                self.later = true;
            }
            return;
        };
        if !cx.picker.show(std::path::Path::new(&text(&v, "path"))) {
            self.job.error = Some(Failed {
                code: "file.not_allowed".into(),
                params: Json::Obj(Vec::new()),
            });
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Records)
    }
}

/// A new record that says what it corrects. There is no link between the two
/// yet (G-611), so the old first line is quoted. The Android app writes the
/// same words.
fn correction(label: &str, old: &str, day: &str, text: &str) -> String {
    let line = old.lines().next().unwrap_or_default();
    let mut quote: String = line.chars().take(60).collect();
    if quote.len() < line.len() {
        quote = format!("{}…", quote.trim_end());
    }
    let what = if quote.is_empty() {
        day.to_string()
    } else {
        format!("{day} “{quote}”")
    };
    format!("{label}: {what}\n{text}")
}

#[derive(Default)]
struct AddNote {
    /// The record this one puts right, with the new text.
    correcting: Option<(Record, String)>,
    kept: bool,
    job: Job,
}

impl AddNote {
    fn correcting(old: Record) -> Self {
        Self {
            correcting: Some((old, String::new())),
            ..Self::default()
        }
    }
}

impl Screen for AddNote {
    fn enter(&mut self, cx: &mut Cx) {
        self.kept = self.correcting.is_none() && !cx.draft.is_empty();
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        let title = if self.correcting.is_some() {
            "screen.add_note.correcting"
        } else {
            "screen.add_note.title"
        };
        widgets::title(ui, &cx.say(title));
        if self.kept {
            widgets::note(ui, &cx.say("screen.add_note.draft"));
        }
        if let Some((old, _)) = &self.correcting {
            widgets::card(ui, |ui| widgets::line(ui, &old.text));
            widgets::note(ui, &cx.say("screen.add_note.correct_about"));
        }
        let label = cx.say("screen.add_note.label");
        let written = match &mut self.correcting {
            Some((_, text)) => text,
            None => &mut cx.draft,
        };
        widgets::area(ui, &label, written);
        // A correction says which record it puts right, the way the phone
        // writes it (G-611).
        let full = match &self.correcting {
            Some((old, text)) => correction(
                &cx.say("screen.record.correction"),
                &old.text,
                &format::date(old.ms),
                text.trim(),
            ),
            None => cx.draft.trim().to_string(),
        };
        let written = match &self.correcting {
            Some((_, text)) => text.trim(),
            None => cx.draft.trim(),
        };
        let too_long = full.len() > MAX_TEXT;
        if too_long {
            widgets::error(ui, Some(cx.say("screen.add_note.too_long")));
        }
        let ready = !written.is_empty() && !too_long;
        self.job.show(cx, ui);
        if !self.job.running()
            && widgets::main_button_if(ui, ready, &cx.say("screen.add_note.save"))
        {
            let params = Json::obj([("text", Json::Str(full))]);
            self.job.start(cx, "add", "records.add", params);
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        if self.job.end(answer).is_some() {
            if self.correcting.is_none() {
                cx.draft.clear();
            }
            let away = cx.status.as_ref().is_some_and(|s| !s.keeper_reachable);
            let mut said = cx.say("screen.add_note.saved");
            if away {
                said = format!("{said}. {}", cx.say("screen.add_note.will_send"));
            }
            cx.flash = Some(said);
            cx.refresh_status();
            cx.back();
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::Records)
    }
}
