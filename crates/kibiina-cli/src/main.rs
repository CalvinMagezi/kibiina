//! The `kibiina` command. A thin layer over `kibiina-node`: it reads the
//! arguments, calls one function and says the result in plain words.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod hub;

use kibiina_core::ids::DeviceId;
use kibiina_core::role::Role;
use kibiina_node::Profile;

/// `(name, what it does, milestone or "")`. An empty milestone means it works.
const COMMANDS: &[(&str, &str, &str)] = &[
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
        "let a device in: invite <request code or @file> [--role R] [--kinds a,b]",
        "",
    ),
    (
        "join",
        "join with an invite code: join <invite code or @file> [--folder F]",
        "",
    ),
    (
        "sync",
        "exchange entries with the hub and the shared folder: sync [--folder F] [--hub ADDRESS] [--every SECONDS]",
        "",
    ),
    (
        "hub",
        "serve sealed files to your other devices: hub [--lan] [--plain] [--owner KEY] [--dir D] [--max-bytes N] [--every SECONDS]",
        "",
    ),
    (
        "link",
        "point this device at a hub: link <the line the hub printed>",
        "",
    ),
    (
        "keep",
        "save the files of a folder in the circle: keep <folder> [--prune]",
        "",
    ),
    (
        "fetch",
        "write the circle's files into a folder: fetch <folder>",
        "",
    ),
    ("add", "write a record: add <kind> <text>", ""),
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
        "restore",
        "get a circle back on a blank device, from the eight words",
        "",
    ),
    (
        "restore-test",
        "prove the words and the folder rebuild the circle",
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
];

fn help() {
    println!("kibiina {}", env!("CARGO_PKG_VERSION"));
    println!("Encrypted, replicated logs for small groups. Experimental: do not keep");
    println!("anything here that you cannot afford to lose or leak.");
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
    println!("then ~/.kibiina). --label <text> names this device when it asks to join.");
    println!("--hub <line> uses a hub instead of, or as well as, a shared folder.");
    println!("Plan: docs/BUILD_PLAN.md");
}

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
    every: Option<u64>,
    hub: Option<String>,
    hub_opts: hub::HubOpts,
    out: Option<PathBuf>,
    pin: Option<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        positional: Vec::new(),
        home: None,
        folder: None,
        store_hint: "(write here where the shared folder is)".into(),
        card: None,
        label: "this device".into(),
        role: "writer".into(),
        kinds: Vec::new(),
        prune: false,
        every: None,
        hub: None,
        hub_opts: hub::HubOpts::default(),
        out: None,
        pin: None,
    };
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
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
            "--out" => a.out = Some(value()?.into()),
            "--pin" => a.pin = Some(value()?),
            "--role" => a.role = value()?,
            "--kinds" => a.kinds = value()?.split(',').map(str::to_string).collect(),
            "--prune" => a.prune = true,
            "--hub" => a.hub = Some(value()?),
            "--lan" => a.hub_opts.lan = true,
            "--listen" => a.hub_opts.listen = Some(value()?),
            "--dir" => a.hub_opts.dir = Some(value()?.into()),
            "--allow-bearer" => a.hub_opts.allow_bearer = true,
            "--plain" => a.hub_opts.plain = true,
            "--owner" => a.hub_opts.owner = Some(value()?),
            "--allow-host" => a.hub_opts.allow_hosts.push(value()?),
            "--max-bytes" => {
                a.hub_opts.max_bytes = Some(value()?.parse().map_err(|_| {
                    "--max-bytes needs a number of bytes (0 means no limit)".to_string()
                })?);
            }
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

/// A code can be typed or pasted, or sit in a file: `@request.txt`.
fn code_arg(arg: &str) -> Result<String, String> {
    match arg.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path)
            .map(|t| t.trim().to_string())
            .map_err(|x| format!("cannot read {path}: {x}")),
        None => Ok(arg.to_string()),
    }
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
    std::env::var_os("HOME")
        .map(|h| Path::new(&h).join(".kibiina"))
        .ok_or_else(|| "no place to keep files: pass --home <folder>".to_string())
}

fn short(d: &DeviceId) -> String {
    d.to_hex()[..8].to_string()
}

/// The eight words are read from the keyboard or a pipe. They are never taken
/// from an option, so they do not end up in a shell history.
fn read_words() -> Result<String, String> {
    use std::io::{IsTerminal, Read};
    if std::io::stdin().is_terminal() {
        eprintln!("Type the eight words, then press Enter (they will show on the screen):");
    }
    let mut s = String::new();
    std::io::stdin()
        .take(4096)
        .read_to_string(&mut s)
        .map_err(|e| e.to_string())?;
    Ok(s)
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

/// One round of `sync` with one road: entries, then the pieces of kept files.
fn sync_road(p: &mut Profile, road: &hub::Road, say_where: bool) -> Result<(), String> {
    let e = |e: kibiina_core::Error| e.to_string();
    let used_before = road.stats.as_ref().map(|s| s.snapshot());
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
    if n > 0 {
        println!("{n} pieces of kept files were sent.");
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
    sync_roads(p, &roads)?;
    if let Some(m) = hub::push_roster(p, home) {
        println!("{m}");
    }
    Ok(())
}

fn sync_roads(p: &mut Profile, roads: &[hub::Road]) -> Result<(), String> {
    let many = roads.len() > 1;
    let mut worked = 0;
    let mut last = String::new();
    for road in roads {
        match sync_road(p, road, many) {
            Ok(()) => worked += 1,
            Err(m) => {
                eprintln!("kibiina: could not sync with {}: {m}", road.name);
                last = m;
            }
        }
    }
    if worked == 0 { Err(last) } else { Ok(()) }
}

fn run(cmd: &str, a: &Args) -> Result<(), String> {
    let e = |e: kibiina_core::Error| e.to_string();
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
    let home = home_dir(a)?;
    if cmd == "hub" && a.every.is_none() {
        // A hub that only serves needs no circle and no device key.
        return hub::serve(&home, &a.hub_opts, None, |_| {});
    }
    let mut p = Profile::open(&home, &a.label).map_err(e)?;
    if let Some(f) = &a.folder {
        p.set_folder(f).map_err(e)?;
    }
    if let Some(h) = &a.hub {
        hub::link(&mut p, &home, h)?;
    }
    match cmd {
        "init" => {
            let name = need(0, "a name for the circle")?;
            let made = p.init(&name).map_err(e)?;
            println!(
                "Circle started. This device ({}) is its admin.",
                short(&made.device)
            );
            println!();
            let card = kibiina_node::card::Card {
                circle_name: &name,
                store_hint: &a.store_hint,
                words: &made.words,
            };
            println!("{}", kibiina_node::card::card_text(&card));
            println!("These words are shown now and never kept by Kibiina. Write them down");
            println!("or print the card, and keep it away from this device and the folder.");
            if let Some(path) = &a.card {
                std::fs::write(path, kibiina_node::card::card_html(&card))
                    .map_err(|x| x.to_string())?;
                println!(
                    "A printable card was written to {}. It holds the secret words: print it, then delete the file.",
                    path.display()
                );
            }
            if p.folder().is_none() && p.hub().is_none() {
                println!(
                    "Next: set a shared folder with `kibiina sync --folder <folder>`, or link a hub with `kibiina link <address>`."
                );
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
        "status" => {
            let r = p.status().map_err(e)?;
            for row in &r.rows {
                println!(
                    "{}  {:<12} {:<10} {:<10} last seen {}{}",
                    short(&row.device),
                    row.label,
                    row.role,
                    row.place,
                    when(row.last_seen_ms, r.now_ms),
                    if row.is_me { "  (this device)" } else { "" }
                );
            }
            println!("Restore last tested: {}", when(r.last_restore_ms, r.now_ms));
            let word = match r.health.level {
                kibiina_backup::Level::Green => "GREEN: safe",
                kibiina_backup::Level::Amber => "AMBER: fine today, not yet proven or spread out",
                kibiina_backup::Level::Red => {
                    "RED: one accident from losing data, or no proof it can be restored"
                }
            };
            println!(
                "{word} ({} fresh copies in {} places)",
                r.health.fresh_copies, r.health.locations
            );
            for why in &r.health.reasons {
                println!("  - {why}");
            }
        }
        "restore" => {
            let r = hub::restore(&mut p, &home, &read_words()?)?;
            println!("Got it back: {} entries.", r.entries);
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
        }
        "restore-test" => {
            let words = read_words()?;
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
                std::fs::write(path, kibiina_node::card::card_html(&card))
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
            let code = p.join_request_code();
            // A code for a new kind of device is long (about 2,400 characters), so a
            // file travels better than a pasted line: attach it in a chat (ADR-0019).
            if let Some(path) = &a.out {
                std::fs::write(path, format!("{code}\n")).map_err(|x| x.to_string())?;
                println!(
                    "Wrote {}. Send that file to the person who runs the circle.",
                    path.display()
                );
            } else {
                println!("Send this code to the person who runs the circle:");
                println!("{code}");
            }
        }
        "invite" => {
            let role =
                Role::parse(&a.role).ok_or("the role is admin, writer, contributor or reader")?;
            let code = p
                .invite(&code_arg(&need(0, "the request code")?)?, role, &a.kinds)
                .map_err(e)?;
            // The hub must know the new device before it first calls.
            if let Some(m) = hub::push_roster(&p, &home) {
                println!("{m}");
            }
            println!("Invite made. Send it to the new device, then run `kibiina sync` here so");
            println!("the folder carries the news:");
            println!("{code}");
        }
        "join" => {
            let inv = p
                .join(
                    &code_arg(&need(0, "the invite code")?)?,
                    a.folder.as_deref(),
                )
                .map_err(e)?;
            println!("Joined the circle \"{}\". Now run `kibiina sync`.", inv.tag);
        }
        "sync" => {
            let Some(secs) = a.every else {
                return sync_once(&mut p, &home);
            };
            // A device that stays on and keeps the shared place fresh. One bad
            // round (a disk unplugged, a hub out of reach) must not stop it,
            // so errors are said and the loop goes on. The roads are made once,
            // so a hub connection and its listing cache last across rounds.
            let roads = hub::roads(&p, &home)?;
            println!("Syncing every {secs} seconds. Press Ctrl-C to stop.");
            loop {
                match sync_roads(&mut p, &roads) {
                    Ok(()) => {
                        if let Some(m) = hub::push_roster(&p, &home) {
                            println!("{m}");
                        }
                    }
                    Err(m) => eprintln!("kibiina: this round failed, trying again later: {m}"),
                }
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
            }];
            hub::serve(&home, &a.hub_opts, a.every, |roster| {
                if let Err(m) = sync_roads(&mut p, &own) {
                    eprintln!("kibiina: this round failed, trying again later: {m}");
                }
                // The circle decides who may use this hub. A device removed
                // from it is cut off here at the next round.
                hub::follow_circle(&p, roster);
            })?;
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
            }
            println!("Run `kibiina sync` to send and fetch.");
        }
        "keep" => {
            let root = need(0, "the folder to keep")?;
            let r = p.keep_folder(Path::new(&root), a.prune).map_err(e)?;
            println!(
                "Kept. {} new, {} changed, {} removed, {} unchanged ({} bytes sealed).",
                r.added, r.changed, r.removed, r.unchanged, r.bytes_sealed
            );
            for (path, why) in &r.skipped {
                println!("  left out: {path} ({why})");
            }
            println!("Run `kibiina sync` to send them.");
        }
        "fetch" => {
            let root = need(0, "the folder to write into")?;
            let roads = hub::roads(&p, &home).unwrap_or_default();
            let r = p
                .keep_fetch(Path::new(&root), roads.first().map(|r| r.store.as_ref()))
                .map_err(e)?;
            println!(
                "Done. {} written, {} removed, {} already the same.",
                r.written, r.removed, r.unchanged
            );
            for path in &r.waiting {
                println!(
                    "  not here yet: {path} (its pieces have not arrived: sync and try again)"
                );
            }
            for (path, why) in &r.skipped {
                println!("  left alone: {path} ({why})");
            }
        }
        "add" => {
            let kind = need(0, "a kind, for example farm.note")?;
            let text = a.positional.get(1..).unwrap_or(&[]).join(" ");
            p.add(&kind, &text).map_err(e)?;
            println!("Saved.");
        }
        "list" => {
            for r in p.list().map_err(e)? {
                println!("{}  #{}  {}  {}", short(&r.author), r.seq, r.kind, r.text);
            }
        }
        "members" => {
            for (d, label, role) in p.members().map_err(e)? {
                println!("{}  {:<10} {}", short(&d), role, label);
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

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
            println!("kibiina {}", env!("CARGO_PKG_VERSION"));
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
            match run(name, &parsed) {
                Ok(()) => ExitCode::SUCCESS,
                Err(m) => {
                    eprintln!("kibiina: {m}");
                    ExitCode::from(1)
                }
            }
        }
    }
}
