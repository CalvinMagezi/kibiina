//! Writing records and reading them back.

use kibiina_core::Error;
use kibiina_core::ids::{DeviceId, EntryId};
use kibiina_node::{DATA_MARK, NoteFilter, split_record};

use super::{number, photos, size, sync, text, text_opt, uint};
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::serve::Worker;

/// Records a page holds at most.
const PAGE: usize = 100;
/// The longest record an app writes: a few pages of text.
const MAX_TEXT: usize = 32 * 1024;
/// The kind an app's records have when it names none.
const KIND: &str = "note";

pub(crate) fn list(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let entry = |s: &str| {
        kibiina_core::hex::decode_array::<32>(s)
            .map(EntryId)
            .map_err(|_| Failure::with("request.bad_params", "param", Json::str("before")))
    };
    let author = |s: &str| {
        kibiina_core::hex::decode_array::<32>(s)
            .map(DeviceId)
            .map_err(|_| Failure::new("device.unknown"))
    };
    let filter = NoteFilter {
        before: text_opt(p, "before").map(entry).transpose()?,
        query: text_opt(p, "query").map(str::to_string),
        author: text_opt(p, "author_id").map(author).transpose()?,
        ..NoteFilter::default()
    };
    let limit = number(p, "limit").map_or(PAGE, |n| usize::try_from(n).unwrap_or(PAGE).min(PAGE));
    let home = w.home();
    let prof = w.profile()?;
    let names = prof.names().map_err(|e| fail::of(&e))?;
    let page = prof.notes(&filter, limit).map_err(|e| fail::of(&e))?;
    let next = page.more.then(|| page.notes.last()).flatten().map(|n| n.id);
    let records = page
        .notes
        .into_iter()
        .map(|n| {
            let whole = n.text.unwrap_or_default();
            let shot = photos::of(&whole);
            let (words, data) = match &shot {
                // What says where the pieces are is not the app's business.
                Some(s) => (s.words.as_str(), None),
                None => split_record(&whole),
            };
            let mut record = vec![
                ("id".into(), Json::str(kibiina_core::hex::encode(&n.id.0))),
                ("author_id".into(), Json::str(n.author.to_hex())),
                (
                    "author_name".into(),
                    Json::str(names.get(&n.author).cloned().unwrap_or_default()),
                ),
                ("ms".into(), uint(n.ms)),
                ("kind".into(), Json::str(n.kind)),
                ("text".into(), Json::str(words)),
                ("sent".into(), Json::Bool(n.sent)),
            ];
            if let Some(data) = data {
                record.push(("data".into(), Json::str(data)));
            }
            if let Some(path) = shot
                .as_ref()
                .and_then(|s| photos::thumb_path(&home, &n.id, s))
            {
                record.push(("photo_path".into(), Json::str(path)));
            }
            Json::Obj(record)
        })
        .collect();
    let mut out = vec![
        ("records".to_string(), Json::Arr(records)),
        ("total".to_string(), size(page.total)),
    ];
    if let Some(id) = next {
        out.push((
            "next".to_string(),
            Json::str(kibiina_core::hex::encode(&id.0)),
        ));
    }
    Ok(Json::Obj(out))
}

pub(crate) fn add(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let photo = text_opt(p, "photo_path");
    let thumb = text_opt(p, "thumb_path");
    if photo.is_some() && thumb.is_none() {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("thumb_path"),
        ));
    }
    let body = text(p, "text");
    // With a picture, the mark between words and data is ours to place.
    if body.trim().is_empty() || (photo.is_some() && body.contains(DATA_MARK)) {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("text"),
        ));
    }
    if body.len() > MAX_TEXT {
        return Err(Failure::new("file.too_large"));
    }
    let kind = text_opt(p, "kind").unwrap_or(KIND);
    if kind.is_empty() || kind.starts_with("kibiina.") || kind.starts_with("app.") {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("kind"),
        ));
    }
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let prof = w.profile()?;
    // A record the circle would not count must not look saved (G-504).
    if !prof.may_write(kind) {
        return Err(Failure::new("role.not_allowed"));
    }
    // The pieces are safe here before the record that names them exists.
    let with_photo;
    let body = match photo.zip(thumb) {
        Some((photo, thumb)) => {
            with_photo = photos::prepare(prof, body, photo, thumb)?;
            with_photo.as_str()
        }
        None => body,
    };
    let entry = match prof.add(kind, body) {
        // Another process wrote at the same moment: read it and try once more.
        Err(Error::Fork { .. }) => {
            prof.catch_up().map_err(|e| fail::of(&e))?;
            prof.add(kind, body)
        }
        r => r,
    }
    .map_err(|e| fail::of(&e))?;
    sync::changed(w, true, false);
    Ok(Json::obj([(
        "id",
        Json::str(kibiina_core::hex::encode(&entry.id.0)),
    )]))
}
