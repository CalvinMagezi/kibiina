//! The `kibiina` command. Skeleton: the commands are named and documented so
//! every session builds toward the same surface. None work yet.

use std::process::ExitCode;

const COMMANDS: &[(&str, &str, &str)] = &[
    ("init", "start a new circle on this device", "M3"),
    ("invite", "make a one-time invite for another device", "M3"),
    ("join", "join a circle from an invite", "M3"),
    ("status", "show members, copies, locations and health", "M4"),
    ("sync", "exchange entries with a folder or a peer", "M3"),
    ("export", "write a .circle bundle for sending by file", "M3"),
    ("import", "read a .circle bundle", "M3"),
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
    println!("Encrypted, replicated logs for small groups. Experimental.");
    println!();
    println!("Commands (none implemented yet; milestone in brackets):");
    for (name, what, milestone) in COMMANDS {
        println!("  {name:<13} {what} [{milestone}]");
    }
    println!();
    println!("Plan: docs/BUILD_PLAN.md");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("help" | "--help" | "-h") => {
            help();
            ExitCode::SUCCESS
        }
        Some("--version" | "-V") => {
            println!("kibiina {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(cmd) => {
            if let Some((name, _, milestone)) = COMMANDS.iter().find(|(n, _, _)| *n == cmd) {
                eprintln!(
                    "kibiina {name}: not implemented yet (milestone {milestone}, see docs/BUILD_PLAN.md)"
                );
                ExitCode::from(2)
            } else {
                eprintln!("kibiina: unknown command {cmd:?}; try `kibiina help`");
                ExitCode::from(64)
            }
        }
    }
}
