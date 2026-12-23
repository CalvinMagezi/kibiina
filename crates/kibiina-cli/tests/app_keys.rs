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

    let made = ok(&t, &["app", "key", "new", "one.key"], "");
    let paper = words(&made);
    ok(&t, &["app", "key", "check", "one.key"], &paper);
    let (good, said) = run(
        &t,
        &["app", "key", "check", "one.key"],
        "zoo ".repeat(24).as_str(),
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
            "",
        )
    };
    pack("one.key", "1", "v1.kibapp");
    let fingerprint = ok(&t, &["app", "key", "show", "one.key"], "");
    ok(
        &t,
        &["app", "install", "v1.kibapp", "--pin", fingerprint.trim()],
        "",
    );

    // The key file is lost: a release it signed is enough, with the paper.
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
        &paper,
    );
    let next_paper = words(&changed);
    assert_ne!(next_paper, paper);
    ok(&t, &["app", "key", "check", "two.key"], &next_paper);

    let said = ok(&t, &["app", "install", "two.key.kibkey"], "");
    assert!(said.contains("changed keys"), "{said}");
    pack("two.key", "2", "v2.kibapp");
    let said = ok(&t, &["app", "install", "v2.kibapp"], "");
    assert!(said.contains("version 2"), "{said}");
    let said = ok(&t, &["app", "status"], "");
    let new = ok(&t, &["app", "key", "show", "two.key"], "");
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
        &next_paper,
    );
    words(&again);
    pack("three.key", "3", "v3.kibapp");
    let said = ok(&t, &["app", "install", "v3.kibapp"], "");
    assert!(said.contains("version 3"), "{said}");
}
