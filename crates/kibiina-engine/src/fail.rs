//! Turning a library error into a code a screen can act on.

use std::io;

use kibiina_core::Error;
use kibiina_node::keyseal;

use crate::contract::Failure;
use crate::json::Json;

/// A code for a library error. What has no code of its own is `internal`, and
/// the detail goes to the log.
pub(crate) fn of(e: &Error) -> Failure {
    let code = match e {
        Error::NotInCircle => "circle.none",
        Error::AlreadyInCircle => "circle.exists",
        Error::NoFolder => "keeper.unreachable",
        Error::OldWords => "words.replaced",
        Error::MissingKey(_) | Error::NotPermitted => "role.not_allowed",
        Error::BadEncoding(why) if why.contains("device.key") => "home.damaged",
        Error::BadEncoding(why) if why.contains("another version") => "code.other_version",
        Error::BadEncoding(why) if why.contains("too large") => "file.too_large",
        Error::BadEncoding(_) => "code.damaged",
        Error::Refused(why) => refused(why),
        Error::Storage(why) => storage(why),
        _ => "internal",
    };
    if code == "internal" {
        eprintln!("kibiina-engine: {e}");
    }
    Failure::new(code)
}

fn refused(why: &str) -> &'static str {
    let has = |part: &str| why.contains(part);
    if why == keyseal::LOCKED {
        "engine.locked"
    } else if why == keyseal::BAD_KEY {
        "engine.bad_key"
    } else if has("another device") && has("invite") {
        "code.other_device"
    } else if has("already has a circle") {
        "circle.exists"
    } else if has("older version") {
        "code.other_version"
    } else if has("words open nothing") || has("words do not open") || has("open another circle") {
        "words.wrong"
    } else if has("too big") || has("bigger than") {
        "file.too_large"
    } else if has("took over this restore") || has("restore") && has("turn") {
        "restore.turn_taken"
    } else if has("replaced") {
        "words.replaced"
    } else if has("may not") || has("only an admin") || has("admin") || has("not allowed") {
        "role.not_allowed"
    } else if has("no such member") || has("no member") || has("no single member") {
        "device.unknown"
    } else {
        eprintln!("kibiina-engine: {why}");
        "role.not_allowed"
    }
}

fn storage(why: &str) -> &'static str {
    let low = why.to_lowercase();
    if low.contains("disk is full") || low.contains("no space") {
        "disk.full"
    } else if low.contains("damaged") || low.contains("malformed") {
        "home.damaged"
    } else if low.contains("locked") || low.contains("busy") {
        "home.in_use"
    } else if low.contains("permission") || low.contains("denied") {
        "file.not_allowed"
    } else {
        "internal"
    }
}

/// A file the person named could not be read or written.
pub(crate) fn file(e: &io::Error) -> Failure {
    match e.kind() {
        io::ErrorKind::NotFound => Failure::new("file.not_found"),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            Failure::new("file.not_allowed")
        }
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            Failure::with("disk.full", "needed_bytes", Json::Int(0))
        }
        _ => {
            eprintln!("kibiina-engine: {e}");
            Failure::new("internal")
        }
    }
}
