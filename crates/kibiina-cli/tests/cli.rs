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
    for cmd in [
        "init",
        "invite",
        "join",
        "request",
        "export",
        "import",
        "status",
        "sync",
        "restore-test",
    ] {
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

/// Two real processes, one shared folder, one hand-carried file. The whole of
/// Checkpoint E through the command a person would type.
#[test]
fn two_devices_converge_through_the_command_line() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home_a, home_b, home_c, folder) = (p("a"), p("b"), p("c"), p("shared"));

    let (code, out, err) = kibiina(&["init", "farm", "--home", &home_a, "--folder", &folder]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("recovery secret"));
    kibiina(&["add", "farm.note", "bought", "feed", "--home", &home_a]);

    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm iPad"]);
    let request = out.lines().last().unwrap().to_string();
    assert!(request.starts_with("kib1-req-"));
    let (code, out, err) = kibiina(&["invite", &request, "--role", "writer", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    let invite = out.lines().last().unwrap().to_string();
    assert!(kibiina(&["join", &invite, "--home", &home_b, "--folder", &folder]).0 == Some(0));

    assert_eq!(kibiina(&["sync", "--home", &home_a]).0, Some(0));
    assert_eq!(kibiina(&["sync", "--home", &home_b]).0, Some(0));
    let (_, list, _) = kibiina(&["list", "--home", &home_b]);
    assert!(list.contains("bought feed"), "{list}");
    kibiina(&["add", "farm.milk_sale", "12", "litres", "--home", &home_b]);
    kibiina(&["sync", "--home", &home_b]);
    kibiina(&["sync", "--home", &home_a]);
    let (_, list, _) = kibiina(&["list", "--home", &home_a]);
    assert!(list.contains("12 litres"), "{list}");

    // A third device gets everything from a file carried by hand.
    let (_, out, _) = kibiina(&["request", "--home", &home_c]);
    let request = out.lines().last().unwrap().to_string();
    let (_, out, _) = kibiina(&["invite", &request, "--role", "reader", "--home", &home_a]);
    let invite = out.lines().last().unwrap().to_string();
    kibiina(&["join", &invite, "--home", &home_c]);
    let file = p("farm.circle");
    assert_eq!(kibiina(&["export", &file, "--home", &home_a]).0, Some(0));
    let (code, _, err) = kibiina(&["import", &file, "--home", &home_c]);
    assert_eq!(code, Some(0), "{err}");
    let (_, list, _) = kibiina(&["list", "--home", &home_c]);
    assert!(
        list.contains("bought feed") && list.contains("12 litres"),
        "{list}"
    );

    // Plain words for a mistake.
    let (code, _, err) = kibiina(&["join", "kib1-inv-nonsense", "--home", &p("d")]);
    assert_eq!(code, Some(1));
    assert!(err.contains("kibiina:"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}
