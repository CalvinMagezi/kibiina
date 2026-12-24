//! Letting devices in, and what each may do.

use kibiina_core::role::Role;
use kibiina_node::peek;

use super::{Cx, confirmed, device_id, name, nothing, sync, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::road;
use crate::serve::Worker;

/// A code from a paste or a file, cleaned of what phones and chats add, and of
/// the kind that was asked for.
fn code(raw: &str, want: &str) -> Result<String, Failure> {
    let code = kibiina_node::code::clean_pasted(raw);
    if code.starts_with(want) {
        Ok(code)
    } else if code.starts_with("kib1-") {
        Err(Failure::new("code.wrong_kind"))
    } else {
        Err(Failure::new("code.damaged"))
    }
}

const REQUEST: &str = "kib1-req-";
const INVITE: &str = "kib1-inv-";

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

pub(crate) fn check_code(p: &Json) -> Result<Json, Failure> {
    let asked =
        peek::request_summary(&code(text(p, "join_code"), REQUEST)?).map_err(|e| fail::of(&e))?;
    Ok(Json::obj([
        ("check_number", Json::Str(asked.check_number)),
        ("device_name", Json::Str(asked.label)),
    ]))
}

pub(crate) fn with_code(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let request = code(text(p, "join_code"), REQUEST)?;
    let role = Role::parse(text(p, "role")).ok_or_else(|| Failure::new("request.bad_params"))?;
    let asked = peek::request_summary(&request).map_err(|e| fail::of(&e))?;
    // The person compared numbers: a code that was swapped on the way fails.
    if digits(&asked.check_number) != digits(text(p, "check_number")) {
        return Err(Failure::new("code.wrong_number"));
    }
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let invite = w
        .profile()?
        .invite(&request, role, &[])
        .map_err(|e| fail::of(&e))?;
    super::keeper::follow(w);
    sync::changed(w, false, false);
    Ok(Json::obj([
        ("invite_code", Json::Str(invite)),
        ("device_id", Json::str(asked.device.to_hex())),
    ]))
}

pub(crate) fn request_code(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let device = name(text(p, "device_name"))?;
    if w.has_circle()? {
        return Err(Failure::new("circle.exists"));
    }
    let prof = w.profile()?;
    prof.rename_before_joining(&device)
        .map_err(|e| fail::of(&e))?;
    Ok(Json::obj([
        ("join_code", Json::Str(prof.join_request_code())),
        ("check_number", Json::Str(prof.join_check_number())),
    ]))
}

pub(crate) fn with_invite(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let invite = code(text(p, "invite_code"), INVITE)?;
    if w.has_circle()? {
        return Err(Failure::new("circle.exists"));
    }
    let inv = w.profile()?.join(&invite, None).map_err(|e| fail::of(&e))?;
    cx.progress("fetch");
    // The records arrive with the first sync, which needs a place to read.
    let _ = sync::round(w, cx.stop, &|s| cx.progress(s));
    sync::changed(w, true, true);
    Ok(Json::obj([("circle_name", Json::Str(inv.tag))]))
}

pub(crate) fn list(w: &mut Worker) -> Result<Json, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let people = w.profile()?.people().map_err(|e| fail::of(&e))?;
    let devices = people
        .into_iter()
        .map(|d| {
            let mut o = vec![
                ("device_id".to_string(), Json::str(d.device.to_hex())),
                ("name".to_string(), Json::Str(d.name)),
                ("role".to_string(), Json::str(d.role.as_str())),
                ("me".to_string(), Json::Bool(d.me)),
                ("removed".to_string(), Json::Bool(d.removed)),
            ];
            if let Some(ms) = d.last_seen_ms {
                o.push(("last_seen_ms".to_string(), uint(ms)));
            }
            if let Some(place) = d.place {
                o.push(("place".to_string(), Json::Str(place)));
            }
            Json::Obj(o)
        })
        .collect();
    Ok(Json::obj([("devices", Json::Arr(devices))]))
}

/// The member named, other than this device.
fn other(w: &mut Worker, id: &str) -> Result<kibiina_core::ids::DeviceId, Failure> {
    let device = device_id(id)?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let prof = w.profile()?;
    if device == prof.device_id() {
        return Err(Failure::new("device.self"));
    }
    let known = prof
        .people()
        .map_err(|e| fail::of(&e))?
        .iter()
        .any(|d| d.device == device && !d.removed);
    if known {
        Ok(device)
    } else {
        Err(Failure::new("device.unknown"))
    }
}

pub(crate) fn remove(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    confirmed(p)?;
    let device = other(w, text(p, "device_id"))?;
    w.profile()?
        .remove(&device.to_hex())
        .map_err(|e| fail::of(&e))?;
    super::keeper::follow(w);
    cx.progress("send");
    let sent = sync::round(w, cx.stop, &|s| cx.progress(s)).is_ok();
    sync::changed(w, false, false);
    // The new key counts at once here. Others have it when it is sent.
    let home = w.home();
    let has_road = !road::roads(w.profile()?, &home).is_empty();
    Ok(Json::obj([(
        "key_change",
        Json::str(if sent && has_road { "done" } else { "pending" }),
    )]))
}

pub(crate) fn set_role(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let role = Role::parse(text(p, "role")).ok_or_else(|| Failure::new("request.bad_params"))?;
    let device = other(w, text(p, "device_id"))?;
    w.profile()?
        .set_role(&device, role)
        .map_err(|e| fail::of(&e))?;
    super::keeper::follow(w);
    sync::changed(w, false, false);
    Ok(nothing())
}

pub(crate) fn set_place(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let device = device_id(text(p, "device_id"))?;
    let place = text(p, "place").trim();
    if place.is_empty() || place.chars().count() > 64 {
        return Err(Failure::new("name.bad"));
    }
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    w.profile()?
        .set_place(&device.to_hex(), place)
        .map_err(|e| fail::of(&e))?;
    // The others judge by it too.
    sync::changed(w, false, false);
    w.shared.event("status.changed", nothing());
    Ok(nothing())
}
