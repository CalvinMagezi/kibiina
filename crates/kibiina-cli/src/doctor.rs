//! `kibiina doctor`: look at this device and say, in plain words, what is fine
//! and what to type to fix what is not. It changes nothing, and it uses no
//! network unless asked with `--hub` (G-305).

use std::path::Path;

use kibiina_node::Profile;

#[derive(Default)]
pub struct Findings {
    pub problems: usize,
    pub notes: usize,
}

fn ok(msg: &str) {
    println!("  ok    {msg}");
}

fn fix(f: &mut Findings, msg: &str, how: &str) {
    f.problems += 1;
    println!("  FIX   {msg}");
    println!("        {how}");
}

fn note(f: &mut Findings, msg: &str, how: &str) {
    f.notes += 1;
    println!("  note  {msg}");
    println!("        {how}");
}

/// Is the folder this command lives in on the PATH?
fn exe_dir() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()?.parent()?.canonicalize().ok()
}

fn on_path() -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.canonicalize().ok()?;
    let path = std::env::var_os("PATH")?;
    Some(std::env::split_paths(&path).any(|p| p.canonicalize().is_ok_and(|c| c == dir)))
}

fn how_to_add_to_path(folder: &str) -> String {
    if cfg!(windows) {
        format!(
            "add this folder to Path under \"Edit environment variables for your account\", then open a new window:  {folder}"
        )
    } else {
        format!(
            "add this line to your shell's start-up file (~/.zshrc or ~/.bashrc):  export PATH=\"{folder}:$PATH\""
        )
    }
}

/// What to type to close a folder or file to other people.
fn how_to_close(path: &Path, dir: bool) -> String {
    if cfg!(windows) {
        let inherit = if dir { "(OI)(CI)" } else { "" };
        format!(
            "icacls \"{}\" /inheritance:r /grant:r \"%USERNAME%:{inherit}F\"",
            path.display()
        )
    } else {
        let mode = if dir { 700 } else { 600 };
        format!("chmod {mode} {}", path.display())
    }
}

pub fn run(home: &Path, label: &str, ask_hub: bool) -> Result<Findings, String> {
    let e = |e: kibiina_core::Error| crate::friendly::plain(&e);
    let mut f = Findings::default();
    println!("kibiina {}  (home: {})", crate::VERSION, home.display());
    println!();

    println!("This machine");
    match on_path() {
        Some(true) | None => ok("`kibiina` is on your PATH"),
        Some(false) => note(
            &mut f,
            "the folder holding `kibiina` is not on your PATH, so a new terminal may not find it",
            &how_to_add_to_path(
                &exe_dir().map_or("<the folder that holds kibiina>".into(), |d| {
                    d.display().to_string()
                }),
            ),
        ),
    }
    if home.exists() {
        match kibiina_sync::private::too_open(home) {
            Some(true) => fix(
                &mut f,
                "other people on this machine can look inside your Kibiina folder",
                &how_to_close(home, true),
            ),
            _ => ok("the Kibiina folder is closed to other people on this machine"),
        }
        let key = home.join("device.key");
        if key.exists() {
            match kibiina_sync::private::too_open(&key) {
                Some(true) => fix(
                    &mut f,
                    "the device key can be read by other people on this machine",
                    &how_to_close(&key, false),
                ),
                _ => ok("the device key is private to you"),
            }
        }
    }
    // Do not open a blank home: that would fix this device's name for good.
    if !home.join("state.db").exists() {
        fix(
            &mut f,
            "this device is not in a circle yet (there is no Kibiina folder here)",
            "run `kibiina setup` (it asks whether to start a circle, join one, or get one back)",
        );
        return Ok(f);
    }

    println!();
    println!("This device in its circle");
    let p = Profile::open(home, label).map_err(e)?;
    let Some(circle) = p.circle() else {
        fix(
            &mut f,
            "this device is not in a circle yet",
            "run `kibiina setup` (it asks whether to start a circle, join one, or get one back)",
        );
        return Ok(f);
    };
    let name = circle
        .state()
        .tag
        .clone()
        .unwrap_or_else(|| "(unnamed)".into());
    ok(&format!(
        "in the circle \"{name}\" as device {}",
        &p.device_id().to_hex()[..8]
    ));

    println!();
    println!("How your devices reach each other");
    match p.folder() {
        // A hub is the other road (G-291): no folder is needed on this device.
        None if p.hub().is_some() => ok(&format!(
            "this device syncs through the hub at {}",
            p.hub().unwrap_or_default()
        )),
        None => fix(
            &mut f,
            "no shared folder or hub is set, so nothing can reach your other devices",
            "kibiina sync --folder <the shared folder>   (or, if a hub is running: kibiina link <the link line>)",
        ),
        Some(dir) => {
            if !dir.is_dir() {
                fix(
                    &mut f,
                    &format!("the shared folder {} is not there right now", dir.display()),
                    "if the circle is new, run `kibiina sync` and the folder is made. Otherwise a disk may be unplugged or a drive not mounted: reconnect it, or point at another with kibiina sync --folder <folder>",
                );
            } else if std::fs::read_dir(dir).is_err() {
                fix(
                    &mut f,
                    &format!("the shared folder {} cannot be read", dir.display()),
                    "check who may open that folder",
                );
            } else {
                ok(&format!("{} is there and can be read", dir.display()));
            }
        }
    }

    if ask_hub {
        match p.hub() {
            None => note(
                &mut f,
                "no hub is linked on this device, so there is none to ask",
                "kibiina link <the line the hub printed>, if one is running",
            ),
            Some(addr) => match crate::hub::ask(addr, home, &p.channel_secret()) {
                Ok(()) => ok(&format!("the hub at {addr} answers")),
                Err(why) => fix(
                    &mut f,
                    &format!("the hub at {addr} did not answer: {why}"),
                    "check that the hub is running and this device is on the same network. A hub whose address changed is found by itself there. If it still does not answer, link again: kibiina link <the line it printed>",
                ),
            },
        }
    } else if p.hub().is_some() {
        println!("        `kibiina doctor --hub` also asks the hub whether it answers.");
    }

    println!();
    println!("Is your history safe?");
    let r = p.status().map_err(e)?;
    let other_devices = r.rows.iter().filter(|x| !x.is_me).count();
    if other_devices == 0 {
        note(
            &mut f,
            "this is the only device in the circle, so losing it loses everything the shared place cannot give back",
            "add a second device: on it, install Kibiina and run `kibiina setup`",
        );
    } else {
        ok(&format!("{other_devices} other device(s) in the circle"));
    }
    match r.last_restore_ms {
        // The words are kept by whoever looks after the circle (G-292). A
        // writer is not asked to test them, and has no way to.
        _ if !r.tests_restore => ok(
            "the eight words are kept by whoever looks after the circle, so they are not tested here",
        ),
        None => fix(
            &mut f,
            "the eight words have never been tested",
            "kibiina restore-test   (it asks for the eight words and keeps them hidden)",
        ),
        Some(_) => ok("the eight words were tested"),
    }
    match r.health.level {
        kibiina_backup::Level::Green => ok("health is GREEN"),
        _ => {
            for why in r
                .health
                .reasons
                .iter()
                .filter(|w| !w.contains("restore has never"))
            {
                note(&mut f, why, "`kibiina status` shows the whole picture");
            }
        }
    }

    println!();
    if f.problems == 0 {
        println!("Nothing to fix.");
    } else {
        println!("{} thing(s) to fix.", f.problems);
    }
    Ok(f)
}
