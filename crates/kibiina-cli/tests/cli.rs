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

/// A hub started by the command, three devices that share no folder, a
/// restore from the hub, and the refusals a stranger gets.
#[test]
fn devices_with_no_shared_folder_keep_one_circle_through_a_hub() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let base = std::env::temp_dir().join(format!("kibiina-cli-hub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (hub_home, home_a, home_b, blank) = (p("hubhome"), p("a"), p("b"), p("blank"));

    // On loopback and a free port by default: no open port on the network.
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(["hub", "--home", &hub_home, "--listen", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let hub = Stop(child);
    let mut link = String::new();
    let mut said = String::new();
    while let Some(Ok(l)) = lines.next() {
        said.push_str(&l);
        said.push('\n');
        if let Some(rest) = l.trim().strip_prefix("kibiina link ") {
            link = rest.to_string();
            break;
        }
    }
    // The line is the secure road's: the hub's public key, a colon, the secret.
    assert!(link.starts_with("khub://"), "{said}");
    assert!(said.contains("Only this device can reach it"), "{said}");
    let token = link
        .trim_start_matches("khub://")
        .split('@')
        .next()
        .unwrap()
        .split_once(':')
        .unwrap()
        .1
        .to_string();
    assert!(token.len() == 64 && !said.contains("0.0.0.0"), "{said}");
    // The key is in a file only its owner can read.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(base.join("hubhome/hub.channel"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "the token file is open to others: {mode:o}"
        );
    }

    let (code, out, err) = kibiina(&["init", "farm", "--home", &home_a, "--hub", &link]);
    assert_eq!(code, Some(0), "{err}");
    let words: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let (n, w) = l.trim().split_once(". ")?;
            (n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()) && !w.contains(' '))
                .then(|| w.to_string())
        })
        .collect();
    assert_eq!(words.len(), 8, "{out}");
    kibiina(&["add", "farm.note", "bought", "feed", "--home", &home_a]);
    let (code, out, err) = kibiina(&["sync", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("This used about"), "{out}");
    // The address is kept without the key.
    let (_, status, _) = kibiina(&["status", "--home", &home_a]);
    assert!(!status.contains(&token));
    assert!(
        !std::fs::read(base.join("a/state.db"))
            .unwrap()
            .windows(token.len())
            .any(|w| w == token.as_bytes())
    );

    // The second device is linked with the one pasted line, then joins.
    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm phone"]);
    let request = out.lines().last().unwrap().to_string();
    let (_, out, _) = kibiina(&["invite", &request, "--home", &home_a]);
    let invite = out.lines().last().unwrap().to_string();
    let (code, out, err) = kibiina(&["link", &link, "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Reached the hub"), "{out}");
    assert_eq!(kibiina(&["join", &invite, "--home", &home_b]).0, Some(0));
    kibiina(&["sync", "--home", &home_a]);
    assert_eq!(kibiina(&["sync", "--home", &home_b]).0, Some(0));
    let (_, list, _) = kibiina(&["list", "--home", &home_b]);
    assert!(list.contains("bought feed"), "{list}");

    // Kept files travel the same road.
    let src = p("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(base.join("src/notes.txt"), b"herd list").unwrap();
    assert_eq!(kibiina(&["keep", &src, "--home", &home_a]).0, Some(0));
    kibiina(&["sync", "--home", &home_a]);
    kibiina(&["sync", "--home", &home_b]);
    let out_dir = p("fetched");
    let (code, _, err) = kibiina(&["fetch", &out_dir, "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        std::fs::read(base.join("fetched/notes.txt")).unwrap(),
        b"herd list"
    );

    // The words restore a blank device from the hub alone, through the
    // recovery member's key (a blank device is not on the hub's list), and the restore test passes.
    let phrase = words.join(" ");
    let (code, out, err) = kibiina_in(&["restore-test", "--home", &home_a], &phrase);
    assert_eq!(code, Some(0), "{out} {err}");
    assert!(out.contains("PASSED"), "{out}");
    let (code, out, err) = kibiina_in(&["restore", "--home", &blank, "--hub", &link], &phrase);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Got it back"), "{out}");
    let (_, list, _) = kibiina(&["list", "--home", &blank]);
    assert!(list.contains("bought feed"), "{list}");

    // Strangers last: a few wrong hellos shut their address out for a minute,
    // and every device here is on 127.0.0.1.
    // A stranger with the wrong secret gets no answer, and is told in plain
    // words that the link or the list is wrong. The link itself is saved.
    let wrong = link.replace(&token, &"00".repeat(32));
    let (code, out, _) = kibiina(&["link", &wrong, "--home", &p("stranger")]);
    assert_eq!(code, Some(0));
    assert!(out.contains("secure hello"), "{out}");
    // The right line from a device the circle does not list gets the same.
    let (code, out, _) = kibiina(&["link", &link, "--home", &p("stranger2")]);
    assert_eq!(code, Some(0));
    assert!(out.contains("secure hello"), "{out}");

    drop(hub);
    // With the hub gone, a sync says so and does not lose anything.
    let (code, _, err) = kibiina(&["sync", "--home", &home_a]);
    assert_eq!(code, Some(1));
    assert!(err.contains("cannot reach the hub"), "{err}");
    let (_, list, _) = kibiina(&["list", "--home", &home_a]);
    assert!(list.contains("bought feed"), "{list}");
    let _ = std::fs::remove_dir_all(&base);
}
