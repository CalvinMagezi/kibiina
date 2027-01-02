//! The engine contract, version 1: the commands an app sends, the replies and
//! events the engine writes back, and the stable error codes. The tables here
//! are the contract. `docs/app/ENGINE_CONTRACT.md` is checked against them
//! by a test, and so is every fixture.
//!
//! Screens own every word a person reads. The engine sends codes and values.

use crate::json::Json;

/// The protocol version. It changes only when a message would be read wrongly
/// by the other side. New commands, events, codes and optional fields do not
/// change it.
pub const PROTOCOL: i64 = 1;

/// The longest line either side may send, in bytes, without the line end.
pub const MAX_LINE: usize = 1024 * 1024;

/// Request ids are positive and fit a JavaScript number.
pub const MAX_ID: i64 = (1 << 53) - 1;

/// What a field holds.
#[derive(Debug, Clone, Copy)]
pub enum Type {
    Str,
    /// A whole number, zero or more.
    Uint,
    Bool,
    Strs,
    /// One of these words.
    OneOf(&'static [&'static str]),
    Obj(&'static [Field]),
    List(&'static [Field]),
}

/// One field of params, a result or an event.
#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub name: &'static str,
    pub ty: Type,
    pub required: bool,
    /// Never written to a log. See [`redact`].
    pub secret: bool,
}

/// A command an app can send.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    pub name: &'static str,
    pub params: &'static [Field],
    pub result: &'static [Field],
    /// Events that carry this request's id while it runs.
    pub events: &'static [&'static str],
    pub about: &'static str,
}

/// Something the engine says without being asked, or while a command runs.
#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub name: &'static str,
    pub params: &'static [Field],
    pub about: &'static str,
}

/// A failure an app can show. Codes never change meaning once shipped.
#[derive(Debug, Clone, Copy)]
pub struct ErrorCode {
    pub code: &'static str,
    /// Names of the values sent with it.
    pub params: &'static [&'static str],
    pub about: &'static str,
}

const fn req(name: &'static str, ty: Type) -> Field {
    Field {
        name,
        ty,
        required: true,
        secret: false,
    }
}

const fn opt(name: &'static str, ty: Type) -> Field {
    Field {
        name,
        ty,
        required: false,
        secret: false,
    }
}

const fn secret(mut f: Field) -> Field {
    f.secret = true;
    f
}

/// Roles, as the circle log names them.
pub const ROLES: &[&str] = &["admin", "writer", "contributor", "reader"];
/// Why a pairing code finished without anyone joining.
pub const PAIR_ENDS: &[&str] = &["expired", "too_many", "wrong_number", "refused"];
/// How safe the records are, as `circle.status` judges it.
pub const HEALTH: &[&str] = &["green", "amber", "red"];
/// The network the app's host is on. The engine cannot ask the system.
pub const NETWORKS: &[&str] = &["wifi", "mobile", "other", "none"];
/// What `update.status` says.
pub const UPDATE_STATES: &[&str] = &["off", "none", "found", "ready"];
/// Where a restore reads from.
pub const SOURCES: &[&str] = &["keeper", "folder", "file"];
/// What a kept file is doing.
pub const FILE_STATES: &[&str] = &["kept", "not_sent", "changed_twice"];

/// Codes in `circle.status` reasons and `attention.raised`. The app turns each
/// into words (`attention.<code>`).
pub const ATTENTION: &[&str] = &[
    "few_copies",
    "one_place",
    "words_unchecked",
    "words_untested",
    "words_test_old",
    "unsent_records",
    "unsent_pictures",
    "keeper_unreachable",
    "join_request",
    "device_added",
    "device_removed",
    "key_change_pending",
    "two_admins_removed",
    "clock_wrong",
    "disk_low",
    "storage_damaged",
    "engine_restarted",
    "update_ready",
    "update_rolled_back",
    "data_limit_reached",
];

/// Where a circle app stands on this device (`apps.list`).
pub const APP_STATES: &[&str] = &[
    "new",
    "unknown_publisher",
    "ready",
    "update",
    "stopped",
    "withdrawn",
    "problem",
];

/// Why `files.keep` or `files.fetch` left a file out (`skip.<why>`).
pub const SKIP_REASONS: &[&str] = &[
    "link",
    "not_a_file",
    "bad_name",
    "too_large",
    "changed_while_reading",
    "unreadable",
    "local_changes",
    "not_available",
];
/// What `doctor.run` looks at (`check.<code>`).
pub const DOCTOR_CHECKS: &[&str] = &[
    "private_files",
    "storage",
    "free_space",
    "clock",
    "in_circle",
    "road",
    "keeper",
    "other_devices",
    "words_tested",
];
/// What a person can do about a failed check (`fix.<code>`). The app knows which
/// screen each one opens.
pub const DOCTOR_FIXES: &[&str] = &[
    "start_or_join",
    "link_keeper",
    "check_wifi",
    "check_folder",
    "add_device",
    "test_words",
    "set_clock",
    "free_space",
    "restart",
    "restore",
];

/// Steps named by `progress` events (`step.<code>`).
pub const STEPS: &[&str] = &[
    "unlock",
    "connect",
    "search",
    "check",
    "send",
    "fetch",
    "write",
    "wait_approval",
    "wait_network",
];

const DEVICE: &[Field] = &[
    req("device_id", Type::Str),
    req("name", Type::Str),
    req("role", Type::OneOf(ROLES)),
    req("me", Type::Bool),
    req("removed", Type::Bool),
    opt("last_seen_ms", Type::Uint),
    opt("place", Type::Str),
];

const RECORD: &[Field] = &[
    req("id", Type::Str),
    req("author_id", Type::Str),
    req("author_name", Type::Str),
    req("ms", Type::Uint),
    req("kind", Type::Str),
    secret(req("text", Type::Str)),
    secret(opt("data", Type::Str)),
    opt("photo_path", Type::Str),
    opt("sent", Type::Bool),
];

const KEPT_FILE: &[Field] = &[
    req("path", Type::Str),
    req("bytes", Type::Uint),
    req("ms", Type::Uint),
    req("state", Type::OneOf(FILE_STATES)),
];

const VERSION: &[Field] = &[
    req("version", Type::Str),
    req("ms", Type::Uint),
    req("bytes", Type::Uint),
    req("device_name", Type::Str),
];

const KEEPER_STATE: &[Field] = &[
    req("linked", Type::Bool),
    req("reachable", Type::Bool),
    opt("last_ok_ms", Type::Uint),
];

const CHECK: &[Field] = &[
    req("code", Type::OneOf(DOCTOR_CHECKS)),
    req("ok", Type::Bool),
    opt("fix", Type::OneOf(DOCTOR_FIXES)),
];

const SKIPPED: &[Field] = &[
    req("path", Type::Str),
    req("why", Type::OneOf(SKIP_REASONS)),
];

const KEEPER_DEVICE: &[Field] = &[
    req("device_id", Type::Str),
    req("name", Type::Str),
    req("used_bytes", Type::Uint),
    opt("share_bytes", Type::Uint),
    opt("last_seen_ms", Type::Uint),
];

const SETTINGS: &[Field] = &[
    req("wifi_only", Type::Bool),
    req("daily_limit_bytes", Type::Uint),
    req("paused", Type::Bool),
];

const WARNING: &[Field] = &[req("code", Type::Str)];

const APP: &[Field] = &[
    req("app", Type::Str),
    req("state", Type::OneOf(APP_STATES)),
    req("publisher", Type::Str),
    req("can_go_back", Type::Bool),
    opt("version", Type::Uint),
    opt("new_version", Type::Uint),
    opt("bytes", Type::Uint),
    req("vouched", Type::Bool),
    // What runs, or what would be added, cannot reach the network (ADR-0068).
    req("sealed", Type::Bool),
];

macro_rules! commands {
    ($($name:literal => [$($p:expr),*] -> $result:expr, [$($ev:literal),*], $about:literal;)*) => {
        &[$(Command {
            name: $name,
            params: &[$($p),*],
            result: $result,
            events: &[$($ev),*],
            about: $about,
        }),*]
    };
}

/// Every command of version 1.
pub const COMMANDS: &[Command] = commands! {
    "engine.hello" => [req("protocol", Type::Uint), opt("app_version", Type::Str),
                       opt("app_build", Type::Uint), opt("app_kind", Type::OneOf(crate::update::KINDS))]
        -> &[req("protocol", Type::Uint), req("engine_version", Type::Str), req("locked", Type::Bool),
             req("has_circle", Type::Bool), req("features", Type::Strs)], [],
        "First message. Says what this engine can do.";
    "engine.unlock" => [secret(req("wrap_key", Type::Str))]
        -> &[req("has_circle", Type::Bool)], [],
        "Give the key the host keeps (Keystore, keychain, DPAPI) that opens the device secrets.";
    "engine.cancel" => [req("target", Type::Uint)] -> &[req("found", Type::Bool)], [],
        "Stop a running command. It answers with `cancelled`.";
    "engine.shutdown" => [] -> &[], [],
        "Finish what is being written, answer, and exit.";

    "circle.create" => [req("device_name", Type::Str), req("circle_name", Type::Str)]
        -> &[req("circle_id", Type::Str), req("device_id", Type::Str), secret(req("words", Type::Strs))],
        ["progress"],
        "Start a circle. The eight words are sent this once and never kept.";
    "circle.status" => []
        -> &[req("has_circle", Type::Bool), req("device_id", Type::Str), opt("circle_name", Type::Str),
             opt("device_name", Type::Str), opt("role", Type::OneOf(ROLES)), opt("health", Type::OneOf(HEALTH)),
             req("safe", Type::Bool), req("reasons", Type::Strs), req("unsent", Type::Uint),
             req("copies", Type::Uint), req("places", Type::Uint), req("words_checked", Type::Bool),
             req("data_today_bytes", Type::Uint), req("paused", Type::Bool),
             opt("last_sync_ms", Type::Uint), opt("words_tested_ms", Type::Uint),
             req("keeper", Type::Obj(KEEPER_STATE))], [],
        "What the Home screen shows. `safe` is false while records wait to leave this device.";
    "circle.delete_preview" => []
        -> &[req("other_copies", Type::Uint), req("unsent", Type::Uint), req("last_copy", Type::Bool)], [],
        "What deleting from this device would lose.";
    "circle.leave" => [req("confirm", Type::Bool)] -> &[req("still_listed", Type::Bool)], ["progress"],
        "Tell the circle this device goes, when its role allows, then delete the local copy.";
    "circle.delete_local" => [req("confirm", Type::Bool)] -> &[], [],
        "Delete this device's copy and keys without telling anyone.";

    "words.list" => [] -> &[req("words", Type::Strs)], [],
        "The 2,048 words, for suggestions while a person types.";
    "words.confirmed" => [] -> &[], [],
        "The person has shown they wrote the words down.";
    "words.test" => [secret(req("words", Type::Strs))]
        -> &[req("passed", Type::Bool), req("records", Type::Uint)], ["progress"],
        "Prove the words rebuild the circle. Writes nothing.";
    "words.new" => [] -> &[secret(req("words", Type::Strs))], ["progress"],
        "Make new words. The old card stops working.";

    "invite.start" => [req("role", Type::OneOf(ROLES))]
        -> &[req("invite_id", Type::Str), secret(req("ticket", Type::Str)), secret(req("qr_rows", Type::Strs)),
             req("expires_ms", Type::Uint)], ["pair.request", "pair.ended"],
        "Show a pairing code. `qr_rows` is its picture, one string a row, `1` dark, to be drawn with four light modules around it. Join requests arrive as `pair.request` events.";
    "invite.approve" => [req("request_id", Type::Str)] -> &[req("device_id", Type::Str)], ["progress"],
        "Let the device in, after both screens showed the same number.";
    "invite.refuse" => [req("request_id", Type::Str)] -> &[], [],
        "Turn a join request down.";
    "invite.cancel" => [req("invite_id", Type::Str)] -> &[], [],
        "Stop showing a pairing code.";
    "invite.check_code" => [secret(req("join_code", Type::Str))]
        -> &[req("check_number", Type::Str), req("device_name", Type::Str)], [],
        "Long code road: read a request from a paste or a file.";
    "invite.with_code" => [secret(req("join_code", Type::Str)), req("role", Type::OneOf(ROLES)),
                           req("check_number", Type::Str)]
        -> &[secret(req("invite_code", Type::Str)), req("device_id", Type::Str)], [],
        "Long code road: let the device in and get the invite to send back.";

    "join.start" => [secret(req("ticket", Type::Str)), req("device_name", Type::Str)]
        -> &[req("circle_name", Type::Str)], ["pair.check_number", "progress"],
        "Join with a scanned or pasted pairing code. Answers when joined.";
    "join.confirm" => [req("target", Type::Uint), req("same", Type::Bool)] -> &[], [],
        "Say whether both screens show the same number.";
    "join.state" => [] -> &[req("waiting", Type::Bool), opt("check_number", Type::Str)], [],
        "A join that was in progress when the app closed.";
    "join.cancel" => [] -> &[], [],
        "Give up a join that is waiting.";
    "join.request_code" => [req("device_name", Type::Str)]
        -> &[secret(req("join_code", Type::Str)), req("check_number", Type::Str)], [],
        "Long code road: what a new device sends to an admin.";
    "join.with_invite" => [secret(req("invite_code", Type::Str))]
        -> &[req("circle_name", Type::Str)], ["progress"],
        "Long code road: join with the invite that came back.";

    "restore.start" => [secret(req("words", Type::Strs)), req("source", Type::OneOf(SOURCES)),
                        secret(opt("link", Type::Str)), opt("path", Type::Str), opt("device_name", Type::Str),
                        opt("take_over", Type::Bool)]
        -> &[req("records", Type::Uint), opt("newest_ms", Type::Uint)], ["progress"],
        "Get the records back on a blank device from the eight words. A carried file is rewritten to hold this device: keep that one.";

    "records.list" => [opt("before", Type::Str), opt("limit", Type::Uint), secret(opt("query", Type::Str)),
                       opt("author_id", Type::Str)]
        -> &[req("records", Type::List(RECORD)), opt("next", Type::Str), req("total", Type::Uint)], [],
        "Records, newest first, up to 100 a page. Kept files are not records. `photo_path` is a small picture, when there is one. `sent` is false while a record of this device has reached no shared place.";
    "records.photo" => [req("id", Type::Str)] -> &[req("path", Type::Str)], ["progress"],
        "Get the full photo of a record, from a keeper if it is not here.";
    "records.add" => [secret(req("text", Type::Str)), opt("kind", Type::Str), opt("photo_path", Type::Str),
                      opt("thumb_path", Type::Str), secret(opt("data", Type::Str))]
        -> &[req("id", Type::Str)], ["progress"],
        "Write a record. For a photo the app gives a small JPEG, PNG or WebP (at most 8 MiB) and a tiny copy of it (at most 48 KiB), which travels in the record. `data` is a string kept as given, never read by the engine, with or without a photo, and a list gives it back as `data`. It is not empty, holds no U+001E, and `text` then holds none either. Words and data together are at most 32 KiB.";

    "files.list" => [] -> &[req("folders", Type::Strs), req("files", Type::List(KEPT_FILE))], [],
        "Kept folders and files. `changed_twice` files were changed on two devices.";
    "files.keep" => [req("folder", Type::Str), opt("prune", Type::Bool)]
        -> &[req("files", Type::Uint), req("bytes", Type::Uint), req("skipped", Type::List(SKIPPED))],
        ["progress"],
        "Keep a folder in the circle.";
    "files.fetch_plan" => [req("folder", Type::Str)]
        -> &[req("files", Type::Uint), req("bytes", Type::Uint), opt("free_bytes", Type::Uint)], [],
        "What fetching would cost, before any data is used.";
    "files.fetch" => [req("folder", Type::Str), req("agreed_bytes", Type::Uint)]
        -> &[req("files", Type::Uint), req("skipped", Type::List(SKIPPED))], ["progress"],
        "Write kept files into a folder. Fails with `confirm.needed` above the agreed size.";
    "files.versions" => [req("path", Type::Str)] -> &[req("versions", Type::List(VERSION))], [],
        "Older versions of one kept file.";
    "files.bring_back" => [req("path", Type::Str), req("version", Type::Str), req("to", Type::Str)]
        -> &[], ["progress"],
        "Write an old version to a new file.";
    "files.tidy_plan" => [opt("days", Type::Uint)]
        -> &[req("bytes", Type::Uint), req("unsent", Type::Uint), req("too_new", Type::Uint)], [],
        "What tidying would free, and how many pieces stay because nothing else holds them or they are new.";
    "files.tidy" => [opt("days", Type::Uint)]
        -> &[req("freed_bytes", Type::Uint), req("unsent", Type::Uint)], ["progress"],
        "Free sealed copies that a keeper already holds.";
    "files.sweep_plan" => [opt("keep", Type::Uint), opt("days", Type::Uint)]
        -> &[req("plan_id", Type::Str), req("versions", Type::Uint), req("bytes", Type::Uint)], [],
        "What removing old versions would free (ADR-0049).";
    "files.sweep" => [req("plan_id", Type::Str), req("confirm", Type::Bool)]
        -> &[req("freed_bytes", Type::Uint)], ["progress"],
        "Remove the old versions of one plan.";

    "devices.list" => [] -> &[req("devices", Type::List(DEVICE))], [],
        "Everyone in the circle. A device cannot be renamed after it joins (G-487).";
    "devices.remove" => [req("device_id", Type::Str), req("confirm", Type::Bool)]
        -> &[req("key_change", Type::OneOf(&["done", "pending"]))], ["progress"],
        "Take a device out. It keeps what it already read.";
    "devices.set_role" => [req("device_id", Type::Str), req("role", Type::OneOf(ROLES))] -> &[], [],
        "Change what a device may do.";
    "devices.set_place" => [req("device_id", Type::Str), req("place", Type::Str)] -> &[], [],
        "Note where a device lives. Kept on this device only.";

    "keeper.start" => [opt("limit_bytes", Type::Uint), opt("lan", Type::Bool)]
        -> &[secret(req("link", Type::Str)), secret(req("qr_rows", Type::Strs)), req("address", Type::Str)],
        ["progress"],
        "Turn this device into the keeper.";
    "keeper.stop" => [] -> &[], [],
        "Stop keeping.";
    "keeper.status" => []
        -> &[req("on", Type::Bool), opt("address", Type::Str), req("devices_seen", Type::Uint),
             req("used_bytes", Type::Uint), req("limit_bytes", Type::Uint),
             req("devices", Type::List(KEEPER_DEVICE)), req("warnings", Type::List(WARNING))], [],
        "What the keeper screen shows.";
    "link.set" => [secret(req("link", Type::Str))] -> &[req("reachable", Type::Bool)], ["progress"],
        "Use the keeper that printed this link line.";
    "link.check" => [] -> &[req("reachable", Type::Bool)], [],
        "Ask the keeper if it answers.";

    "sync.now" => [] -> &[req("sent", Type::Uint), req("received", Type::Uint)], ["progress"],
        "Exchange records now.";
    "sync.pause" => [] -> &[], [],
        "Stop background syncing until `sync.resume`.";
    "sync.resume" => [] -> &[], [],
        "Start background syncing again.";

    "host.state" => [req("network", Type::OneOf(NETWORKS)), req("metered", Type::Bool),
                     req("on_battery", Type::Bool), req("foreground", Type::Bool),
                     opt("battery_percent", Type::Uint)]
        -> &[], [],
        "The app tells the engine what only the system knows. Send on every change.";
    "settings.get" => [] -> SETTINGS, [],
        "Engine settings. Language and theme belong to the app.";
    "settings.set" => [opt("wifi_only", Type::Bool), opt("daily_limit_bytes", Type::Uint)]
        -> SETTINGS, [],
        "Change some settings. A limit of 0 is no limit.";

    "transfer.export" => [req("to", Type::Str), opt("pictures", Type::Bool)]
        -> &[req("bytes", Type::Uint), req("records", Type::Uint)], ["progress"],
        "Write a `.circle` file to carry. It holds the pictures on records that are here, unless `pictures` is false.";
    "transfer.import" => [req("from", Type::Str)] -> &[req("new_records", Type::Uint)], ["progress"],
        "Read a `.circle` file.";
    "transfer.readable" => [req("to", Type::Str)]
        -> &[req("records", Type::Uint), req("files", Type::Uint)], ["progress"],
        "Write everything in a form a person can read, unsealed.";

    "update.status" => []
        -> &[req("state", Type::OneOf(UPDATE_STATES)), req("build", Type::Uint), opt("version", Type::Uint),
             opt("bytes", Type::Uint), opt("failed_version", Type::Uint)], [],
        "Whether a newer build of the app waits: `off` (this build cannot update itself), `none`, `found` (in the circle, not here yet) or `ready` (checked and kept, to install).";
    "update.download" => [req("agreed_bytes", Type::Uint)] -> &[req("version", Type::Uint)], ["progress"],
        "Fetch the newer build the circle carries. Fails with `confirm.needed` above the agreed size.";
    "update.open" => [req("path", Type::Str), opt("pass_on", Type::Bool)]
        -> &[req("for_this_device", Type::Bool), req("version", Type::Uint), req("passed_on", Type::Bool)], ["progress"],
        "Check a `.kibapp` update file. With `pass_on`, also put it into the circle for other devices.";
    "update.prepare" => [] -> &[req("folder", Type::Str), req("file", Type::Str), req("version", Type::Uint)], [],
        "Write the checked files where the app installs them from.";
    "update.failed" => [req("version", Type::Uint), opt("chosen", Type::Bool)] -> &[], [],
        "That version was installed and did not work, or, with `chosen`, the person went back from it. It is not offered again.";

    "doctor.run" => [opt("keeper", Type::Bool)] -> &[req("checks", Type::List(CHECK))], ["progress"],
        "Check this device and say what to fix.";
    "report.build" => [] -> &[secret(req("text", Type::Str))], [],
        "A report to share, with names and addresses removed. Shown before it is sent.";

    "apps.list" => [] -> &[req("apps", Type::List(APP)), req("admin", Type::Bool)], [],
        "Circle apps: those the circle carries and those on this device (ADR-0058).";
    "apps.install" => [req("app", Type::Str), opt("pin", Type::Str)]
        -> &[req("version", Type::Uint)], ["progress"],
        "Add an app. `pin` is the publisher's fingerprint a person compared; not needed when an admin vouched for it.";
    "apps.update" => [req("app", Type::Str)]
        -> &[req("version", Type::Uint), req("changed", Type::Bool)], ["progress"],
        "Take the newest version. Nothing updates without this.";
    "apps.rollback" => [req("app", Type::Str)] -> &[req("version", Type::Uint)], [],
        "Go back to the version before. Works with no signal.";
    "apps.remove" => [req("app", Type::Str), req("confirm", Type::Bool)] -> &[], [],
        "Take an app off this device. Its records stay in the circle.";
    "apps.add_file" => [req("path", Type::Str)]
        -> &[req("app", Type::Str), req("version", Type::Uint), req("publisher", Type::Str),
             req("sealed", Type::Bool)],
        ["progress"],
        "Put a carried app file (`.kibapp`) into the circle. Installing is still each person's choice.";
    "apps.vouch" => [req("app", Type::Str)] -> &[], [],
        "Admin: everyone may take this app from the publisher this device pinned.";
    "apps.stop" => [req("app", Type::Str), req("version", Type::Uint)] -> &[], [],
        "Admin: nobody runs this version. Devices that do go back.";
    "apps.withdraw" => [req("app", Type::Str), req("confirm", Type::Bool)] -> &[], [],
        "Admin: take an app away from the circle.";
    "apps.open" => [req("app", Type::Str)]
        -> &[secret(req("url", Type::Str)), req("version", Type::Uint)], [],
        "Serve the app to this device only. Show the address at once; it works for two minutes.";
    "apps.close" => [req("app", Type::Str)] -> &[], [],
        "Stop serving an app.";
};

macro_rules! events {
    ($($name:literal => [$($p:expr),*], $about:literal;)*) => {
        &[$(Event { name: $name, params: &[$($p),*], about: $about }),*]
    };
}

/// Every event of version 1. `for` is the id of the request it belongs to.
pub const EVENTS: &[Event] = events! {
    "engine.ready" => [req("protocol", Type::Uint), req("engine_version", Type::Str), req("locked", Type::Bool)],
        "Written once, before anything else.";
    "progress" => [req("for", Type::Uint), req("step", Type::Str), opt("done", Type::Uint),
                   opt("total", Type::Uint), opt("bytes", Type::Uint)],
        "A running command moved on.";
    "sync.done" => [req("sent", Type::Uint), req("received", Type::Uint), req("ms", Type::Uint)],
        "A background sync finished.";
    "data.used" => [req("today_bytes", Type::Uint), req("total_bytes", Type::Uint)],
        "Data used with a keeper.";
    "peer.seen" => [req("device_id", Type::Str), req("ms", Type::Uint)],
        "A device was heard from.";
    "pair.request" => [req("for", Type::Uint), req("invite_id", Type::Str), req("request_id", Type::Str),
                       req("device_name", Type::Str), req("check_number", Type::Str)],
        "Someone scanned this device's pairing code.";
    "pair.ended" => [req("for", Type::Uint), req("invite_id", Type::Str), req("why", Type::OneOf(PAIR_ENDS))],
        "A pairing code is finished without anyone joining.";
    "pair.check_number" => [req("for", Type::Uint), req("check_number", Type::Str)],
        "Show this number; the other screen shows it too.";
    "attention.raised" => [req("code", Type::Str), opt("device_id", Type::Str), opt("device_name", Type::Str),
                           opt("days", Type::Uint), opt("count", Type::Uint)],
        "Something a person should know.";
    "attention.cleared" => [req("code", Type::Str)],
        "It is over.";
    "status.changed" => [],
        "Ask `circle.status` again.";
    "records.changed" => [],
        "Ask `records.list` again.";
    "files.changed" => [],
        "Ask `files.list` again.";
};

macro_rules! errors {
    ($($code:literal => [$($p:literal),*], $about:literal;)*) => {
        &[$(ErrorCode { code: $code, params: &[$($p),*], about: $about }),*]
    };
}

/// Every error code of version 1.
pub const ERRORS: &[ErrorCode] = errors! {
    "request.bad" => [], "Not a message of this protocol.";
    "request.bad_params" => ["param"], "A value is missing or of the wrong type.";
    "request.unknown_command" => [], "This engine has no such command.";
    "request.too_long" => [], "A line over 1 MiB.";
    "request.duplicate_id" => [], "A request with this id is still running.";
    "protocol.unsupported" => ["engine_protocol"], "The app and the engine do not speak the same version.";
    "engine.locked" => [], "Send `engine.unlock` first.";
    "engine.bad_key" => [], "The wrap key does not open this device's secrets.";
    "engine.busy" => [], "Another long command is running.";
    "home.in_use" => [], "Another engine or command holds this folder.";
    "home.damaged" => [], "This device's files are damaged.";
    "circle.none" => [], "This device is in no circle.";
    "circle.exists" => [], "This device is in a circle already.";
    "name.bad" => [], "An empty name, or one that would not tell devices apart.";
    "words.wrong" => [], "The words do not open any circle there.";
    "words.unknown" => ["position"], "A word is not in the list.";
    "words.replaced" => [], "These words were replaced by newer ones.";
    "role.not_allowed" => [], "This device's role may not do that.";
    "device.unknown" => [], "No such device in this circle.";
    "device.self" => [], "Not on this device itself.";
    "code.damaged" => [], "A code or link that does not read.";
    "code.wrong_kind" => [], "A code meant for another step.";
    "code.expired" => [], "The pairing code is too old.";
    "code.not_delivered" => [], "The new device was added but did not get the answer. A new code gives it the answer.";
    "code.wrong_number" => [], "The check numbers differ.";
    "code.other_device" => [], "An invite made for another device.";
    "code.other_version" => [], "Made by a version this one does not read.";
    "code.refused" => [], "The other side said no.";
    "keeper.unreachable" => [], "The keeper did not answer.";
    "keeper.refused" => [], "The keeper does not let this device in.";
    "keeper.full" => [], "The keeper has no room.";
    "keeper.blocked" => [], "The keeper could not open its port.";
    "restore.turn_taken" => [], "Another device is restoring with these words.";
    "restore.stopped" => [], "A restore stopped half way; run it again.";
    "restore.nothing_found" => [], "No records at that place.";
    "network.none" => [], "No network.";
    "data.limit" => ["limit_bytes"], "Over today's data limit.";
    "disk.full" => ["needed_bytes"], "Not enough free space.";
    "file.not_found" => [], "No such file or folder.";
    "file.not_allowed" => [], "The system would not let the engine read or write there.";
    "file.too_large" => [], "Larger than the engine takes.";
    "file.exists" => [], "Something of that name is there; nothing is written over.";
    "file.other_circle" => [], "The file holds another circle's records.";
    "clock.wrong" => [], "This device's clock cannot be right.";
    "app.unknown" => [], "No such app.";
    "app.needs_publisher" => [], "Compare the publisher's fingerprint first.";
    "app.bad_publisher" => [], "That is not a publisher's fingerprint.";
    "app.other_publisher" => [], "Made by another publisher than the one trusted here.";
    "app.damaged" => [], "A signature or a file does not check out.";
    "app.older" => [], "Older than what this device already had.";
    "app.unsealed" => [], "A web page offered where a sealed app runs.";
    "app.waiting" => ["files"], "Some files have not arrived yet.";
    "app.stopped" => [], "An admin stopped this version.";
    "app.withdrawn" => [], "An admin took this app away.";
    "app.none_before" => [], "No version before this one is here.";
    "app.too_many" => [], "The app is writing too fast.";
    "app.closed" => [], "Open the app from Kibiina again.";
    "confirm.needed" => ["bytes"], "Ask the person, then send the command again with their answer.";
    "update.off" => [], "This build cannot update itself.";
    "update.none" => [], "There is no newer version to install.";
    "update.untrusted" => [], "Not from our publisher. Nothing was installed.";
    "update.damaged" => [], "The update is damaged or forged.";
    "update.old" => [], "Not newer than what this device has.";
    "update.not_here" => [], "The files of the update have not arrived yet.";
    "cancelled" => [], "Stopped by `engine.cancel`.";
    "not_built" => [], "Named in the contract, not built in this engine yet.";
    "internal" => [], "A fault in the engine. The log has the detail.";
};

pub fn command(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

pub fn event(name: &str) -> Option<&'static Event> {
    EVENTS.iter().find(|e| e.name == name)
}

pub fn error_code(code: &str) -> Option<&'static ErrorCode> {
    ERRORS.iter().find(|e| e.code == code)
}

/// Check `value` against `fields`. With `strict`, a key the contract does not
/// name is an error: the fake engine and the fixtures are strict, so a typo
/// shows at once. A real engine reads past keys it does not know.
///
/// The error is the dotted name of the field that is wrong.
pub fn check(fields: &[Field], value: &Json, strict: bool) -> Result<(), String> {
    let Json::Obj(pairs) = value else {
        return Err(String::new());
    };
    if strict {
        if let Some((k, _)) = pairs
            .iter()
            .find(|(k, _)| !fields.iter().any(|f| f.name == k))
        {
            return Err(k.clone());
        }
    }
    for f in fields {
        match value.get(f.name) {
            None | Some(Json::Null) if !f.required => {}
            None => return Err(f.name.to_string()),
            Some(v) => check_type(f.ty, v, strict).map_err(|inner| {
                if inner.is_empty() {
                    f.name.to_string()
                } else {
                    format!("{}.{inner}", f.name)
                }
            })?,
        }
    }
    Ok(())
}

fn check_type(ty: Type, v: &Json, strict: bool) -> Result<(), String> {
    let ok = match (ty, v) {
        (Type::Str, Json::Str(_)) | (Type::Bool, Json::Bool(_)) => true,
        (Type::Uint, Json::Int(n)) => *n >= 0,
        (Type::Strs, Json::Arr(items)) => items.iter().all(|i| matches!(i, Json::Str(_))),
        (Type::OneOf(words), Json::Str(s)) => words.contains(&s.as_str()),
        (Type::Obj(fields), Json::Obj(_)) => return check(fields, v, strict),
        (Type::List(fields), Json::Arr(items)) => {
            for item in items {
                check(fields, item, strict)?;
            }
            true
        }
        _ => false,
    };
    if ok { Ok(()) } else { Err(String::new()) }
}

/// A request an app sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: i64,
    pub cmd: String,
    pub params: Json,
}

/// A failure to send back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: &'static str,
    pub params: Json,
}

impl Failure {
    pub fn new(code: &'static str) -> Self {
        Self {
            code,
            params: Json::Obj(Vec::new()),
        }
    }

    pub fn with(code: &'static str, key: &str, value: Json) -> Self {
        Self {
            code,
            params: Json::Obj(vec![(key.to_string(), value)]),
        }
    }
}

/// Read one request line. On failure also gives the id to answer, when the
/// line had a usable one.
pub fn parse_request(line: &str) -> Result<Request, (Option<i64>, Failure)> {
    if line.len() > MAX_LINE {
        return Err((None, Failure::new("request.too_long")));
    }
    let bad = |id| (id, Failure::new("request.bad"));
    let v = Json::parse(line).map_err(|_| bad(None))?;
    let id = v
        .get("id")
        .and_then(Json::as_int)
        .filter(|id| (1..=MAX_ID).contains(id));
    let version = v.get("v").and_then(Json::as_int).ok_or_else(|| bad(id))?;
    if version != PROTOCOL {
        return Err((
            id,
            Failure::with(
                "protocol.unsupported",
                "engine_protocol",
                Json::Int(PROTOCOL),
            ),
        ));
    }
    let id = id.ok_or_else(|| bad(None))?;
    let cmd = v
        .get("cmd")
        .and_then(Json::as_str)
        .ok_or_else(|| bad(Some(id)))?
        .to_string();
    let params = match v.get("params") {
        None => Json::Obj(Vec::new()),
        Some(p @ Json::Obj(_)) => p.clone(),
        Some(_) => return Err(bad(Some(id))),
    };
    Ok(Request { id, cmd, params })
}

/// A good reply line, without the line end.
pub fn reply(re: i64, result: Json) -> Json {
    Json::obj([
        ("v", Json::Int(PROTOCOL)),
        ("re", Json::Int(re)),
        ("ok", Json::Bool(true)),
        ("result", result),
    ])
}

/// A failed reply line. `re` is null when the request had no id to answer.
pub fn failed(re: Option<i64>, failure: &Failure) -> Json {
    Json::obj([
        ("v", Json::Int(PROTOCOL)),
        ("re", re.map_or(Json::Null, Json::Int)),
        ("ok", Json::Bool(false)),
        (
            "error",
            Json::obj([
                ("code", Json::str(failure.code)),
                ("params", failure.params.clone()),
            ]),
        ),
    ])
}

/// Whether a field of this name is secret anywhere in the contract.
fn is_secret_name(name: &str) -> bool {
    fn walk(fields: &[Field], name: &str) -> bool {
        fields.iter().any(|f| {
            (f.secret && f.name == name)
                || match f.ty {
                    Type::Obj(inner) | Type::List(inner) => walk(inner, name),
                    _ => false,
                }
        })
    }
    COMMANDS
        .iter()
        .any(|c| walk(c.params, name) || walk(c.result, name))
}

/// A line that is safe to write to a log: every secret value is replaced. A
/// line that does not read is dropped whole, because it might hold anything.
pub fn redact(line: &str) -> String {
    fn walk(v: &mut Json) {
        match v {
            Json::Obj(pairs) => {
                for (k, inner) in pairs {
                    if is_secret_name(k) {
                        *inner = Json::str("***");
                    } else {
                        walk(inner);
                    }
                }
            }
            Json::Arr(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    match Json::parse(line) {
        Ok(mut v) => {
            walk(&mut v);
            v.to_string()
        }
        Err(_) => "(a line that does not read)".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_shaped() {
        let shaped = |n: &str| {
            !n.is_empty()
                && n.split('.').all(|p| {
                    !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                })
        };
        let mut seen = std::collections::BTreeSet::new();
        for c in COMMANDS {
            assert!(shaped(c.name) && c.name.contains('.'), "{}", c.name);
            assert!(seen.insert(c.name), "{} twice", c.name);
            for e in c.events {
                assert!(event(e).is_some(), "{}: no event {e}", c.name);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for e in EVENTS {
            assert!(shaped(e.name), "{}", e.name);
            assert!(seen.insert(e.name), "{} twice", e.name);
        }
        let mut seen = std::collections::BTreeSet::new();
        for e in ERRORS {
            assert!(shaped(e.code), "{}", e.code);
            assert!(seen.insert(e.code), "{} twice", e.code);
        }
        for w in ATTENTION
            .iter()
            .chain(STEPS)
            .chain(SKIP_REASONS)
            .chain(DOCTOR_CHECKS)
            .chain(DOCTOR_FIXES)
        {
            assert!(shaped(w) && !w.contains('.'), "{w}");
        }
    }

    #[test]
    fn a_request_is_read_or_refused_with_a_code() {
        let r = parse_request(r#"{"v":1,"id":3,"cmd":"circle.status"}"#).unwrap();
        assert_eq!((r.id, r.cmd.as_str()), (3, "circle.status"));
        let code = |line: &str| {
            let (id, f) = parse_request(line).unwrap_err();
            (id, f.code)
        };
        assert_eq!(code("nonsense"), (None, "request.bad"));
        assert_eq!(code(r#"{"v":1,"id":0,"cmd":"a.b"}"#), (None, "request.bad"));
        assert_eq!(code(r#"{"v":1,"id":2}"#), (Some(2), "request.bad"));
        assert_eq!(
            code(r#"{"v":2,"id":2,"cmd":"a.b"}"#),
            (Some(2), "protocol.unsupported")
        );
        assert_eq!(
            code(r#"{"v":1,"id":2,"cmd":"a.b","params":[]}"#),
            (Some(2), "request.bad")
        );
        let long = format!(r#"{{"v":1,"id":1,"cmd":"{}"}}"#, "a".repeat(MAX_LINE));
        assert_eq!(code(&long), (None, "request.too_long"));
    }

    #[test]
    fn a_wrong_value_is_named() {
        let c = command("devices.set_role").unwrap();
        let params = |s: &str| Json::parse(s).unwrap();
        assert_eq!(
            check(
                c.params,
                &params(r#"{"device_id":"a","role":"admin"}"#),
                true
            ),
            Ok(())
        );
        assert_eq!(
            check(
                c.params,
                &params(r#"{"device_id":"a","role":"boss"}"#),
                true
            ),
            Err("role".into())
        );
        assert_eq!(
            check(c.params, &params(r#"{"role":"admin"}"#), true),
            Err("device_id".into())
        );
        let extra = params(r#"{"device_id":"a","role":"admin","colour":"red"}"#);
        assert_eq!(check(c.params, &extra, true), Err("colour".into()));
        assert_eq!(check(c.params, &extra, false), Ok(()));
    }

    #[test]
    fn secrets_never_reach_a_log() {
        let line = r#"{"v":1,"id":1,"cmd":"restore.start","params":{"words":["abandon","ability"],"source":"keeper","link":"kibiina-hub-secret"}}"#;
        let safe = redact(line);
        assert!(
            !safe.contains("abandon") && !safe.contains("hub-secret"),
            "{safe}"
        );
        assert!(
            safe.contains("restore.start") && safe.contains("keeper"),
            "{safe}"
        );
        let reply =
            r#"{"v":1,"re":1,"ok":true,"result":{"records":[{"id":"a","text":"two cows"}]}}"#;
        assert!(!redact(reply).contains("cows"));
        assert!(!redact("words: abandon").contains("abandon"));
    }
}
