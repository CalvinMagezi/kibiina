//! The commands about kept files: `keep`, `sweep`, `versions` and the readable
//! lines `list` shows for them. `fetch` and `bring-back` are in `fetch`.

use std::collections::BTreeMap;
use std::path::Path;

use kibiina_core::ids::DeviceId;
use kibiina_node::keep_history::{Record, Rival, record};
use kibiina_node::keep_sweep::SweepOptions;
use kibiina_node::{Profile, split_record};

use crate::{Args, clean, friendly, hub, short};

/// The label of every device, for saying who.
pub fn names(p: &Profile) -> BTreeMap<DeviceId, String> {
    p.members()
        .unwrap_or_default()
        .into_iter()
        .map(|(d, label, _)| (d, clean(&label)))
        .collect()
}

fn who(d: &DeviceId, names: &BTreeMap<DeviceId, String>) -> String {
    match names.get(d) {
        Some(n) if !n.is_empty() => n.clone(),
        _ => short(d),
    }
}

/// `YYYY-MM-DD` of a time in milliseconds, in UTC.
pub fn date(ms: u64) -> String {
    // Days since 1970 to a calendar date (Howard Hinnant's method).
    let z = (ms / 86_400_000) as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// What to say about another version of a file.
pub fn apart(other: &Rival, names: &BTreeMap<DeviceId, String>) -> String {
    let (path, from) = (clean(&other.path), who(&other.author, names));
    if other.removed {
        format!("{path} ({from} removed it without seeing the other change)")
    } else {
        format!(
            "{path} ({from}'s is kept: kibiina bring-back \"{path}\" {} <new file>)",
            other.name
        )
    }
}

pub fn keep(p: &mut Profile, root: &Path, name: Option<&str>, prune: bool) -> Result<(), String> {
    let r = match name {
        Some(name) => p.keep_folder_named(root, name, prune),
        None => p.keep_folder(root, prune),
    }
    .map_err(|e| friendly::plain(&e))?;
    println!(
        "Kept. {} new, {} changed, {} removed, {} unchanged ({} bytes sealed).",
        r.added, r.changed, r.removed, r.unchanged, r.bytes_sealed
    );
    for (path, why) in &r.skipped {
        println!("  left out: {path} ({why})");
    }
    for path in &r.behind {
        println!(
            "  not sent: {} is unchanged here and newer elsewhere. Get it with: kibiina fetch <folder>{}",
            clean(path),
            name.map(|n| format!(" --name {}", clean(n)))
                .unwrap_or_default()
        );
    }
    if !r.never_here.is_empty() {
        for path in r.never_here.iter().take(10) {
            println!("  not removed: {}", clean(path));
        }
        println!(
            "  {} kept files were never in this folder, so --prune left them. To delete one: fetch into this folder, delete it, then keep --prune again.",
            r.never_here.len()
        );
    }
    let names = names(p);
    for other in &r.rivals {
        println!(
            "  also changed elsewhere since this folder last had it, and yours is now the one in use: {}",
            apart(other, &names)
        );
    }
    for other in &r.misdated {
        println!(
            "  replaced a version of {} that is dated in the future. Check the date on: {}",
            clean(&other.path),
            who(&other.author, &names)
        );
    }
    println!("Run `kibiina sync` to send them.");
    Ok(())
}

pub fn sweep(p: &mut Profile, home: &Path, a: &Args) -> Result<(), String> {
    // The store is a folder this device owns: the hub's, or the shared one.
    let dir = match (&a.hub_opts.dir, p.folder()) {
        (Some(d), _) => d.clone(),
        (None, _) if hub::store_dir(home, &a.hub_opts).is_dir() => {
            hub::store_dir(home, &a.hub_opts)
        }
        (None, Some(f)) => f.to_path_buf(),
        (None, None) => {
            return Err(
                "no store folder to sweep: pass --dir <the folder the store lives in>".into(),
            );
        }
    };
    let o = SweepOptions {
        keep_versions: a.keep.unwrap_or(3),
        keep_days: a.days.unwrap_or(14),
        apply: a.yes,
        ..Default::default()
    };
    let r = p.keep_sweep(&dir, &o).map_err(|e| friendly::plain(&e))?;
    if !r.blocked.is_empty() {
        for why in &r.blocked {
            println!("Nothing was removed: {why}.");
        }
        return Err("the sweep stopped, so no file was touched".into());
    }
    println!(
        "{} versions stay (the newest {} of each file from each device, and anything from the last {} days). {} are older.",
        r.versions_kept, o.keep_versions, o.keep_days, r.versions_retired
    );
    if r.future_dated > 0 {
        println!(
            "{} versions are dated in the future, so a device's date is wrong. Check it. They push no other device's versions out.",
            r.future_dated
        );
    }
    if r.applied {
        println!(
            "Removed {} pieces ({}) from {}.",
            r.pieces,
            hub::human_bytes(r.bytes),
            dir.display()
        );
    } else {
        println!(
            "Dry run: {} pieces ({}) in {} are only needed by older versions. Nothing was removed. To remove them, run the same command with --yes.",
            r.pieces,
            hub::human_bytes(r.bytes),
            dir.display()
        );
    }
    if r.too_new > 0 {
        println!("{} pieces stay: they are newer than 7 days.", r.too_new);
    }
    if r.unlisted > 0 {
        println!(
            "{} older versions have no readable list of parts (retired before, or not here yet): left alone.",
            r.unlisted
        );
    }
    println!(
        "The log still lists every version. Other stores need the same command where they live."
    );
    if let Some(why) = &r.not_noted {
        println!("Which versions were removed could not be noted for the other devices ({why}).");
    } else if r.applied && r.pieces > 0 {
        println!(
            "Run `kibiina sync` on each device, so none sends a retired version back to another store."
        );
    }
    Ok(())
}

/// `kibiina versions`: the kept files, or every version of one.
pub fn versions(p: &Profile, path: Option<&str>) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let Some(path) = path else {
        let view = p.keep_view().map_err(e)?;
        let mut any = false;
        for (path, k) in &view.latest {
            if let Some(size) = k.size() {
                any = true;
                println!("{:>10}  {}", hub::human_bytes(size), clean(path));
            }
        }
        if any {
            println!("For the versions of one: kibiina versions <path>");
        } else {
            println!("No kept files yet.");
            friendly::next(&["kibiina keep <folder>"]);
        }
        return Ok(());
    };
    let all = p.keep_versions(path).map_err(e)?;
    if all.is_empty() {
        return Err(format!(
            "no kept file is called {path}: `kibiina versions` lists them"
        ));
    }
    let names = names(p);
    println!("{}, newest first:", clean(path));
    for v in all.iter().rev() {
        let what = match v.size {
            Some(n) => hub::human_bytes(n),
            None => "removed".into(),
        };
        let mut note = String::new();
        if v.current {
            note.push_str("  (in use)");
        }
        if let Some(ms) = v.retired_ms {
            note.push_str(&format!("  (retired on {})", date(ms)));
        }
        println!(
            "  {:<16}  {}  {:>10}  {}{note}",
            v.name,
            date(v.wall_ms),
            what,
            who(&v.author, &names)
        );
    }
    if all.len() > 1 {
        println!("To get one back: kibiina bring-back <path> <version> <new file>");
    }
    Ok(())
}

pub fn list(p: &Profile) -> Result<(), String> {
    let rows = p.list().map_err(|e| friendly::plain(&e))?;
    let mut shown = false;
    for r in &rows {
        // A kept-file record is a list of piece names. Say what happened
        // instead (G-320).
        // Records of kept databases are piece names too: `db list` shows them.
        if r.kind.starts_with("kibiina.db.") {
            continue;
        }
        let text = match record(&r.kind, r.text.as_bytes()) {
            Some(Record::Note) => continue,
            Some(Record::Saved { path, size }) => {
                format!("{}, saved ({})", path, hub::human_bytes(size))
            }
            Some(Record::Removed { path }) => format!("{path}, removed"),
            Some(Record::Retired(n)) => format!("{n} old versions of kept files retired"),
            // The words a person wrote, not an app's data after them.
            None => match split_record(&r.text) {
                (words, Some(data)) if data.starts_with("{\"photo\":") => {
                    format!("{words} [photo]")
                }
                (words, _) => words.to_string(),
            },
        };
        shown = true;
        println!(
            "{}  #{}  {}  {}",
            short(&r.author),
            r.seq,
            clean(&r.kind),
            clean(&text)
        );
    }
    if !shown {
        println!("No records yet.");
        friendly::next(&["kibiina add farm.note \"my first note\""]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::date;

    #[test]
    fn dates_are_right_at_the_edges() {
        for (ms, want) in [
            (0, "1970-01-01"),
            (951_782_400_000, "2000-02-29"),
            (1_798_761_599_999, "2026-12-31"),
            (1_798_761_600_000, "2027-01-01"),
        ] {
            assert_eq!(date(ms), want);
        }
    }
}
