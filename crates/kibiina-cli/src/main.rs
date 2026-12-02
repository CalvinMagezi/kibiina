//! The `kibiina` command. A thin layer over `kibiina-node`: it reads the
//! arguments, calls one function and says the result in plain words.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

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
        "make a code that asks an admin to let this device in",
        "",
    ),
    (
        "invite",
        "let a device in: invite <request code> [--role R] [--kinds a,b]",
        "",
    ),
    (
        "join",
        "join with an invite code: join <invite code> [--folder F]",
        "",
    ),
    (
        "sync",
        "exchange entries through the shared folder: sync [--folder F]",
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
    ("status", "show copies, places and health", "M4"),
    (
        "checkpoint",
        "print a signed summary partners can verify",
        "M4",
    ),
    (
        "restore-test",
        "rebuild a blank device from words and compare",
        "M4",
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
    println!("Plan: docs/BUILD_PLAN.md");
}

struct Args {
    positional: Vec<String>,
    home: Option<PathBuf>,
    folder: Option<PathBuf>,
    label: String,
    role: String,
    kinds: Vec<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        positional: Vec::new(),
        home: None,
        folder: None,
        label: "this device".into(),
        role: "writer".into(),
        kinds: Vec::new(),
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
            "--role" => a.role = value()?,
            "--kinds" => a.kinds = value()?.split(',').map(str::to_string).collect(),
            f if f.starts_with("--") => return Err(format!("unknown option {f}")),
            _ => a.positional.push(args[i].clone()),
        }
        i += 1;
    }
    Ok(a)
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

fn run(cmd: &str, a: &Args) -> Result<(), String> {
    let e = |e: kibiina_core::Error| e.to_string();
    let need = |n: usize, what: &str| {
        a.positional
            .get(n)
            .cloned()
            .ok_or_else(|| format!("missing {what}; try `kibiina help`"))
    };
    let mut p = Profile::open(&home_dir(a)?, &a.label).map_err(e)?;
    if let Some(f) = &a.folder {
        p.set_folder(f).map_err(e)?;
    }
    match cmd {
        "init" => {
            let made = p.init(&need(0, "a name for the circle")?).map_err(e)?;
            println!(
                "Circle started. This device ({}) is its admin.",
                short(&made.device)
            );
            println!(
                "A recovery secret was saved to {}.",
                made.recovery_file.display()
            );
            println!("Keep a copy somewhere safe and apart from this device. Recovery by");
            println!("words is not built yet, so this file is the only way back if every");
            println!("admin device is lost.");
            if p.folder().is_none() {
                println!("Next: set a shared folder with `kibiina sync --folder <folder>`.");
            }
        }
        "request" => {
            println!("Send this code to the person who runs the circle:");
            println!("{}", p.join_request_code());
        }
        "invite" => {
            let role =
                Role::parse(&a.role).ok_or("the role is admin, writer, contributor or reader")?;
            let code = p
                .invite(&need(0, "the request code")?, role, &a.kinds)
                .map_err(e)?;
            println!("Invite made. Send it to the new device, then run `kibiina sync` here so");
            println!("the folder carries the news:");
            println!("{code}");
        }
        "join" => {
            let inv = p
                .join(&need(0, "the invite code")?, a.folder.as_deref())
                .map_err(e)?;
            println!("Joined the circle \"{}\". Now run `kibiina sync`.", inv.tag);
        }
        "sync" => {
            let r = p.sync().map_err(e)?;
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
                    "{} files in the folder could not be read and were skipped.",
                    r.unreadable
                );
            }
            if r.held > 0 {
                println!("{} entries are waiting for earlier ones to arrive.", r.held);
            }
            if !r.store_forks.is_empty() {
                println!("Warning: a device may have been copied. Ask the admin to check.");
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
