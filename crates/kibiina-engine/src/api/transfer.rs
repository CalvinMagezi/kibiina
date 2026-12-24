//! Carrying records by file, reading them without Kibiina, and checking a
//! device.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use kibiina_node::{NoteFilter, Profile};
use kibiina_sync::BlindStore;

use super::files::free_bytes;
use super::{Cx, flag, size, sync, text};
use crate::contract::Failure;
use crate::doctor;
use crate::fail;
use crate::home::{self, write_carried};
use crate::json::Json;
use crate::road;
use crate::serve::{Worker, held};

/// The largest `.circle` file read, far above any circle's records.
const MAX_BUNDLE: u64 = 512 << 20;

fn absolute(p: &Json, key: &str) -> Result<PathBuf, Failure> {
    let path = PathBuf::from(text(p, key));
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(Failure::with("request.bad_params", "param", Json::str(key)))
    }
}

fn circle(w: &mut Worker) -> Result<&mut Profile, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    w.profile()
}

fn count(p: &Profile) -> Result<usize, Failure> {
    Ok(p.notes(&NoteFilter::default(), 0)
        .map_err(|e| fail::of(&e))?
        .total)
}

/// A whole `.circle` file, within the size the engine takes.
pub(crate) fn read_bundle(from: &Path) -> Result<Vec<u8>, Failure> {
    // Asked first: Windows says "not allowed" for opening a folder.
    if from.is_dir() {
        return Err(Failure::new("file.not_found"));
    }
    let f = std::fs::File::open(from).map_err(|e| fail::file(&e))?;
    let mut bytes = Vec::new();
    f.take(MAX_BUNDLE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fail::file(&e))?;
    if bytes.len() as u64 > MAX_BUNDLE {
        return Err(Failure::new("file.too_large"));
    }
    Ok(bytes)
}

pub(crate) fn export(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let to = absolute(p, "to")?;
    let prof = circle(w)?;
    if to.is_dir() {
        return Err(Failure::new("file.exists"));
    }
    cx.progress("write");
    let bytes = if super::flag(p, "pictures") == Some(false) {
        prof.export_without_pictures()
    } else {
        prof.export()
    }
    .map_err(|e| fail::of(&e))?;
    let records = count(prof)?;
    write_carried(&to, &bytes).map_err(|e| fail::file(&e))?;
    Ok(Json::obj([
        ("bytes", size(bytes.len())),
        ("records", size(records)),
    ]))
}

pub(crate) fn import(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let from = absolute(p, "from")?;
    let bytes = read_bundle(&from)?;
    let prof = circle(w)?;
    cx.progress("check");
    let before = count(prof)?;
    if prof.bundle_is_foreign(&bytes).map_err(|e| fail::of(&e))? {
        return Err(Failure::new("file.other_circle"));
    }
    prof.import(&bytes).map_err(|e| fail::of(&e))?;
    let new = count(prof)?.saturating_sub(before);
    if new > 0 {
        sync::changed(w, true, true);
    }
    Ok(Json::obj([("new_records", size(new))]))
}

/// Every record as a line a person can read, oldest first.
fn readable_text(p: &Profile) -> Result<String, Failure> {
    let names = p.names().map_err(|e| fail::of(&e))?;
    let notes = p
        .notes(&NoteFilter::default(), usize::MAX)
        .map_err(|e| fail::of(&e))?;
    let mut out = String::new();
    for n in notes.notes.iter().rev() {
        let who = names.get(&n.author).map_or("", String::as_str);
        out.push_str(&format!(
            "{}\t{who}\t{}\t{}\n",
            date_time(n.ms),
            n.kind,
            n.text.as_deref().unwrap_or("(sealed: key not held yet)")
        ));
    }
    Ok(out)
}

/// `YYYY-MM-DD HH:MM UTC` of a time in milliseconds.
fn date_time(ms: u64) -> String {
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
    let mins = ms / 60_000 % 1_440;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", mins / 60, mins % 60)
}

pub(crate) fn readable(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let to = absolute(p, "to")?;
    let home = w.home();
    let prof = circle(w)?;
    cx.progress("write");
    std::fs::create_dir_all(&to).map_err(|e| fail::file(&e))?;
    let text = readable_text(prof)?;
    write_carried(&to.join("records.txt"), text.as_bytes()).map_err(|e| fail::file(&e))?;
    let records = count(prof)?;
    let mut files = 0;
    if !prof.kept_files().map_err(|e| fail::of(&e))?.is_empty() {
        // Kept files, unsealed, from what this device and its folder hold.
        let roads = road::roads(prof, &home);
        let free: Vec<&dyn BlindStore> = roads
            .iter()
            .filter(|r| r.stats.is_none())
            .map(|r| r.store.as_ref())
            .collect();
        let got = prof
            .keep_fetch_asking(
                &to.join("files"),
                &kibiina_node::keep::Roads {
                    free: &free,
                    paid: None,
                    room: None,
                },
                &mut |_| true,
            )
            .map_err(|e| fail::of(&e))?
            .unwrap_or_default();
        files = got.written + got.unchanged;
    }
    Ok(Json::obj([
        ("records", size(records)),
        ("files", size(files)),
    ]))
}

/// Whether others on this machine can read the key.
fn too_open(path: &Path) -> bool {
    kibiina_sync::private::too_open(path) == Some(true)
}

/// One line of `doctor.run`: a code, whether it is fine, and what to do.
fn check(code: &str, ok: bool, fix: &str) -> Json {
    let mut o = vec![
        ("code".to_string(), Json::str(code)),
        ("ok".to_string(), Json::Bool(ok)),
    ];
    if !ok {
        o.push(("fix".to_string(), Json::str(fix)));
    }
    Json::Obj(o)
}

/// The end of 2025: a clock before it cannot be right.
const EARLIEST_MS: u64 = 1_767_000_000_000;

/// Below this a phone cannot take in a day's records and pictures.
const LOW_SPACE: u64 = 100 << 20;

pub(crate) fn doctor(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    cx.progress("check");
    let home = w.home();
    let state = held(&w.shared.state).clone();
    let mut out = vec![
        check("clock", home::now_ms() > EARLIEST_MS, "set_clock"),
        // Opening the home at the next start closes a key file left open.
        check(
            "private_files",
            !too_open(&home.join("device.key")),
            "restart",
        ),
        check(
            "free_space",
            free_bytes(&home).is_none_or(|n| n >= LOW_SPACE),
            "free_space",
        ),
    ];
    let joined = w.has_circle()?;
    out.push(check("in_circle", joined, "start_or_join"));
    if joined {
        let prof = circle(w)?;
        out.push(check("storage", prof.check_everything().is_ok(), "restore"));
        let report = prof.status().map_err(|e| fail::of(&e))?;
        out.push(check(
            "words_tested",
            !state.words_unchecked && !matches!(doctor::words(&report), doctor::Words::NeverTested),
            "test_words",
        ));
        out.push(check(
            "other_devices",
            doctor::other_devices(&report) > 0,
            "add_device",
        ));
        let roads = road::roads(prof, &home);
        let bad_folder = matches!(
            doctor::folder(prof),
            doctor::Folder::Gone(_) | doctor::Folder::Unreadable(_)
        );
        out.push(check(
            "road",
            !roads.is_empty() && !bad_folder,
            if bad_folder {
                "check_folder"
            } else {
                "link_keeper"
            },
        ));
        if flag(p, "keeper") == Some(true) {
            cx.progress("connect");
            let ok = roads
                .iter()
                .filter(|r| r.stats.is_some())
                .all(|r| r.store.list("0000000000000000/").is_ok());
            out.push(check("keeper", ok, "check_wifi"));
        }
    }
    w.shared.event("status.changed", super::nothing());
    Ok(Json::obj([("checks", Json::Arr(out))]))
}

/// A report to send to whoever helps. No names, no addresses, no record text.
pub(crate) fn report(w: &mut Worker) -> Result<Json, Failure> {
    let version = w.shared.version.clone();
    let state = held(&w.shared.state).clone();
    let down = w.shared.keeper_down.load(Ordering::SeqCst);
    let prof = circle(w)?;
    let report = prof.status().map_err(|e| fail::of(&e))?;
    let unsent = prof.unsent().map_err(|e| fail::of(&e))?;
    let records = count(prof)?;
    let text = format!(
        "engine {version}\nrecords {records}\nentries checked at open {}\ndevices {}\nfresh copies {} in {} places\nrecords waiting {unsent}\nkeeper {}\nfolder {}\ndata today {} bytes\n",
        report.opened.entries,
        report.rows.len(),
        report.health.fresh_copies,
        report.health.locations,
        match (prof.hub().is_some(), down) {
            (false, _) => "none",
            (true, false) => "linked",
            (true, true) => "not answering",
        },
        if prof.folder().is_some() {
            "set"
        } else {
            "none"
        },
        state.used_today(),
    );
    Ok(Json::obj([("text", Json::Str(text))]))
}
