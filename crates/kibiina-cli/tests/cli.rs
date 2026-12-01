use std::process::Command;

fn kibiina(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .output()
        .expect("the kibiina binary runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn version_and_help_work() {
    let (code, out, _) = kibiina(&["--version"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("kibiina "));
    let (code, out, _) = kibiina(&["help"]);
    assert_eq!(code, Some(0));
    for cmd in ["init", "invite", "join", "status", "sync", "restore-test"] {
        assert!(out.contains(cmd), "help lists {cmd}");
    }
}

#[test]
fn unbuilt_commands_say_so_and_fail_with_2() {
    let (code, _, err) = kibiina(&["restore-test"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("not implemented yet"));
}

#[test]
fn unknown_commands_fail_with_64() {
    let (code, _, err) = kibiina(&["frobnicate"]);
    assert_eq!(code, Some(64));
    assert!(err.contains("unknown command"));
}
