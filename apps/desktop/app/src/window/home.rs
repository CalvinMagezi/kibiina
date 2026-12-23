//! Home: are my records safe? One sentence, one button, then the facts
//! (`apps/design/screens/04-home.md`).

use std::collections::BTreeSet;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use eframe::egui::{self, Ui};
use kibiina_desktop_core::sentence::{self, Fix, Mark, Status};
use kibiina_desktop_core::words;
use kibiina_engine::json::Json;

use super::Window;
use super::link::Tag;
use super::theme::{self, Palette};
use super::widgets;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// "14:05" today, "23/12 14:05" before.
pub fn when(ms: u64, now: DateTime<Local>) -> Option<String> {
    let then = DateTime::from_timestamp_millis(i64::try_from(ms).ok()?)?.with_timezone(&Local);
    let format = if then.date_naive() == now.date_naive() {
        "%H:%M"
    } else {
        "%d/%m %H:%M"
    };
    Some(then.format(format).to_string())
}

/// Sizes as the screens say them: one decimal at most.
pub fn size(bytes: u64) -> String {
    let (unit, one) = match bytes {
        0..1_000_000 => ("KB", 1_000.0),
        1_000_000..1_000_000_000 => ("MB", 1_000_000.0),
        _ => ("GB", 1_000_000_000.0),
    };
    let n = (bytes as f64 / one * 10.0).round() / 10.0;
    format!("{n} {unit}")
}

pub(super) fn show(w: &mut Window, ui: &mut Ui) {
    let p = Palette::now(ui);
    if w.told.key_lost {
        state(
            ui,
            Mark::Act,
            &words::error(w.told.lang, "engine.bad_key", &[]),
        );
        return;
    }
    let Some(status) = w.status.clone() else {
        ui.label(egui::RichText::new(w.say("screen.common.checking")).color(p.muted));
        if let Some(code) = w.error.clone() {
            state(ui, Mark::Act, &words::error(w.told.lang, &code, &[]));
        }
        return;
    };
    if !status.has_circle {
        widgets::logo(ui);
        ui.label(egui::RichText::new(w.say("screen.welcome.line")).size(theme::HEADING));
        return;
    }
    widgets::title(ui, &status.circle_name);
    if status.paused {
        widgets::card(ui, |ui| {
            ui.label(w.say("screen.home.paused"));
            if widgets::quiet_button(ui, &w.say("screen.home.resume")) {
                w.link.ask("sync.resume", Json::Obj(Vec::new()), Tag::Other);
            }
        });
    }
    let headline = sentence::headline(&status, &BTreeSet::new(), w.told.unsent_since_ms, now_ms());
    state(ui, headline.mark, &w.say(headline.key));
    let sending = w.link.client.is_waiting_for(&Tag::Send);
    if headline.fix == Some(Fix::SendNow)
        && !sending
        && widgets::main_button(ui, &w.say(Fix::SendNow.key()))
    {
        send_now(w);
    }
    if let Some(code) = w.error.clone() {
        ui.label(egui::RichText::new(words::error(w.told.lang, &code, &[])).color(p.danger));
    }
    facts(w, ui, &status);
    if sending {
        ui.spinner();
    } else if headline.fix != Some(Fix::SendNow)
        && widgets::quiet_button(ui, &w.say(Fix::SendNow.key()))
    {
        send_now(w);
    }
    settings(w, ui);
}

fn send_now(w: &mut Window) {
    w.error = None;
    w.link.ask("sync.now", Json::Obj(Vec::new()), Tag::Send);
}

fn state(ui: &mut Ui, mark: Mark, sentence: &str) {
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            widgets::state_icon(ui, mark);
            ui.add(egui::Label::new(egui::RichText::new(sentence).size(theme::HEADING)).wrap());
        });
    });
}

fn facts(w: &Window, ui: &mut Ui, s: &Status) {
    let lang = w.told.lang;
    let count = |n: u64| n.to_string();
    widgets::card(ui, |ui| {
        let last = s
            .last_sync_ms
            .and_then(|ms| when(ms, Local::now()))
            .unwrap_or_else(|| w.say("screen.common.never"));
        widgets::fact(ui, &w.say("screen.home.last_sent"), &last);
        let waiting = if s.unsent == 0 {
            w.say("screen.home.none_waiting")
        } else {
            count(s.unsent)
        };
        widgets::fact(ui, &w.say("screen.home.waiting_count"), &waiting);
        let copies = words::say(
            lang,
            "screen.home.copies_value",
            &[("copies", &count(s.copies)), ("places", &count(s.places))],
        );
        widgets::fact(ui, &w.say("screen.home.copies"), &copies);
        if s.role == "admin" {
            let tested = s
                .words_tested_ms
                .and_then(|ms| when(ms, Local::now()))
                .unwrap_or_else(|| w.say("screen.common.never"));
            widgets::fact(ui, &w.say("screen.home.words_tested"), &tested);
        }
        // The engine does not yet say the keeper's name (G-581), so the words
        // go without it.
        let keeper = if !s.keeper_linked {
            w.say("screen.home.keeper_none")
        } else {
            let key = if s.keeper_reachable {
                "screen.home.keeper_ok"
            } else {
                "screen.home.keeper_away"
            };
            capital(words::say(lang, key, &[("name", "")]).trim_start_matches([',', ' ']))
        };
        widgets::fact(ui, &w.say("screen.home.keeper"), &keeper);
        widgets::fact(
            ui,
            &w.say("screen.home.data_today"),
            &size(s.data_today_bytes),
        );
    });
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The two choices the shell itself needs. The More screen holds the rest.
fn settings(w: &mut Window, ui: &mut Ui) {
    widgets::card(ui, |ui| {
        if w.told.may_autostart {
            let mut on = w.told.autostart;
            let label = w.say("screen.keep_running.start_at_login");
            if ui.checkbox(&mut on, label).changed() {
                w.told.autostart = on;
                w.link.tell("set_autostart", vec![("on", Json::Bool(on))]);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(w.say("screen.more.language"));
            for (lang, name) in [
                (words::Lang::En, "screen.language.english"),
                (words::Lang::Lg, "screen.language.luganda"),
            ] {
                let chosen = w.told.lang == lang;
                if ui.selectable_label(chosen, w.say(name)).clicked() && !chosen {
                    w.told.lang = lang;
                    w.link
                        .tell("set_lang", vec![("lang", Json::str(lang.code()))]);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_read_plainly() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(18_400), "18.4 KB");
        assert_eq!(size(2_500_000), "2.5 MB");
        assert_eq!(size(1_000_000_000), "1 GB");
        let now = Local::now();
        let today = when(now.timestamp_millis() as u64, now).unwrap();
        assert_eq!(today.len(), 5);
        let before = when(now.timestamp_millis() as u64 - 40 * 86_400_000, now).unwrap();
        assert_eq!(before.len(), 11);
    }
}
