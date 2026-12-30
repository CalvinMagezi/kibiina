use std::process::Command;

fn kibiina(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .env("KIBIINA_HINTS", "1")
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
    // Built from a git checkout, it names the commit, so two builds can be told apart (G-191).
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let head = Command::new("git")
        .args(["-C", root, "rev-parse", "HEAD"])
        .output();
    if let (Ok(head), None) = (head, std::env::var_os("KIBIINA_BUILD")) {
        if head.status.success() && std::path::Path::new(root).join(".git").exists() {
            let head = String::from_utf8_lossy(&head.stdout);
            assert!(out.contains(&head[..12]), "{out} does not name {head}");
        }
    }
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
    let (code, out, err) = kibiina(&[
        "invite", &request, "--role", "writer", "--yes", "--home", &home_a,
    ]);
    assert_eq!(code, Some(0), "{err}");
    let invite = out.lines().last().unwrap().to_string();
    // The invite can also come from a file: `@invite.txt`.
    let invite_file = p("invite.txt");
    std::fs::write(&invite_file, format!("{invite}\n")).unwrap();
    let at_file = format!("@{invite_file}");
    assert!(kibiina(&["join", &at_file, "--home", &home_b, "--folder", &folder]).0 == Some(0));
    // A device that joined can write at once, before it has ever synced.
    let (code, _, err) = kibiina(&["add", "farm.note", "written offline", "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");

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
    let (_, out, _) = kibiina(&[
        "invite", &request, "--role", "reader", "--yes", "--home", &home_a,
    ]);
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
    // A reader is told, and nothing is saved as if it counted (G-504).
    let (code, out, err) = kibiina(&["add", "farm.note", "from a reader", "--home", &home_c]);
    assert_eq!(code, Some(1), "{out}");
    assert!(err.contains("would never count"), "{err}");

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
        .env("KIBIINA_HINTS", "1")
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

fn kibiina_env(
    args: &[&str],
    input: &str,
    home_env: &std::path::Path,
) -> (Option<i32>, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(args)
        .env("KIBIINA_HINTS", "1")
        .env("HOME", home_env)
        // Where Windows keeps the same things.
        .env("USERPROFILE", home_env)
        .env("LOCALAPPDATA", home_env)
        .env("KIBIINA_LABEL", "test-machine")
        .env_remove("KIBIINA_HOME")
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

fn scratch(name: &str) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!("kibiina-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

/// A new device is let in by carrying two files, with no code typed or pasted.
/// Also the old dead end: joining with no folder, then fixing it.
#[test]
fn a_device_is_let_in_by_files_and_a_missing_folder_is_explained() {
    let base = scratch("files");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home_a, home_b, folder) = (p("a"), p("b"), p("shared"));
    let (req, inv) = (p("request.txt"), p("invite.txt"));

    assert_eq!(
        kibiina(&["init", "farm", "--home", &home_a, "--folder", &folder]).0,
        Some(0)
    );

    let (code, out, err) = kibiina(&[
        "request", "--home", &home_b, "--label", "laptop B", "--out", &req,
    ]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Wrote the request"), "{out}");
    assert!(out.contains("This device is "), "{out}");
    assert!(
        !out.contains("kib1-req-"),
        "the code goes to the file, not the screen: {out}"
    );
    let request = std::fs::read_to_string(&req).unwrap();
    assert!(request.starts_with("kib1-req-"));

    // The codes the wrong way round are named, not just refused.
    let (code, _, err) = kibiina(&["invite", &format!("@{inv}"), "--home", &home_a]);
    assert_eq!(code, Some(1));
    assert!(err.contains("could not read"), "{err}");

    // At a keyboard the admin is asked, and answers.
    let (code, out, err) = kibiina_in(
        &[
            "invite",
            &format!("@{req}"),
            "--home",
            &home_a,
            "--out",
            &inv,
        ],
        "y\n",
    );
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Wrote it to"), "{out}");
    assert!(err.contains("A request from \"laptop B\""), "{err}");
    assert!(err.contains("kibiina sync"), "a next step is said: {err}");
    let invite = std::fs::read_to_string(&inv).unwrap();
    assert!(invite.starts_with("kib1-inv-"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in [&req, &inv] {
            let mode = std::fs::metadata(f).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{f} is private");
        }
    }
    let (code, _, err) = kibiina(&["join", &req, "--home", &home_b]);
    assert_eq!(code, Some(1));
    assert!(err.contains("a request code, not an invite code"), "{err}");
    assert_eq!(kibiina(&["sync", "--home", &home_a]).0, Some(0));

    // A wrapped invite on standard input works, and the home stays private.
    let wrapped: String = invite
        .trim()
        .as_bytes()
        .chunks(60)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    let (code, out, err) = kibiina_in(&["join", "-", "--home", &home_b], &wrapped);
    assert_eq!(code, Some(0), "{err}");
    // No folder yet: it says exactly what to type, and that works.
    assert!(out.contains("does not know the shared folder"), "{out}");
    assert!(err.contains("kibiina sync --folder"), "{err}");
    let (code, _, err) = kibiina(&["sync", "--home", &home_b]);
    assert_eq!(code, Some(1));
    assert!(!err.contains("bad encoding"), "{err}");
    assert!(err.contains("kibiina sync --folder"), "{err}");
    let (code, _, err) = kibiina(&["sync", "--folder", &folder, "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&home_b).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "the home is closed to other people");
    }
}

#[test]
fn the_guided_setup_starts_a_circle_and_lets_a_second_device_in() {
    let base = scratch("setup");
    let home = base.join("user");
    let synced = home.join("Dropbox");
    std::fs::create_dir_all(&synced).unwrap();
    let (a, b) = (
        base.join("a").to_string_lossy().into_owned(),
        base.join("b").to_string_lossy().into_owned(),
    );

    // First device: 1 (start), device name, circle name, folder 1, no card.
    let (code, out, err) = kibiina_env(&["setup", "--home", &a], "1\nlaptop\nfarm\n1\nn\n", &home);
    assert_eq!(code, Some(0), "{out}\n{err}");
    assert!(out.contains("THE EIGHT WORDS"), "{out}");
    assert!(home.join("Dropbox/kibiina").is_dir());

    // Second device: 2 (join, step one), name, folder 1. It makes a request file and stops.
    let (code, out, err) = kibiina_env(&["setup", "--home", &b], "2\nphone\n1\n", &home);
    assert_eq!(code, Some(0), "{out}\n{err}");
    let request = home.join("kibiina-request-phone.txt");
    assert!(request.is_file(), "{out}");

    // First device again: now it is in a circle, so it offers to let a device in.
    let answer = format!("1\n{}\ny\n", request.display());
    let (code, out, err) = kibiina_env(&["setup", "--home", &a], &answer, &home);
    assert_eq!(code, Some(0), "{out}\n{err}");
    assert!(out.contains("already in the circle \"farm\""), "{out}");
    let invite = std::fs::read_dir(&home)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("kibiina-invite-")
        })
        .expect("an invite file was written");

    // Second device finishes through setup: 3 (I have the invite), folder 1, the file.
    let answer = format!("3\n1\n{}\n", invite.display());
    let (code, out, err) = kibiina_env(&["setup", "--home", &b], &answer, &home);
    assert_eq!(code, Some(0), "{out}\n{err}");
    // An empty input must not hang or invent an answer.
    let (code, _, err) = kibiina_env(
        &["setup", "--home", &base.join("c").to_string_lossy()],
        "",
        &home,
    );
    assert_eq!(code, Some(1));
    assert!(err.contains("no answer"), "{err}");
    let (_, members, _) = kibiina(&["members", "--home", &b]);
    assert!(members.contains("phone"), "{members}");
}

#[test]
fn doctor_says_what_to_fix_and_changes_nothing() {
    let base = scratch("doctor");
    let (home, folder) = (
        base.join("a").to_string_lossy().into_owned(),
        base.join("shared").to_string_lossy().into_owned(),
    );
    let (code, out, _) = kibiina(&["doctor", "--home", &home]);
    assert_eq!(code, Some(1));
    assert!(out.contains("not in a circle"), "{out}");
    assert!(out.contains("kibiina setup"), "{out}");

    kibiina(&["init", "farm", "--home", &home, "--folder", &folder]);
    kibiina(&["sync", "--home", &home]);
    let (code, out, _) = kibiina(&["doctor", "--home", &home]);
    assert_eq!(code, Some(1), "the words are untested: {out}");
    assert!(out.contains("in the circle \"farm\""), "{out}");
    assert!(out.contains("is there and can be read"), "{out}");
    assert!(out.contains("restore-test"), "{out}");

    std::fs::remove_dir_all(&folder).unwrap();
    let (_, out, _) = kibiina(&["doctor", "--home", &home]);
    assert!(out.contains("is not there right now"), "{out}");

    // Neither a folder nor a hub: told to set one, and the hub is named too.
    let lone = base.join("lone").to_string_lossy().into_owned();
    kibiina(&["init", "farm", "--home", &lone]);
    let (code, out, _) = kibiina(&["doctor", "--home", &lone]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("no shared folder or hub is set"), "{out}");
    assert!(out.contains("kibiina link"), "{out}");
}

#[test]
fn small_kindnesses() {
    let base = scratch("kind");
    let home = base.join("a").to_string_lossy().into_owned();
    // Options before the command work.
    kibiina(&["init", "farm", "--home", &home]);
    let (code, out, _) = kibiina(&["--home", &home, "list"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("No records yet"), "{out}");
    // An empty record is refused.
    let (code, _, err) = kibiina(&["add", "farm.note", "--home", &home]);
    assert_eq!(code, Some(1));
    assert!(err.contains("nothing to save"), "{err}");
    // Errors do not wear the word "encoding" when it is not about encoding.
    let (_, _, err) = kibiina(&["list", "--home", &base.join("empty").to_string_lossy()]);
    assert!(!err.contains("bad encoding"), "{err}");
    // Help leads a new person to setup, and lists the commands that exist.
    let (_, out, _) = kibiina(&["help"]);
    assert!(out.contains("kibiina setup"), "{out}");
    for c in ["doctor", "new-words", "completions", "keep", "fetch"] {
        assert!(out.contains(c), "help lists {c}");
    }
    let (code, out, _) = kibiina(&["completions", "bash"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("complete") && out.contains("setup"), "{out}");
}

/// A script that joins stderr to stdout and takes the last line as the code
/// (as `scripts/device-smoke.sh` does) must still get the code.
#[test]
fn next_steps_stay_out_of_a_script_that_reads_the_last_line() {
    let base = scratch("quiet");
    let (a, b) = (
        base.join("a").to_string_lossy().into_owned(),
        base.join("b").to_string_lossy().into_owned(),
    );
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(args)
            .output()
            .unwrap();
        let mut all = String::from_utf8_lossy(&out.stdout).into_owned();
        all.push_str(&String::from_utf8_lossy(&out.stderr));
        all
    };
    run(&["init", "farm", "--home", &a]);
    let req = run(&["request", "--home", &b]);
    assert!(
        req.lines().last().unwrap().starts_with("kib1-req-"),
        "{req}"
    );
    assert!(!req.contains("Next:"), "{req}");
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

    // G-291: a device that reaches the others through the hub has no shared
    // folder, and doctor must not tell it to set one. It says which hub, and
    // never shows the key.
    let (_, doc, _) = kibiina(&["doctor", "--home", &home_a]);
    assert!(!doc.contains("no shared folder"), "{doc}");
    assert!(!doc.contains("kibiina sync --folder"), "{doc}");
    assert!(doc.contains("through the hub at"), "{doc}");
    assert!(!doc.contains(&token), "{doc}");

    // The second device is linked with the one pasted line, then joins.
    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm phone"]);
    let request = out.lines().last().unwrap().to_string();
    let (_, out, _) = kibiina(&["invite", &request, "--yes", "--home", &home_a]);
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
    let (code, out, err) = kibiina(&["fetch", &out_dir, "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        std::fs::read(base.join("fetched/notes.txt")).unwrap(),
        b"herd list"
    );
    assert!(out.contains("of data from the hub at"), "{out}");
    // G-310: the size was said before it was read, on stderr. A script is not
    // asked anything.
    assert!(
        err.contains("to read from the hub, for 1 file") && !err.contains("Go on?"),
        "{err}"
    );
    // G-157: the running total is there to see.
    let (_, status, _) = kibiina(&["status", "--home", &home_b]);
    assert!(status.contains("Data used with a hub: about"), "{status}");
    // G-305: asked, doctor says the hub answers. Not asked, it says how to ask.
    let (_, doc, _) = kibiina(&["doctor", "--home", &home_a]);
    assert!(
        doc.contains("doctor --hub") && !doc.contains("ok    the hub at"),
        "{doc}"
    );
    let (_, doc, _) = kibiina(&["doctor", "--hub", "--home", &home_a]);
    assert!(
        doc.contains("ok    the hub at") && doc.contains("answers"),
        "{doc}"
    );
    assert!(!doc.contains(&token), "{doc}");
    let (code, _, err) = kibiina(&["doctor", "--hub", &link, "--home", &home_a]);
    assert_eq!(code, Some(1));
    assert!(err.contains("takes no address"), "{err}");
    let (code, _, err) = kibiina(&["sync", "--home", &home_a, "--hub"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("--hub needs a value"), "{err}");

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
    // G-319: the long error is printed once, then one short line.
    assert_eq!(err.matches("Gave up after").count(), 1, "{err}");
    assert!(err.contains("nothing was synced"), "{err}");
    // G-305: a stopped hub no longer looks fine to a person who asks.
    let (code, doc, _) = kibiina(&["doctor", "--hub", "--home", &home_a]);
    assert_eq!(code, Some(1));
    assert!(
        doc.contains("FIX") && doc.contains("did not answer"),
        "{doc}"
    );
    let (_, list, _) = kibiina(&["list", "--home", &home_a]);
    assert!(list.contains("bought feed"), "{list}");
    let _ = std::fs::remove_dir_all(&base);
}

/// G-288. Every device but the hub is lost. The words restore a blank device
/// from the hub alone, and then `sync` and `fetch` work at once on that device's
/// own key, with no other device running first. Strangers that retry on the way
/// do not shut anyone out.
#[test]
fn restore_with_only_the_hub_left_then_sync_and_fetch_work_at_once() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let base = scratch("lost-all");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (hub_home, home_a, blank) = (p("hubhome"), p("a"), p("blank"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args(["hub", "--home", &hub_home, "--listen", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let _hub = Stop(child);
    let mut link = String::new();
    while let Some(Ok(l)) = lines.next() {
        if let Some(rest) = l.trim().strip_prefix("kibiina link ") {
            link = rest.to_string();
            break;
        }
    }
    assert!(link.starts_with("khub://"), "{link}");

    // The only device writes, keeps a file, syncs, and is then lost.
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
    let src = p("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(base.join("src/notes.txt"), b"herd list").unwrap();
    assert_eq!(kibiina(&["keep", &src, "--home", &home_a]).0, Some(0));
    assert_eq!(kibiina(&["sync", "--home", &home_a]).0, Some(0));

    // A blank device restores from the hub. The hub does not know its own key.
    let phrase = words.join(" ");
    let (code, out, err) = kibiina_in(&["restore", "--home", &blank, "--hub", &link], &phrase);
    assert_eq!(code, Some(0), "{out} {err}");
    assert!(out.contains("Got it back"), "{out}");
    assert!(
        !out.contains("not on the hub's list"),
        "the restore left the device unlisted: {out}"
    );

    // Strangers that hold the line but are not listed retry a few times. They
    // must not shut the address out for the restored device (G-297).
    for n in 0..4 {
        let (code, out, _) = kibiina(&["link", &link, "--home", &p(&format!("stranger{n}"))]);
        assert_eq!(code, Some(0));
        assert!(out.contains("secure hello"), "{out}");
    }

    // The restored device works on its own key, at once.
    let (code, out, err) = kibiina(&["sync", "--home", &blank]);
    assert_eq!(code, Some(0), "{out} {err}");
    let out_dir = p("fetched");
    let (code, out, err) = kibiina(&["fetch", &out_dir, "--home", &blank]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        std::fs::read(base.join("fetched/notes.txt")).unwrap(),
        b"herd list"
    );
    // G-289: fetch says what it used. Here the pieces came from the hub.
    assert!(
        out.contains("This used about ") && out.contains("of data from the hub at"),
        "{out}"
    );
    // Again: nothing is missing, so nothing is downloaded, and it says so.
    let (code, out, err) = kibiina(&["fetch", &out_dir, "--home", &blank]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("This used no data"), "{out}");
    kibiina(&[
        "add",
        "farm.note",
        "after",
        "the",
        "restore",
        "--home",
        &blank,
    ]);
    let (code, _, err) = kibiina(&["sync", "--home", &blank]);
    assert_eq!(code, Some(0), "{err}");
    let (_, list, _) = kibiina(&["list", "--home", &blank]);
    assert!(
        list.contains("bought feed") && list.contains("after the restore"),
        "{list}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// G-142 and G-298. A hub told which device to expect goes to that device and
/// no other. And a hub whose list was made by an older command, with the
/// recovery member as a plain member, is put right by the admin's next `sync`,
/// with nothing changed in the circle.
#[test]
fn a_hub_takes_the_expected_owner_and_an_old_list_is_put_right() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    // Start a hub and read its link line.
    fn start(args: &[&str]) -> (Stop, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let child = Stop(child);
        let (mut link, mut said) = (String::new(), String::new());
        while let Some(Ok(l)) = lines.next() {
            said.push_str(&l);
            said.push('\n');
            if let Some(rest) = l.trim().strip_prefix("kibiina link ") {
                link = rest.to_string();
            }
            if l.contains("holds a secret") {
                break;
            }
        }
        assert!(link.starts_with("khub://"), "{said}");
        // Keep reading so the hub never blocks on a full pipe.
        std::thread::spawn(move || lines.for_each(drop));
        (child, link, said)
    }

    let base = scratch("expect");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (hub_home, home_a) = (p("hubhome"), p("a"));
    let (code, _, err) = kibiina(&["init", "farm", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    let (_, status, _) = kibiina(&["status", "--home", &home_a]);
    let number = status
        .lines()
        .find_map(|l| l.strip_prefix("Number of this device, for a new hub: "))
        .expect("status shows the number")
        .trim()
        .to_string();

    // A free port, kept across the restart so the linked device finds the hub.
    let listen = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let args = [
        "hub", "--home", &hub_home, "--listen", &listen, "--expect", &number,
    ];
    let (hub, link, said) = start(&args);
    assert!(said.contains("Only the device with the number"), "{said}");
    // Somebody else who was sent the line gets there first.
    let (_, out, _) = kibiina(&["link", &link, "--home", &p("other")]);
    assert!(out.contains("secure hello"), "{out}");
    let (code, out, err) = kibiina(&["link", &link, "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Reached the hub"), "{out}");
    assert!(out.contains(&number), "{out}");
    let (code, out, err) = kibiina(&["sync", "--home", &home_a]);
    assert_eq!(code, Some(0), "{out} {err}");

    // Make the list what an older command sent: the recovery member a plain
    // member, and the mark in its old two-part form.
    drop(hub);
    let roster_path = base.join("hubhome/hub.roster");
    let roster = std::fs::read_to_string(&roster_path).unwrap();
    let mine = number.replace('-', "");
    let old: Vec<String> = roster
        .lines()
        .map(|l| match l.strip_suffix(" admin") {
            Some(key) if !key.starts_with(&mine) => format!("{key} member"),
            _ => l.to_string(),
        })
        .collect();
    let old = old.join("\n") + "\n";
    assert_ne!(old, roster, "{roster}");
    std::fs::write(&roster_path, &old).unwrap();
    let mark_path = base.join("a/hub-roster.sent");
    let mark = std::fs::read_to_string(&mark_path).unwrap();
    let two: Vec<&str> = mark.split(' ').take(2).collect();
    std::fs::write(&mark_path, two.join(" ")).unwrap();

    let (_hub, _, said) = start(&args);
    assert!(said.contains("already has an owner"), "{said}");
    let (code, out, err) = kibiina(&["sync", "--home", &home_a]);
    assert_eq!(code, Some(0), "{out} {err}");
    assert_eq!(std::fs::read_to_string(&roster_path).unwrap(), roster);
    let _ = std::fs::remove_dir_all(&base);
}

/// Any command opens a home, and that used to fix the device's name for good.
#[test]
fn a_label_given_later_still_names_a_device_that_has_not_joined() {
    let base = scratch("label");
    let (a, b) = (
        base.join("a").to_string_lossy().into_owned(),
        base.join("b").to_string_lossy().into_owned(),
    );
    kibiina(&["init", "farm", "--home", &a]);
    // The first thing a new person types is not always `request`.
    let (code, _, _) = kibiina(&["status", "--home", &b]);
    assert_eq!(code, Some(1));
    let (_, out, _) = kibiina(&["request", "--home", &b, "--label", "farm iPad"]);
    let request = out.lines().last().unwrap().to_string();
    let (_, _, err) = kibiina(&["invite", &request, "--yes", "--home", &a]);
    assert!(err.contains("A request from \"farm iPad\""), "{err}");
}

/// `tidy` gives back the space of sealed copies a shared place already holds,
/// and leaves the files in their folders alone.
#[test]
fn tidy_frees_only_what_the_shared_place_holds() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-tidy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src")).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, folder, src) = (p("a"), p("shared"), p("src"));
    std::fs::write(base.join("src/data.bin"), vec![7u8; 100_000]).unwrap();

    // No shared place yet: nothing to check against, and it says so.
    let (code, _, err) = kibiina(&["init", "farm", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    let (code, _, err) = kibiina(&["tidy", "--home", &home]);
    assert_ne!(code, Some(0));
    assert!(err.contains("no shared folder"), "{err}");
    assert_eq!(
        kibiina(&["sync", "--home", &home, "--folder", &folder]).0,
        Some(0)
    );

    assert_eq!(kibiina(&["keep", &src, "--home", &home]).0, Some(0));
    // Not sent: they stay, and the command says to sync.
    let (code, out, err) = kibiina(&["tidy", "--days", "0", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("Freed 0 sealed pieces") && out.contains("Run `kibiina sync`"),
        "{out}"
    );
    assert_eq!(kibiina(&["sync", "--home", &home]).0, Some(0));
    // Sent, but newer than the default day: they stay.
    let (_, out, _) = kibiina(&["tidy", "--home", &home]);
    assert!(
        out.contains("Freed 0") && out.contains("newer than 1 day"),
        "{out}"
    );
    let (code, out, err) = kibiina(&["tidy", "--days", "0", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    assert!(!out.contains("Freed 0 "), "{out}");
    assert!(
        out.contains("files in their folders are untouched"),
        "{out}"
    );
    assert!(base.join("src/data.bin").exists());
    assert_eq!(
        kibiina(&["tidy", "--days", "x", "--home", &home]).0,
        Some(64)
    );
}

fn count_files(p: &std::path::Path) -> usize {
    std::fs::read_dir(p).map_or(0, |rd| {
        rd.map(|e| e.unwrap().path())
            .map(|e| if e.is_dir() { count_files(&e) } else { 1 })
            .sum()
    })
}

fn backdate(p: &std::path::Path) {
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 86_400);
    for e in std::fs::read_dir(p).unwrap() {
        let e = e.unwrap().path();
        if e.is_dir() {
            backdate(&e);
        } else {
            let f = std::fs::OpenOptions::new().write(true).open(&e).unwrap();
            f.set_modified(old).unwrap();
        }
    }
}

/// `sweep` counts first, removes only with `--yes`, leaves young pieces, and
/// keeps the newest version whole.
#[test]
fn sweep_removes_old_versions_only_when_told() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("src")).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, folder, src, out_dir) = (p("a"), p("shared"), p("src"), p("restored"));
    let (code, _, err) = kibiina(&["init", "backups", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    for seed in [1u8, 2, 3] {
        let bytes: Vec<u8> = (0..60_000usize)
            .map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed))
            .collect();
        std::fs::write(base.join("src/night.bak"), bytes).unwrap();
        assert_eq!(kibiina(&["keep", &src, "--home", &home]).0, Some(0));
        let (code, _, err) = kibiina(&["sync", "--home", &home, "--folder", &folder]);
        assert_eq!(code, Some(0), "{err}");
    }
    let before = count_files(&base.join("shared/blobs"));
    assert!(before >= 6, "{before}");

    // Without a number that makes sense, or a place to sweep, it stops.
    assert_eq!(
        kibiina(&["sweep", "--keep", "0", "--home", &home]).0,
        Some(64)
    );
    let (code, _, err) = kibiina(&["sweep", "--home", &home, "--dir", &p("nowhere")]);
    assert_ne!(code, Some(0));
    assert!(err.contains("not a folder"), "{err}");

    // A dry run says what it would do and does none of it.
    let args = |yes: bool| {
        let mut v = vec![
            "sweep", "--home", &home, "--dir", &folder, "--keep", "1", "--days", "0",
        ];
        if yes {
            v.push("--yes");
        }
        v.into_iter().map(String::from).collect::<Vec<_>>()
    };
    let run = |v: Vec<String>| kibiina(&v.iter().map(String::as_str).collect::<Vec<_>>());
    let (code, out, err) = run(args(false));
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("Dry run") && out.contains("Nothing was removed"),
        "{out}"
    );
    assert_eq!(count_files(&base.join("shared/blobs")), before);

    // With --yes, pieces younger than a week still stay.
    let (code, out, err) = run(args(true));
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("Removed 0 pieces") && out.contains("newer than 7 days"),
        "{out}"
    );
    assert_eq!(count_files(&base.join("shared/blobs")), before);

    // Old enough, they go, and the newest version still restores from the store.
    backdate(&base.join("shared/blobs"));
    let (code, out, err) = run(args(true));
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("Removed ") && !out.contains("Removed 0 "),
        "{out}"
    );
    assert!(count_files(&base.join("shared/blobs")) < before);
    let (code, out, err) = kibiina(&["fetch", &out_dir, "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    // G-289: a shared folder is not mobile data, and the command says so.
    assert!(
        out.contains("This used no mobile data: it read the folder"),
        "{out}"
    );
    assert_eq!(
        std::fs::read(base.join("restored/night.bak"))
            .unwrap()
            .len(),
        60_000
    );
}

/// ADR-0049: `list` says what happened to a kept file, and an old version is
/// listed and brought back into a new file, never over one.
#[test]
fn an_old_version_of_a_kept_file_is_listed_and_brought_back() {
    let base = scratch("versions");
    std::fs::create_dir_all(base.join("src")).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, src, old) = (p("a"), p("src"), p("old.txt"));
    assert_eq!(kibiina(&["init", "farm", "--home", &home]).0, Some(0));
    for text in ["six litres", "nine litres"] {
        std::fs::write(base.join("src/book.txt"), text).unwrap();
        assert_eq!(kibiina(&["keep", &src, "--home", &home]).0, Some(0));
    }

    let (_, out, _) = kibiina(&["list", "--home", &home]);
    assert!(out.contains("book.txt, saved (11 bytes)"), "{out}");
    assert!(!out.contains("chunk") && !out.contains("over "), "{out}");

    let (_, out, _) = kibiina(&["versions", "--home", &home]);
    assert!(out.contains("book.txt"), "{out}");
    let (code, out, err) = kibiina(&["versions", "book.txt", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    let oldest = out
        .lines()
        .rfind(|l| l.starts_with("  "))
        .and_then(|l| l.split_whitespace().next())
        .expect("a version line")
        .to_string();

    let args = ["bring-back", "book.txt", &oldest, &old, "--home", &home];
    let (code, _, err) = kibiina(&args);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "six litres");
    let (code, _, err) = kibiina(&args);
    assert_ne!(code, Some(0));
    assert!(err.contains("nothing is written over"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

/// Stops a background command when the test ends, however it ends.
struct Kill(std::process::Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// G-271: `sync --every` stays on while other commands write to the same home.
/// A record added by a second command must reach the other device on a later
/// round, with no restart.
#[test]
fn a_record_added_while_sync_every_runs_reaches_the_other_device() {
    let base = scratch("every");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home_a, home_b, folder) = (p("a"), p("b"), p("shared"));
    let (code, _, err) = kibiina(&["init", "farm", "--home", &home_a, "--folder", &folder]);
    assert_eq!(code, Some(0), "{err}");
    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm phone"]);
    let request = out.lines().last().unwrap().to_string();
    let (_, out, _) = kibiina(&[
        "invite", &request, "--role", "writer", "--yes", "--home", &home_a,
    ]);
    let invite = out.lines().last().unwrap().to_string();
    assert_eq!(
        kibiina(&["join", &invite, "--home", &home_b, "--folder", &folder]).0,
        Some(0)
    );

    // The loop starts first and holds the circle from here on.
    let _loop = Kill(
        Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(["sync", "--every", "5", "--home", &home_a])
            .env("KIBIINA_HINTS", "0")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the loop starts"),
    );
    std::thread::sleep(std::time::Duration::from_millis(1500));
    // A different command writes. The loop's copy has never seen it.
    let (code, _, err) = kibiina(&["add", "farm.note", "added", "meanwhile", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");

    // Within a few rounds the other device gets it.
    let mut seen = false;
    for _ in 0..8 {
        kibiina(&["sync", "--home", &home_b]);
        let (_, list, _) = kibiina(&["list", "--home", &home_b]);
        if list.contains("added meanwhile") {
            seen = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    assert!(seen, "the record written by a second command never arrived");
}

/// G-287. A reader that stops early (`kibiina help | head -1`) is not an error
/// in this program. It ends quietly, with no panic text, and exits the way a
/// command killed by a closed pipe does (141).
#[cfg(unix)]
#[test]
fn a_closed_pipe_ends_quietly() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;
    let base = scratch("pipe");
    let home = base.join("a").to_string_lossy().into_owned();
    kibiina(&["init", "farm", "--home", &home]);
    for args in [vec!["help"], vec!["status", "--home", &home]] {
        // The reader is gone before the command starts, so it cannot finish
        // writing first however busy the machine is (G-379). Closing our copy
        // is not enough: a test running beside this one may be between `fork`
        // and `exec` and still hold another, and then the write succeeds. A
        // shutdown closes the socket itself, for every copy (G-484).
        let (reader, writer) = UnixStream::pair().unwrap();
        reader.shutdown(std::net::Shutdown::Both).unwrap();
        drop(reader);
        let child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(&args)
            .stdout(Stdio::from(OwnedFd::from(writer)))
            .stderr(Stdio::piped())
            .spawn()
            .expect("the kibiina binary runs");
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !err.contains("panicked") && !err.contains("Broken pipe") && err.is_empty(),
            "{args:?} was not quiet: {err}"
        );
        assert_eq!(out.status.code(), Some(141), "{args:?}");
    }
}

/// G-290. Two devices that joined by `restore` must not both be listed as
/// `this device`. A restored device with no name given is named from its own id.
#[test]
fn restored_devices_can_be_told_apart() {
    let base = scratch("restored-names");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, one, two, folder) = (p("a"), p("one"), p("two"), p("shared"));
    let (code, out, err) = kibiina(&["init", "farm", "--home", &home, "--folder", &folder]);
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
    let phrase = words.join(" ");
    assert_eq!(kibiina(&["sync", "--home", &home]).0, Some(0));
    for h in [&one, &two] {
        let (code, _, err) = kibiina_in(&["restore", "--home", h, "--folder", &folder], &phrase);
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(kibiina(&["sync", "--home", h]).0, Some(0));
    }
    assert_eq!(kibiina(&["sync", "--home", &home]).0, Some(0));
    let (_, members, _) = kibiina(&["members", "--home", &home]);
    assert!(
        !members.contains("this device"),
        "no device should be named this device: {members}"
    );
    let names: Vec<&str> = members.lines().filter(|l| l.contains("restored")).collect();
    assert_eq!(names.len(), 2, "{members}");
    assert_ne!(names[0], names[1], "{members}");
    // A name given on the command line still wins.
    let three = p("three");
    let (code, _, err) = kibiina_in(
        &[
            "restore",
            "--home",
            &three,
            "--folder",
            &folder,
            "--label",
            "farm laptop",
        ],
        &phrase,
    );
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(kibiina(&["sync", "--home", &three]).0, Some(0));
    assert_eq!(kibiina(&["sync", "--home", &home]).0, Some(0));
    let (_, members, _) = kibiina(&["members", "--home", &home]);
    assert!(members.contains("farm laptop"), "{members}");
}

/// G-292. The eight words are kept by whoever looks after the circle, so only
/// an admin device is asked to test them. A writer's `doctor`, `status` and
/// `sync` do not ask it, and its health does not stay amber for that.
#[test]
fn a_writer_is_not_asked_to_test_the_words() {
    let base = scratch("writer-words");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home_a, home_b, folder) = (p("a"), p("b"), p("shared"));
    let (code, _, err) = kibiina(&["init", "farm", "--home", &home_a, "--folder", &folder]);
    assert_eq!(code, Some(0), "{err}");
    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "farm phone"]);
    let request = out.lines().last().unwrap().to_string();
    let (_, out, _) = kibiina(&[
        "invite", &request, "--role", "writer", "--yes", "--home", &home_a,
    ]);
    let invite = out.lines().last().unwrap().to_string();
    assert_eq!(
        kibiina(&["join", &invite, "--home", &home_b, "--folder", &folder]).0,
        Some(0)
    );
    let (_, out, _) = kibiina(&["sync", "--home", &home_b]);
    assert!(!out.contains("restore-test"), "sync asks a writer: {out}");
    let (_, out, _) = kibiina(&["doctor", "--home", &home_b]);
    assert!(!out.contains("never been tested"), "{out}");
    assert!(!out.contains("restore-test"), "{out}");
    assert!(out.contains("looks after the circle"), "{out}");
    let (_, out, _) = kibiina(&["status", "--home", &home_b]);
    assert!(!out.contains("restore-test"), "{out}");
    assert!(!out.contains("restore has never"), "{out}");
    // The admin device is still asked.
    let (_, out, _) = kibiina(&["doctor", "--home", &home_a]);
    assert!(out.contains("never been tested"), "{out}");
}

/// G-137, G-110, G-325, G-023, G-315: nobody is let in until the admin has said
/// the numbers match, and two devices are told apart.
#[test]
fn a_device_is_let_in_only_after_the_numbers_are_compared() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (a, b, c) = (p("a"), p("b"), p("c"));
    let (code, _, err) = kibiina(&["init", "farm", "--home", &a]);
    assert_eq!(code, Some(0), "{err}");

    let line = |out: &str, start: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(start))
            .unwrap_or_else(|| panic!("no {start:?} line in {out}"))
            .to_string()
    };
    // A device given no name is named from its own id, not `this device`.
    let (_, out, _) = kibiina(&["request", "--home", &b]);
    let request = out.lines().last().unwrap().to_string();
    let number = line(&out, "Check number: ");
    let named = line(&out, "This device is ");
    assert!(
        named.contains(&format!("(\"device-{}\")", &named[..4])),
        "{named}"
    );

    // No answer, or anything but yes, lets nobody in.
    for answer in ["", "n\n", "\n"] {
        let (code, out, err) = kibiina_in(&["invite", &request, "--home", &a], answer);
        assert_eq!(code, Some(1), "{err}");
        assert!(!out.contains("kib1-inv-"), "{out}");
        assert!(err.contains(&format!("Check number: {number}")), "{err}");
        assert!(err.contains("not let in"), "{err}");
    }
    let (_, members, _) = kibiina(&["members", "--home", &a]);
    assert_eq!(
        members.lines().count(),
        2,
        "only the owner and recovery: {members}"
    );

    let (code, out, err) = kibiina_in(&["invite", &request, "--home", &a], "y\n");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.lines().last().unwrap().starts_with("kib1-inv-"),
        "{out}"
    );

    // A second device taking a name already in use is pointed out, and a name
    // cannot rewrite the screen around the number.
    let name = named.split('"').nth(1).unwrap().to_string();
    let (_, out, _) = kibiina(&["request", "--home", &c, "--label", &name]);
    let twin = out.lines().last().unwrap().to_string();
    let (_, _, err) = kibiina_in(&["invite", &twin, "--home", &a], "n\n");
    assert!(err.contains("already has a device called"), "{err}");
    let (_, out, _) = kibiina(&["request", "--home", &c, "--label", "x\u{1b}[2K\u{202e}y"]);
    let hostile = out.lines().last().unwrap().to_string();
    let (_, _, err) = kibiina_in(&["invite", &hostile, "--home", &a], "n\n");
    assert!(
        !err.contains('\u{1b}') && !err.contains('\u{202e}'),
        "{err:?}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn old_records_come_in_from_a_file_one_on_each_line() {
    let base = scratch("from");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, lines) = (p("a"), p("book.txt"));
    assert_eq!(kibiina(&["init", "farm", "--home", &home]).0, Some(0));
    std::fs::write(
        &lines,
        "\u{feff}12 litres\r\n\r\n  sold a calf  \nbought feed\n",
    )
    .unwrap();
    let (code, out, err) = kibiina(&["add", "farm.note", "--from", &lines, "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("Saved 3 records."), "{out}");
    let (_, out, _) = kibiina(&["list", "--home", &home]);
    for text in ["12 litres", "sold a calf", "bought feed"] {
        assert!(out.contains(text), "{out}");
    }
    let (code, _, err) = kibiina(&["add", "farm.note", "x", "--from", &lines, "--home", &home]);
    assert_ne!(code, Some(0));
    assert!(err.contains("not both"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

/// ADR-0043 through the command: a removal changes the hub's secret, a device
/// that was off follows by itself, and a leaked line can be thrown away.
#[test]
fn a_removal_changes_the_hubs_secret_and_the_others_follow_by_themselves() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn start(args: &[&str]) -> (Stop, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let child = Stop(child);
        let (mut link, mut said) = (String::new(), String::new());
        while let Some(Ok(l)) = lines.next() {
            said.push_str(&l);
            said.push('\n');
            if let Some(rest) = l.trim().strip_prefix("kibiina link ") {
                link = rest.to_string();
            }
            if l.contains("holds a secret") {
                break;
            }
        }
        assert!(link.starts_with("khub://"), "{said}");
        std::thread::spawn(move || lines.for_each(drop));
        (child, link, said)
    }

    let base = scratch("new-secret");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (hub_home, a, b, c) = (p("hubhome"), p("a"), p("b"), p("c"));
    let listen = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let args = ["hub", "--home", &hub_home, "--listen", &listen];
    let (hub, line, _) = start(&args);
    let ok = |args: &[&str]| {
        let (code, out, err) = kibiina(args);
        assert_eq!(code, Some(0), "{args:?}: {out}{err}");
        out
    };
    let token = |home: &str| {
        std::fs::read_to_string(std::path::Path::new(home).join("hub-link.token")).unwrap()
    };

    ok(&["init", "farm", "--home", &a, "--hub", &line]);
    ok(&["sync", "--home", &a]);
    for (home, name) in [(&b, "farm phone"), (&c, "old phone")] {
        let request = ok(&["request", "--home", home, "--label", name]);
        let request = request.lines().last().unwrap();
        let invite = ok(&["invite", request, "--yes", "--home", &a]);
        let invite = invite.lines().last().unwrap().to_string();
        ok(&["link", &line, "--home", home]);
        ok(&["join", &invite, "--home", home]);
        ok(&["sync", "--home", &a]);
        ok(&["sync", "--home", home]);
    }
    let first = token(&a);

    let members = ok(&["members", "--home", &a]);
    let gone = members
        .lines()
        .find(|l| l.contains("old phone"))
        .and_then(|l| l.split_whitespace().next())
        .unwrap()
        .to_string();
    let out = ok(&["remove", &gone, "--home", &a]);
    assert!(out.contains("goes stale"), "{out}");
    let out = ok(&["sync", "--home", &a]);
    assert!(out.contains("The hub has the circle's new secret"), "{out}");
    let second = token(&a);
    assert_ne!(first, second);
    // The record is not one a person sees.
    assert!(!ok(&["list", "--home", &a]).contains("hub-secret"));

    // The phone was off: it gets in with the old secret and takes the new one.
    let out = ok(&["sync", "--home", &b]);
    assert!(out.contains("This device has the new one"), "{out}");
    assert_eq!(token(&b), second);
    ok(&["sync", "--home", &b]);
    // It has been answered with the new one, so the old one is gone.
    assert!(!base.join("b/hub-link.older").exists());
    // The removed phone is not let in, and never learns the new one. (`doctor`
    // asks once; a sync would try for most of a minute.)
    let (_, out, _) = kibiina(&["doctor", "--hub", "--home", &c]);
    assert!(out.contains("secure hello"), "{out}");
    assert_eq!(token(&c), first);

    // The line leaked and nobody can carry the news to a plain hub: its
    // secrets are thrown away and every device links again.
    drop(hub);
    let (hub, fresh, said) = start(&[
        "hub",
        "--home",
        &hub_home,
        "--listen",
        &listen,
        "--new-secret",
    ]);
    assert!(said.contains("The old secret is gone"), "{said}");
    assert_ne!(fresh, line);
    let (_, out, _) = kibiina(&["doctor", "--hub", "--home", &b]);
    assert!(out.contains("out of date"), "{out}");
    // The admin pastes the new line. Its next sync draws a secret that matches
    // the circle and the hub again, and the phone follows once re-linked.
    ok(&["link", &fresh, "--home", &a]);
    let out = ok(&["sync", "--home", &a]);
    assert!(out.contains("The hub has the circle's new secret"), "{out}");
    ok(&["link", &fresh, "--home", &b]);
    ok(&["sync", "--home", &b]);
    ok(&["sync", "--home", &b]);
    assert_eq!(token(&a), token(&b));
    assert!(!base.join("b/hub-link.older").exists());
    // Pasting the same line again, as a script would, changes nothing.
    let held = token(&b);
    ok(&["sync", "--home", &b, "--hub", &fresh]);
    assert_eq!(token(&b), held);
    drop(hub);
    let _ = std::fs::remove_dir_all(&base);
}

/// A hub that is also an admin of the circle takes the new secret from its own
/// copy, and `--new-secret` there needs nobody to link again.
#[test]
fn a_member_hub_takes_a_new_secret_from_its_own_copy() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let base = scratch("member-secret");
    let home = base.join("hubhome").to_string_lossy().into_owned();
    let (code, out, err) = kibiina(&["init", "farm", "--home", &home]);
    assert_eq!(code, Some(0), "{out}{err}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
        .args([
            "hub",
            "--home",
            &home,
            "--listen",
            "127.0.0.1:0",
            "--every",
            "5",
            "--new-secret",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let hub = Stop(child);
    let mut links = Vec::new();
    let mut said = String::new();
    while let Some(Ok(l)) = lines.next() {
        said.push_str(&l);
        said.push('\n');
        if let Some(rest) = l.trim().strip_prefix("kibiina link ")
            && rest.starts_with("khub://")
        {
            links.push(rest.to_string());
            if links.len() == 2 {
                break;
            }
        }
    }
    assert_eq!(links.len(), 2, "{said}");
    assert_ne!(links[0], links[1], "{said}");
    assert!(said.contains("Devices move to it by themselves"), "{said}");
    let kept = std::fs::read_to_string(base.join("hubhome/hub.secrets")).unwrap();
    // The old one is still answered, so nobody is locked out.
    assert_eq!(kept.lines().count(), 4, "{kept}");
    drop(hub);
    let _ = std::fs::remove_dir_all(&base);
}

/// With no `--home`, the folder is the person's own: `~/.kibiina`, and on
/// Windows the folder for a program's data on this machine.
#[test]
fn the_default_home_is_the_persons_own_folder() {
    let base = scratch("default-home");
    let (code, _, err) = kibiina_env(&["init", "farm"], "", &base);
    assert_eq!(code, Some(0), "{err}");
    let name = if cfg!(windows) { "kibiina" } else { ".kibiina" };
    let home = base.join(name);
    assert!(home.join("device.key").is_file(), "{}", home.display());
    let _ = std::fs::remove_dir_all(&base);
}

/// The same on Windows, where a closed pipe has another name (G-287, G-261).
#[cfg(windows)]
#[test]
// `std::io::pipe` is newer than the oldest compiler the crates support; this is
// only a test, and only on Windows.
#[allow(clippy::incompatible_msrv)]
fn a_closed_pipe_ends_quietly_on_windows() {
    use std::process::Stdio;
    let base = scratch("pipe-windows");
    let home = base.join("a").to_string_lossy().into_owned();
    kibiina(&["init", "farm", "--home", &home]);
    for args in [vec!["help"], vec!["status", "--home", &home]] {
        // The reader is gone before the command starts (G-379).
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let child = Command::new(env!("CARGO_BIN_EXE_kibiina"))
            .args(&args)
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .spawn()
            .expect("the kibiina binary runs");
        let out = child.wait_with_output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.is_empty(), "{args:?} was not quiet: {err}");
        assert_eq!(out.status.code(), Some(141), "{args:?}");
    }
}

/// G-535, ADR-0065. No folder and no hub: a `.circle` file and the eight words
/// bring a blank device back.
#[test]
fn a_carried_file_and_the_words_restore_with_no_folder() {
    let base = scratch("carried");
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home, new, file) = (p("a"), p("new"), p("farm.circle"));
    let (code, out, err) = kibiina(&["init", "farm", "--home", &home]);
    assert_eq!(code, Some(0), "{err}");
    let phrase: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let (n, w) = l.trim().split_once(". ")?;
            (n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()) && !w.contains(' '))
                .then(|| w.to_string())
        })
        .collect();
    assert_eq!(phrase.len(), 8, "{out}");
    let phrase = phrase.join(" ");
    assert_eq!(
        kibiina(&["add", "farm.note", "the first calf", "--home", &home]).0,
        Some(0)
    );
    assert_eq!(kibiina(&["export", &file, "--home", &home]).0, Some(0));

    // A blank device cannot `import`: it is told what to do instead.
    let (code, _, err) = kibiina(&["import", &file, "--home", &new]);
    assert_ne!(code, Some(0));
    assert!(err.contains("restore --file"), "{err}");

    let before = std::fs::metadata(&file).unwrap().len();
    let (code, out, err) = kibiina_in(&["restore", "--file", &file, "--home", &new], &phrase);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(err.contains("one device at a time"), "{err}");
    assert!(out.contains("now has this device in it"), "{out}");
    assert!(std::fs::metadata(&file).unwrap().len() > before);
    let (_, list, _) = kibiina(&["list", "--home", &new]);
    assert!(list.contains("the first calf"), "{list}");
}

/// What HQ drives to let a device in: state as JSON, the words once, the invite
/// and the hub's line, and asking again adds nothing.
#[test]
fn a_program_can_start_a_circle_and_let_a_device_in() {
    let base = std::env::temp_dir().join(format!("kibiina-cli-json-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let p = |s: &str| base.join(s).to_string_lossy().into_owned();
    let (home_a, home_b) = (p("a"), p("b"));

    // Looking at a computer that never ran Kibiina makes no key on it.
    let (code, out, err) = kibiina(&["status", "--json", "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out.trim(), r#"{"v":1,"circle":false}"#);
    assert!(!base.join("b").join("device.key").exists());

    let (code, out, err) = kibiina(&["init", "home", "--json", "--home", &home_a]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(out.lines().count(), 1, "{out}");
    assert!(out.contains(r#""circle_name":"home""#) && out.contains(r#""words":[""#));

    let (_, out, _) = kibiina(&["request", "--home", &home_b, "--label", "old-laptop"]);
    let request = out.lines().last().unwrap().to_string();
    let invite = |extra: &[&str]| {
        let mut args = vec![
            "invite", &request, "--role", "writer", "--yes", "--home", &home_a,
        ];
        args.extend_from_slice(extra);
        let (code, out, err) = kibiina(&args);
        assert_eq!(code, Some(0), "{err}");
        out
    };
    // With no hub there is no line to print.
    let out = invite(&["--with-link"]);
    assert!(!out.contains("kibiina-link: "), "{out}");
    let code_line = out.lines().find(|l| l.starts_with("kib1-inv-")).unwrap();
    let (code, _, err) = kibiina(&["join", code_line, "--home", &home_b]);
    assert_eq!(code, Some(0), "{err}");
    invite(&[]);

    let (_, out, _) = kibiina(&["status", "--json", "--home", &home_a]);
    assert!(out.contains(r#""role":"admin""#), "{out}");
    assert!(out.contains(r#""road":"none""#), "{out}");
    assert_eq!(out.matches(r#""name":"old-laptop""#).count(), 1, "{out}");

    let (code, _, err) = kibiina(&["members", "--json", "--home", &home_a]);
    assert_ne!(code, Some(0));
    assert!(err.contains("--json works with status and init"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}
