//! The tray's decisions and a stand-in window over the real engine, with no
//! screen: what the app does, end to end.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use kibiina_crypto::recovery::TEST_ONLY_WEAK;
use kibiina_desktop_core::client::{Client, Incoming};
use kibiina_desktop_core::engine::Engine;
use kibiina_desktop_core::keys::WrapKey;
use kibiina_desktop_core::prefs::Prefs;
use kibiina_desktop_core::supervisor::{Effect, Event, Menu, Setup, Supervisor, TrayView};
use kibiina_desktop_core::words::{self, Lang};
use kibiina_engine::json::Json;
use kibiina_engine::serve::Options;

struct App {
    supervisor: Supervisor,
    engine: Option<Engine>,
    events: Receiver<Event>,
    send: Sender<Event>,
    view: Option<TrayView>,
    window: Client<&'static str>,
    inbox: Vec<Incoming<&'static str>>,
    autostart: Option<bool>,
    quit: bool,
    now: u64,
}

impl App {
    fn start(home: &std::path::Path, wrap: WrapKey) -> Self {
        let (send, events) = channel();
        let mut options = Options::new(home, "test");
        options.argon_for_tests = Some(TEST_ONLY_WEAK);
        let said = send.clone();
        let engine = Engine::start(options, move |line| {
            let _ = said.send(Event::Engine(line));
        })
        .unwrap();
        let mut app = Self {
            supervisor: Supervisor::new(Setup {
                prefs: Prefs::default(),
                wrap,
                system_lang: Lang::En,
                autostart_on: false,
                may_autostart: true,
                can_go_back: false,
                has_tray: true,
                home: home.to_path_buf(),
            }),
            engine: Some(engine),
            events,
            send,
            view: None,
            window: Client::new(0),
            inbox: Vec::new(),
            autostart: None,
            quit: false,
            now: 1,
        };
        let effects = app.supervisor.start(app.now);
        app.apply(effects);
        app
    }

    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::ToEngine(line) => self.engine.as_mut().unwrap().send(&line),
                Effect::ToWindow(line) => {
                    if let Some(got) = self.window.take(&line) {
                        self.inbox.push(got);
                    }
                }
                Effect::OpenWindow {
                    generation,
                    id_base,
                } => {
                    self.window = Client::new(id_base);
                    let _ = self.send.send(Event::Window {
                        generation,
                        line: Some(r#"{"host":"ready"}"#.into()),
                    });
                }
                Effect::Tray(v) => self.view = Some(v),
                Effect::SetAutostart(on) => self.autostart = Some(on),
                Effect::Quit => {
                    self.engine.take().unwrap().stop();
                    self.quit = true;
                }
                Effect::CloseWindow
                | Effect::SavePrefs(_)
                | Effect::RestartEngine
                | Effect::Install { .. }
                | Effect::Healthy
                | Effect::Reported
                | Effect::GoBack => {}
            }
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(self) {
            let left = end.saturating_duration_since(Instant::now());
            let event = self
                .events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("waited for {what}"));
            self.now += 1;
            let effects = self.supervisor.handle(event, self.now);
            self.apply(effects);
        }
    }

    fn window_asks(&mut self, cmd: &'static str, params: Json) -> Result<Json, String> {
        let (id, line) = self.window.request(cmd, params, cmd);
        let effects = self.supervisor.handle(
            Event::Window {
                generation: 1,
                line: Some(line),
            },
            self.now,
        );
        self.apply(effects);
        let answered = move |app: &App| {
            app.inbox
                .iter()
                .any(|m| matches!(m, Incoming::Reply { id: got, .. } if *got == id))
        };
        self.until(cmd, answered);
        let reply = self.inbox.iter().find_map(|m| match m {
            Incoming::Reply {
                id: got, result, ..
            } if *got == id => Some(result.clone()),
            _ => None,
        });
        reply.unwrap().map_err(|(code, _)| format!("{cmd}: {code}"))
    }
}

fn dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("kib-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn status_line(app: &App) -> &str {
    app.view.as_ref().map_or("", |v| v.status.as_str())
}

#[test]
fn a_person_makes_a_circle_writes_a_record_and_the_tray_follows() {
    let home = dir("circle");
    let mut app = App::start(&home, WrapKey::Use("5a".repeat(32)));
    let welcome = words::say(Lang::En, "screen.welcome.line", &[]);
    app.until("the welcome line", |a| status_line(a) == welcome);

    let effects = app.supervisor.handle(Event::Menu(Menu::Open), app.now);
    app.apply(effects);
    app.until("the window", |a| !a.inbox.is_empty());

    assert_eq!(
        app.window_asks("engine.shutdown", Json::Obj(Vec::new())),
        Err("engine.shutdown: request.bad".to_string())
    );
    let made = app
        .window_asks(
            "circle.create",
            Json::obj([
                ("device_name", Json::str("Office computer")),
                ("circle_name", Json::str("Example farm")),
            ]),
        )
        .unwrap();
    assert!(matches!(made.get("words"), Some(Json::Arr(w)) if w.len() == 8));
    // One device holds the only copy: the tray must not call that safe.
    let only = words::say(Lang::En, "screen.home.only_copy", &[]);
    app.until("the only copy warning", |a| status_line(a) == only);
    assert_eq!(app.autostart, Some(true));

    app.window_asks(
        "records.add",
        Json::obj([("text", Json::str("Morning milk: 24 litres"))]),
    )
    .unwrap();
    let list = app
        .window_asks("records.list", Json::Obj(Vec::new()))
        .unwrap();
    assert_eq!(list.get("total").and_then(Json::as_int), Some(1));

    // The key the app gave sealed the device's secrets.
    assert!(kibiina_node_sealed(&home));

    let effects = app.supervisor.handle(Event::Menu(Menu::Quit), app.now);
    app.apply(effects);
    let effects = app.supervisor.handle(
        Event::Window {
            generation: 1,
            line: Some(r#"{"host":"quit"}"#.into()),
        },
        app.now,
    );
    app.apply(effects);
    assert!(app.quit);

    // Without the key, the next start says so and writes nothing new.
    let mut again = App::start(&home, WrapKey::Lost("gone".into()));
    let lost = words::error(Lang::En, "engine.bad_key", &[]);
    again.until("the lost key", |a| status_line(a) == lost);
    again.engine.take().unwrap().stop();
    std::fs::remove_dir_all(&home).unwrap();
}

fn kibiina_node_sealed(home: &std::path::Path) -> bool {
    std::fs::read_to_string(home.join("device.key"))
        .is_ok_and(|t| t.starts_with("kibiina-sealed-key-1"))
}

#[test]
fn a_second_engine_on_the_same_home_is_said_plainly() {
    let home = dir("busy");
    let mut first = App::start(&home, WrapKey::Unsealed(String::new()));
    let welcome = words::say(Lang::En, "screen.welcome.line", &[]);
    first.until("the first engine", |a| status_line(a) == welcome);
    let mut second = App::start(&home, WrapKey::Unsealed(String::new()));
    let busy = words::error(Lang::En, "home.in_use", &[]);
    second.until("home.in_use", |a| status_line(a) == busy);
    second.engine.take().unwrap().stop();
    first.engine.take().unwrap().stop();
    std::fs::remove_dir_all(&home).unwrap();
}
