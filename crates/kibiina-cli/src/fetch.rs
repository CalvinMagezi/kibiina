//! `kibiina fetch <folder>`: write the circle's files. Each piece comes from
//! this device, then the shared folder, then the hub, so data is paid for only
//! when nothing nearer has it (G-312). Before a hub is asked, the size is said,
//! and a person at a screen is asked first when it is large (G-310).

use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::Path;

use kibiina_node::Profile;
use kibiina_node::keep::{Needed, Roads};
use kibiina_node::keep_history::Brought;
use kibiina_sync::BlindStore;

use crate::{hub, kept};

/// Above this a person at a screen is asked before the hub is read.
const ASK_ABOVE: u64 = 5_000_000;

/// Ask only a person who can answer, about data that costs something.
fn must_ask(bytes: u64, yes: bool, on_a_screen: bool) -> bool {
    !yes && on_a_screen && bytes > ASK_ABOVE
}

fn said_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Say the size, on stderr so a script reading the output is unchanged, and ask
/// when it is large. `false` means the person said no.
pub(crate) fn agree(needed: &Needed, yes: bool) -> bool {
    if needed.bytes == 0 {
        return true;
    }
    let files = match needed.files {
        1 => "1 file".to_string(),
        n => format!("{n} files"),
    };
    eprintln!(
        "kibiina: about {} to read from the hub, for {files}.",
        hub::human_bytes(needed.bytes)
    );
    let on_a_screen = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    if !must_ask(needed.bytes, yes, on_a_screen) {
        return true;
    }
    eprint!("Go on? [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let read = std::io::stdin().lock().take(64).read_line(&mut line);
    read.is_ok() && said_yes(&line)
}

/// Bytes free where `path` is, or would be once made. `None` where the system
/// cannot be asked, and then nothing is checked.
fn free_bytes(path: &Path) -> Option<u64> {
    let real = path
        .ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.exists())
        .unwrap_or(Path::new("."));
    #[cfg(unix)]
    {
        let v = rustix::fs::statvfs(real).ok()?;
        Some(v.f_bavail.saturating_mul(v.f_frsize))
    }
    #[cfg(windows)]
    {
        fs4::available_space(real).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = real;
        None
    }
}

/// `kibiina bring-back`: one old version of a kept file, into a new file.
pub fn bring_back(
    p: &Profile,
    home: &Path,
    path: &str,
    version: &str,
    dest: &Path,
    yes: bool,
    ignore_space: bool,
) -> Result<(), String> {
    let roads = hub::roads(p, home).unwrap_or_default();
    let free: Vec<&dyn BlindStore> = roads
        .iter()
        .filter(|r| r.stats.is_none())
        .map(|r| r.store.as_ref())
        .collect();
    let paid = roads.iter().find(|r| r.stats.is_some());
    let stats = paid.and_then(|r| r.stats.clone());
    let mut word = None;
    let got = p
        .keep_bring_back(
            path,
            version,
            dest,
            &Roads {
                free: &free,
                paid: paid.map(|r| r.store.as_ref()),
                room: (!ignore_space).then_some(&free_bytes),
            },
            &mut |needed| {
                let go = paid.is_none() || agree(needed, yes);
                if go {
                    word = Some(hub::Ticker::for_person(stats.clone()));
                }
                go
            },
        )
        .map_err(|e| crate::friendly::plain(&e))?;
    drop(word);
    match got {
        Brought::Written => {
            println!("Done. {version} of {path} is in {}.", dest.display());
            Ok(())
        }
        Brought::Declined => {
            println!("Nothing was fetched.");
            Ok(())
        }
        Brought::Retired(ms) => Err(format!(
            "that old version was retired on {}: `kibiina sweep` removed it to save space, and it cannot be brought back from here",
            kept::date(ms)
        )),
        Brought::NotHere => Err(
            "its pieces are not on this device or in the shared place yet: run `kibiina sync`, or `kibiina sync` on the device that kept it, then try again"
                .into(),
        ),
        Brought::NoRoom(need, free) => Err(format!(
            "not enough space: it needs about {} and {} is free. Free some, or add --ignore-space",
            hub::human_bytes(need),
            hub::human_bytes(free)
        )),
    }
}

pub fn run(
    p: &Profile,
    home: &Path,
    root: &Path,
    name: Option<&str>,
    yes: bool,
    ignore_space: bool,
) -> Result<(), String> {
    let roads = hub::roads(p, home).unwrap_or_default();
    let free: Vec<&dyn BlindStore> = roads
        .iter()
        .filter(|r| r.stats.is_none())
        .map(|r| r.store.as_ref())
        .collect();
    let folder = roads.iter().find(|r| r.stats.is_none());
    let paid = roads.iter().find(|r| r.stats.is_some());
    let stats = paid.and_then(|r| r.stats.clone());
    let used_before = stats.as_ref().map(|s| s.snapshot());

    let mut word = None;
    let places = Roads {
        free: &free,
        paid: paid.map(|r| r.store.as_ref()),
        room: (!ignore_space).then_some(&free_bytes),
    };
    let mut ask = |needed: &Needed| {
        // Without a hub there is nothing to pay for and nothing to say.
        let go = paid.is_none() || agree(needed, yes);
        if go {
            word = Some(hub::Ticker::for_person(stats.clone()));
        }
        go
    };
    let r = match name {
        Some(name) => p.keep_fetch_named(root, name, &places, &mut ask),
        None => p.keep_fetch_asking(root, &places, &mut ask),
    }
    .map_err(|e| crate::friendly::plain(&e))?;
    drop(word);
    let Some(r) = r else {
        println!("Nothing was fetched. When you are ready: kibiina fetch <folder> --yes");
        return Ok(());
    };
    println!(
        "Done. {} written, {} removed, {} already the same.",
        r.written, r.removed, r.unchanged
    );
    // Say what it used (G-289): a person on paid data is owed this.
    let used = stats.as_ref().zip(used_before).map(|(s, before)| {
        let now = s.snapshot();
        (now.sent - before.sent) + (now.received - before.received)
    });
    match (paid, used, folder) {
        (Some(hub_road), Some(n), _) if n > 0 => println!(
            "This used about {} of data from {}.",
            hub::human_bytes(n),
            hub_road.name
        ),
        (_, _, Some(f)) if paid.is_none() => {
            println!("This used no mobile data: it read {}.", f.name)
        }
        (_, _, Some(f)) => println!(
            "This used no data: every piece was on this device or in {}.",
            f.name
        ),
        (Some(_), _, None) => {
            println!("This used no data: every piece was already on this device.")
        }
        (None, _, None) => {
            println!("This used no data: it used only what this device already held.")
        }
    }
    for path in &r.waiting {
        println!("  not here yet: {path} (its pieces have not arrived: sync and try again)");
    }
    for (path, why) in &r.skipped {
        println!("  left alone: {path} ({why})");
    }
    for n in &r.no_room {
        println!(
            "  no room: {} (needs about {}, {} is free). Free some space, or add --ignore-space.",
            n.path,
            hub::human_bytes(n.need),
            hub::human_bytes(n.free)
        );
    }
    if let Ok(Some(m)) = p.newer_note() {
        println!("  {}", crate::clean(&m));
    }
    let names = kept::names(p);
    for other in &r.rivals {
        println!(
            "  changed on two devices apart: {}",
            kept::apart(other, &names)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_person_is_asked_and_only_about_a_large_fetch() {
        assert!(must_ask(ASK_ABOVE + 1, false, true));
        assert!(!must_ask(ASK_ABOVE, false, true));
        assert!(!must_ask(ASK_ABOVE + 1, true, true), "--yes skips");
        assert!(!must_ask(u64::MAX, false, false), "a script is never asked");
        for yes in ["y\n", "Yes\n", "  YES  "] {
            assert!(said_yes(yes), "{yes:?}");
        }
        for no in ["", "\n", "n", "no", "yess", "ok"] {
            assert!(!said_yes(no), "{no:?}");
        }
    }
}
