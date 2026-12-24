use super::*;

fn setup(wrap: WrapKey) -> Setup {
    Setup {
        prefs: Prefs::default(),
        wrap,
        system_lang: Lang::En,
        autostart_on: false,
        may_autostart: true,
        can_go_back: false,
        has_tray: true,
        home: PathBuf::from("/tmp/example"),
    }
}

fn sent(effects: &[Effect]) -> Vec<Json> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::ToEngine(l) => Json::parse(l).ok(),
            _ => None,
        })
        .collect()
}

fn cmds(effects: &[Effect]) -> Vec<String> {
    sent(effects)
        .iter()
        .filter_map(|v| v.get("cmd").and_then(Json::as_str).map(str::to_string))
        .collect()
}

fn id_of(effects: &[Effect], cmd: &str) -> i64 {
    sent(effects)
        .iter()
        .find(|v| v.get("cmd").and_then(Json::as_str) == Some(cmd))
        .and_then(|v| v.get("id").and_then(Json::as_int))
        .unwrap_or_else(|| panic!("no {cmd}"))
}

fn reply(id: i64, result: &str) -> Event {
    Event::Engine(Some(format!(
        r#"{{"v":1,"re":{id},"ok":true,"result":{result}}}"#
    )))
}

fn reply_error(id: i64, code: &str) -> Event {
    Event::Engine(Some(format!(
        r#"{{"v":1,"re":{id},"ok":false,"error":{{"code":"{code}","params":{{}}}}}}"#
    )))
}

const CIRCLE: &str = r#"{"has_circle":true,"safe":true,"copies":3,"places":2,"unsent":0,"paused":false,"role":"admin","reasons":[]}"#;

fn with_circle() -> Supervisor {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new())));
    let start = s.start(1);
    s.handle(reply(id_of(&start, "circle.status"), CIRCLE), 2);
    s
}

fn view(effects: &[Effect]) -> TrayView {
    effects
        .iter()
        .rev()
        .find_map(|e| match e {
            Effect::Tray(v) => Some(v.clone()),
            _ => None,
        })
        .expect("a tray view")
}

#[test]
fn it_unlocks_before_it_asks_for_anything_of_the_home() {
    let mut s = Supervisor::new(setup(WrapKey::Use("ab".repeat(32))));
    let start = s.start(1);
    assert_eq!(
        cmds(&start),
        [
            "engine.hello",
            "engine.unlock",
            "host.state",
            "circle.status"
        ]
    );
}

#[test]
fn a_lost_key_is_said_and_nothing_is_unlocked() {
    let mut s = Supervisor::new(setup(WrapKey::Lost("gone".into())));
    let start = s.start(1);
    assert!(!cmds(&start).contains(&"engine.unlock".to_string()));
    assert_eq!(
        view(&start).status,
        words::error(Lang::En, "engine.bad_key", &[])
    );
}

#[test]
fn start_at_sign_in_is_turned_on_once_there_is_a_circle() {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new())));
    let start = s.start(1);
    let got = s.handle(reply(id_of(&start, "circle.status"), CIRCLE), 2);
    assert!(got.contains(&Effect::SetAutostart(true)));
    assert_eq!(view(&got).status, "Your records are safe.");
    assert_eq!(view(&got).icon, TrayIcon::Fine);
    // Turned off by the person, it stays off.
    s.handle(Event::Menu(Menu::Open), 3);
    let off = s.handle(
        Event::Window {
            generation: 1,
            line: Some(r#"{"host":"set_autostart","on":false}"#.into()),
        },
        4,
    );
    assert!(off.contains(&Effect::SetAutostart(false)));
    let again = s.handle(
        Event::Engine(Some(
            r#"{"v":1,"event":"status.changed","params":{}}"#.into(),
        )),
        5,
    );
    let got = s.handle(reply(id_of(&again, "circle.status"), CIRCLE), 6);
    assert!(!got.iter().any(|e| matches!(e, Effect::SetAutostart(_))));
}

#[test]
fn the_window_gets_its_replies_and_the_tray_keeps_its_own() {
    let mut s = with_circle();
    let opened = s.handle(Event::Menu(Menu::Open), 3);
    assert!(opened.contains(&Effect::OpenWindow {
        generation: 1,
        id_base: WINDOW_SPAN
    }));
    let ready = s.handle(
        Event::Window {
            generation: 1,
            line: Some(r#"{"host":"ready"}"#.into()),
        },
        4,
    );
    assert!(matches!(&ready[0], Effect::ToWindow(l) if l.contains(r#""host":"prefs""#)));
    let theirs = r#"{"v":1,"re":1000001,"ok":true,"result":{}}"#;
    assert_eq!(
        s.handle(Event::Engine(Some(theirs.into())), 5),
        [Effect::ToWindow(theirs.into())]
    );
    let mine = format!(r#"{{"v":1,"re":{},"ok":true,"result":{{}}}}"#, TRAY_IDS + 1);
    assert!(s.handle(Event::Engine(Some(mine)), 6).is_empty());
    // A line from a window that is gone is not passed on.
    s.handle(
        Event::Window {
            generation: 1,
            line: None,
        },
        7,
    );
    let late = Event::Window {
        generation: 1,
        line: Some(r#"{"v":1,"id":5,"cmd":"records.list","params":{}}"#.into()),
    };
    assert!(s.handle(late, 8).is_empty());
    let next = s.handle(Event::OpenRequested, 9);
    assert!(next.contains(&Effect::OpenWindow {
        generation: 2,
        id_base: 2 * WINDOW_SPAN
    }));
}

#[test]
fn quit_asks_once_and_a_second_quit_goes() {
    let mut s = with_circle();
    let first = s.handle(Event::Menu(Menu::Quit), 3);
    assert!(!first.contains(&Effect::Quit));
    assert!(first.iter().any(|e| matches!(e, Effect::OpenWindow { .. })));
    let second = s.handle(Event::Menu(Menu::Quit), 4);
    assert!(second.contains(&Effect::Quit));
}

#[test]
fn quit_is_at_once_with_no_circle_or_no_window() {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new())));
    s.start(1);
    assert!(s.handle(Event::Menu(Menu::Quit), 2).contains(&Effect::Quit));
    let mut s = with_circle();
    s.handle(Event::Menu(Menu::Quit), 3);
    s.handle(Event::WindowFailed, 4);
    s.handle(Event::Menu(Menu::Quit), 5);
    assert!(s.handle(Event::Menu(Menu::Quit), 6).contains(&Effect::Quit));
}

#[test]
fn a_dead_engine_is_started_again_a_few_times_only() {
    let mut s = with_circle();
    for _ in 0..RESTARTS {
        let out = s.handle(Event::Engine(None), 3);
        assert_eq!(out[0], Effect::RestartEngine);
    }
    let gave_up = s.handle(Event::Engine(None), 4);
    assert!(!gave_up.contains(&Effect::RestartEngine));
    assert_eq!(view(&gave_up).icon, TrayIcon::Attention);
}

#[test]
fn pause_shows_and_waking_nudges_the_engine() {
    let mut s = with_circle();
    let out = s.handle(Event::Menu(Menu::PauseResume), 3);
    assert_eq!(cmds(&out), ["sync.pause"]);
    let woke = s.handle(Event::Tick { woke: true }, 4);
    assert_eq!(cmds(&woke), ["host.state", "host.state", "circle.status"]);
    let paused = CIRCLE.replace(r#""paused":false"#, r#""paused":true"#);
    let got = s.handle(reply(id_of(&woke, "circle.status"), &paused), 5);
    assert_eq!(view(&got).icon, TrayIcon::Paused);
    assert_eq!(view(&got).pause, "Start again");
}

/// A tray built as an updating kind, told there is something newer.
fn offered() -> (Supervisor, Vec<Effect>) {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new()))).built_as("android", 10);
    let start = s.start(1);
    let status = CIRCLE.replace(r#""reasons":[]"#, r#""reasons":["update_ready"]"#);
    let got = s.handle(reply(id_of(&start, "circle.status"), &status), 2);
    let found = s.handle(
        reply(
            id_of(&got, "update.status"),
            r#"{"state":"found","build":10,"version":11,"bytes":6000000}"#,
        ),
        3,
    );
    (s, found)
}

#[test]
fn a_newer_build_is_offered_fetched_and_handed_over() {
    let (mut s, found) = offered();
    let line = view(&found).update.expect("an update line");
    assert_eq!(line, ("Update Kibiina (6.0 MB)".to_string(), true));
    let chosen = s.handle(Event::Menu(Menu::Update), 4);
    assert_eq!(cmds(&chosen), ["update.download"]);
    assert!(!view(&chosen).update.unwrap().1);
    // A second click while it runs asks nothing more.
    assert!(cmds(&s.handle(Event::Menu(Menu::Update), 4)).is_empty());
    let fetched = s.handle(
        reply(id_of(&chosen, "update.download"), r#"{"version":11}"#),
        5,
    );
    let prepared = s.handle(
        reply(
            id_of(&fetched, "update.prepare"),
            r#"{"folder":"/tmp/example/ready","file":"app","version":11}"#,
        ),
        6,
    );
    assert!(prepared.contains(&Effect::Install {
        folder: PathBuf::from("/tmp/example/ready"),
        file: "app".into(),
        version: 11,
    }));
}

#[test]
fn a_failed_install_says_so_and_only_a_bad_build_is_put_aside() {
    let (mut s, _) = offered();
    let again = s.handle(
        Event::InstallFailed {
            version: 11,
            bad: false,
        },
        4,
    );
    assert!(!cmds(&again).contains(&"update.failed".to_string()));
    let line = view(&again).update.expect("still offered");
    assert_eq!(
        line.0,
        words::say(Lang::En, "screen.updates.install_failed", &[])
    );
    assert!(line.1, "choosing it tries again");
    let bad = s.handle(
        Event::InstallFailed {
            version: 11,
            bad: true,
        },
        5,
    );
    assert!(cmds(&bad).contains(&"update.failed".to_string()));
}

#[test]
fn a_build_that_was_undone_is_told_to_the_engine() {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new())));
    s.report_failed(11);
    let start = s.start(1);
    assert!(cmds(&start).contains(&"update.failed".to_string()));
    let heard = s.handle(reply(id_of(&start, "update.failed"), "{}"), 2);
    assert!(heard.contains(&Effect::Reported));
}

#[test]
fn where_first_run_is_gets_remembered_and_told_to_the_next_window() {
    let mut s = with_circle();
    let opened = s.handle(Event::Menu(Menu::Open), 3);
    let Some(Effect::OpenWindow { generation, .. }) = opened
        .iter()
        .find(|e| matches!(e, Effect::OpenWindow { .. }))
    else {
        panic!("no window")
    };
    let generation = *generation;
    let say = |s: &mut Supervisor, line: &str| {
        s.handle(
            Event::Window {
                generation,
                line: Some(line.into()),
            },
            4,
        )
    };
    let saved = |effects: &[Effect]| {
        effects.iter().find_map(|e| match e {
            Effect::SavePrefs(p) => Some(p.step),
            _ => None,
        })
    };
    let words = say(&mut s, r#"{"host":"set_step","step":"words"}"#);
    assert_eq!(saved(&words), Some(Some(crate::prefs::Step::Words)));
    let told = say(&mut s, r#"{"host":"ready"}"#);
    assert!(
        told.iter().any(|e| matches!(
            e,
            Effect::ToWindow(line) if line.contains(r#""step":"words""#)
        )),
        "{told:?}"
    );
    let done = say(&mut s, r#"{"host":"set_step"}"#);
    assert_eq!(saved(&done), Some(None));
}

#[test]
fn the_window_can_install_what_is_ready_and_ask_to_go_back() {
    let mut setup = setup(WrapKey::Unsealed(String::new()));
    setup.can_go_back = true;
    let mut s = Supervisor::new(setup).built_as("android", 10);
    let start = s.start(1);
    s.handle(reply(id_of(&start, "circle.status"), CIRCLE), 2);
    let opened = s.handle(Event::Menu(Menu::Open), 3);
    let generation = opened
        .iter()
        .find_map(|e| match e {
            Effect::OpenWindow { generation, .. } => Some(*generation),
            _ => None,
        })
        .expect("a window");
    let say = |s: &mut Supervisor, line: &str| {
        s.handle(
            Event::Window {
                generation,
                line: Some(line.into()),
            },
            4,
        )
    };
    say(&mut s, r#"{"host":"ready"}"#);
    let asked = say(&mut s, r#"{"host":"update_now"}"#);
    assert_eq!(cmds(&asked), ["update.prepare"]);
    let failed = s.handle(
        reply_error(id_of(&asked, "update.prepare"), "update.none"),
        5,
    );
    assert!(failed.iter().any(|e| matches!(
        e,
        Effect::ToWindow(line) if line.contains("install_failed")
    )));
    assert!(say(&mut s, r#"{"host":"go_back"}"#).contains(&Effect::GoBack));
}

#[test]
fn a_version_the_person_left_is_told_as_chosen() {
    let mut s = Supervisor::new(setup(WrapKey::Unsealed(String::new())));
    s.report_left(11);
    let start = s.start(1);
    assert!(start.iter().any(|e| matches!(
        e,
        Effect::ToEngine(line) if line.contains("update.failed") && line.contains(r#""chosen":true"#)
    )));
}
