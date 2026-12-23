//! `kibiina engine run`: what an app sees when it starts the command.

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn engine_run_speaks_only_json_lines_on_standard_output() {
    let home = std::env::temp_dir().join(format!("kibiina-cli-engine-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(["engine", "run", "--home"])
        .arg(&home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"{\"v\":1,\"id\":1,\"cmd\":\"engine.hello\",\"params\":{\"protocol\":1}}\n")
        .unwrap();
    // The end of input ends the engine.
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let lines: Vec<&str> = std::str::from_utf8(&out.stdout).unwrap().lines().collect();
    assert!(
        lines.iter().all(|l| l.starts_with("{\"v\":1,")),
        "{lines:?}"
    );
    assert!(lines[0].contains("engine.ready"), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("\"re\":1,\"ok\":true")),
        "{lines:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn engine_without_run_says_what_to_type() {
    let home = std::env::temp_dir().join(format!("kibiina-cli-noengine-{}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(["engine", "--home"])
        .arg(&home)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("kibiina engine run"));
    let _ = std::fs::remove_dir_all(&home);
}
