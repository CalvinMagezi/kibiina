//! What `--json` and `--with-link` print, for a program that drives the command
//! (HQ letting a device in, or a script). One line of JSON, so that the words a
//! person reads can change without breaking it.

use std::path::Path;

use kibiina_engine::json::Json;
use kibiina_node::Profile;

use crate::friendly;

/// What `invite --with-link` prints before the hub's line, sealed to the new
/// device (`kib1-link-`), which `join --hub` takes.
pub const LINK_PREFIX: &str = "kibiina-link: ";

fn line(fields: Vec<(&str, Json)>) {
    let mut all = vec![("v".to_string(), Json::Int(1))];
    all.extend(fields.into_iter().map(|(k, v)| (k.to_string(), v)));
    println!("{}", Json::Obj(all));
}

/// `status --json`: is this device in a circle, as what, and who else is. It
/// reads only: a computer that never ran Kibiina gets no device key from it.
pub fn state(home: &Path, label: &str) -> Result<(), String> {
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
    }
    line(fields);
    Ok(())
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
