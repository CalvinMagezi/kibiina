//! What `--json` and `--with-link` print, for a program that drives the command
//! (HQ letting a device in, or a script). One line of JSON, so that the words a
//! person reads can change without breaking it.

use std::path::Path;

use kibiina_engine::json::Json;
use kibiina_node::Profile;

use crate::{friendly, hub};

/// What `invite --with-link` prints before the hub's line, sealed to the new
/// device (`kib1-link-`), which `join --hub` takes.
pub const LINK_PREFIX: &str = "kibiina-link: ";

fn line(fields: Vec<(&str, Json)>) {
    let mut all = vec![("v".to_string(), Json::Int(1))];
    all.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
    println!("{}", Json::Obj(all));
}

/// `status --json`: is this device in a circle, as what, who else is, and what
/// can be shown about its copies (ADR-0075). It makes nothing: a computer that
/// never ran Kibiina gets no device key from it. With `probe` it also asks
/// each place whether it answers, which costs a little data with a hub.
pub fn state(home: &Path, label: &str, probe: bool) -> Result<(), String> {
    if !home.join("device.key").exists() {
        line(vec![("circle", Json::Bool(false))]);
        return Ok(());
    }
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let p = Profile::open(home, label).map_err(e)?;
    let mut fields = vec![
        ("circle", Json::Bool(p.circle().is_some())),
        ("device", Json::str(p.device_id().to_hex())),
        ("name", Json::str(p.label())),
    ];
    if let Some(c) = p.circle() {
        let people = p.people().map_err(e)?;
        fields.push(("circle_id", Json::str(kibiina_core::hex::encode(&c.id().0))));
        fields.push((
            "circle_name",
            Json::str(c.state().tag.clone().unwrap_or_default()),
        ));
        if let Some(me) = people.iter().find(|d| d.me && !d.removed) {
            fields.push(("role", Json::str(me.role.as_str())));
        }
        let road = if p.hub().is_some() {
            "hub"
        } else if p.folder().is_some() {
            "folder"
        } else {
            "none"
        };
        fields.push(("road", Json::str(road)));
        let devices = people
            .into_iter()
            .map(|d| {
                Json::obj([
                    ("device", Json::str(d.device.to_hex())),
                    ("name", Json::Str(d.name)),
                    ("role", Json::str(d.role.as_str())),
                    ("me", Json::Bool(d.me)),
                    ("removed", Json::Bool(d.removed)),
                ])
            })
            .collect();
        fields.push(("devices", Json::Arr(devices)));
        fields.push(("copies", Json::Arr(copies(&p, home, probe)?)));
        if let Some(at) = p.restore_tested_ms().map_err(e)? {
            fields.push(("restore_tested_ms", number(at)));
        }
    }
    line(fields);
    Ok(())
}

fn number(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// One entry for each place this device sends to. A fact this device does not
/// have is left out, so a reader can tell "no" from "not known".
fn copies(p: &Profile, home: &Path, probe: bool) -> Result<Vec<Json>, String> {
    if p.hub().is_none() && p.folder().is_none() {
        return Ok(Vec::new());
    }
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let mut out = Vec::new();
    for road in hub::roads(p, home)? {
        let place = road.store.place();
        let is_hub = place.starts_with("hub:");
        let notes = p.place_notes(&place).map_err(e)?;
        let mut fields = vec![
            ("route", Json::str(if is_hub { "hub" } else { "folder" })),
            ("unsent_records", number(notes.unsent_records)),
            (
                "held_back_pieces",
                number(p.keep_held_back(&place).map_err(e)?.pieces),
            ),
        ];
        if let Some(at) = notes.sent_ms {
            fields.push(("sent_ms", number(at)));
        }
        if let Some(c) = notes.checked {
            fields.push(("checked_ms", number(c.at_ms)));
            fields.push(("check_ok", Json::Bool(c.whole)));
            fields.push(("check_current", Json::Bool(c.current)));
        }
        if probe {
            let answers = match reach(p, home, &road, notes.sent_ms.is_some()) {
                Ok(()) => p
                    .keep_waiting(road.store.as_ref())
                    .map_err(|x| friendly::plain(&x)),
                Err(why) => Err(why),
            };
            match answers {
                Ok(waiting) => {
                    fields.push(("reach", Json::str("ok")));
                    fields.push(("waiting_pieces", number(waiting.pieces)));
                }
                Err(why) => {
                    fields.push(("reach", Json::str("unreachable")));
                    fields.push(("why", Json::Str(why)));
                }
            }
        }
        let fields = fields.into_iter().map(|(k, v)| (k.to_string(), v));
        out.push(Json::Obj(fields.collect()));
    }
    Ok(out)
}

/// Is the place there right now? One short try for a hub.
pub(crate) fn reach(
    p: &Profile,
    home: &Path,
    road: &hub::Road,
    sent_before: bool,
) -> Result<(), String> {
    if let Some(addr) = p.hub()
        && road.store.place().starts_with("hub:")
    {
        return hub::ask(addr, home, &p.channel_secret());
    }
    let there = road.store.there().map_err(|x| x.to_string())?;
    // A folder nothing was ever sent to may be empty, but it has to exist.
    if there || (!sent_before && p.folder().is_some_and(Path::is_dir)) {
        Ok(())
    } else {
        Err("the folder is not there, or it is empty".into())
    }
}

/// `init --json`: start the circle and hand the eight words to the program that
/// asked, on standard output and nowhere else. That program must show them to
/// the person and keep no copy: they open everything the circle holds.
pub fn init(p: &mut Profile, circle: &str) -> Result<(), String> {
    let e = |e: kibiina_core::Error| friendly::plain(&e);
    let made = p.init(circle).map_err(e)?;
    // So that the others read this name and not "creator" (G-842).
    p.announce_name().map_err(e)?;
    let id = p.circle().map(|c| c.id().0).unwrap_or_default();
    line(vec![
        ("circle_id", Json::str(kibiina_core::hex::encode(&id))),
        ("circle_name", Json::str(circle)),
        ("device", Json::str(made.device.to_hex())),
        (
            "words",
            Json::Arr(made.words.into_iter().map(Json::Str).collect()),
        ),
    ]);
    Ok(())
}
