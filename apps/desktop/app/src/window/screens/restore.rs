//! Getting records back from the eight words
//! (`apps/design/screens/03-restore.md`).

use eframe::egui::Ui;
use kibiina_desktop_core::prefs::Step;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen};
use super::super::format;
use super::super::widgets;
use super::words::{Secret, WordEntry};
use super::{Job, Place, number, people};

/// Another device restoring is offered to be taken over after this long.
const TAKE_OVER_MS: u64 = 2 * 60 * 1000;

pub struct Words {
    device: String,
    entry: WordEntry,
}

impl Words {
    pub fn new(device: String) -> Self {
        Self {
            device,
            entry: WordEntry::all(),
        }
    }
}

impl Screen for Words {
    fn enter(&mut self, cx: &mut Cx) {
        cx.need_word_list();
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.restore_words.title"));
        widgets::line(ui, &cx.say("screen.restore_words.why"));
        self.entry.ui(cx, ui);
        let words = self.entry.resolved(&cx.word_list);
        if widgets::main_button_if(ui, words.is_some(), &cx.say("screen.common.continue"))
            && let Some(words) = words
        {
            cx.push(From {
                device: self.device.clone(),
                words,
                link: Secret::default(),
            });
        }
    }

    fn leave(&mut self, cx: &mut Cx) {
        self.entry.clear(cx);
    }

    fn secret(&self) -> bool {
        true
    }
}

/// Where the records are.
struct From {
    device: String,
    words: Vec<Secret>,
    link: Secret,
}

impl From {
    fn go(&self, cx: &mut Cx, source: &'static str, key: &str, value: &str) {
        cx.push(Running {
            device: self.device.clone(),
            words: self.words.clone(),
            source,
            place: (key.to_string(), Secret::new(value.to_string())),
            take_over: false,
            since_ms: format::now_ms(),
            job: Job::default(),
        });
    }
}

impl Screen for From {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.restore_from.title"));
        widgets::field(
            ui,
            &cx.say("screen.restore_from.type_address"),
            &mut self.link,
            2048,
        );
        if !self.link.trim().is_empty()
            && widgets::main_button(ui, &cx.say("screen.common.continue"))
        {
            let link = Secret::new(self.link.trim().to_string());
            self.go(cx, "keeper", "link", &link);
        }
        if widgets::choice(ui, &cx.say("screen.restore_from.folder"), "", false) {
            let title = cx.say("screen.restore_from.folder");
            if let Some(path) = cx.picker.folder(&title) {
                self.go(cx, "folder", "path", &path.to_string_lossy());
            }
        }
        let about = cx.say("screen.restore_from.one_at_a_time");
        if widgets::choice(ui, &cx.say("screen.restore_from.file"), &about, false) {
            let title = cx.say("screen.restore_from.file");
            if let Some(path) = cx.picker.open_file(&title) {
                self.go(cx, "file", "path", &path.to_string_lossy());
            }
        }
        widgets::note(ui, &cx.say("screen.common.same_network"));
    }

    fn leave(&mut self, _: &mut Cx) {
        self.words.clear();
        self.link = Secret::default();
    }

    fn secret(&self) -> bool {
        true
    }
}

struct Running {
    device: String,
    words: Vec<Secret>,
    source: &'static str,
    /// The `link` or `path` param.
    place: (String, Secret),
    take_over: bool,
    since_ms: u64,
    job: Job,
}

impl Running {
    fn start(&mut self, cx: &mut Cx) {
        let words = self.words.iter().map(|w| Json::str(w.as_str())).collect();
        let mut fields = vec![
            ("words".to_string(), Json::Arr(words)),
            ("source".to_string(), Json::str(self.source)),
            (self.place.0.clone(), Json::str(self.place.1.as_str())),
            ("device_name".to_string(), Json::str(&self.device)),
        ];
        if self.take_over {
            fields.push(("take_over".to_string(), Json::Bool(true)));
        }
        self.since_ms = format::now_ms();
        self.job
            .start(cx, "restore", "restore.start", Json::Obj(fields));
    }
}

impl Screen for Running {
    fn enter(&mut self, cx: &mut Cx) {
        if self.job.request.is_none() && self.job.error.is_none() {
            self.start(cx);
        }
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.restore_progress.title"));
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
        let Some(code) = self.job.error.as_ref().map(|e| e.code.clone()) else {
            return;
        };
        match code.as_str() {
            // Back to the words, still filled in.
            "words.wrong" | "words.unknown" | "words.replaced" => {
                if widgets::main_button(ui, &cx.say("screen.common.back")) {
                    cx.back();
                    cx.back();
                }
            }
            "restore.turn_taken" if format::now_ms() - self.since_ms < TAKE_OVER_MS => {
                widgets::line(ui, &cx.say("screen.restore_progress.busy"));
                if widgets::main_button(ui, &cx.say("screen.restore_progress.busy_wait")) {
                    self.start(cx);
                }
            }
            "restore.turn_taken" => {
                widgets::line(ui, &cx.say("screen.restore_progress.take_over_warning"));
                if widgets::main_button(ui, &cx.say("screen.restore_progress.take_over")) {
                    self.take_over = true;
                    self.start(cx);
                }
            }
            _ => {
                widgets::line(ui, &cx.say("screen.restore_progress.stopped"));
                if widgets::main_button(ui, &cx.say("screen.restore_progress.resume")) {
                    self.start(cx);
                }
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            cx.refresh_status();
            cx.reset(Done {
                records: number(&v, "records"),
                newest_ms: v.get("newest_ms").map(|_| number(&v, "newest_ms")),
                from_file: self.source == "file",
            });
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn leave(&mut self, cx: &mut Cx) {
        if let Some(id) = self.job.request {
            cx.cancel(id);
        }
        self.words.clear();
    }

    fn can_go_back(&self) -> bool {
        !self.job.running()
    }
}

struct Done {
    records: u64,
    newest_ms: Option<u64>,
    from_file: bool,
}

impl Screen for Done {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::state_icon(ui, kibiina_desktop_core::sentence::Mark::Fine);
        widgets::title(ui, &cx.say("screen.restore_done.title"));
        let count = self.records.to_string();
        widgets::line(
            ui,
            &cx.say_with("screen.restore_done.count", &[("count", &count)]),
        );
        if let Some(ms) = self.newest_ms {
            let date = format::date(ms);
            widgets::line(
                ui,
                &cx.say_with("screen.restore_done.newest", &[("date", &date)]),
            );
            widgets::note(ui, &cx.say("screen.restore_done.older_warning"));
        }
        if self.from_file {
            widgets::note(ui, &cx.say("screen.restore_done.no_pictures"));
        }
        if cx
            .status
            .as_ref()
            .is_some_and(|s| s.keeper_linked && !s.keeper_reachable)
        {
            widgets::note(ui, &cx.say("screen.restore_done.keeper_unknown"));
        }
        if widgets::main_button(ui, &cx.say("screen.restore_done.remove_lost")) {
            cx.set_step(Some(Step::Place));
            cx.push(people::Lost::default());
        }
        if widgets::quiet_button(ui, &cx.say("screen.restore_done.later")) {
            cx.set_step(Some(Step::Place));
            cx.reset(Place::default());
        }
    }

    fn can_go_back(&self) -> bool {
        false
    }
}
