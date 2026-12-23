//! The eight words: showing them, checking them, testing them and making new
//! ones. They are held in memory only, wiped when the screen goes, never
//! written to a file and never put on the clipboard by the app.

use std::hash::{BuildHasher, RandomState};

use eframe::egui::{self, Ui};
use kibiina_desktop_core::prefs::Step;
use kibiina_engine::json::Json;
use zeroize::Zeroizing;

use super::super::app::{Answer, Cx, Screen, Tab};
use super::super::theme;
use super::super::widgets;
use super::{Job, Place, flag, no_params, texts};

pub type Secret = Zeroizing<String>;

pub const WORDS: usize = 8;

/// Boxes for some of the words, each with suggestions from the list.
pub struct WordEntry {
    /// Which word each box is for, from 1.
    numbers: Vec<usize>,
    values: Vec<Secret>,
    ids: Vec<egui::Id>,
    label: &'static str,
}

/// The word a box holds: written whole, or by its first four letters.
pub fn word_of<'a>(list: &'a [String], typed: &str) -> Option<&'a str> {
    let typed = typed.trim().to_lowercase();
    if let Some(exact) = list.iter().find(|w| **w == typed) {
        return Some(exact);
    }
    if typed.chars().count() < 4 {
        return None;
    }
    let mut starting = list.iter().filter(|w| w.starts_with(&typed));
    let first = starting.next()?;
    starting.next().is_none().then_some(first)
}

impl WordEntry {
    pub fn new(numbers: Vec<usize>, label: &'static str) -> Self {
        let values = numbers.iter().map(|_| Secret::default()).collect();
        Self {
            ids: Vec::new(),
            values,
            numbers,
            label,
        }
    }

    pub fn all() -> Self {
        Self::new((1..=WORDS).collect(), "screen.restore_words.word_n")
    }

    /// Every box as a word of the list, when they all are.
    pub fn resolved(&self, list: &[String]) -> Option<Vec<Secret>> {
        self.values
            .iter()
            .map(|v| word_of(list, v).map(|w| Secret::new(w.to_string())))
            .collect()
    }

    pub fn ui(&mut self, cx: &Cx, ui: &mut Ui) {
        self.ids.clear();
        for (number, value) in self.numbers.iter().zip(&mut self.values) {
            let label = cx.say_with(self.label, &[("number", &number.to_string())]);
            let response = widgets::field(ui, &label, value, 16);
            self.ids.push(response.id);
            // One word to a box, even when more are pasted.
            if value.trim().contains(char::is_whitespace) {
                *value = Secret::new(value.split_whitespace().next().unwrap_or("").to_string());
            }
            let typed = value.trim().to_lowercase();
            if typed.is_empty() {
                continue;
            }
            let near: Vec<&String> = cx
                .word_list
                .iter()
                .filter(|w| w.starts_with(&typed) && **w != typed)
                .take(4)
                .collect();
            if response.has_focus() || response.lost_focus() {
                ui.horizontal_wrapped(|ui| {
                    for word in &near {
                        if ui.button(word.as_str()).clicked() {
                            *value = Secret::new((*word).clone());
                        }
                    }
                });
            }
            if !cx.word_list.is_empty()
                && near.is_empty()
                && word_of(&cx.word_list, value).is_none()
            {
                widgets::note(ui, &cx.say("screen.words_check.not_a_word"));
            }
        }
        widgets::note(ui, &cx.say("screen.words_check.english"));
    }

    /// Empty the boxes and drop what egui remembers of them.
    pub fn clear(&mut self, cx: &mut Cx) {
        for v in &mut self.values {
            *v = Secret::default();
        }
        cx.forget.append(&mut self.ids);
    }
}

/// Where the words screens go when they are done.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum After {
    FirstRun,
    Settings,
}

impl After {
    /// What the tray remembers while these words are not yet on paper.
    fn step(self) -> Step {
        match self {
            After::FirstRun => Step::Words,
            After::Settings => Step::NewWords,
        }
    }

    fn next(self, cx: &mut Cx) {
        match self {
            After::FirstRun => {
                cx.set_step(Some(Step::Place));
                cx.reset(Place::default());
            }
            After::Settings => {
                cx.set_step(None);
                cx.back();
            }
        }
    }
}

pub struct WordsShow {
    words: Vec<Secret>,
    after: After,
    /// The words shown before are gone, so these are new.
    replaced: bool,
    job: Job,
}

impl WordsShow {
    fn with(words: Vec<String>, after: After, replaced: bool) -> Self {
        Self {
            words: words.into_iter().map(Secret::new).collect(),
            after,
            replaced,
            job: Job::default(),
        }
    }

    pub fn first(words: Vec<String>) -> Self {
        Self::with(words, After::FirstRun, false)
    }

    /// First run again, after the window closed on the words.
    pub fn again() -> Self {
        Self::with(Vec::new(), After::FirstRun, true)
    }

    /// "Make new words", from More or after a lost phone.
    pub fn renewed() -> Self {
        Self::with(Vec::new(), After::Settings, false)
    }

    /// New words again, after the window closed on them: the paper has none.
    pub fn renewed_again() -> Self {
        Self::with(Vec::new(), After::Settings, true)
    }
}

impl Screen for WordsShow {
    fn enter(&mut self, cx: &mut Cx) {
        cx.need_word_list();
        if self.words.is_empty() && !self.job.running() {
            cx.set_step(Some(self.after.step()));
            self.job.start(cx, "new", "words.new", no_params());
        }
    }

    fn reply(&mut self, _: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.words = texts(&v, "words").into_iter().map(Secret::new).collect();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.words_show.title"));
        if self.replaced {
            widgets::line(ui, &cx.say("screen.words_show.gone"));
        }
        self.job.show(cx, ui);
        if self.words.is_empty() {
            if self.job.error.is_some()
                && widgets::main_button(ui, &cx.say("screen.common.try_again"))
            {
                self.job.start(cx, "new", "words.new", no_params());
            }
            return;
        }
        widgets::line(ui, &cx.say("screen.words_show.why"));
        widgets::line(ui, &cx.say("screen.words_show.write"));
        widgets::card(ui, |ui| {
            for (i, word) in self.words.iter().enumerate() {
                let line = format!("{}.  {}", i + 1, word.as_str());
                ui.label(egui::RichText::new(line).size(theme::TITLE));
            }
        });
        widgets::note(ui, &cx.say("screen.words_show.keep_apart"));
        if self.after == After::Settings {
            widgets::note(ui, &cx.say("screen.words.send_first"));
        }
        if widgets::main_button(ui, &cx.say("screen.words_show.done")) {
            let words = std::mem::take(&mut self.words);
            cx.replace(WordsCheck::new(words, self.after));
        }
    }

    fn secret(&self) -> bool {
        true
    }

    fn can_go_back(&self) -> bool {
        false
    }
}

/// Three of the eight, picked afresh each time.
pub struct WordsCheck {
    words: Vec<Secret>,
    after: After,
    numbers: Vec<usize>,
    entry: WordEntry,
    wrong: bool,
    skipping: bool,
}

/// Three different numbers from 1 to 8. Only which boxes are asked for, so the
/// standard library's random seed is enough.
fn three() -> Vec<usize> {
    let mut all: Vec<usize> = (1..=WORDS).collect();
    let mut seed = RandomState::new().hash_one(0u8);
    let mut out: Vec<usize> = (0..3)
        .map(|_| {
            let i = (seed % all.len() as u64) as usize;
            seed /= all.len() as u64;
            all.remove(i)
        })
        .collect();
    out.sort_unstable();
    out
}

impl WordsCheck {
    fn new(words: Vec<Secret>, after: After) -> Self {
        let numbers = three();
        Self {
            entry: WordEntry::new(numbers.clone(), "screen.words_check.word_n"),
            numbers,
            words,
            after,
            wrong: false,
            skipping: false,
        }
    }

    fn right(&self, list: &[String]) -> bool {
        self.entry.resolved(list).is_some_and(|typed| {
            self.numbers
                .iter()
                .zip(typed)
                .all(|(n, word)| self.words.get(n - 1) == Some(&word))
        })
    }
}

impl Screen for WordsCheck {
    fn enter(&mut self, cx: &mut Cx) {
        cx.need_word_list();
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.words_check.title"));
        widgets::line(ui, &cx.say("screen.words_check.why"));
        self.entry.ui(cx, ui);
        if self.wrong {
            widgets::error(ui, Some(cx.say("screen.words_check.wrong")));
            if widgets::quiet_button(ui, &cx.say("screen.common.back")) {
                let words = std::mem::take(&mut self.words);
                let mut shown = WordsShow::with(Vec::new(), self.after, false);
                shown.words = words;
                cx.replace(shown);
            }
        }
        if widgets::main_button(ui, &cx.say("screen.common.continue")) {
            if self.right(&cx.word_list) {
                cx.ask("confirmed", "words.confirmed", no_params());
            } else {
                self.wrong = true;
            }
        }
        if widgets::quiet_button(ui, &cx.say("screen.words_check.skip")) {
            self.skipping = true;
        }
        if self.skipping {
            let answer = widgets::ask(
                ui.ctx(),
                &cx.say("screen.words_check.skip_title"),
                Some(&cx.say("screen.words_check.skip_body")),
                &cx.say("screen.common.cancel"),
                Some(&cx.say("screen.words_check.skip_confirm")),
            );
            match answer {
                Some(true) => self.skipping = false,
                Some(false) => self.after.next(cx),
                None => {}
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, _: Answer) {
        cx.refresh_status();
        self.after.next(cx);
    }

    fn leave(&mut self, cx: &mut Cx) {
        self.words.clear();
        self.entry.clear(cx);
    }

    fn secret(&self) -> bool {
        true
    }

    fn can_go_back(&self) -> bool {
        false
    }
}

/// "My eight words" in More.
pub struct WordsMenu {
    testing: Option<WordEntry>,
    renewing: bool,
    job: Job,
    result: Option<bool>,
}

impl WordsMenu {
    pub fn new() -> Self {
        Self {
            testing: None,
            renewing: false,
            job: Job::default(),
            result: None,
        }
    }
}

impl Screen for WordsMenu {
    fn enter(&mut self, cx: &mut Cx) {
        cx.need_word_list();
    }

    fn ui(&mut self, cx: &mut Cx, ui: &mut Ui) {
        widgets::title(ui, &cx.say("screen.more.words"));
        if !cx.is_admin() {
            widgets::line(ui, &cx.say("screen.words.not_yours"));
            return;
        }
        match self.result {
            Some(true) => widgets::line(ui, &cx.say("screen.words.passed")),
            Some(false) => widgets::error(ui, Some(cx.say("screen.words.differs"))),
            None => {}
        }
        self.job.show(cx, ui);
        if let Some(entry) = &mut self.testing {
            entry.ui(cx, ui);
            let words = entry.resolved(&cx.word_list);
            if !self.job.running()
                && widgets::main_button_if(ui, words.is_some(), &cx.say("screen.words.test"))
                && let Some(words) = words
            {
                self.result = None;
                let list = words.iter().map(|w| Json::str(w.as_str())).collect();
                let params = Json::obj([("words", Json::Arr(list))]);
                self.job.start(cx, "test", "words.test", params);
            }
            return;
        }
        if widgets::main_button(ui, &cx.say("screen.words.test")) {
            self.testing = Some(WordEntry::all());
        }
        if widgets::quiet_button(ui, &cx.say("screen.words.new")) {
            self.renewing = true;
        }
        if self.renewing {
            match widgets::ask(
                ui.ctx(),
                &cx.say("screen.words.new_title"),
                Some(&cx.say("screen.words.new_body")),
                &cx.say("screen.common.cancel"),
                Some(&cx.say("screen.words.new_do")),
            ) {
                Some(true) => self.renewing = false,
                Some(false) => {
                    self.renewing = false;
                    cx.push(WordsShow::renewed());
                }
                None => {}
            }
        }
    }

    fn reply(&mut self, cx: &mut Cx, _: &'static str, answer: Answer) {
        if let Some(v) = self.job.end(answer) {
            self.result = Some(flag(&v, "passed"));
            if let Some(mut entry) = self.testing.take() {
                entry.clear(cx);
            }
            cx.refresh_status();
        }
    }

    fn event(&mut self, _: &mut Cx, name: &str, params: &Json) {
        self.job.event(name, params);
    }

    fn leave(&mut self, cx: &mut Cx) {
        if let Some(mut entry) = self.testing.take() {
            entry.clear(cx);
        }
    }

    fn tab(&self) -> Option<Tab> {
        Some(Tab::More)
    }

    fn secret(&self) -> bool {
        self.testing.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_letters_name_a_word_and_three_numbers_differ() {
        let list: Vec<String> = ["able", "about", "above", "absent"]
            .map(String::from)
            .to_vec();
        assert_eq!(word_of(&list, "abse"), Some("absent"));
        assert_eq!(word_of(&list, "Able "), Some("able"));
        assert_eq!(word_of(&list, "abo"), None);
        assert_eq!(word_of(&list, "abov"), Some("above"));
        assert_eq!(word_of(&list, "zzzz"), None);
        for _ in 0..50 {
            let n = three();
            assert!(n.len() == 3 && n[0] < n[1] && n[1] < n[2] && n[2] <= WORDS);
        }
    }
}
