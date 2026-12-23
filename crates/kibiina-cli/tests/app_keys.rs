//! ADR-0044 through the command a publisher types: make a key, check the paper,
//! change keys, and a phone follows. Keys are throwaway.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

struct Tmp(PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(t: &Tmp, args: &[&str], typed: &str) -> (bool, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .arg("--home")
        .arg(t.0.join("home"))
        .current_dir(&t.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that asks for nothing may close its input first.
    let _ = child.stdin.take().unwrap().write_all(typed.as_bytes());
    let out = child.wait_with_output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn ok(t: &Tmp, args: &[&str], typed: &str) -> String {
    let (good, text) = run(t, args, typed);
    assert!(good, "{args:?}: {text}");
    text
}

/// A throwaway passphrase, as the first line of what is piped in.
const PASS: &str = "six throwaway words for a test\n";

/// The numbered words as a person would copy them.
fn words(screen: &str) -> String {
    let mut out = Vec::new();
    for line in screen.lines() {
        let mut parts = line.split_whitespace().peekable();
        while let Some(n) = parts.next() {
            let numbered = n
                .strip_suffix('.')
                .is_some_and(|d| d.parse::<usize>() == Ok(out.len() + 1));
            if numbered && out.len() < 24 {
                out.extend(parts.next());
            }
        }
    }
    assert_eq!(out.len(), 24, "{screen}");
    out.join(" ")
}

#[test]
fn a_publisher_changes_keys_with_the_paper_and_the_phone_follows() {
    let t = Tmp(std::env::temp_dir().join(format!("kibiina-cli-keys-{}", std::process::id())));
    std::fs::create_dir_all(t.0.join("site")).unwrap();
    std::fs::write(t.0.join("site/index.html"), "<!doctype html>dairy").unwrap();

    let (good, said) = run(&t, &["app", "key", "new", "one.key"], "too short\n");
    assert!(!good && said.contains("too short"), "{said}");
    assert!(!t.0.join("one.key").exists());

    let made = ok(&t, &["app", "key", "new", "one.key"], PASS);
    let paper = words(&made);
    let file = std::fs::read_to_string(t.0.join("one.key")).unwrap();
    assert!(file.starts_with("kibiina-app-key/3\nargon2id 262144 3 1\n"));
    let checked = format!("{PASS}{paper}");
    ok(&t, &["app", "key", "check", "one.key"], &checked);
    let (good, said) = run(
        &t,
        &["app", "key", "show", "one.key"],
        "six throwaway words for a tesT\n",
    );
    assert!(!good && said.contains("wrong passphrase"), "{said}");
    let (good, said) = run(
        &t,
        &["app", "key", "check", "one.key"],
        &format!("{PASS}{}", "zoo ".repeat(24)),
    );
    assert!(!good, "{said}");

    let pack = |key: &str, version: &str, out: &str| {
        ok(
            &t,
            &[
                "app",
                "pack",
                "site",
                "--app",
                "dairy",
                "--version",
                version,
                "--key",
                key,
                "--out",
                out,
            ],
            PASS,
        )
    };
    pack("one.key", "1", "v1.kibapp");
    let fingerprint = ok(&t, &["app", "key", "show", "one.key"], PASS);
    ok(
        &t,
        &["app", "install", "v1.kibapp", "--pin", fingerprint.trim()],
        "",
    );

    // The key file is lost (or its passphrase): a release it signed is enough,
    // with the paper. The new file gets its own passphrase.
    std::fs::remove_file(t.0.join("one.key")).unwrap();
    let changed = ok(
        &t,
        &[
            "app",
            "key",
            "change",
            "v1.kibapp",
            "--last-good",
            "dairy=1",
            "--out",
            "two.key",
        ],
        &checked,
    );
    let next_paper = words(&changed);
    assert_ne!(next_paper, paper);
    let checked = format!("{PASS}{next_paper}");
    ok(&t, &["app", "key", "check", "two.key"], &checked);

    let said = ok(&t, &["app", "install", "two.key.kibkey"], "");
    assert!(said.contains("changed keys"), "{said}");
    pack("two.key", "2", "v2.kibapp");
    let said = ok(&t, &["app", "install", "v2.kibapp"], "");
    assert!(said.contains("version 2"), "{said}");
    let said = ok(&t, &["app", "status"], "");
    let new = ok(&t, &["app", "key", "show", "two.key"], PASS);
    assert!(said.contains(new.trim()), "{said}");

    // And once more, from the new key file.
    let again = ok(
        &t,
        &[
            "app",
            "key",
            "change",
            "two.key",
            "--last-good",
            "dairy=2",
            "--out",
            "three.key",
        ],
        // The old file's passphrase, the new one, then the words.
        &format!("{PASS}{PASS}{next_paper}"),
    );
    words(&again);
    pack("three.key", "3", "v3.kibapp");
    let said = ok(&t, &["app", "install", "v3.kibapp"], "");
    assert!(said.contains("version 3"), "{said}");
}

#[test]
fn a_key_file_with_no_passphrase_signs_nothing_until_it_is_locked() {
    let t = Tmp(std::env::temp_dir().join(format!("kibiina-cli-lock-{}", std::process::id())));
    std::fs::create_dir_all(t.0.join("site")).unwrap();
    std::fs::write(t.0.join("site/index.html"), "<!doctype html>dairy").unwrap();
    // As `key new` wrote it before the lock: two 32 byte values in the clear.
    let plain = format!(
        "kibiina-app-key/2\n{}\n{}\n",
        "01".repeat(32),
        "02".repeat(32)
    );
    std::fs::write(t.0.join("old.key"), &plain).unwrap();
    let pack = [
        "app",
        "pack",
        "site",
        "--app",
        "dairy",
        "--version",
        "1",
        "--key",
        "old.key",
        "--out",
        "v1.kibapp",
    ];
    let (good, said) = run(&t, &pack, PASS);
    assert!(!good && said.contains("app key lock"), "{said}");
    assert!(!t.0.join("v1.kibapp").exists());

    ok(
        &t,
        &["app", "key", "lock", "old.key", "--out", "new.key"],
        PASS,
    );
    let first = ok(&t, &["app", "key", "show", "new.key"], PASS);
    // A second lock is a change of passphrase: same key, and nothing is replaced.
    let other = "another throwaway phrase here\n";
    let (good, said) = run(
        &t,
        &["app", "key", "lock", "new.key", "--out", "old.key"],
        &format!("{PASS}{other}"),
    );
    assert!(!good && said.contains("exists already"), "{said}");
    assert_eq!(std::fs::read_to_string(t.0.join("old.key")).unwrap(), plain);
    ok(
        &t,
        &["app", "key", "lock", "new.key", "--out", "newer.key"],
        &format!("{PASS}{other}"),
    );
    assert_eq!(ok(&t, &["app", "key", "show", "newer.key"], other), first);
    let (good, said) = run(&t, &["app", "key", "show", "newer.key"], PASS);
    assert!(!good, "{said}");
}

#[test]
fn a_release_waits_for_the_witness_and_only_the_spare_drops_one() {
    let t = Tmp(std::env::temp_dir().join(format!("kibiina-cli-witness-{}", std::process::id())));
    std::fs::create_dir_all(t.0.join("site")).unwrap();
    std::fs::write(t.0.join("site/index.html"), "<!doctype html>dairy").unwrap();

    ok(&t, &["app", "key", "new", "witness.key"], PASS);
    let id = ok(&t, &["app", "key", "witness-id", "witness.key"], PASS);
    let id = id.trim();

    let (good, said) = run(&t, &["app", "key", "new", "no.key", "--need", "1"], PASS);
    assert!(!good && said.contains("--witness"), "{said}");
    assert!(!t.0.join("no.key").exists());

    let made = ok(&t, &["app", "key", "new", "one.key", "--witness", id], PASS);
    assert!(made.contains("needs 1 of 1 witnesses"), "{made}");
    let paper = words(&made);

    let pack = |key: &str, version: &str, out: &str| {
        ok(
            &t,
            &[
                "app",
                "pack",
                "site",
                "--app",
                "dairy",
                "--version",
                version,
                "--key",
                key,
                "--out",
                out,
            ],
            PASS,
        )
    };
    let approve = |file: &str, key: &str, out: &str| {
        run(
            &t,
            &["app", "approve", file, "--key", key, "--out", out],
            PASS,
        )
    };

    let said = pack("one.key", "1", "v1.kibapp");
    assert!(said.contains("No phone will run it yet"), "{said}");
    let fingerprint = ok(&t, &["app", "key", "show", "one.key"], PASS);
    let install = ["app", "install", "v1a.kibapp", "--pin", fingerprint.trim()];
    let (good, said) = run(
        &t,
        &["app", "install", "v1.kibapp", "--pin", fingerprint.trim()],
        "",
    );
    assert!(!good && said.contains("must approve"), "{said}");

    // The publisher's own key is not a witness.
    let (good, said) = approve("v1.kibapp", "one.key", "v1a.kibapp");
    assert!(!good && said.contains("does not ask this key"), "{said}");
    // A witness can say which folder they reviewed. Another one stops it.
    std::fs::create_dir_all(t.0.join("other")).unwrap();
    std::fs::write(t.0.join("other/index.html"), "<!doctype html>not dairy").unwrap();
    let reviewed = |folder: &str| {
        run(
            &t,
            &[
                "app",
                "approve",
                "v1.kibapp",
                "--key",
                "witness.key",
                "--out",
                "v1a.kibapp",
                "--same-as",
                folder,
            ],
            PASS,
        )
    };
    let (good, said) = reviewed("other");
    assert!(!good && said.contains("differs: index.html"), "{said}");
    assert!(!t.0.join("v1a.kibapp").exists());
    let (good, said) = reviewed("site");
    assert!(good && said.contains("1 of the 1"), "{said}");
    ok(&t, &install, "");

    // A new working key keeps the witness, also when only a release is left and
    // that release was never approved.
    std::fs::remove_file(t.0.join("one.key")).unwrap();
    let changed = ok(
        &t,
        &[
            "app",
            "key",
            "change",
            "v1.kibapp",
            "--last-good",
            "dairy=1",
            "--out",
            "two.key",
        ],
        &format!("{PASS}{paper}"),
    );
    assert!(changed.contains("needs 1 of 1 witnesses"), "{changed}");
    let next_paper = words(&changed);
    pack("two.key", "2", "v2.kibapp");
    let (good, said) = run(&t, &["app", "install", "v2.kibapp"], "");
    assert!(!good && said.contains("must approve"), "{said}");
    let (good, said) = approve("v2.kibapp", "witness.key", "v2a.kibapp");
    assert!(good, "{said}");
    let said = ok(&t, &["app", "install", "v2a.kibapp"], "");
    assert!(said.contains("version 2"), "{said}");

    // The spare drops the witness, and the phone follows.
    let dropped = ok(
        &t,
        &[
            "app",
            "key",
            "change",
            "two.key",
            "--witness",
            "none",
            "--last-good",
            "dairy=2",
            "--out",
            "three.key",
        ],
        &format!("{PASS}{PASS}{next_paper}"),
    );
    assert!(dropped.contains("No witness has to approve"), "{dropped}");
    pack("three.key", "3", "v3.kibapp");
    let said = ok(&t, &["app", "install", "v3.kibapp"], "");
    assert!(said.contains("version 3"), "{said}");
}
