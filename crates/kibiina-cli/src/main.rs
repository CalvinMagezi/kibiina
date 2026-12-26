//! The `kibiina` command. A thin layer over `kibiina-node`: it reads the
//! arguments, calls one function and says the result in plain words.

mod app;
mod carried;
mod completions;
mod doctor;
mod fetch;
mod friendly;
mod kept;
mod pair;
mod setup;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod hub;
use kibiina_engine::hub::secret as hub_secret;
use kibiina_engine::hub::usage;

use kibiina_core::ids::DeviceId;
use kibiina_core::role::Role;
use kibiina_node::Profile;

/// `(name, what it does, milestone or "")`. An empty milestone means it works.
const COMMANDS: &[(&str, &str, &str)] = &[
    (
        "setup",
        "start here: asks what you want and does it step by step",
        "",
    ),
    (
        "doctor",
        "check this device and say how to fix what is wrong: doctor [--hub] (--hub also asks the hub if it answers)",
        "",
    ),
    (
        "init",
        "start a new circle on this device: init <name> [--folder F]",
        "",
    ),
    (
        "request",
        "make a code that asks an admin to let this device in: request [--out FILE]",
        "",
    ),
    (
        "invite",
        "let a device in: invite <request code or @file> [--role R] [--kinds a,b] [--out FILE] [--yes]",
        "",
    ),
    (
        "join",
        "join with an invite: join <invite code or @file> [--folder F]",
        "",
    ),
    (
        "pair",
        "add a device in the same room by a code it scans: pair [--role R]; on the new device: pair <code> --label <name>",
        "",
    ),
    (
        "sync",
        "exchange entries with the hub and the shared folder: sync [--folder F] [--hub ADDRESS] [--every SECONDS]",
        "",
    ),
    (
        "hub",
        "serve sealed files to your other devices: hub [--lan] [--plain] [--expect NUMBER] [--owner KEY] [--dir D] [--max-bytes N] [--share-pictures N] [--share-records N] [--no-share NUMBER] [--records-room N] [--every SECONDS] [--new-secret] [--address HOST] [--hidden] [--public] [--show-line] [--no-line]",
        "",
    ),
    (
        "link",
        "point this device at a hub: link <the line the hub printed>",
        "",
    ),
    (
        "app",
        "host an app in your circle: app key|pack|approve|put|install|update|status|rollback|serve|clean (docs/APP_DELIVERY.md)",
        "",
    ),
    (
        "keep",
        "save the files of a folder in the circle: keep <folder> [--prune]",
        "",
    ),
    (
        "fetch",
        "write the circle's files into a folder: fetch <folder> [--yes] [--ignore-space] (--yes skips the question before a large read from a hub)",
        "",
    ),
    (
        "tidy",
        "give back the space of sealed copies the shared place already holds: tidy [--days N]",
        "",
    ),
    (
        "sweep",
        "free the space of old versions of kept files in a store you own: sweep [--dir <folder>] [--keep N] [--days D] [--yes]",
        "",
    ),
    (
        "versions",
        "show the kept files, or every version of one: versions [<path>]",
        "",
    ),
    (
        "bring-back",
        "write an old version of a kept file to a new file: bring-back <path> <version> <new file>",
        "",
    ),
    (
        "add",
        "write a record: add <kind> <text>, or one for each line of a file: add <kind> --from <file>",
        "",
    ),
    ("list", "show the records that count", ""),
    ("members", "show who is in the circle", ""),
    (
        "export",
        "write a .circle file to send by chat: export <file>",
        "",
    ),
    ("import", "read a .circle file: import <file>", ""),
    (
        "remove",
        "take a lost device out: remove <start of its id>",
        "",
    ),
    (
        "place",
        "name where a device lives: place <start of id | me> <farm|home|...>",
        "",
    ),
    ("status", "show copies, places and health", ""),
    (
        "check",
        "check every signature on this device now (opening is fast because it need not)",
        "",
    ),
    (
        "restore",
        "get a circle back on a blank device, from the eight words: restore [--file <file.circle>] [--show] [--take-over]",
        "",
    ),
    (
        "restore-test",
        "prove the words and the folder rebuild the circle: restore-test [--show]",
        "",
    ),
    (
        "new-words",
        "make new recovery words (the old card stops working)",
        "",
    ),
    (
        "checkpoint",
        "print a signed summary a partner can keep: checkpoint [--out FILE]",
        "",
    ),
    (
        "proof",
        "make a proof for a checkpoint: proof <code or @file> <file>",
        "",
    ),
    (
        "verify",
        "check a checkpoint and its proof: verify <code or @file> <file> [--pin KEY]",
        "",
    ),
    (
        "engine",
        "for the Kibiina app, which talks to it in JSON lines: engine run",
        "",
    ),
    (
        "completions",
        "print tab completion for your shell: completions bash|zsh|fish",
        "",
    ),
];

/// The package version, then the source commit in brackets when the build knew it.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("KIBIINA_BUILD_SUFFIX"));

fn help() {
    println!("kibiina {VERSION}");
    println!("Encrypted, replicated logs for small groups. Experimental: do not keep");
    println!("anything here that you cannot afford to lose or leak.");
    println!();
    println!("New here? Run `kibiina setup`. It asks what you want and does it step by step.");
    println!(
        "Adding another device to a circle: docs/ADD_A_DEVICE.md. Is something wrong? `kibiina doctor`."
    );
    println!();
    println!("Commands:");
    for (name, what, milestone) in COMMANDS {
        let tail = if milestone.is_empty() {
            String::new()
        } else {
            format!(" [not built yet, {milestone}]")
        };
        println!("  {name:<13} {what}{tail}");
    }
    println!();
    println!("Options: --home <folder> keeps this device's files (default: $KIBIINA_HOME,");
    println!(
        "then {}). --label <text> names this device when it asks to join.",
        if cfg!(windows) {
            "%LOCALAPPDATA%\\kibiina"
        } else {
            "~/.kibiina"
        }
    );
    println!("--hub <line> uses a hub instead of, or as well as, a shared folder.");
    println!(
        "--out <file> writes a long code to a file. A code argument can also be `@file` or `-`."
    );
    println!("Plan: docs/BUILD_PLAN.md");
}

/// The name a device has when nobody gave it one.
const DEFAULT_LABEL: &str = "this device";

struct Args {
    positional: Vec<String>,
    home: Option<PathBuf>,
    folder: Option<PathBuf>,
    store_hint: String,
    card: Option<PathBuf>,
    label: String,
    role: String,
    kinds: Vec<String>,
    prune: bool,
    days: Option<u64>,
    keep: Option<usize>,
    yes: bool,
    ignore_space: bool,
    show: bool,
    take_over: bool,
    /// `restore --file`: a carried `.circle` file to come back from.
    file: Option<PathBuf>,
    every: Option<u64>,
    /// `add --from`: a file with one record on each line.
    from: Option<PathBuf>,
    hub: Option<String>,
    /// `--hub` with no address after it, which only `doctor` takes.
    hub_check: bool,
    hub_opts: hub::HubOpts,
    /// Print the hub's link line and do nothing else.
    show_line: bool,
    /// A hub that runs as a service keeps the line out of its log.
    no_line: bool,
    out: Option<PathBuf>,
    pin: Option<String>,
    app_opts: Vec<(String, String)>,
    allow_secrets: Vec<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        positional: Vec::new(),
        home: None,
        folder: None,
        store_hint: "(write here where the shared folder is)".into(),
        card: None,
        label: DEFAULT_LABEL.into(),
        role: "writer".into(),
        kinds: Vec::new(),
        prune: false,
        days: None,
        keep: None,
        yes: false,
        ignore_space: false,
        show: false,
        take_over: false,
        file: None,
        every: None,
        from: None,
        hub: None,
        hub_check: false,
        hub_opts: hub::HubOpts::default(),
        show_line: false,
        no_line: false,
        out: None,
        pin: None,
        app_opts: Vec::new(),
        allow_secrets: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        let mut value = || {
            i += 1;
            args.get(i).cloned().ok_or(format!("{flag} needs a value"))
        };
        match flag {
            "--home" => a.home = Some(value()?.into()),
            "--folder" => a.folder = Some(value()?.into()),
            "--label" => a.label = value()?,
            "--store-hint" => a.store_hint = value()?,
            "--card" => a.card = Some(value()?.into()),
            "--from" => a.from = Some(value()?.into()),
            "--out" => a.out = Some(value()?.into()),
            "--pin" => a.pin = Some(value()?),
            "--allow-secret" => a.allow_secrets.push(value()?),
            "--app" | "--version" | "--key" | "--entry" | "--port" | "--prev" | "--last-good"
            | "--witness" | "--need" | "--same-as" | "--public-host" => {
                a.app_opts.push((flag.to_string(), value()?));
            }
            "--role" => a.role = value()?,
            "--kinds" => a.kinds = value()?.split(',').map(str::to_string).collect(),
            "--prune" => a.prune = true,
            "--days" => {
                a.days =
                    Some(value()?.parse().map_err(|_| {
                        "--days needs a number of days (0 means any age)".to_string()
                    })?);
            }
            "--keep" => {
                a.keep =
                    Some(value()?.parse().ok().filter(|n| *n >= 1).ok_or_else(|| {
                        "--keep needs a number of versions, one or more".to_string()
                    })?);
            }
            "--yes" => a.yes = true,
            "--ignore-space" => a.ignore_space = true,
            "--hub" if next.is_none_or(|v| v.starts_with("--")) => a.hub_check = true,
            "--show" => a.show = true,
            "--take-over" => a.take_over = true,
            "--file" => a.file = Some(value()?.into()),
            "--hub" => a.hub = Some(value()?),
            "--lan" => a.hub_opts.lan = true,
            "--listen" => a.hub_opts.listen = Some(value()?),
            "--dir" => a.hub_opts.dir = Some(value()?.into()),
            "--allow-bearer" => a.hub_opts.allow_bearer = true,
            "--plain" => a.hub_opts.plain = true,
            "--owner" => a.hub_opts.owner = Some(value()?),
            "--expect" => a.hub_opts.expect = Some(value()?),
            "--new-secret" => a.hub_opts.new_secret = true,
            "--address" => a.hub_opts.addresses.push(value()?),
            "--hidden" => a.hub_opts.hidden = true,
            "--public" => a.hub_opts.public = true,
            "--show-line" => a.show_line = true,
            "--no-line" => a.no_line = true,
            "--allow-host" => a.hub_opts.allow_hosts.push(value()?),
            "--max-bytes" => a.hub_opts.max_bytes = Some(bytes_arg(flag, &value()?)?),
            "--records-room" => a.hub_opts.records_room = Some(bytes_arg(flag, &value()?)?),
            "--share-pictures" => a.hub_opts.share_pictures = Some(bytes_arg(flag, &value()?)?),
            "--share-records" => a.hub_opts.share_records = Some(bytes_arg(flag, &value()?)?),
            "--no-share" => a.hub_opts.no_share.push(value()?),
            "--every" => {
                let n: u64 = value()?
                    .parse()
                    .map_err(|_| "--every needs a number of seconds".to_string())?;
                if n < 5 {
                    return Err("--every must be at least 5 seconds".into());
                }
                a.every = Some(n);
            }
            f if f.starts_with("--") => return Err(format!("unknown option {f}")),
            _ => a.positional.push(args[i].clone()),
        }
        i += 1;
    }
    Ok(a)
}

fn bytes_arg(flag: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .map_err(|_| format!("{flag} needs a number of bytes (0 means no limit)"))
}

/// A code can be typed or pasted, or sit in a file (`@request.txt`, a file name, or `-`).
fn code_arg(arg: &str) -> Result<String, String> {
    friendly::read_code(&[arg.to_string()])
}

/// A fingerprint as eight groups of eight characters, easy to read aloud.
fn fingerprint_text(fp: &[u8; 32]) -> String {
    kibiina_core::hex::encode(fp)
        .as_bytes()
        .chunks(8)
        .map(|c| std::str::from_utf8(c).unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn home_dir(a: &Args) -> Result<PathBuf, String> {
    if let Some(h) = &a.home {
        return Ok(h.clone());
    }
    if let Some(h) = std::env::var_os("KIBIINA_HOME") {
        return Ok(h.into());
    }
    friendly::default_home()
        .ok_or_else(|| "no place to keep files: pass --home <folder>".to_string())
}

/// Text that another device wrote, made safe to print. A control character in a
/// label or a record could move the cursor, rewrite earlier lines or set the
/// terminal's title, so each one shows as a question mark (G-135). So do the
/// marks that reorder a line, which could move digits of a check number.
fn clean(s: &str) -> String {
    let reorders = |c| {
        matches!(
            c,
            '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
    };
    s.chars()
        .map(|c| {
            if c.is_control() || reorders(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

fn short(d: &DeviceId) -> String {
    d.to_hex()[..8].to_string()
}

/// The eight words are read from the keyboard or a pipe. They are never taken
/// from an option, so they do not end up in a shell history. At a keyboard they
/// stay hidden unless `--show` asks, because a screen is looked at and keeps
/// its scroll-back (G-035).
fn read_words(show: bool) -> Result<String, String> {
    read_secret(show, "eight", |s| {
        kibiina_backup::words::decode(s)
            .map(|_| ())
            .map_err(|why| why.to_string())
    })
}

/// Secret words from the keyboard or a pipe, checked as they are typed.
fn read_secret(
    show: bool,
    how_many: &str,
    check: impl Fn(&str) -> Result<(), String>,
) -> Result<String, String> {
    use std::io::{BufRead, IsTerminal, Read};
    let e = |e: std::io::Error| e.to_string();
    if !std::io::stdin().is_terminal() {
        let mut s = String::new();
        std::io::stdin()
            .take(4096)
            .read_to_string(&mut s)
            .map_err(e)?;
        // Some Windows tools start what they write with an invisible mark.
        return Ok(s.trim_start_matches('\u{feff}').to_string());
    }
    // Hidden typing hides mistakes too, so a word that is not a word is said
    // at once and the person types again.
    let mut tries = 3;
    loop {
        eprintln!(
            "Type the {how_many} words, then press Enter ({}):",
            if show {
                "they will show on the screen"
            } else {
                "they stay hidden as you type; --show shows them"
            }
        );
        // A person at the keyboard ends the line with Enter. Waiting for the
        // end of the input would need Ctrl-D, which nobody knows.
        let s = if show {
            let mut s = String::new();
            std::io::stdin()
                .lock()
                .take(4096)
                .read_line(&mut s)
                .map_err(e)?;
            s
        } else {
            rpassword::read_password().map_err(e)?
        };
        tries -= 1;
        match check(&s) {
            Err(why) if tries > 0 && !s.is_empty() => eprintln!("{why}."),
            _ => return Ok(s),
        }
    }
}

fn when(ms: Option<u64>, now: u64) -> String {
    match ms {
        None => "never".to_string(),
        Some(t) => {
            let days = now.saturating_sub(t) / 86_400_000;
            match days {
                0 => "today".to_string(),
                1 => "1 day ago".to_string(),
                d => format!("{d} days ago"),
            }
        }
    }
}

/// A device that was given no name is named from its own id, which is unique:
/// two devices both listed as `this device` cannot be told apart (G-290, G-315).
fn name_if_unnamed(p: &mut Profile, a: &Args, kind: &str) -> Result<(), String> {
    if a.label == DEFAULT_LABEL && p.label() == DEFAULT_LABEL {
        let name = format!("{kind}-{}", &p.device_id().to_hex()[..4]);
        p.rename_before_joining(&name)
            .map_err(|e| friendly::plain(&e))?;
    }
    Ok(())
}

/// Show who is asking and wait for the admin to say the numbers match (G-137,
/// G-110, G-325). A request travels by chat or file, where it can be swapped.
/// All of it goes to stderr, so the invite alone is on stdout.
fn confirm_request(p: &Profile, request: &str, role: &str, yes: bool) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let asked = kibiina_node::peek::request_summary(request).map_err(e)?;
    let members = p.members().map_err(e)?;
    let name = clean(&asked.label);
    eprintln!(
        "A request from \"{name}\", device {}, to join as {role}.",
        short(&asked.device)
    );
    eprintln!("Check number: {}", asked.check_number);
    // A name is free text, so another member may already carry it (G-023).
    let same = |a: &str| a.trim().to_lowercase() == asked.label.trim().to_lowercase();
    for (d, label, _) in &members {
        if *d != asked.device && same(label) {
            eprintln!(
                "Careful: this circle already has a device called \"{}\" ({}). Anyone can choose any name: go by the numbers.",
                clean(label),
                short(d)
            );
        }
    }
    if yes {
        return Ok(());
    }
    eprintln!(
        "Ask whoever holds the new device to read you its check number, on a call or face to face, not in the chat the request came in."
    );
    eprint!("Is it the same number? Let it in? [y/N]: ");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(
            "not let in. Nothing was changed. (A script that has compared the number adds --yes.)"
                .into(),
        )
    }
}

/// One round of `sync` with one road: entries, then the pieces of kept files.
fn sync_road(p: &mut Profile, road: &hub::Road, say_where: bool) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let used_before = road.stats.as_ref().map(|s| s.snapshot());
    let word = hub::Ticker::for_person(road.stats.clone());
    let r = p.sync_with(road.store.as_ref()).map_err(e)?;
    if say_where {
        println!("With {}:", road.name);
    }
    println!(
        "Done. {} new, {} already held, {} sent.",
        r.stored,
        r.duplicates,
        r.uploaded.len()
    );
    if r.rejected_total() > 0 {
        println!("{} entries were refused as not valid.", r.rejected_total());
    }
    if r.unreadable > 0 {
        println!(
            "{} files in the shared place could not be read and were skipped.",
            r.unreadable
        );
    }
    if r.held > 0 {
        println!("{} entries are waiting for earlier ones to arrive.", r.held);
    }
    if !r.store_forks.is_empty() {
        println!("Warning: a device may have been copied. Ask the admin to check.");
    }
    let n = p.keep_send_chunks(road.store.as_ref()).map_err(e)?;
    drop(word);
    if n.sent > 0 {
        println!("{} pieces of kept files were sent.", n.sent);
    }
    if let Some(why) = n.why {
        println!(
            "{} pieces of pictures and kept files stayed on this device: {why}.",
            n.held_back
        );
    }
    if let (Some(s), Some(before)) = (&road.stats, used_before) {
        let now = s.snapshot();
        let used = (now.sent - before.sent) + (now.received - before.received);
        println!("This used about {} of data.", hub::human_bytes(used));
    }
    Ok(())
}

/// One round of `sync` over every road this device has. A road that cannot be
/// reached is said and skipped, as long as one of them worked.
fn sync_once(p: &mut Profile, home: &Path) -> Result<(), String> {
    let roads = hub::roads(p, home)?;
    let heard = sync_roads(p, &roads)?;
    after_sync(p, home, &roads, heard);
    Ok(())
}

/// What follows a round of syncing: the hub learns what it should, and this
/// device takes the hub's new secret when the circle drew one (ADR-0043).
fn after_sync(p: &Profile, home: &Path, roads: &[hub::Road], hub_answers: bool) {
    for road in roads {
        road.settle(home);
    }
    if hub_answers {
        tell_the_hub(p, home);
    }
    if let Some(m) = hub_secret::follow(p, home) {
        println!("{m}");
    }
    if let Ok(Some(m)) = p.newer_note() {
        println!("{}", clean(&m));
    }
}

/// Tell the hub who the circle has, when this device is the one to say.
fn tell_the_hub(p: &Profile, home: &Path) {
    if let Some(m) = hub::push_roster(p, home) {
        println!("{m}");
    }
    if let Some(m) = hub_secret::send(p, home) {
        println!("{m}");
    }
}

/// What the roads of a profile were made from. When it changes the loop makes
/// them again.
fn road_settings(p: &Profile, home: &Path) -> (Option<String>, Option<PathBuf>, Option<String>) {
    (
        p.hub().map(str::to_string),
        p.folder().map(Path::to_path_buf),
        hub_secret::newest(home),
    )
}

/// Sync over each road, saying what went wrong once (G-319). `Ok(false)` means
/// a road worked but the hub never answered, so there is no point calling it
/// again in this round.
fn sync_roads(p: &mut Profile, roads: &[hub::Road]) -> Result<bool, String> {
    let many = roads.len() > 1;
    let mut worked = 0;
    let mut hub_answers = true;
    for road in roads {
        let heard = || road.stats.as_ref().map(|s| s.snapshot().received);
        // Since this round began: a loop keeps one client across rounds.
        let before = heard();
        match sync_road(p, road, many) {
            Ok(()) => worked += 1,
            Err(m) => {
                eprintln!("kibiina: could not sync with {}: {m}", road.name);
                if before.is_some() && heard() == before {
                    hub_answers = false;
                }
            }
        }
    }
    if worked == 0 {
        Err("nothing was synced. Your records stay on this device".into())
    } else {
        Ok(hub_answers)
    }
}

fn run(cmd: &str, a: &Args) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let need = |n: usize, what: &str| {
        a.positional
            .get(n)
            .cloned()
            .ok_or_else(|| format!("missing {what}; try `kibiina help`"))
    };
    if cmd == "verify" {
        // Needs no circle and no keys of our own: a partner can run it.
        let cp = kibiina_node::checkpoint::Checkpoint::from_code(&code_arg(&need(
            0,
            "the checkpoint code",
        )?)?)
        .map_err(e)?;
        let proof = std::fs::read(need(1, "the proof file")?).map_err(|x| x.to_string())?;
        let pin = match &a.pin {
            Some(hex) => Some(
                kibiina_core::hex::decode_array::<32>(hex.trim())
                    .map_err(|_| "--pin is the 64 characters printed with the checkpoint")?,
            ),
            None => None,
        };
        let v = kibiina_node::checkpoint::verify_pinned(&cp, &proof, pin).map_err(e)?;
        println!(
            "Good. The signature fits, and the history of {} devices links up unchanged from the checkpoint to now ({} newer entries).",
            v.authors_checked, v.entries_since
        );
        println!(
            "This shows nothing was rewritten since the checkpoint. It does not show the records were true when written."
        );
        match v.durable {
            kibiina_node::checkpoint::Durable::Yes(fp) => {
                println!(
                    "It also carries a signature a quantum computer cannot forge. Its key: {}",
                    fingerprint_text(&fp)
                );
                if pin.is_none() {
                    println!(
                        "Keep that key. Next time, run verify with --pin {} so a later checkpoint cannot come from a different key.",
                        kibiina_core::hex::encode(&fp)
                    );
                } else {
                    println!("It matches the key you pinned.");
                }
            }
            kibiina_node::checkpoint::Durable::No => println!(
                "This checkpoint has only an Ed25519 signature. It stands until a large quantum computer exists, and not after."
            ),
            kibiina_node::checkpoint::Durable::Unchecked(_) => {
                println!("It carries a quantum-safe signature that this build did not check.")
            }
        }
        return Ok(());
    }
    if cmd == "doctor" && a.hub.is_some() {
        return Err("`doctor --hub` takes no address: it asks the hub this device is linked to. To link one, use `kibiina link`".into());
    }
    if cmd != "doctor" && a.hub_check {
        return Err("--hub needs a value".into());
    }
    match cmd {
        "completions" => return completions::print(a.positional.first().map(String::as_str)),
        "setup" => return setup::run(&home_dir(a)?, a),
        "doctor" => {
            let found = doctor::run(&home_dir(a)?, &a.label, a.hub_check)?;
            return if found.problems == 0 {
                Ok(())
            } else {
                Err("see the lines marked FIX above".into())
            };
        }
        _ => {}
    }
    let home = home_dir(a)?;
    friendly::make_home_private(&home)?;
    if cmd == "engine" {
        // The engine opens the home itself, when a request needs it (ADR-0051).
        if a.positional.first().map(String::as_str) != Some("run") {
            return Err("try `kibiina engine run`".into());
        }
        let options = kibiina_engine::serve::Options::new(&home, VERSION);
        return kibiina_engine::serve::serve(options, std::io::stdin().lock(), std::io::stdout())
            .map_err(|x| format!("the engine stopped: {x}"));
    }
    if cmd == "pair" {
        // The engine's work, so it opens the home the engine's way (ADR-0053).
        return match a.positional.first() {
            Some(code) => pair::scan(&home, VERSION, code, &a.label),
            None => {
                Role::parse(&a.role).ok_or("the role is admin, writer, contributor or reader")?;
                pair::show(&home, VERSION, &a.role)
            }
        };
    }
    if cmd == "app" && app::needs_no_circle(a) {
        return app::run_offline(&home, a);
    }
    if cmd == "hub" && a.show_line {
        println!("{}", hub::line(&home, &a.hub_opts)?);
        return Ok(());
    }
    if cmd == "hub" && a.every.is_none() {
        // A hub that only serves needs no circle and no device key.
        return hub::serve(&home, &a.hub_opts, None, !a.no_line, |_, _, _| {});
    }
    let mut p = Profile::open(&home, &a.label).map_err(e)?;
    friendly::say_how_far(&mut p);
    // The name is fixed when a home is first opened, and any command opens it.
    // An explicit --label before joining must still count (G-107).
    if a.label != DEFAULT_LABEL {
        p.rename_before_joining(&a.label).map_err(e)?;
    }
    if let Some(f) = &a.folder {
        p.set_folder(f).map_err(e)?;
    }
    if let Some(h) = &a.hub {
        hub::link(&mut p, &home, h)?;
    }
    match cmd {
        "init" => {
            let name = need(0, "a name for the circle")?;
            name_if_unnamed(&mut p, a, "device")?;
            let made = p.init(&name).map_err(e)?;
            println!(
                "Circle started. This device ({}) is its admin.",
                short(&made.device)
            );
            println!();
            let hint = match (&a.folder, a.store_hint.starts_with('(')) {
                (Some(f), true) => format!("a folder called {}", f.display()),
                _ => a.store_hint.clone(),
            };
            let card = kibiina_node::card::Card {
                circle_name: &name,
                store_hint: &hint,
                words: &made.words,
            };
            println!("{}", kibiina_node::card::card_text(&card));
            println!("These words are shown now and never kept by Kibiina. Write them down");
            println!("or print the card, and keep it away from this device and the folder.");
            if let Some(path) = &a.card {
                kibiina_node::profile::write_private_file(
                    path,
                    kibiina_node::card::card_html(&card).as_bytes(),
                )
                .map_err(|x| x.to_string())?;
                println!(
                    "A printable card was written to {}. It holds the secret words: print it, then delete the file.",
                    path.display()
                );
            }
            if p.folder().is_none() && p.hub().is_none() {
                friendly::next(&[
                    "1. Write the eight words on paper now. Keep them away from this device.",
                    "2. Choose the shared folder (kibiina sync --folder <folder>) or link a hub (kibiina link <line>)",
                    "3. Add a second device: install Kibiina on it and run `kibiina setup`",
                ]);
            } else {
                friendly::next(&[
                    "1. Write the eight words on paper now. Keep them away from this device.",
                    "2. kibiina sync",
                    "3. Add a second device: install Kibiina on it and run `kibiina setup`",
                    "4. Prove the words work: kibiina restore-test",
                ]);
            }
        }
        "remove" => {
            let gone = p
                .remove(&need(
                    0,
                    "the start of the device id (see `kibiina members`)",
                )?)
                .map_err(e)?;
            println!(
                "Removed {}. A new key was made for everyone else. Run `kibiina sync`.",
                short(&gone)
            );
            if p.hub().is_some() {
                println!(
                    "That sync also changes the secret between your devices and the hub, so the removed device's copy goes stale."
                );
            }
            if let Some(m) = hub::push_roster(&p, &home) {
                println!("{m}");
            }
            println!("It keeps what it already read. Removal stops what it can read from now on.");
        }
        "place" => {
            let d = p
                .set_place(
                    &need(0, "a device (start of its id, or me)")?,
                    &need(1, "a place name")?,
                )
                .map_err(e)?;
            println!("Noted: {} is at \"{}\".", short(&d), a.positional[1]);
        }
        "check" => {
            let t = std::time::Instant::now();
            let o = p.check_everything().map_err(e)?;
            println!(
                "Checked all {} entries in {:.1} seconds. Every signature is good.",
                o.entries,
                t.elapsed().as_secs_f64()
            );
        }
        "status" => {
            if let Some(folder) = p.folder().map(std::path::Path::to_path_buf) {
                let store = kibiina_sync::DirBlindStore::new(folder);
                if let Ok(w) = p.keep_waiting(&store) {
                    p.set_waiting(w);
                }
            } else if let Some(addr) = p.hub() {
                // With only a hub, count what it had no room for last time.
                // Asking the hub would cost data, so this is from the notes.
                let w = p.keep_held_back(&format!("hub:{addr}")).map_err(e)?;
                p.set_waiting(w);
            }
            let r = p.status().map_err(e)?;
            for row in &r.rows {
                println!(
                    "{}  {:<12} {:<10} {:<10} last seen {}{}",
                    short(&row.device),
                    clean(&row.label),
                    row.role,
                    clean(&row.place),
                    when(row.last_seen_ms, r.now_ms),
                    if row.is_me { "  (this device)" } else { "" }
                );
            }
            println!("Restore last tested: {}", when(r.last_restore_ms, r.now_ms));
            println!(
                "Number of this device, for a new hub: {}",
                hub::hub_number(&p.channel_public())
            );
            if let Some(t) = usage::read(&home) {
                println!(
                    "Data used with a hub: about {}, counted since {}",
                    hub::human_bytes(t.bytes),
                    when(Some(t.since_ms), r.now_ms)
                );
            }
            let word = match r.health.level {
                kibiina_backup::Level::Green => "GREEN: safe",
                kibiina_backup::Level::Amber => "AMBER: fine today, not yet proven or spread out",
                kibiina_backup::Level::Red => {
                    "RED: one accident from losing data, or no proof it can be restored"
                }
            };
            let readers = match r.health.read_only_copies {
                0 => String::new(),
                n => format!(", {n} of them read-only"),
            };
            println!(
                "{word} ({} fresh copies{readers} in {} places)",
                r.health.fresh_copies, r.health.locations
            );
            for why in &r.health.reasons {
                println!("  - {why}");
            }
            let o = &r.opened;
            if o.entries > 0 {
                match o.how {
                    kibiina_node::snapshot::OpenHow::Snapshot => println!(
                        "Opened {} entries by its own note: {} signatures checked now, every one rechecked within {} opens (last full check {}).",
                        o.entries,
                        o.checked,
                        kibiina_node::snapshot::AUDIT_DIV,
                        when(Some(o.last_full_ms), r.now_ms)
                    ),
                    kibiina_node::snapshot::OpenHow::Full(why) => println!(
                        "Opened {} entries, checking every signature ({why}).",
                        o.entries
                    ),
                    kibiina_node::snapshot::OpenHow::Empty => {}
                }
                if o.changed_authors > 0 {
                    println!(
                        "  - {} devices' entries on this disk differ from the last check, so they were all checked again.",
                        o.changed_authors
                    );
                }
            }
            for s in r.storage.iter().filter(|s| s.uncounted_bytes > 0) {
                println!(
                    "  - {} holds {} KiB here that does not count (not allowed to write that, or only heartbeats).",
                    s.label,
                    s.uncounted_bytes.div_ceil(1024)
                );
            }
            let mut steps: Vec<&str> = Vec::new();
            if r.last_restore_ms.is_none() && r.tests_restore {
                steps.push("Prove the eight words work: kibiina restore-test");
            }
            if r.health.fresh_copies < 3 || r.health.locations < 2 {
                steps.push("Add another device in a different place: run `kibiina setup` on it");
            }
            friendly::next(&steps);
        }
        "restore" => {
            // Two devices restored with no name would both read `this device`
            // to everyone else. Name it from its own id, which is unique (G-290).
            name_if_unnamed(&mut p, a, "restored")?;
            if a.take_over {
                p.take_over_restore_turn();
            }
            if let Some(file) = &a.file {
                return carried::restore(&mut p, a, file);
            }
            let (r, hub_note) = hub::restore(&mut p, &home, &read_words(a.show)?)?;
            println!("Got it back: {} entries.", r.entries);
            if let Some(m) = hub_note {
                println!("{m}");
            }
            if let Some(ms) = r.newest_ms {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as u64);
                println!(
                    "The newest record is from {}. If you wrote something more recent, a device that still has it can send it.",
                    when(Some(ms), now)
                );
            }
            println!(
                "This device is now a member. Ask someone who looks after the circle to remove the lost one."
            );
            friendly::next(&[
                "kibiina list    (see your records)",
                "kibiina status  (is it safe again?)",
            ]);
        }
        "restore-test" => {
            let words = read_words(a.show)?;
            // Send everything this device holds first, so the test compares like with like.
            let roads = hub::roads(&p, &home).map_err(
                |_| "restore-test needs --folder <the shared folder> or --hub <the hub's line>",
            )?;
            sync_roads(&mut p, &roads)?;
            let t = p.restore_test(&words, roads[0].store.as_ref()).map_err(e)?;
            if t.equal {
                println!(
                    "PASSED. A blank device with only the words rebuilt all {} entries, identical to this one, in {:.1} seconds. Nothing was written to the shared place.",
                    t.restored_entries, t.seconds
                );
            } else {
                println!(
                    "FAILED. The rebuilt circle differs: {} entries missing, {} extra. Nothing was written to the shared place.",
                    t.missing, t.extra
                );
                return Err("the restore does not match; do not rely on this backup yet".into());
            }
        }
        "new-words" => {
            let name = p
                .circle()
                .and_then(|c| c.state().tag.clone())
                .unwrap_or_else(|| "this circle".to_string());
            let words = p.replace_recovery().map_err(e)?;
            println!("New recovery words made. The old card no longer works.");
            println!();
            let card = kibiina_node::card::Card {
                circle_name: &name,
                store_hint: &a.store_hint,
                words: &words,
            };
            println!("{}", kibiina_node::card::card_text(&card));
            println!("Write them down now and destroy the old card. Then run `kibiina sync`.");
            if let Some(path) = &a.card {
                kibiina_node::profile::write_private_file(
                    path,
                    kibiina_node::card::card_html(&card).as_bytes(),
                )
                .map_err(|x| x.to_string())?;
                println!(
                    "A printable card was written to {}. Print it, then delete the file.",
                    path.display()
                );
            }
        }
        "checkpoint" => {
            let cp = p.checkpoint().map_err(e)?;
            // With the second signature the code is about 10,500 characters, so a
            // file is the way to send it (ADR-0019 point 3).
            if let Some(path) = &a.out {
                std::fs::write(path, format!("{}\n", cp.to_code())).map_err(|x| x.to_string())?;
                println!(
                    "Checkpoint made at {} entries. Wrote {}: give that file to your partner and keep a copy.",
                    cp.count,
                    path.display()
                );
            } else {
                println!(
                    "Checkpoint made at {} entries. Give this code to your partner and keep it:",
                    cp.count
                );
                println!("{}", cp.to_code());
            }
            if let Some(pq) = &cp.pq {
                println!(
                    "Its long-term key, for your partner to keep: {}",
                    fingerprint_text(&kibiina_node::checkpoint::pq_fingerprint(&pq.public))
                );
            }
            println!(
                "Later, `kibiina proof <code or @file> <file>` makes the proof they check with `kibiina verify`."
            );
        }
        "proof" => {
            let cp = kibiina_node::checkpoint::Checkpoint::from_code(&code_arg(&need(
                0,
                "the checkpoint code",
            )?)?)
            .map_err(e)?;
            let bytes = p.proof(&cp).map_err(e)?;
            let path = need(1, "a file name")?;
            std::fs::write(&path, &bytes).map_err(|x| x.to_string())?;
            println!(
                "Wrote {path} ({} bytes). It carries no record text.",
                bytes.len()
            );
        }
        "request" => {
            name_if_unnamed(&mut p, a, "device")?;
            let code = p.join_request_code();
            println!(
                "This device is {} (\"{}\").",
                short(&p.device_id()),
                clean(p.label())
            );
            println!("Check number: {}", p.join_check_number());
            println!(
                "Whoever lets it in is asked for this number. Read it to them on a call or face to face."
            );
            let fold = a
                .folder
                .as_ref()
                .map_or("<the shared folder>".to_string(), |f| {
                    f.display().to_string()
                });
            if let Some(path) = &a.out {
                friendly::write_code_file(path, &code)?;
                println!("Wrote the request to {}", path.display());
                println!(
                    "Send that file to the person who runs the circle (chat, USB disk, e-mail)."
                );
            } else {
                println!("Send this code to the person who runs the circle:");
                println!("{code}");
            }
            friendly::next(&[
                "When they send back an invite, on this device:",
                &format!("kibiina join <invite, or @invite-file> --folder {fold}"),
                "kibiina sync",
            ]);
        }
        "invite" => {
            let role =
                Role::parse(&a.role).ok_or("the role is admin, writer, contributor or reader")?;
            let request = friendly::read_code(&a.positional)?;
            friendly::expect_kind(&request, "request")?;
            confirm_request(&p, &request, &a.role, a.yes)?;
            let code = p.invite(&request, role, &a.kinds).map_err(e)?;
            // The hub must know the new device before it first calls.
            if let Some(m) = hub::push_roster(&p, &home) {
                println!("{m}");
            }
            if let Some(path) = &a.out {
                friendly::write_code_file(path, &code)?;
                println!("Invite made. Wrote it to {}", path.display());
                println!("Send that file to the new device (chat, USB disk, e-mail).");
            } else {
                println!("Invite made. Send it to the new device, then run `kibiina sync` here so");
                println!("the folder carries the news:");
                println!("{code}");
            }
            friendly::next(&["Here: kibiina sync    (so the folder carries the news)"]);
        }
        "join" => {
            let code = friendly::read_code(&a.positional)?;
            friendly::expect_kind(&code, "invite")?;
            let inv = p.join(&code, a.folder.as_deref()).map_err(e)?;
            println!("Joined the circle \"{}\".", clean(&inv.tag));
            if p.folder().is_some() {
                friendly::next(&["kibiina sync", "kibiina list"]);
            } else {
                println!("This device does not know the shared folder yet.");
                friendly::next(&[
                    "kibiina sync --folder <the shared folder>    (the same folder the first device uses)",
                    "kibiina list",
                ]);
            }
        }
        "sync" => {
            let Some(secs) = a.every else {
                sync_once(&mut p, &home)?;
                if let Ok(r) = p.status() {
                    if r.last_restore_ms.is_none() && r.tests_restore {
                        friendly::next(&[
                            "Prove your backup works: kibiina restore-test   (it asks for the eight words)",
                        ]);
                    }
                }
                return Ok(());
            };
            // A device that stays on and keeps the shared place fresh. One bad
            // round (a disk unplugged, a hub out of reach) must not stop it,
            // so errors are said and the loop goes on. The roads are made once,
            // so a hub connection and its listing cache last across rounds.
            let mut roads = hub::roads(&p, &home)?;
            let mut made_for = road_settings(&p, &home);
            println!("Syncing every {secs} seconds. Press Ctrl-C to stop.");
            loop {
                // Other commands run on this home while the loop sleeps: an `add`,
                // an `invite`, a `link`. Look at what they saved before each round
                // (G-271). Without this a record written meanwhile was never sent.
                if let Err(m) = p.catch_up() {
                    eprintln!("kibiina: could not read what other commands saved: {m}");
                }
                if road_settings(&p, &home) != made_for {
                    match hub::roads(&p, &home) {
                        Ok(r) => {
                            let now = road_settings(&p, &home);
                            // A new secret alone has already been said.
                            if (&now.0, &now.1) != (&made_for.0, &made_for.1) {
                                println!("The hub or folder changed. Using the new one.");
                            }
                            roads = r;
                            made_for = now;
                        }
                        Err(m) => {
                            eprintln!("kibiina: the new hub or folder is not usable yet: {m}")
                        }
                    }
                }
                match sync_roads(&mut p, &roads) {
                    Ok(heard) => after_sync(&p, &home, &roads, heard),
                    Err(m) => eprintln!("kibiina: this round failed, trying again later: {m}"),
                }
                // Ctrl-C ends the loop between rounds, so count as we go.
                usage::save(&home);
                std::thread::sleep(std::time::Duration::from_secs(secs));
            }
        }
        "hub" => {
            // A hub that is also a member: its own copy of the circle is
            // brought up to date from the folder it serves, between requests.
            let dir = hub::store_dir(&home, &a.hub_opts);
            let own = vec![hub::Road {
                name: format!("the hub's own folder {}", dir.display()),
                store: Box::new(kibiina_sync::DirBlindStore::new(dir)),
                stats: None,
                secret: None,
            }];
            let mut opts = a.hub_opts.clone();
            if opts.new_secret {
                if p.may_write_hub_secret() {
                    // The circle can carry the news, so nobody links again.
                    p.ask_new_hub_secret().map_err(e)?;
                    opts.new_secret = false;
                    println!(
                        "A new secret is being written into the circle. Devices move to it by themselves."
                    );
                } else {
                    hub_secret::hub_forgot(&p, &home);
                }
            }
            hub::serve(
                &home,
                &opts,
                a.every,
                !a.no_line,
                |roster, secrets, step| {
                    if step == hub::Step::BeforeListening {
                        // What this device already holds says who may call (G-322).
                        hub::follow_circle(&p, roster);
                        hub_secret::give_own_hub(&p, &home, secrets);
                        return;
                    }
                    // The hub's own folder is fixed, but the circle is not: records,
                    // invites and removals made by other commands land in the same
                    // database (G-271).
                    if let Err(m) = p.catch_up() {
                        eprintln!("kibiina: could not read what other commands saved: {m}");
                    }
                    if let Err(m) = sync_roads(&mut p, &own) {
                        eprintln!("kibiina: this round failed, trying again later: {m}");
                    }
                    // The circle decides who may use this hub. A device removed
                    // from it is cut off here at the next round.
                    hub::follow_circle(&p, roster);
                    hub_secret::give_own_hub(&p, &home, secrets);
                },
            )?;
        }
        "link" => {
            let u = hub::link(&mut p, &home, &need(0, "the line the hub printed")?)?;
            println!("Linked to the hub at {}.", u.without_token());
            match hub::roads(&p, &home).map(|r| r.into_iter().next()) {
                Ok(Some(r)) if r.stats.is_some() => match hub::check(&r) {
                    Ok(m) => println!("{m}"),
                    Err(m) => println!(
                        "The hub could not be reached just now ({m}). The link is saved; `kibiina sync` will try again."
                    ),
                },
                _ => {}
            }
            if u.hub_public.is_some() {
                println!(
                    "This device's key on the hub (for `kibiina hub --owner`): {}",
                    kibiina_core::hex::encode(&p.channel_public())
                );
                println!(
                    "Or type the short number on a new hub: kibiina hub --expect {}",
                    hub::hub_number(&p.channel_public())
                );
            }
            println!("Run `kibiina sync` to send and fetch.");
        }
        "app" => app::run_circle(&mut p, &home, a)?,
        "keep" => kept::keep(&mut p, Path::new(&need(0, "the folder to keep")?), a.prune)?,
        "tidy" => {
            let roads = hub::roads(&p, &home)?;
            if roads.is_empty() {
                return Err("no shared place to check against: link a hub or set a folder".into());
            }
            let days = a.days.unwrap_or(1);
            let stores: Vec<&dyn kibiina_sync::BlindStore> =
                roads.iter().map(|r| r.store.as_ref()).collect();
            let r = p
                .keep_free_sent(&stores, std::time::Duration::from_secs(days * 86_400))
                .map_err(e)?;
            println!(
                "Freed {} sealed pieces ({}).",
                r.freed,
                hub::human_bytes(r.bytes)
            );
            if r.unsent > 0 {
                println!(
                    "{} pieces stay: a shared place does not hold them yet. Run `kibiina sync`.",
                    r.unsent
                );
            }
            if r.too_new > 0 {
                println!(
                    "{} pieces stay: they are newer than {days} day(s).",
                    r.too_new
                );
            }
            println!("Your files in their folders are untouched.");
        }
        "sweep" => kept::sweep(&mut p, &home, a)?,
        "fetch" => {
            let root = need(0, "the folder to write into")?;
            fetch::run(&p, &home, Path::new(&root), a.yes, a.ignore_space)?;
        }
        "versions" => kept::versions(&p, a.positional.first().map(String::as_str))?,
        "bring-back" => {
            let path = need(0, "the kept file, as `kibiina versions` shows it")?;
            let version = need(1, "the version, as `kibiina versions <path>` shows it")?;
            let dest = need(2, "a new file to write it to")?;
            let dest = Path::new(&dest);
            fetch::bring_back(&p, &home, &path, &version, dest, a.yes, a.ignore_space)?;
        }
        "add" => {
            let kind = need(0, "a kind, for example farm.note")?;
            let text = a.positional.get(1..).unwrap_or(&[]).join(" ");
            // A record the circle would not count must not look saved (G-504).
            if p.circle().is_some() && !p.may_write(&kind) {
                return Err("this device may not write records of this kind, so it would never count. An admin can change that".into());
            }
            if let Some(file) = &a.from {
                if !text.is_empty() {
                    return Err("give the text or --from <file>, not both".into());
                }
                let all = std::fs::read_to_string(file)
                    .map_err(|e| format!("could not read {}: {e}", file.display()))?;
                // Spreadsheets on Windows start a text file with an invisible mark.
                let lines: Vec<&str> = all
                    .trim_start_matches('\u{feff}')
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .collect();
                if lines.is_empty() {
                    return Err(format!("nothing to save: {} is empty", file.display()));
                }
                let n = p.add_many(&kind, &lines).map_err(e)?;
                println!("Saved {n} records.");
            } else if text.trim().is_empty() {
                return Err("nothing to save: write the text after the kind, for example: kibiina add farm.note \"milk was high\"".into());
            } else {
                p.add(&kind, &text).map_err(e)?;
                println!("Saved.");
            }
        }
        "list" => kept::list(&p)?,
        "members" => {
            for (d, label, role) in p.members().map_err(e)? {
                println!("{}  {:<10} {}", short(&d), role, clean(&label));
            }
        }
        "export" => {
            let path = need(0, "a file name")?;
            let bytes = p.export().map_err(e)?;
            std::fs::write(&path, &bytes).map_err(|x| x.to_string())?;
            println!(
                "Wrote {path} ({} bytes). It holds nothing readable without the keys.",
                bytes.len()
            );
        }
        "import" => {
            if p.circle().is_none() {
                return Err("this device is not in a circle yet. To bring one back from a file with your eight words: kibiina restore --file <file>. To join one: kibiina join".into());
            }
            let bytes = std::fs::read(need(0, "a file name")?).map_err(|x| x.to_string())?;
            let r = p.import(&bytes).map_err(e)?;
            println!("Read. {} new, {} already held.", r.stored, r.duplicates);
            if r.rejected_total() > 0 {
                println!("{} entries were refused as not valid.", r.rejected_total());
            }
        }
        _ => unreachable!("checked by the caller"),
    }
    Ok(())
}

/// `kibiina --home X list` means `kibiina list --home X`.
fn hoist_leading_options(args: Vec<String>) -> Vec<String> {
    let mut i = 0;
    while i + 1 < args.len() && matches!(args[i].as_str(), "--home" | "--label" | "--folder") {
        i += 2;
    }
    if i == 0 || i >= args.len() {
        return args;
    }
    let mut out = vec![args[i].clone()];
    out.extend_from_slice(&args[i + 1..]);
    out.extend_from_slice(&args[..i]);
    out
}

/// A reader that goes away early (`kibiina help | head -1`) is not a fault in
/// this program, so it ends quietly the way other commands do: no panic text,
/// and exit 141 (128 and SIGPIPE) for a script that wants to know (G-287).
/// The standard print macros panic on a closed pipe, and the workspace forbids
/// the unsafe call that would restore the default signal action.
fn end_quietly_on_closed_pipe() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or("");
        // Windows calls a closed pipe by its error numbers, in the person's
        // own language: 232 (being closed) and 109 (ended).
        let closed = msg.contains("Broken pipe")
            || (cfg!(windows) && (msg.contains("os error 232") || msg.contains("os error 109")));
        if msg.starts_with("failed printing to std") && closed {
            std::process::exit(141);
        }
        before(info);
    }));
}

fn main() -> ExitCode {
    end_quietly_on_closed_pipe();
    let args = hoist_leading_options(std::env::args().skip(1).collect());
    let Some(cmd) = args.first().map(String::as_str) else {
        help();
        return ExitCode::SUCCESS;
    };
    match cmd {
        "help" | "--help" | "-h" => {
            help();
            ExitCode::SUCCESS
        }
        "--version" | "-V" => {
            println!("kibiina {VERSION}");
            ExitCode::SUCCESS
        }
        _ => {
            let Some((name, _, milestone)) = COMMANDS.iter().find(|(n, _, _)| *n == cmd) else {
                eprintln!("kibiina: unknown command {cmd:?}; try `kibiina help`");
                return ExitCode::from(64);
            };
            if !milestone.is_empty() {
                eprintln!(
                    "kibiina {name}: not implemented yet (milestone {milestone}, see docs/BUILD_PLAN.md)"
                );
                return ExitCode::from(2);
            }
            let parsed = match parse(&args[1..]) {
                Ok(p) => p,
                Err(m) => {
                    eprintln!("kibiina: {m}");
                    return ExitCode::from(64);
                }
            };
            let result = run(name, &parsed);
            if let Ok(home) = home_dir(&parsed) {
                usage::save(&home);
            }
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(m) => {
                    eprintln!("kibiina: {m}");
                    ExitCode::from(1)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn what_another_device_wrote_cannot_drive_the_terminal() {
        let hostile = "ok\x1b[2K\x1b]0;owned\x07\r\nfake line\u{85}";
        let shown = clean(hostile);
        assert!(!shown.chars().any(char::is_control), "{shown:?}");
        assert!(shown.starts_with("ok"));
        assert_eq!(clean("Naïve café, 12 litres"), "Naïve café, 12 litres");
    }
}
