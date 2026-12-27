//! `kibiina db` through the command a person types (ADR-0071): an app's
//! database is kept from one device, checked and taken over on another, and the
//! old home's late writes never become the current database.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("kibiina-db-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, s: &str) -> String {
        self.0.join(s).to_string_lossy().into_owned()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(home: &str, args: &[&str]) -> (bool, String) {
    let mut all = vec!["--home", home];
    all.extend(args);
    // `--home` goes first: what follows `--` belongs to the dump command.
    let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(&all)
        .output()
        .expect("the kibiina binary runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn ok(home: &str, args: &[&str]) -> String {
    let (good, text) = run(home, args);
    assert!(good, "{args:?}: {text}");
    text
}

fn no(home: &str, args: &[&str]) -> String {
    let (good, text) = run(home, args);
    assert!(!good, "{args:?} should have been refused: {text}");
    text
}

/// Two devices of one circle, sharing a folder.
fn two_devices(t: &Tmp) -> (String, String) {
    let (a, b, folder) = (t.path("a"), t.path("b"), t.path("shared"));
    ok(&a, &["init", "kennel", "--folder", &folder]);
    let request = ok(&b, &["request", "--label", "spare-laptop"]);
    let code = |text: &str, start: &str| {
        text.lines()
            .find(|l| l.starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {text}"))
            .to_string()
    };
    let invite = ok(&a, &["invite", &code(&request, "kib1-req-"), "--yes"]);
    ok(
        &b,
        &["join", &code(&invite, "kib1-inv-"), "--folder", &folder],
    );
    ok(&a, &["sync"]);
    ok(&b, &["sync"]);
    (a, b)
}

/// A made up kennel book, big enough for many parts.
fn make_book(path: &str, dogs: u32) {
    let db = rusqlite::Connection::open(path).unwrap();
    let _: String = db
        .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
        .unwrap();
    db.execute_batch("CREATE TABLE dog (id INTEGER PRIMARY KEY, name TEXT, note TEXT)")
        .unwrap();
    db.execute_batch("BEGIN").unwrap();
    for i in 0..dogs {
        db.execute(
            "INSERT INTO dog VALUES (?1, ?2, ?3)",
            rusqlite::params![i, format!("dog {i}"), "x".repeat(200)],
        )
        .unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
}

fn names(path: &str) -> (u32, String) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.query_row(
        "SELECT count(*), (SELECT name FROM dog WHERE id = 1) FROM dog",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn rename(path: &str, to: &str) {
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute("UPDATE dog SET name = ?1 WHERE id = 1", [to])
        .unwrap();
}

#[test]
fn a_database_moves_to_another_device_and_the_old_home_cannot_take_it_back_by_accident() {
    let t = Tmp::new("move");
    let (a, b) = two_devices(&t);
    let live = t.path("live.db");
    make_book(&live, 3000);
    // An app still has it open while it is kept.
    let app = rusqlite::Connection::open(&live).unwrap();
    app.execute("UPDATE dog SET name = 'Max' WHERE id = 1", [])
        .unwrap();

    let keep = ["db", "keep", "kennel", "--sqlite", live.as_str()];
    let first = ok(&a, &keep);
    assert!(first.contains("snapshot kept"), "{first}");
    assert!(ok(&a, &keep).contains("no change"));
    let listed = ok(&a, &["db", "list"]);
    assert!(listed.contains("this device"), "{listed}");
    assert!(listed.contains("not sent yet"), "{listed}");
    ok(&a, &["sync"]);
    ok(&b, &["sync"]);

    // The second device is not the home, and may not write over it by mistake.
    let refused = no(&b, &keep);
    assert!(refused.contains("home of kennel is now"), "{refused}");
    let drill = ok(&b, &["db", "check", "kennel"]);
    assert!(drill.contains("Restore drill passed"), "{drill}");

    // The home is gone: move it. A file that is there is never written over.
    let moved = t.path("moved.db");
    std::fs::write(&moved, b"something of mine").unwrap();
    assert!(no(&b, &["db", "take", "kennel", &moved]).contains("never writes over"));
    std::fs::remove_file(&moved).unwrap();
    // Nor beside a journal that SQLite would apply to it.
    std::fs::write(format!("{moved}-wal"), b"stale").unwrap();
    assert!(no(&b, &["db", "take", "kennel", &moved]).contains("never writes over"));
    std::fs::remove_file(format!("{moved}-wal")).unwrap();

    ok(&b, &["db", "take", "kennel", &moved]);
    assert_eq!(names(&moved), (3000, "Max".into()));
    assert!(Path::new(&moved).is_file());

    // The old home has not heard. What it saves now is never the current one.
    drop(app);
    rename(&live, "written by the old home");
    ok(&a, &keep);
    ok(&a, &["sync"]);
    ok(&b, &["sync"]);
    let versions = ok(&b, &["db", "list", "kennel"]);
    assert!(versions.contains("not used"), "{versions}");
    let again = t.path("again.db");
    ok(&b, &["db", "restore", "kennel", &again]);
    assert_eq!(names(&again).1, "Max");

    // Now it has heard, and stops.
    assert!(no(&a, &keep).contains("home of kennel is now"));

    // The new home carries on, and the old one can take it back by choice.
    rename(&moved, "Bella");
    ok(&b, &["db", "keep", "kennel", "--sqlite", &moved]);
    ok(&b, &["sync"]);
    let back = t.path("back.db");
    ok(&a, &["db", "take", "kennel", &back]);
    assert_eq!(names(&back).1, "Bella");

    // The plain copies made along the way are gone.
    for home in [&a, &b] {
        let left = std::fs::read_dir(Path::new(home).join("db-tmp"))
            .map(|d| d.count())
            .unwrap_or(0);
        assert_eq!(left, 0, "{home}");
    }
}

#[test]
fn a_change_sends_only_what_it_touched_and_a_sweep_leaves_the_snapshots() {
    let t = Tmp::new("cost");
    let (a, b) = two_devices(&t);
    let live = t.path("live.db");
    make_book(&live, 20_000); // about 4 MB
    let keep = ["db", "keep", "kennel", "--sqlite", live.as_str()];
    ok(&a, &keep);
    ok(&a, &["sync"]);
    let shared = t.0.join("shared").join("blobs");
    let held = || -> u64 {
        std::fs::read_dir(&shared)
            .unwrap()
            .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
            .map(|f| f.unwrap().metadata().unwrap().len())
            .sum()
    };
    let before = held();
    rename(&live, "one dog renamed");
    ok(&a, &keep);
    ok(&a, &["sync"]);
    let cost = held() - before;
    assert!(
        cost < 400 * 1024,
        "one renamed row cost {cost} of {before} bytes"
    );

    ok(&a, &["sweep", "--keep", "1", "--days", "0", "--yes"]);
    // The writer's own copies go, and a device that never had them reads all.
    ok(&a, &["tidy", "--days", "0"]);
    ok(&b, &["sync"]);
    assert!(ok(&b, &["db", "check", "kennel"]).contains("passed"));
}

#[cfg(unix)]
#[test]
fn what_a_command_prints_is_kept_and_a_failed_command_keeps_nothing() {
    let t = Tmp::new("dump");
    let (a, b) = two_devices(&t);
    let failed = no(&a, &["db", "keep", "shop", "--", "false"]);
    assert!(failed.contains("nothing was kept"), "{failed}");
    let silent = no(&a, &["db", "keep", "shop", "--", "true"]);
    assert!(silent.contains("empty"), "{silent}");
    assert!(ok(&a, &["db", "list"]).contains("No databases kept yet"));

    // Flags after `--` belong to the command.
    ok(
        &a,
        &[
            "db",
            "keep",
            "shop",
            "--",
            "printf",
            "%s\\n",
            "--clean; select 1;",
        ],
    );
    ok(&a, &["sync"]);
    ok(&b, &["sync"]);
    let out = t.path("shop.sql");
    ok(&b, &["db", "restore", "shop", &out]);
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "--clean; select 1;\n"
    );
    // A restore is not a move.
    assert!(no(&b, &["db", "keep", "shop", "--", "true"]).contains("home of shop"));
}
