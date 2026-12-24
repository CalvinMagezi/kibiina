use super::*;

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("kib-up-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn put(at: &Path, text: &str) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(at, text).unwrap();
}

#[test]
fn a_mac_replaces_the_whole_app_and_others_the_program() {
    let mac = Target::of(Path::new(
        "/Applications/Kibiina.app/Contents/MacOS/kibiina-app",
    ));
    assert_eq!(mac.live(), Path::new("/Applications/Kibiina.app"));
    assert_eq!(mac.staged(), Path::new("/Applications/.Kibiina.new.app"));
    assert_eq!(
        mac.program(&mac.previous()),
        Path::new("/Applications/.Kibiina.previous.app/Contents/MacOS/kibiina-app")
    );
    let win = Target::of(Path::new("/p/Kibiina/kibiina-app.exe"));
    assert_eq!(win.live(), Path::new("/p/Kibiina/kibiina-app.exe"));
    assert_eq!(win.staged(), Path::new("/p/Kibiina/.kibiina-app.new.exe"));
    assert_eq!(win.program(&win.staged()), win.staged());
    // A program that only happens to sit in a folder called like a bundle.
    let odd = Target::of(Path::new("/x/Tools.app/bin/kibiina-app"));
    assert_eq!(odd.live(), Path::new("/x/Tools.app/bin/kibiina-app"));
}

#[test]
fn an_update_for_another_kind_of_install_is_refused() {
    let dir = Tmp::new("shape");
    let folder = dir.0.join("ready");
    put(&folder.join("kibiina-app.exe"), "new");
    put(
        &folder.join("Kibiina.app/Contents/MacOS/kibiina-app"),
        "new",
    );
    let mac = Target::of(&dir.0.join("Kibiina.app/Contents/MacOS/kibiina-app"));
    let file = Target::of(&dir.0.join("kibiina-app.exe"));
    assert!(stage(&mac, &folder, "kibiina-app.exe").is_err());
    assert!(stage(&file, &folder, "Kibiina.app/Contents/MacOS/kibiina-app").is_err());
    assert!(stage(&file, &folder, "../kibiina-app.exe").is_err());
    assert!(stage(&mac, &folder, "Kibiina.app/Contents/MacOS/other").is_err());
}

#[test]
fn swapping_keeps_the_old_one_and_going_back_restores_it() {
    let dir = Tmp::new("swap");
    let folder = dir.0.join("ready");
    put(
        &folder.join("Kibiina.app/Contents/MacOS/kibiina-app"),
        "new",
    );
    put(&folder.join("Kibiina.app/Contents/Info.plist"), "new list");
    let exe = dir.0.join("apps/Kibiina.app/Contents/MacOS/kibiina-app");
    put(&exe, "old");
    let t = Target::of(&exe);
    assert!(t.can_replace());
    assert!(swap_back(&t).is_err(), "nothing to go back to yet");
    stage(&t, &folder, "Kibiina.app/Contents/MacOS/kibiina-app").unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "old", "not yet");
    swap(&t).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "new");
    assert_eq!(fs::read_to_string(t.program(&t.previous())).unwrap(), "old");
    swap_back(&t).unwrap();
    assert_eq!(fs::read_to_string(&exe).unwrap(), "old");
    assert!(!t.previous().exists() && !t.failed().exists());
}

#[test]
fn a_start_is_counted_and_a_build_that_never_works_gives_up() {
    let dir = Tmp::new("marker");
    let at = dir.0.join("update.json");
    assert_eq!(on_start(&at, 7), OnStart::Nothing);
    let trial = Marker {
        version: 7,
        stage: Stage::Trial,
        tries: 0,
    };
    trial.write(&at).unwrap();
    assert_eq!(on_start(&at, 7), OnStart::Prove);
    assert_eq!(on_start(&at, 7), OnStart::Prove);
    assert_eq!(on_start(&at, 7), OnStart::GiveUp);
    Marker {
        stage: Stage::Failed,
        ..trial
    }
    .write(&at)
    .unwrap();
    assert_eq!(on_start(&at, 6), OnStart::Report(7));
    trial.write(&at).unwrap();
    assert_eq!(on_start(&at, 6), OnStart::Nothing, "never swapped");
    assert!(!at.exists());
    trial.write(&at).unwrap();
    on_start(&at, 7);
    works(&at, 7);
    assert_eq!(Marker::read(&at).unwrap().stage, Stage::Works);
    assert_eq!(on_start(&at, 7), OnStart::Nothing);
    assert!(!at.exists());
}

#[cfg(unix)]
fn script(at: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    put(at, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_staged_build_must_check_itself_and_say_the_right_number() {
    let dir = Tmp::new("check");
    let program = dir.0.join("app");
    let limit = Duration::from_secs(10);
    script(&program, "echo 'kibiina-app self-check ok build=12'");
    check_program(&program, 12, limit).unwrap();
    assert!(check_program(&program, 13, limit).is_err());
    script(
        &program,
        "echo 'kibiina-app self-check ok build=12'; exit 1",
    );
    assert!(check_program(&program, 12, limit).is_err());
    script(&program, "sleep 30");
    assert!(check_program(&program, 12, Duration::from_millis(300)).is_err());
    assert!(check_program(&dir.0.join("missing"), 12, limit).is_err());
}

#[cfg(unix)]
#[test]
fn a_new_build_that_dies_or_stays_silent_has_failed() {
    let dir = Tmp::new("watch");
    let at = dir.0.join("update.json");
    let trial = Marker {
        version: 2,
        stage: Stage::Trial,
        tries: 0,
    };
    let run = |body: &str| {
        let program = dir.0.join("app");
        script(&program, body);
        trial.write(&at).unwrap();
        let mut child = spawn(Command::new(program).arg(&at)).unwrap();
        let ok = watch(
            &mut child,
            &at,
            Duration::from_millis(600),
            Duration::from_millis(1500),
        );
        let _ = child.kill();
        let _ = child.wait();
        ok
    };
    let says =
        |stage: &str| format!(r#"echo '{{"version":2,"stage":"{stage}","tries":1}}' > "$1""#);
    assert!(!run("exit 1"), "it died");
    assert!(!run("sleep 30"), "it never said it was alive");
    assert!(run(&format!("{}; sleep 30", says("works"))));
    assert!(
        !run(&format!("{}; exit 3", says("alive"))),
        "it died after starting"
    );
    assert!(
        run(&format!("{}; sleep 30", says("alive"))),
        "it is waiting for the person"
    );
}

#[test]
fn the_engine_answers_a_self_check() {
    assert_eq!(
        self_check(41).unwrap(),
        "kibiina-app self-check ok build=41"
    );
}

/// A whole update with shell scripts standing in for builds. A script that is
/// asked to check itself prints the line; started normally it runs `body` with
/// the marker path as `$1`.
#[cfg(unix)]
#[test]
fn an_update_that_works_stays_and_one_that_does_not_is_undone() {
    let works = r#"echo '{"version":5,"stage":"works","tries":1}' > "$1"; sleep 2"#;
    let dies = "exit 9";
    for (body, want) in [(works, Applied::Updated), (dies, Applied::WentBack)] {
        let dir = Tmp::new("apply");
        let live = dir.0.join("app/kibiina-app");
        let log = dir.0.join("log");
        script(&live, &format!("echo old >> '{}'", log.display()));
        let folder = dir.0.join("ready");
        script(
            &folder.join("kibiina-app"),
            &format!(
                "if [ \"$1\" = --self-check ]; then echo 'kibiina-app self-check ok build=5'; exit 0; fi\n{body}"
            ),
        );
        let marker = dir.0.join("update.json");
        let target = Target::of(&live);
        let mut closed = false;
        let got = apply(
            &Install {
                target: &target,
                folder: &folder,
                entry: "kibiina-app",
                version: 5,
                marker: &marker,
                args: &[marker.to_string_lossy().into_owned()],
                alive: Duration::from_secs(5),
                works: Duration::from_secs(10),
            },
            || closed = true,
        );
        assert!(closed);
        assert_eq!(got, want);
        let old_is_back = fs::read_to_string(&live).unwrap().contains("echo old");
        assert_eq!(old_is_back, want == Applied::WentBack);
        if want == Applied::WentBack {
            assert_eq!(Marker::read(&marker).unwrap().stage, Stage::Failed);
            // The old build was started again.
            let end = Instant::now() + Duration::from_secs(5);
            while !log.exists() && Instant::now() < end {
                thread::sleep(Duration::from_millis(50));
            }
            assert!(log.exists(), "the old build did not start again");
        } else {
            assert!(target.previous().exists(), "kept until the next update");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_bad_build_changes_nothing() {
    let dir = Tmp::new("bad");
    let live = dir.0.join("app/kibiina-app");
    put(&live, "old");
    let folder = dir.0.join("ready");
    script(&folder.join("kibiina-app"), "exit 1");
    let target = Target::of(&live);
    let got = apply(
        &Install {
            target: &target,
            folder: &folder,
            entry: "kibiina-app",
            version: 5,
            marker: &dir.0.join("update.json"),
            args: &[],
            alive: ALIVE,
            works: WORKS,
        },
        || panic!("nothing may close for a bad build"),
    );
    assert!(matches!(got, Applied::Broken(_)), "{got:?}");
    assert_eq!(fs::read_to_string(&live).unwrap(), "old");
    assert!(!target.staged().exists() && !dir.0.join("update.json").exists());
}

/// Two real builds of the app: the newer one replaces the older as on a
/// person's computer, starts, finds its engine working and says so.
#[cfg(unix)]
#[test]
#[ignore = "needs a display and two builds: KIBIINA_APP_DIR=<empty folder> KIBIINA_REAL_OLD=<app> KIBIINA_REAL_NEW=<app> KIBIINA_REAL_BUILD=<new build> xvfb-run cargo test -p kibiina-desktop-core -- --ignored a_real_build"]
fn a_real_build_replaces_another() {
    let env = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let (old, new) = (env("KIBIINA_REAL_OLD"), env("KIBIINA_REAL_NEW"));
    let build: u64 = std::env::var("KIBIINA_REAL_BUILD")
        .unwrap()
        .parse()
        .unwrap();
    let dirs = crate::paths::Dirs::new(env("KIBIINA_APP_DIR"));
    let dir = Tmp::new("real");
    let live = dir.0.join("kibiina-app");
    let folder = dir.0.join("checked");
    fs::create_dir_all(&folder).unwrap();
    fs::copy(&old, &live).unwrap();
    fs::copy(&new, folder.join("kibiina-app")).unwrap();
    let marker = dirs.root.join("update.json");
    fs::create_dir_all(&dirs.root).unwrap();
    let target = Target::of(&live);
    let args = ["--background".to_string()];
    let got = apply(
        &Install {
            target: &target,
            folder: &folder,
            entry: "kibiina-app",
            version: build,
            marker: &marker,
            args: &args,
            alive: ALIVE,
            works: WORKS,
        },
        || {},
    );
    // End the new app before looking, whatever happened.
    let _ = crate::instance::ask_to_exit(&dirs);
    assert_eq!(got, Applied::Updated);
    assert_eq!(Marker::read(&marker).unwrap().stage, Stage::Works);
    assert_eq!(fs::read(&live).unwrap(), fs::read(&new).unwrap());
    assert_eq!(
        fs::read(target.previous()).unwrap(),
        fs::read(&old).unwrap()
    );
}
