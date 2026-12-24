//! The screens, driven by their labels with no window, against the fake engine.
//! The tray's side of the pipe is played here too.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{self, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kibiina_crypto::recovery::TEST_ONLY_WEAK;
use kibiina_desktop_core::engine::Engine;
use kibiina_desktop_core::words;
use kibiina_engine::fake::{Fake, scenario};
use kibiina_engine::json::Json;
use kibiina_engine::serve::Options;

use super::app::App;
use super::picker::Picker;
use super::{fonts, theme};

/// Answers the system's file windows from a list, and keeps what the browser
/// was asked to open.
struct Picks(Rc<RefCell<VecDeque<PathBuf>>>, Rc<RefCell<Vec<String>>>);

impl Picker for Picks {
    fn folder(&mut self, _: &str) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }

    fn open_file(&mut self, _: &str) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }

    fn save_file(&mut self, _: &str, _: &str) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }

    fn show(&mut self, file: &std::path::Path) -> bool {
        self.1.borrow_mut().push(file.display().to_string());
        true
    }

    fn browse(&mut self, url: &str) -> bool {
        self.1.borrow_mut().push(url.to_string());
        true
    }
}

enum Side {
    Fake(Box<Fake>),
    /// The engine itself, in this process, over its pipes.
    Real {
        engine: Engine,
        said: Receiver<Option<String>>,
    },
}

/// Send one line and read until its answer, handing back every line said.
fn exchange(engine: &mut Engine, said: &Receiver<Option<String>>, line: &str) -> Vec<String> {
    let id = |l: &str, key: &str| Json::parse(l).ok()?.get(key).and_then(Json::as_int);
    let want = id(line, "id");
    engine.send(line);
    let mut out = Vec::new();
    loop {
        let got = said
            .recv_timeout(Duration::from_secs(60))
            .expect("the engine did not answer")
            .expect("the engine stopped");
        let answered = id(&got, "re") == want;
        out.push(got);
        if answered {
            return out;
        }
    }
}

struct World {
    app: App,
    engine: Side,
    /// Every line the engine said.
    heard: Vec<Json>,
    /// What the tray would say when the window is ready.
    prefs: String,
    /// Every engine request, in order.
    asked: Vec<Json>,
    /// Every word to the tray.
    told: Vec<Json>,
}

impl World {
    /// Carry lines both ways until there are no more.
    fn pump(&mut self, ctx: &egui::Context) {
        while !self.app.cx.out.is_empty() {
            for line in std::mem::take(&mut self.app.cx.out) {
                let v = Json::parse(&line).expect("the window wrote a broken line");
                if let Some(host) = v.get("host").and_then(Json::as_str) {
                    let ready = host == "ready";
                    self.told.push(v);
                    if ready {
                        self.app.receive(ctx, &self.prefs.clone());
                    }
                    continue;
                }
                self.asked.push(v);
                let answers: Vec<String> = match &mut self.engine {
                    Side::Fake(fake) => fake.answer(&line).0.iter().map(Json::to_string).collect(),
                    Side::Real { engine, said } => exchange(engine, said, &line),
                };
                for answer in answers {
                    self.heard.extend(Json::parse(&answer));
                    self.app.receive(ctx, &answer);
                }
            }
        }
    }
}

struct Test {
    harness: Harness<'static, World>,
    picks: Rc<RefCell<VecDeque<PathBuf>>>,
    browsed: Rc<RefCell<Vec<String>>>,
}

fn prefs(extra: &str) -> String {
    format!(
        r#"{{"host":"prefs","lang":"en","picked_lang":true,"autostart":false,"may_autostart":true,"has_tray":true,"told_still_running":true{extra}}}"#
    )
}

impl Test {
    fn new(name: &str, prefs: String) -> Self {
        let fake = Fake::new(scenario(name).expect("no such scenario"));
        Self::with(Side::Fake(Box::new(fake)), prefs)
    }

    /// Over the real engine with a fresh home.
    fn real(home: &std::path::Path) -> Self {
        let mut options = Options::new(home, "test");
        options.argon_for_tests = Some(TEST_ONLY_WEAK);
        let (send, said) = channel();
        let mut engine = Engine::start(options, move |line| {
            let _ = send.send(line);
        })
        .expect("the engine starts");
        // The tray's part: give the engine its key before the window asks.
        let unlock = format!(
            r#"{{"v":1,"id":1,"cmd":"engine.unlock","params":{{"wrap_key":"{}"}}}}"#,
            "07".repeat(32)
        );
        exchange(&mut engine, &said, &unlock);
        Self::with(Side::Real { engine, said }, prefs(""))
    }

    fn with(engine: Side, prefs: String) -> Self {
        let picks = Rc::new(RefCell::new(VecDeque::new()));
        let browsed = Rc::new(RefCell::new(Vec::new()));
        let world = World {
            app: App::new(1000, Box::new(Picks(picks.clone(), browsed.clone()))),
            engine,
            heard: Vec::new(),
            prefs,
            asked: Vec::new(),
            told: Vec::new(),
        };
        let fonts = fonts::system().expect("a system font");
        let harness = Harness::builder()
            .with_size(Vec2::new(640.0, 2400.0))
            .with_context_setup(move |ctx| {
                ctx.set_fonts(fonts);
                theme::apply(ctx);
            })
            .build_ui_state(
                |ui, world: &mut World| {
                    let ctx = ui.ctx().clone();
                    world.pump(&ctx);
                    world.app.draw(ui);
                    world.pump(&ctx);
                },
                world,
            );
        let mut test = Self {
            harness,
            picks,
            browsed,
        };
        test.settle();
        test
    }

    /// A few frames: enough for a press to be seen and answered. Not `run`,
    /// which never ends while a spinner turns.
    fn settle(&mut self) {
        self.harness.run_steps(4);
    }

    fn sees(&self, text: &str) -> bool {
        self.harness
            .query_all_by_label_contains(text)
            .next()
            .is_some()
    }

    #[track_caller]
    fn expect(&self, key: &str) {
        let text = words::say(words::Lang::En, key, &[]);
        assert!(self.sees(&text), "not on screen: {key} ({text})");
    }

    /// Press the button with these words.
    #[track_caller]
    fn press_text(&mut self, text: &str) {
        self.harness
            .get_by_role_and_label(Role::Button, text)
            .click();
        self.settle();
    }

    /// The button of the question on top, when a button below says the same.
    #[track_caller]
    fn answer(&mut self, key: &str) {
        let text = words::say(words::Lang::En, key, &[]);
        self.harness
            .get_all_by_role_and_label(Role::Button, &text)
            .last()
            .expect("no such button")
            .click();
        self.settle();
    }

    #[track_caller]
    fn press(&mut self, key: &str) {
        let text = words::say(words::Lang::En, key, &[]);
        self.press_text(&text);
    }

    /// Click the box with this label and type.
    #[track_caller]
    fn write(&mut self, label: &str, text: &str) {
        let role = |many| {
            if many {
                Role::MultilineTextInput
            } else {
                Role::TextInput
            }
        };
        let many = self
            .harness
            .query_by_role_and_label(Role::TextInput, label)
            .is_none();
        self.harness
            .get_by_role_and_label(role(many), label)
            .click();
        self.settle();
        self.harness
            .get_by_role_and_label(role(many), label)
            .type_text(text);
        self.settle();
    }

    #[track_caller]
    fn write_in(&mut self, key: &str, text: &str) {
        let label = words::say(words::Lang::En, key, &[]);
        self.write(&label, text);
    }

    /// The params of the last request of this command.
    #[track_caller]
    fn last(&self, cmd: &str) -> Json {
        self.harness
            .state()
            .asked
            .iter()
            .rev()
            .find(|v| v.get("cmd").and_then(Json::as_str) == Some(cmd))
            .and_then(|v| v.get("params").cloned())
            .unwrap_or_else(|| panic!("{cmd} was not asked"))
    }

    fn asked(&self, cmd: &str) -> bool {
        self.harness
            .state()
            .asked
            .iter()
            .any(|v| v.get("cmd").and_then(Json::as_str) == Some(cmd))
    }

    fn told_step(&self) -> Option<String> {
        self.harness
            .state()
            .told
            .iter()
            .rev()
            .find(|v| v.get("host").and_then(Json::as_str) == Some("set_step"))
            .map(|v| {
                v.get("step")
                    .and_then(Json::as_str)
                    .unwrap_or("done")
                    .to_string()
            })
    }
}

const WORDS: [&str; 8] = [
    "abandon", "ability", "able", "about", "above", "absent", "absorb", "abstract",
];

/// Fill the boxes a words screen asks for, by the number in each label.
fn fill_words(t: &mut Test, label_key: &str, typed: impl Fn(usize) -> String) -> usize {
    let mut filled = 0;
    for n in 1..=8 {
        let label = words::say(words::Lang::En, label_key, &[("number", &n.to_string())]);
        if t.sees(&label) {
            t.write(&label, &typed(n - 1));
            filled += 1;
        }
    }
    filled
}

#[test]
fn a_new_person_picks_a_language_and_starts_a_circle() {
    let mut t = Test::new(
        "first_run",
        r#"{"host":"prefs","lang":"en","picked_lang":false,"may_autostart":true,"has_tray":true}"#
            .into(),
    );
    t.expect("screen.language.title");
    t.press("screen.common.continue");
    t.press("screen.welcome.new");
    t.write_in("screen.name_device.label", "Record keeper phone");
    t.press("screen.common.continue");
    t.press("screen.name_circle.example_farm");
    t.press("screen.common.continue");
    assert_eq!(
        t.last("circle.create")
            .get("circle_name")
            .and_then(Json::as_str),
        Some("Our farm")
    );
    // The words are shown, numbered, and the tray is told where we are.
    t.expect("screen.words_show.title");
    assert!(t.sees("8.  abstract"));
    assert_eq!(t.told_step().as_deref(), Some("words"));
    t.press("screen.words_show.done");
    // The words are gone from the screen while three are asked for.
    assert!(!t.sees("8.  abstract"));
    let filled = fill_words(&mut t, "screen.words_check.word_n", |i| {
        WORDS[i].to_string()
    });
    assert_eq!(filled, 3);
    t.press("screen.common.continue");
    assert!(t.asked("words.confirmed"));
    assert_eq!(t.told_step().as_deref(), Some("place"));
    t.press("screen.place.farm");
    t.press("screen.common.continue");
    assert_eq!(
        t.last("devices.set_place")
            .get("place")
            .and_then(Json::as_str),
        Some("Farm")
    );
    assert_eq!(t.told_step().as_deref(), Some("keep"));
    t.press("screen.common.continue");
    assert_eq!(t.told_step().as_deref(), Some("done"));
    t.expect("screen.home.last_sent");
}

#[test]
fn a_wrong_word_is_said_and_skipping_is_asked_twice() {
    let mut t = Test::new("first_run", prefs(""));
    t.press("screen.welcome.new");
    t.write_in("screen.name_device.label", "A");
    t.press("screen.common.continue");
    t.write_in("screen.name_circle.label", "B");
    t.press("screen.common.continue");
    t.press("screen.words_show.done");
    fill_words(&mut t, "screen.words_check.word_n", |_| "zoo".to_string());
    t.press("screen.common.continue");
    assert!(!t.asked("words.confirmed"));
    t.expect("screen.words_check.wrong");
    t.press("screen.words_check.skip");
    t.expect("screen.words_check.skip_body");
    t.press("screen.words_check.skip_confirm");
    assert_eq!(t.told_step().as_deref(), Some("place"));
    assert!(!t.asked("words.confirmed"));
}

#[test]
fn a_window_closed_on_the_words_makes_new_ones() {
    let t = Test::new("everyday", prefs(r#","step":"words""#));
    assert!(t.asked("words.new"));
    t.expect("screen.words_show.gone");
    assert!(t.sees("1.  abstract"));
}

#[test]
fn joining_by_file_reads_and_writes_the_two_codes() {
    let dir = std::env::temp_dir().join(format!("kibiina-join-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let request = dir.join("join-request.txt");
    let invite = dir.join("invite.txt");
    std::fs::write(&invite, "kib1-inv-example-not-real\n").unwrap();

    let mut t = Test::new("join", prefs(""));
    t.press("screen.welcome.join");
    t.write_in("screen.name_device.label", "New computer");
    t.press("screen.common.continue");
    t.press("screen.join_file.title");
    t.press("screen.join_file.step_request");
    assert!(t.sees("4829 1300 5521 0764"));
    t.picks.borrow_mut().push_back(request.clone());
    t.press("screen.join_file.share_request");
    assert_eq!(
        std::fs::read_to_string(&request).unwrap(),
        "kib1-req-example-not-real"
    );
    t.picks.borrow_mut().push_back(invite);
    t.press("screen.join_file.open_invite");
    assert_eq!(
        t.last("join.with_invite")
            .get("invite_code")
            .and_then(Json::as_str),
        Some("kib1-inv-example-not-real")
    );
    assert!(t.sees("You are in Example farm"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn joining_by_pasted_code_compares_the_numbers() {
    let mut t = Test::new("join", prefs(""));
    t.press("screen.welcome.join");
    t.write_in("screen.name_device.label", "New computer");
    t.press("screen.common.continue");
    t.press("screen.scan.paste");
    t.write_in("screen.scan.paste", "kibiina-example-ticket-not-real");
    t.press("screen.common.continue");
    assert!(t.sees("4829 1300 5521 0764"));
    t.press("screen.check_number.match");
    assert_eq!(
        t.last("join.confirm").get("same").and_then(Json::as_bool),
        Some(true)
    );
    assert!(t.sees("You are in Example farm"));
}

#[test]
fn a_pairing_code_shows_and_asks_before_letting_anyone_in() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.people");
    t.press("screen.people.add");
    t.press("screen.invite.show");
    // The engine says someone took the code.
    t.expect("screen.check_number.title");
    assert!(t.sees("4829 1300 5521 0764"));
    assert!(!t.asked("invite.approve"));
    t.press("screen.check_number.match");
    assert!(t.asked("invite.approve"));
}

#[test]
fn a_code_the_engine_closes_says_why() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.people");
    t.press("screen.people.add");
    t.press("screen.invite.show");
    let ended =
        r#"{"v":1,"event":"pair.ended","params":{"for":1,"invite_id":"inv1","why":"too_many"}}"#;
    let ctx = t.harness.ctx.clone();
    t.harness.state_mut().app.receive(&ctx, ended);
    t.settle();
    t.press("screen.common.back");
    t.expect("screen.invite.too_many");
    // The dead code is not cancelled a second time.
    t.press("screen.common.back");
    assert!(!t.asked("invite.cancel"));
}

#[test]
fn records_are_listed_added_and_corrected() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.records");
    assert!(t.sees("Bought two bags of maize bran"));
    t.press("screen.records.add_note");
    t.write_in("screen.add_note.label", "Morning milk: 25 litres");
    t.press("screen.add_note.save");
    assert_eq!(
        t.last("records.add").get("text").and_then(Json::as_str),
        Some("Morning milk: 25 litres")
    );
    t.expect("screen.add_note.saved");
    t.press_text("Morning milk: 24 litres");
    t.press("screen.record.fetch_photo");
    assert!(t.browsed.borrow()[0].ends_with("e2-full.jpg"));
    t.press("screen.record.correct");
    t.write_in("screen.add_note.label", "It was 23 litres");
    t.press("screen.add_note.save");
    let text = t.last("records.add");
    let text = text.get("text").and_then(Json::as_str).unwrap();
    assert!(text.starts_with("Correction of: "), "{text}");
    assert!(text.contains("“Morning milk: 24 litres"), "{text}");
    assert!(text.ends_with("It was 23 litres"), "{text}");
}

#[test]
fn every_place_in_the_side_list_opens() {
    let mut t = Test::new("everyday", prefs(""));
    for (place, then) in [
        ("screen.nav.records", "screen.records.add_note"),
        ("screen.nav.files", "screen.files.keep_folder"),
        ("screen.nav.people", "screen.people.add"),
        ("screen.nav.more", "screen.more.group_safety"),
        ("screen.nav.home", "screen.home.last_sent"),
    ] {
        t.press(place);
        t.expect(then);
    }
}

/// Open every screen More leads to, and come back.
#[test]
fn every_row_of_more_opens_and_goes_back() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    for (row, then) in [
        ("screen.more.apps", "screen.apps.add_file"),
        ("screen.more.language", "screen.keep_running.start_at_login"),
        ("screen.more.data", "screen.data.wifi_only"),
        ("screen.more.keeper", "screen.keeper.show_code"),
        ("screen.more.carry", "screen.carry.about"),
        ("screen.more.export", "screen.export.warning"),
        ("screen.more.words", "screen.words.new"),
        ("screen.more.updates", "screen.updates.open_file"),
        ("screen.more.leave", "screen.leave.body"),
        ("screen.more.delete", "screen.delete.body"),
        ("screen.more.doctor", "screen.doctor.ask_keeper"),
        ("screen.more.about", "screen.about.what"),
    ] {
        t.press(row);
        t.expect(then);
        t.press("screen.common.back");
        t.expect("screen.more.group_safety");
    }
}

#[test]
fn new_words_from_settings_come_back_to_where_they_were_asked() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    t.press("screen.more.words");
    t.press("screen.words.new");
    t.answer("screen.words.new_do");
    assert_eq!(t.told_step().as_deref(), Some("new_words"));
    assert!(t.sees("1.  abstract"));
    t.press("screen.words_show.done");
    let new: Vec<&str> = WORDS.iter().rev().copied().collect();
    fill_words(&mut t, "screen.words_check.word_n", |i| new[i].to_string());
    t.press("screen.common.continue");
    assert_eq!(t.told_step().as_deref(), Some("done"));
    t.expect("screen.words.test");
}

#[test]
fn the_words_are_tested_by_their_first_four_letters() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    t.press("screen.more.words");
    t.press("screen.words.test");
    let filled = fill_words(&mut t, "screen.restore_words.word_n", |i| {
        WORDS[i].chars().take(4).collect()
    });
    assert_eq!(filled, 8);
    t.press("screen.words.test");
    let Some(Json::Arr(sent)) = t.last("words.test").get("words").cloned() else {
        panic!("no words sent")
    };
    let sent: Vec<&str> = sent.iter().filter_map(Json::as_str).collect();
    assert_eq!(sent, WORDS);
    t.expect("screen.words.passed");
}

#[test]
fn restoring_from_a_folder_ends_on_what_came_back() {
    let mut t = Test::new("restore", prefs(""));
    t.press("screen.welcome.restore");
    t.write_in("screen.name_device.label", "New computer");
    t.press("screen.common.continue");
    fill_words(&mut t, "screen.restore_words.word_n", |i| {
        WORDS[i].to_string()
    });
    t.press("screen.common.continue");
    t.picks
        .borrow_mut()
        .push_back(PathBuf::from("/tmp/example/shared"));
    t.press("screen.restore_from.folder");
    assert_eq!(
        t.last("restore.start").get("source").and_then(Json::as_str),
        Some("folder")
    );
    t.expect("screen.restore_done.title");
}

#[test]
fn a_person_is_removed_only_after_being_told_what_it_means() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.people");
    assert!(t.sees("Manager phone"));
    t.press_text("Manager phone");
    t.press("screen.device.remove");
    t.expect("screen.remove.will_not");
    assert!(!t.asked("devices.remove"));
    t.press("screen.remove.do");
    assert_eq!(
        t.last("devices.remove")
            .get("confirm")
            .and_then(Json::as_bool),
        Some(true)
    );
    t.expect("screen.remove.done");
}

#[test]
fn deleting_needs_the_circle_name_and_ends_at_the_start() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    t.press("screen.more.delete");
    let label = words::say(
        words::Lang::En,
        "screen.delete.type_name",
        &[("circle", "Example farm")],
    );
    t.write(&label, "Example farm");
    t.press("screen.delete.do");
    assert!(t.asked("circle.delete_local"));
}

#[test]
fn leaving_says_when_the_others_still_list_this_computer() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    t.press("screen.more.leave");
    // The engine's news comes first, as the real one sends it.
    let gone = r#"{"v":1,"event":"status.changed","params":{}}"#;
    let ctx = t.harness.ctx.clone();
    t.harness.state_mut().app.receive(&ctx, gone);
    t.settle();
    t.press("screen.leave.do");
    assert!(t.asked("circle.leave"));
}

#[cfg(unix)]
#[test]
fn a_saved_code_is_for_this_user_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("kibiina-private-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let request = dir.join("join-request.txt");
    let mut t = Test::new("join", prefs(""));
    t.press("screen.welcome.join");
    t.write_in("screen.name_device.label", "New computer");
    t.press("screen.common.continue");
    t.press("screen.join_file.title");
    t.press("screen.join_file.step_request");
    t.picks.borrow_mut().push_back(request.clone());
    t.press("screen.join_file.share_request");
    let mode = std::fs::metadata(&request).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn closing_the_window_says_once_that_the_app_stays() {
    let mut t = Test::new(
        "everyday",
        r#"{"host":"prefs","lang":"en","picked_lang":true,"has_tray":true}"#.into(),
    );
    assert!(!t.harness.state_mut().app.close_wanted());
    t.settle();
    t.expect("screen.tray.still_running");
    t.press("screen.common.close");
    assert!(t.harness.state().app.closing);
}

#[test]
fn a_circle_app_opens_in_the_browser_from_home() {
    let mut t = Test::new("everyday", prefs(""));
    let open = words::say(
        words::Lang::En,
        "screen.apps.open_named",
        &[("name", "dairy")],
    );
    t.press_text(&open);
    assert_eq!(
        t.last("apps.open").get("app").and_then(Json::as_str),
        Some("dairy")
    );
    let browsed = t.browsed.borrow().clone();
    assert_eq!(browsed.len(), 1);
    assert!(browsed[0].starts_with("http://127.0.0.1:"));
    // And Home is shown again.
    t.expect("screen.nav.more");
    t.press_text(&open);
    assert_eq!(t.browsed.borrow().len(), 2);
}

#[test]
fn an_app_is_added_and_removed_only_after_asking() {
    let mut t = Test::new("everyday", prefs(""));
    t.press("screen.nav.more");
    t.press("screen.more.apps");
    t.press_text("stock");
    t.expect("screen.apps.vouched");
    let add = words::say(words::Lang::En, "screen.apps.add", &[("size", "20.5 KB")]);
    t.press_text(&add);
    // Vouched by an admin: no code is typed or sent.
    assert!(t.last("apps.install").get("pin").is_none());
    t.press("screen.common.back");
    t.press_text("dairy");
    t.press("screen.apps.remove");
    t.expect("screen.apps.remove_title");
    assert!(!t.asked("apps.remove"));
    t.answer("screen.apps.remove");
    assert_eq!(
        t.last("apps.remove").get("confirm").and_then(Json::as_bool),
        Some(true)
    );
}

/// The eight words the engine made, from its answer to `circle.create`.
fn made_words(t: &Test) -> Vec<String> {
    let result = t
        .harness
        .state()
        .heard
        .iter()
        .filter_map(|v| v.get("result"))
        .find(|r| r.get("circle_id").is_some())
        .expect("no circle was made");
    let Some(Json::Arr(words)) = result.get("words") else {
        panic!("no words")
    };
    words
        .iter()
        .filter_map(|w| w.as_str().map(String::from))
        .collect()
}

/// One person's first days, on the real engine: nothing is made up here, so a
/// screen that sends or reads the wrong thing fails.
#[test]
fn a_first_week_on_the_real_engine() {
    let base = std::env::temp_dir().join(format!("kibiina-screens-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let folder = base.join("accounts");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("march.txt"), "seed 40").unwrap();
    let carried = base.join("example.circle");
    let export = base.join("export");
    std::fs::create_dir_all(&export).unwrap();

    let mut t = Test::real(&base.join("home"));
    t.press("screen.welcome.new");
    t.write_in("screen.name_device.label", "Office computer");
    t.press("screen.common.continue");
    t.write_in("screen.name_circle.label", "Example farm");
    t.press("screen.common.continue");
    let words = made_words(&t);
    assert_eq!(words.len(), 8);
    assert!(t.sees(&format!("8.  {}", words[7])));
    t.press("screen.words_show.done");
    fill_words(&mut t, "screen.words_check.word_n", |i| words[i].clone());
    t.press("screen.common.continue");
    t.press("screen.place.work");
    t.press("screen.common.continue");
    t.press("screen.common.continue");
    t.expect("screen.home.only_copy");

    t.press("screen.nav.records");
    t.expect("screen.records.empty");
    t.press("screen.records.add_note");
    t.write_in("screen.add_note.label", "Morning milk: 24 litres");
    t.press("screen.add_note.save");
    assert!(t.sees("Morning milk: 24 litres"));
    assert!(t.sees("Office computer"));
    // Nothing else has it yet, so the list says so.
    t.expect("screen.records.not_sent");

    t.press("screen.nav.files");
    t.picks.borrow_mut().push_back(folder.clone());
    t.press("screen.files.keep_folder");
    assert!(t.sees("march.txt"));

    t.press("screen.nav.people");
    assert!(t.sees("Office computer"));
    t.expect("screen.people.alone");

    t.press("screen.nav.more");
    t.press("screen.more.carry");
    t.picks.borrow_mut().push_back(carried.clone());
    t.press("screen.carry.save");
    assert!(carried.metadata().unwrap().len() > 0);
    t.picks.borrow_mut().push_back(carried.clone());
    t.press("screen.scan.file");
    t.expect("screen.carry.nothing_new");
    t.press("screen.common.back");

    t.press("screen.more.export");
    t.picks.borrow_mut().push_back(export.clone());
    t.press("screen.export.choose");
    t.press("screen.export.do");
    let written = std::fs::read_dir(&export).unwrap().next().unwrap().unwrap();
    let text = std::fs::read_to_string(written.path().join("records.txt")).unwrap();
    assert!(text.contains("Morning milk: 24 litres"));
    t.press("screen.common.back");

    t.press("screen.more.data");
    t.press("screen.data.pause");
    t.expect("screen.data.resume");
    t.press("screen.common.back");
    t.press("screen.more.doctor");
    t.expect("check.other_devices");
    t.press("screen.common.back");

    // A keeper needs a port; the words test says what it needs instead.
    t.press("screen.more.words");
    t.press("screen.words.test");
    fill_words(&mut t, "screen.restore_words.word_n", |i| words[i].clone());
    t.press("screen.words.test");
    assert!(t.asked("words.test"));
    t.press("screen.common.back");

    t.press("screen.more.delete");
    t.expect("screen.delete.last_copy");
    let label = words::say(
        words::Lang::En,
        "screen.delete.type_name",
        &[("circle", "Example farm")],
    );
    t.write(&label, "Example farm");
    t.press("screen.delete.do");
    t.expect("screen.welcome.new");

    let Side::Real { engine, .. } = t.harness.into_state().engine else {
        unreachable!()
    };
    engine.stop();
    let _ = std::fs::remove_dir_all(base);
}

/// Every key the screens name has words, so no code shows in place of them.
#[test]
fn every_key_on_a_screen_has_words() {
    let sources = [
        include_str!("app.rs"),
        include_str!("screens/apps.rs"),
        include_str!("screens/carry.rs"),
        include_str!("screens/files.rs"),
        include_str!("screens/first_run.rs"),
        include_str!("screens/home.rs"),
        include_str!("screens/join.rs"),
        include_str!("screens/keeper.rs"),
        include_str!("screens/mod.rs"),
        include_str!("screens/more.rs"),
        include_str!("screens/people.rs"),
        include_str!("screens/records.rs"),
        include_str!("screens/restore.rs"),
        include_str!("screens/words.rs"),
    ];
    let areas = [
        "screen.",
        "error.",
        "step.",
        "skip.",
        "check.",
        "fix.",
        "attention.",
    ];
    let mut seen = 0;
    for quoted in sources.iter().flat_map(|s| s.split('"').skip(1).step_by(2)) {
        let key_like = areas.iter().any(|a| quoted.starts_with(a))
            && !quoted.contains('{')
            && !quoted.ends_with('.')
            && !quoted.starts_with("attention.raised")
            && !quoted.starts_with("attention.cleared");
        if key_like {
            seen += 1;
            assert!(words::has(quoted), "no words for {quoted}");
        }
    }
    assert!(seen > 200, "only {seen} keys found");
}

#[test]
fn an_update_in_the_circle_is_fetched_and_a_file_is_opened() {
    let mut t = Test::new("everyday", prefs(r#","can_go_back":true"#));
    t.press("screen.nav.more");
    t.press("screen.more.updates");
    let size = |key: &str| words::say(words::Lang::En, key, &[("size", "5.8 MB")]);
    assert!(t.sees(&size("screen.updates.found")));
    t.press_text(&size("screen.updates.download"));
    assert_eq!(
        t.last("update.download")
            .get("agreed_bytes")
            .and_then(Json::as_int),
        Some(5_800_000)
    );
    t.picks
        .borrow_mut()
        .push_back(PathBuf::from("/tmp/example/kibiina.kibapp"));
    t.press("screen.updates.open_file");
    let path = t.last("update.open").get("path").cloned();
    assert_eq!(
        path.as_ref().and_then(Json::as_str),
        Some("/tmp/example/kibiina.kibapp")
    );
    t.expect("screen.updates.passed_on");
    // Going back is asked twice, and it is the tray that does it.
    t.press("screen.updates.go_back");
    t.expect("screen.updates.go_back_body");
    t.press("screen.updates.go_back");
    assert!(
        t.harness
            .state()
            .told
            .iter()
            .any(|v| v.get("host").and_then(Json::as_str) == Some("go_back"))
    );
}
