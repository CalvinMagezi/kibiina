//! Starting, opening, leaving and getting back a circle, and its words.

use std::sync::atomic::Ordering;

use kibiina_backup::words;
use kibiina_node::keyseal;

use super::{Cx, confirmed, flag, name, nothing, size, sync, text, text_opt, texts, uint};
use crate::api::transfer::read_bundle;
use crate::contract::{Failure, PROTOCOL, SOURCES};
use crate::fail;
use crate::home;
use crate::home::write_carried;
use crate::hub::{self, Fault};
use crate::json::Json;
use crate::road;
use crate::serve::{App, Worker, held};

/// What this engine can do, for `engine.hello`.
pub const FEATURES: &[&str] = &[
    "records",
    "photos",
    "files",
    "long_code",
    "pairing",
    "updates",
];

pub(crate) fn hello(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    if super::number(p, "protocol") != u64::try_from(PROTOCOL).ok() {
        return Err(Failure::with(
            "protocol.unsupported",
            "engine_protocol",
            Json::Int(PROTOCOL),
        ));
    }
    if let Some(kind) = text_opt(p, "app_kind") {
        *held(&w.shared.app) = Some(App {
            kind: kind.to_string(),
            build: super::number(p, "app_build").unwrap_or(0),
        });
    }
    let locked = w.shared.locked();
    let has_circle = !locked && w.has_circle()?;
    Ok(Json::obj([
        ("protocol", Json::Int(PROTOCOL)),
        ("engine_version", Json::str(w.shared.version.clone())),
        ("locked", Json::Bool(locked)),
        ("has_circle", Json::Bool(has_circle)),
        (
            "features",
            Json::Arr(FEATURES.iter().map(|f| Json::str(*f)).collect()),
        ),
    ]))
}

pub(crate) fn unlock(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let key = kibiina_core::hex::decode_array::<32>(text(p, "wrap_key"))
        .map_err(|_| Failure::new("engine.bad_key"))?;
    let previous = *w.shared.wrap_key();
    *w.shared.wrap_key() = Some(key);
    w.close();
    // Opening proves the key, and seals a key file that was plain.
    if keyseal::is_sealed(&w.home()) || w.home().join(keyseal::FILE).exists() {
        if let Err(f) = w.profile() {
            *w.shared.wrap_key() = previous;
            return Err(f);
        }
    }
    let has_circle = w.has_circle()?;
    let _ = w.nudge.send(crate::serve::Message::Nudge);
    Ok(Json::obj([("has_circle", Json::Bool(has_circle))]))
}

pub(crate) fn create(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let device = name(text(p, "device_name"))?;
    let circle = name(text(p, "circle_name"))?;
    if w.has_circle()? {
        return Err(Failure::new("circle.exists"));
    }
    cx.progress("write");
    let p = w.profile()?;
    p.rename_before_joining(&device).map_err(|e| fail::of(&e))?;
    let made = p.init(&circle).map_err(|e| fail::of(&e))?;
    // So that the others read this name and not "creator" (G-842).
    p.announce_name().map_err(|e| fail::of(&e))?;
    w.shared.update_state(|s| s.words_unchecked = true);
    sync::changed(w, false, false);
    Ok(Json::obj([
        (
            "circle_id",
            Json::str(kibiina_core::hex::encode(&made.circle.0)),
        ),
        ("device_id", Json::str(made.device.to_hex())),
        (
            "words",
            Json::Arr(made.words.into_iter().map(Json::Str).collect()),
        ),
    ]))
}

pub(crate) fn delete_preview(w: &mut Worker) -> Result<Json, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let p = w.profile()?;
    let report = p.status().map_err(|e| fail::of(&e))?;
    let unsent = p.unsent().map_err(|e| fail::of(&e))?;
    let shared_place = p.folder().is_some() || p.hub().is_some();
    let others = report
        .rows
        .iter()
        .filter(|r| !r.is_me && r.last_seen_ms.is_some())
        .count();
    Ok(Json::obj([
        ("other_copies", size(others)),
        ("unsent", uint(unsent)),
        (
            "last_copy",
            Json::Bool(others == 0 && (!shared_place || unsent > 0)),
        ),
    ]))
}

pub(crate) fn leave(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    confirmed(p)?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let mut told = w.profile()?.remove_self().map_err(|e| fail::of(&e))?;
    if told {
        cx.progress("send");
        // The others learn it only when it reaches a place they read.
        told = sync::round(w, cx.stop, &|s| cx.progress(s)).is_ok();
    }
    cx.check()?;
    empty(w)?;
    Ok(Json::obj([("still_listed", Json::Bool(!told))]))
}

pub(crate) fn delete_local(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    confirmed(p)?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    empty(w)?;
    Ok(nothing())
}

/// Delete this device's records and keys, and forget what the engine knew.
fn empty(w: &mut Worker) -> Result<(), Failure> {
    // Held to the end, so the front worker comes back to the new, blank home.
    let _front = w.hold_front();
    w.close();
    super::keeper::halt(w);
    held(&w.shared.apps).clear();
    super::pair::forget(&w.shared);
    home::delete_own(&w.home()).map_err(|e| fail::file(&e))?;
    w.shared.generation.fetch_add(1, Ordering::SeqCst);
    w.shared.update_state(|s| {
        let choices = s.choices;
        *s = crate::home::State {
            choices,
            ..Default::default()
        };
    });
    held(&w.shared.attention).clear();
    w.shared.event("status.changed", nothing());
    w.shared.event("records.changed", nothing());
    w.shared.event("files.changed", nothing());
    Ok(())
}

pub(crate) fn words_list() -> Result<Json, Failure> {
    Ok(Json::obj([(
        "words",
        Json::Arr(words::all().into_iter().map(Json::str).collect()),
    )]))
}

pub(crate) fn words_confirmed(w: &mut Worker) -> Result<Json, Failure> {
    w.shared.update_state(|s| s.words_unchecked = false);
    w.shared.event("status.changed", nothing());
    Ok(nothing())
}

/// The words as typed, or the place of the one that is not in the list.
fn phrase(p: &Json) -> Result<String, Failure> {
    let typed = texts(p, "words").join(" ");
    match words::decode(&typed) {
        Ok(_) => Ok(typed),
        Err(words::PhraseError::Unknown { position }) => {
            Err(Failure::with("words.unknown", "position", size(position)))
        }
        Err(_) => Err(Failure::new("words.wrong")),
    }
}

pub(crate) fn words_test(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let typed = phrase(p)?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    // Send what this device holds first, so the test compares like with like.
    sync::round(w, cx.stop, &|s| cx.progress(s))?;
    let home = w.home();
    let prof = w.profile()?;
    let roads = road::roads(prof, &home);
    let first = roads
        .first()
        .ok_or_else(|| Failure::new("restore.nothing_found"))?;
    cx.progress("check");
    let t = prof
        .restore_test(&typed, first.store.as_ref())
        .map_err(|e| restore_failure(&e))?;
    let records = prof
        .notes(&Default::default(), 0)
        .map_err(|e| fail::of(&e))?
        .total;
    w.shared.event("status.changed", nothing());
    Ok(Json::obj([
        ("passed", Json::Bool(t.equal)),
        ("records", size(records)),
    ]))
}

pub(crate) fn words_new(w: &mut Worker, cx: &Cx) -> Result<Json, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    cx.progress("write");
    let words = w.profile()?.replace_recovery().map_err(|e| fail::of(&e))?;
    w.shared.update_state(|s| s.words_unchecked = true);
    sync::changed(w, false, false);
    Ok(Json::obj([(
        "words",
        Json::Arr(words.into_iter().map(Json::Str).collect()),
    )]))
}

/// A restore that found nothing, or could not be read, in restore words.
fn restore_failure(e: &kibiina_core::Error) -> Failure {
    use kibiina_core::Error;
    match e {
        // A wrong word, a wrong place and no pointer look the same (S25).
        Error::Refused(why) if why.contains("recovery words") => Failure::new("words.wrong"),
        _ => fail::of(e),
    }
}

pub(crate) fn restore(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let typed = phrase(p)?;
    let source = text(p, "source");
    debug_assert!(SOURCES.contains(&source));
    let path = || {
        text_opt(p, "path")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| Failure::with("request.bad_params", "param", Json::str("path")))
    };
    // Where from is looked at before anything here changes.
    let from = match source {
        "file" => From::File(Carried::open(&path()?)?),
        "folder" => {
            let folder = path()?;
            if !folder.is_dir() {
                return Err(Failure::new("file.not_found"));
            }
            From::Folder(folder)
        }
        _ => From::Keeper(text_opt(p, "link").map(str::trim)),
    };
    let device = text_opt(p, "device_name").map(name).transpose()?;
    let home = w.home();
    let prof = w.profile()?;
    if let Some(d) = &device {
        prof.rename_before_joining(d).map_err(|e| fail::of(&e))?;
    } else if prof.label() == "this device" {
        let d = format!("restored-{}", &prof.device_id().to_hex()[..4]);
        prof.rename_before_joining(&d).map_err(|e| fail::of(&e))?;
    }
    if flag(p, "take_over") == Some(true) {
        prof.take_over_restore_turn();
    }
    cx.progress("fetch");
    cx.check()?;
    let report = match from {
        From::Folder(folder) => prof
            .restore_from_folder(&typed, &folder)
            .map_err(|e| restore_failure(&e))?,
        From::File(carried) => {
            let (report, newer) = prof
                .restore_from_bundle(&typed, &carried.bytes)
                .map_err(|e| restore_failure(&e))?;
            carried.keep(&newer);
            report
        }
        From::Keeper(line) => {
            if let Some(line) = line {
                super::keeper::use_line(prof, &home, line)?;
            } else if prof.hub().is_none() {
                return Err(Failure::with(
                    "request.bad_params",
                    "param",
                    Json::str("link"),
                ));
            }
            let (report, note) = hub::restore(prof, &home, &typed).map_err(|f| match f {
                Fault::Node(e) => restore_failure(&e),
                Fault::Said(why) => {
                    eprintln!("kibiina-engine: {why}");
                    Failure::new("keeper.unreachable")
                }
            })?;
            if let Some(note) = note {
                eprintln!("kibiina-engine: {note}");
            }
            report
        }
    };
    let records = prof
        .notes(&Default::default(), 0)
        .map_err(|e| fail::of(&e))?
        .total;
    sync::changed(w, true, true);
    let mut out = vec![("records".to_string(), size(records))];
    if let Some(ms) = report.newest_ms {
        out.push(("newest_ms".to_string(), uint(ms)));
    }
    Ok(Json::Obj(out))
}

/// Where a restore reads.
enum From<'a> {
    Folder(std::path::PathBuf),
    File(Carried),
    /// The keeper's line, unless this device is linked already.
    Keeper(Option<&'a str>),
}

/// A `.circle` file that a device comes back from. The file is rewritten to
/// hold the new device, so that the next restore from it does not sign at the
/// same place with the words (ADR-0065, G-841).
struct Carried {
    path: std::path::PathBuf,
    beside: std::path::PathBuf,
    bytes: Vec<u8>,
}

impl Carried {
    /// Read the file, and make sure there is room to write beside it: a restore
    /// that could not update its file must not start.
    fn open(path: &std::path::Path) -> Result<Self, Failure> {
        let bytes = read_bundle(path)?;
        let mut beside = path.as_os_str().to_owned();
        beside.push(".part");
        let beside = std::path::PathBuf::from(beside);
        write_carried(&beside, &bytes).map_err(|e| fail::file(&e))?;
        Ok(Self {
            path: path.to_path_buf(),
            beside,
            bytes,
        })
    }

    /// Put the newer bytes in the old file's place. The restore is done by now,
    /// so a failure here goes to the log and does not undo it.
    fn keep(&self, newer: &[u8]) {
        let done = write_carried(&self.beside, newer)
            .and_then(|()| kibiina_sync::place::replace(&self.beside, &self.path));
        if let Err(e) = done {
            eprintln!("kibiina-engine: the carried file was not updated: {e}");
        }
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        // Nothing to remove once it was renamed into place.
        let _ = std::fs::remove_file(&self.beside);
    }
}
