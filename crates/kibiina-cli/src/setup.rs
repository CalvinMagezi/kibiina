//! `kibiina setup`: the guided road. It asks what the person wants, then runs
//! the ordinary commands for them, so what it does can be read in `help`, and
//! everything it does is also possible by hand.
//!
//! It never handles keys itself. It only collects answers (a name, a folder, a
//! file name) and calls the same code the commands call.

use std::io::Write;
use std::path::{Path, PathBuf};

use kibiina_node::Profile;

use crate::friendly::{expand_tilde, machine_name};

fn ask(prompt: &str) -> Result<String, String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let n = std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(
            "no answer was given (the input ended). Run `kibiina setup` again in a terminal."
                .into(),
        );
    }
    Ok(line.trim().to_string())
}

fn ask_default(prompt: &str, default: &str) -> Result<String, String> {
    let a = ask(&format!("{prompt} [{default}]: "))?;
    Ok(if a.is_empty() { default.to_string() } else { a })
}

fn yes(prompt: &str) -> Result<bool, String> {
    Ok(matches!(
        ask(&format!("{prompt} [y/N]: "))?.to_lowercase().as_str(),
        "y" | "yes"
    ))
}

/// A path as a person types it: maybe quoted by drag-and-drop, maybe with `~`.
fn typed_path(s: &str) -> String {
    let s = s.trim().trim_matches(|c| c == '\'' || c == '"');
    expand_tilde(s).to_string_lossy().into_owned()
}

fn out_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn file_safe(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let t = t.trim_matches('-');
    if t.is_empty() {
        "device".into()
    } else {
        t.to_lowercase()
    }
}

/// Folders people commonly sync with their other devices, if they exist here.
fn synced_candidates() -> Vec<PathBuf> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for rel in [
        "Dropbox",
        "Google Drive",
        "OneDrive",
        "Sync",
        "Library/Mobile Documents/com~apple~CloudDocs",
    ] {
        let p = home.join(rel);
        if p.is_dir() {
            found.push(p);
        }
    }
    // macOS keeps Drive, OneDrive and Dropbox under CloudStorage.
    if let Ok(rd) = std::fs::read_dir(home.join("Library/CloudStorage")) {
        let mut more: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        more.sort();
        found.extend(more);
    }
    found
}

/// Where the circle's scrambled files live. The same folder name on every
/// device, inside whatever synced folder that device has.
fn choose_folder(preset: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if let Some(f) = preset {
        return Ok(Some(f.to_path_buf()));
    }
    println!();
    println!("Your devices pass the circle's scrambled files through one shared folder:");
    println!("a Dropbox, Google Drive, OneDrive or iCloud folder, or a USB disk. Whoever runs");
    println!("that service cannot read them. (No shared folder? You can skip this now.)");
    let cands = synced_candidates();
    for (i, c) in cands.iter().enumerate() {
        println!("  {}. {}", i + 1, c.display());
    }
    let a = ask("Type a number from the list, or the path of a folder, or press Enter to skip: ")?;
    if a.is_empty() {
        return Ok(None);
    }
    let base = match a.parse::<usize>() {
        Ok(n) if n >= 1 && n <= cands.len() => cands[n - 1].clone(),
        _ => PathBuf::from(typed_path(&a)),
    };
    if !base.is_dir() {
        return Err(format!(
            "{} is not a folder that exists on this device",
            base.display()
        ));
    }
    let folder = if base.file_name().is_some_and(|n| n == "kibiina") {
        base
    } else {
        base.join("kibiina")
    };
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    println!("Using {}", folder.display());
    Ok(Some(folder))
}

/// Run an ordinary command as if it were typed.
fn call(
    cmd: &str,
    positional: &[&str],
    flags: &[(&str, String)],
    home: &Path,
) -> Result<(), String> {
    let mut v: Vec<String> = positional.iter().map(|s| (*s).to_string()).collect();
    for (k, val) in flags {
        v.push((*k).to_string());
        v.push(val.clone());
    }
    v.push("--home".into());
    v.push(home.to_string_lossy().into_owned());
    let parsed = crate::parse(&v)?;
    crate::run(cmd, &parsed)
}

pub fn run(home: &Path, a: &crate::Args) -> Result<(), String> {
    crate::friendly::make_home_private(home)?;
    // Do not open the profile on a blank home: opening it fixes the device's
    // name for good, and we have not asked for the name yet.
    let state = if home.join("state.db").exists() {
        let p = Profile::open(home, &a.label).map_err(|e| crate::friendly::plain(&e))?;
        p.circle().map(|c| {
            (
                c.state().tag.clone().unwrap_or_else(|| "(unnamed)".into()),
                p.folder().map(Path::to_path_buf),
            )
        })
    } else {
        None
    };
    println!("Kibiina setup. Press Ctrl-C at any time; nothing is half-done.");
    match state {
        Some((name, folder)) => in_circle(home, &name, folder.as_deref()),
        None => new_device(home, a),
    }
}

fn new_device(home: &Path, a: &crate::Args) -> Result<(), String> {
    println!();
    println!("This device is not in a circle yet. What do you want to do?");
    println!("  1. Start a new circle (this is the first device)");
    println!("  2. Join a circle that already exists (step 1: make a request to send)");
    println!("  3. Finish joining (step 2: I now have the invite file for this device)");
    println!("  4. Get a circle back after losing a device (I have the eight words)");
    let choice = ask("Number: ")?;
    if !matches!(choice.as_str(), "1" | "2" | "3" | "4") {
        return Err("please type 1, 2, 3 or 4".into());
    }
    let label = if choice == "3" {
        a.label.clone()
    } else if a.label == crate::DEFAULT_LABEL {
        ask_default("A name for this device", &machine_name())?
    } else {
        a.label.clone()
    };
    match choice.as_str() {
        "1" => {
            let name = ask_default("A short name for the circle", "my-circle")?;
            let folder = choose_folder(a.folder.as_deref())?;
            let mut flags = vec![("--label", label)];
            if let Some(f) = &folder {
                flags.push(("--folder", f.to_string_lossy().into_owned()));
            }
            if yes(
                "Also write a printable recovery card file? It holds the secret words: print it, then delete it.",
            )? {
                flags.push((
                    "--card",
                    out_dir()
                        .join("kibiina-recovery-card.html")
                        .to_string_lossy()
                        .into_owned(),
                ));
            }
            call("init", &[&name], &flags, home)?;
            if folder.is_some() {
                println!();
                call("sync", &[], &[], home)?;
            }
            Ok(())
        }
        "2" => {
            let folder = choose_folder(a.folder.as_deref())?;
            let file = out_dir().join(format!("kibiina-request-{}.txt", file_safe(&label)));
            let mut flags = vec![
                ("--label", label),
                ("--out", file.to_string_lossy().into_owned()),
            ];
            if let Some(f) = &folder {
                flags.push(("--folder", f.to_string_lossy().into_owned()));
            }
            call("request", &[], &flags, home)?;
            println!();
            println!(
                "Send that file to a device that is already in the circle, and ask the person"
            );
            println!("there to run `kibiina setup` and choose \"Let another device in\".");
            println!("They send you back an invite file. Then run `kibiina setup` here again and");
            println!("choose 3. Nothing is lost if you close this window now.");
            Ok(())
        }
        "3" => {
            let folder = choose_folder(a.folder.as_deref())?;
            println!("Give the path of the invite file (or paste the invite itself).");
            let ans = ask("Invite file: ")?;
            if ans.is_empty() {
                return Err("no invite given. Run `kibiina setup` again when you have it.".into());
            }
            let invite = if ans.starts_with("kib") {
                ans
            } else {
                format!("@{}", typed_path(&ans))
            };
            let mut flags = Vec::new();
            if let Some(f) = &folder {
                flags.push(("--folder", f.to_string_lossy().into_owned()));
            }
            call("join", &[&invite], &flags, home)?;
            if folder.is_some() {
                println!();
                call("sync", &[], &[], home)?;
            }
            Ok(())
        }
        _ => {
            let folder = choose_folder(a.folder.as_deref())?.ok_or(
                "getting a circle back needs the shared folder it was kept in. Run `kibiina setup` again when you have it.",
            )?;
            println!();
            call(
                "restore",
                &[],
                &[
                    ("--label", label),
                    ("--folder", folder.to_string_lossy().into_owned()),
                ],
                home,
            )
        }
    }
}

fn in_circle(home: &Path, name: &str, folder: Option<&Path>) -> Result<(), String> {
    println!();
    println!("This device is already in the circle \"{name}\".");
    println!("  1. Let another device in");
    println!("  2. Check this device (kibiina doctor)");
    println!("  3. Sync now");
    match ask("Number: ")?.as_str() {
        "1" => {
            if folder.is_none() {
                return Err("set the shared folder first: kibiina sync --folder <folder>".into());
            }
            println!();
            println!("On the new device: install Kibiina, run `kibiina setup`, choose 2.");
            println!(
                "It makes a request file. Send it to this device, then give its path here (or"
            );
            println!(
                "paste the request itself). Then send the invite file back to the new device."
            );
            let ans = ask("Request file: ")?;
            if ans.is_empty() {
                return Ok(());
            }
            let request = if ans.starts_with("kib") {
                ans
            } else {
                format!("@{}", typed_path(&ans))
            };
            let code = crate::friendly::clean_code(&match request.strip_prefix('@') {
                Some(path) => std::fs::read_to_string(path)
                    .map_err(|e| format!("could not read {path}: {e}"))?,
                None => request.clone(),
            });
            let (who, name) = kibiina_node::peek::request_summary(&code)
                .map_err(|e| crate::friendly::plain(&e))?;
            println!();
            println!(
                "This request is from \"{name}\", device {}.",
                &who.to_hex()[..8]
            );
            println!("The new device printed the same number when it made the request.");
            if !yes("Does that match, and do you want to let it in?")? {
                return Err("not let in. Nothing was changed.".into());
            }
            let out = out_dir().join(format!("kibiina-invite-{}.txt", crate::friendly::stamp()));
            call(
                "invite",
                &[&request],
                &[("--out", out.to_string_lossy().into_owned())],
                home,
            )?;
            println!();
            call("sync", &[], &[], home)
        }
        "2" => {
            let found = crate::doctor::run(home, "this device")?;
            if found.problems == 0 {
                Ok(())
            } else {
                Err("see the lines marked FIX above".into())
            }
        }
        "3" => call("sync", &[], &[], home),
        _ => Err("please type 1, 2 or 3".into()),
    }
}
