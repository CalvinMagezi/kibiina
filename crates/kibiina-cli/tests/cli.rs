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
    assert!(out.contains("RECOVERY CARD") && out.contains("THE EIGHT WORDS"));
    kibiina(&["add", "farm.note", "bought", "feed", "--home", &home_a]);

    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm iPad"]);
    let request = out.lines().last().unwrap().to_string();
    assert!(request.starts_with("kib1-req-"));
    // The same request as a file, for a chat app that does not like a long line.
    let req_file = p("request.txt");
    let (code, _, err) = kibiina(&[
        "request",
        "--home",
        &home_b,
        "--label",
        "farm iPad",
        "--out",
        &req_file,
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(std::fs::read_to_string(&req_file).unwrap().trim(), request);
    let (code, out, err) = kibiina(&["invite", &request, "--role", "writer", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    let invite = out.lines().last().unwrap().to_string();
    // The invite can also come from a file: `@invite.txt`.
    let invite_file = p("invite.txt");
    std::fs::write(&invite_file, format!("{invite}\n")).unwrap();
    let at_file = format!("@{invite_file}");
    assert!(kibiina(&["join", &at_file, "--home", &home_b, "--folder", &folder]).0 == Some(0));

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

fn kibiina_in(args: &[&str], input: &str) -> (Option<i32>, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the kibiina binary runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The recovery card, the restore test, a restore on a blank device and a
/// checkpoint, through the command a person would type (S24, S53 in miniature).
#[test]
fn the_words_on_the_card_bring_everything_back_through_the_command_line() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-rec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, blank, folder, card) = (p("a"), p("blank"), p("shared"), p("card.html"));

    let (code, out, err) = kibiina(&[
        "init",
        "farm",
        "--home",
        &home,
        "--folder",
        &folder,
        "--card",
        &card,
        "--store-hint",
        "the shared drive folder called kibiina-farm",
    ]);
    assert_eq!(code, Some(0), "{err}");
    // The card is shown once, with the eight words numbered.
    let words: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let (n, w) = l.split_once(". ")?;
            (n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()) && !w.contains(' '))
                .then(|| w.to_string())
        })
        .collect();
    assert_eq!(words.len(), 8, "{out}");
    assert!(out.contains("the shared drive folder called kibiina-farm"));
    let html = std::fs::read_to_string(&card).unwrap();
    assert!(html.contains(&words[0]) && html.contains("To get your records back"));
    kibiina(&["add", "farm.note", "milk", "was", "high", "--home", &home]);
    assert_eq!(kibiina(&["sync", "--home", &home]).0, Some(0));
    let phrase = words.join(" ");

    // The restore test passes, and the words never reach a file in the profile.
    let (code, out, err) = kibiina_in(&["restore-test", "--home", &home], &phrase);
    assert_eq!(code, Some(0), "{out} {err}");
    assert!(out.contains("PASSED"), "{out}");
    for e in std::fs::read_dir(&home).unwrap().flatten() {
        if let Ok(text) = std::fs::read(e.path()) {
            assert!(
                !text
                    .windows(words[0].len() + 1 + words[1].len())
                    .any(|w| w == format!("{} {}", words[0], words[1]).as_bytes()),
                "the words appear in {:?}",
                e.path()
            );
        }
    }
    let (_, status, _) = kibiina(&["status", "--home", &home]);
    assert!(status.contains("Restore last tested: today"), "{status}");

    // A wrong word fails in plain words and changes nothing.
    let wrong = phrase.replacen(
        &words[3],
        if words[3] == "zoo" { "abandon" } else { "zoo" },
        1,
    );
    let (code, _, err) = kibiina_in(&["restore", "--home", &blank, "--folder", &folder], &wrong);
    assert_eq!(code, Some(1));
    assert!(err.contains("open nothing"), "{err}");

    // The right words bring it back on a blank device.
    let (code, out, err) = kibiina_in(&["restore", "--home", &blank, "--folder", &folder], &phrase);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Got it back"), "{out}");
    let (_, list, _) = kibiina(&["list", "--home", &blank]);
    assert!(list.contains("milk was high"), "{list}");

    // A checkpoint and its proof are checked by someone who has no circle at all.
    // The checkpoint travels as a file: with the post-quantum signature it is long.
    let cp_file = p("checkpoint.txt");
    let (code, out, err) = kibiina(&["checkpoint", "--home", &home, "--out", &cp_file]);
    assert_eq!(code, Some(0), "{err}");
    let fingerprint: String = out
        .lines()
        .find_map(|l| l.strip_prefix("Its long-term key, for your partner to keep: "))
        .expect("the key is printed")
        .split(' ')
        .collect();
    assert_eq!(fingerprint.len(), 64);
    let at_cp = format!("@{cp_file}");
    kibiina(&["add", "farm.note", "later", "--home", &home]);
    let proof = p("proof.bin");
    assert_eq!(
        kibiina(&["proof", &at_cp, &proof, "--home", &home]).0,
        Some(0)
    );
    let (code, out, err) = kibiina(&["verify", &at_cp, &proof]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Good."), "{out}");
    assert!(out.contains("a quantum computer cannot forge"), "{out}");
    assert!(out.contains(&format!("--pin {fingerprint}")), "{out}");
    // With the right pin it passes. With another key's pin it is refused.
    let (code, out, _) = kibiina(&["verify", &at_cp, &proof, "--pin", &fingerprint]);
    assert_eq!(code, Some(0));
    assert!(out.contains("matches the key you pinned"), "{out}");
    let (code, _, err) = kibiina(&["verify", &at_cp, &proof, "--pin", &"ab".repeat(32)]);
    assert_eq!(code, Some(1));
    assert!(err.contains("pinned"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}
