//! Records by file, with no network at all (`apps/design/screens/09-carry.md`).

use chrono::Local;
use eframe::egui::Ui;
use kibiina_engine::json::Json;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::widgets;
use super::{Job, number};

/// Chat apps refuse files over about this.
const LARGE: u64 = 16_000_000;

#[derive(Default)]
pub struct Carry {
    name: String,
    said: Vec<String>,
    job: Job,
}

/// The circle's name and today, as a file name any computer takes.
fn file_name(circle: &str, date: &str) -> String {
    let safe: String = circle
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let safe = safe.trim_matches('-');
    let safe = if safe.is_empty() { "kibiina" } else { safe };
    format!("{safe}-{date}.circle")
}

impl Screen for Carry {
    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.carry.title"));
        widgets::line(ui, &cx.say("screen.carry.about"));
        for line in &self.said {
            widgets::line(ui, line);
        }
        self.job.show(cx, ui);
        if self.job.running() {
            return;
        }
        if widgets::main_button(ui, &cx.say("screen.carry.save")) {
            let circle = cx
                .status
                .as_ref()
                .map(|s| s.circle_name.clone())
                .unwrap_or_default();
            let name = file_name(&circle, &Local::now().format("%Y-%m-%d").to_string());
            let title = cx.say("screen.carry.save");
            if let Some(to) = cx.picker.save_file(&title, &name) {
                self.name = to.file_name().unwrap_or_default().to_string_lossy().into();
                self.said.clear();
                let params = Json::obj([("to", Json::str(to.to_string_lossy()))]);
                self.job.start(cx, "save", "transfer.export", params);
            }
        }
        if widgets::quiet_button(ui, &cx.say("screen.scan.file")) {
            let title = cx.say("screen.scan.file");
            if let Some(from) = cx.picker.open_file(&title) {
                self.said.clear();
                let params = Json::obj([("from", Json::str(from.to_string_lossy()))]);
                self.job.start(cx, "open", "transfer.import", params);
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, what: &'static str, answer: Answer) {
        let Some(v) = self.job.end(answer) else {
            return;
        };
        if what == "save" {
            self.said = vec![cx.say_with("screen.carry.saved", &[("name", &self.name)])];
            if number(&v, "bytes") > LARGE {
                self.said.push(cx.say("screen.carry.large"));
            }
        } else {
            let new = number(&v, "new_records");
            self.said = vec![if new == 0 {
                cx.say("screen.carry.nothing_new")
            } else {
                cx.say_with("screen.carry.got", &[("count", &new.to_string())])
            }];
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circle_name_makes_a_safe_file_name() {
        assert_eq!(
            file_name("Our farm/..", "2026-01-02"),
            "Our-farm-2026-01-02.circle"
        );
        assert_eq!(file_name("///", "2026-01-02"), "kibiina-2026-01-02.circle");
    }
}
