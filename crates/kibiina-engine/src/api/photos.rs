//! Pictures on records (ADR-0069). The app makes a picture small and a tiny
//! copy of it; the engine seals the picture into pieces kept on this device,
//! and writes the record with the tiny copy inside, so a list shows at once on
//! a slow link and the whole picture travels later.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use kibiina_core::hex;
use kibiina_core::ids::{EntryId, Epoch};
use kibiina_node::blob::{BlobRef, MAX_BLOB_BYTES};
use kibiina_node::{DATA_MARK, Profile, split_record};
use kibiina_sync::BlindStore;

use super::text;
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::road;
use crate::serve::Worker;

/// The largest picture taken. The app sends one of a few hundred kilobytes.
pub(crate) const MAX_PICTURE: usize = 8 << 20;
/// The largest tiny copy, which travels inside the record itself.
const MAX_THUMB: usize = 48 * 1024;
/// Where opened pictures are written for the app to read, under the home.
pub(crate) const FOLDER: &str = "pictures";

/// What a record says about its picture.
pub(crate) struct Shot {
    pub words: String,
    /// The app's own string beside the picture (ADR-0073), kept as written.
    pub data: Option<String>,
    pub blob: BlobRef,
    pub thumb: Option<Vec<u8>>,
}

/// The kind of picture these bytes are, by how they begin.
fn kind_of(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("image/jpeg", "jpg"))
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.len() > 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

/// The picture a record holds, when it holds one. Reads the app's own layout,
/// and the one the browser library writes (ADR-0016), where the whole record
/// is one object.
pub(crate) fn of(whole: &str) -> Option<Shot> {
    let (words, data) = split_record(whole);
    let (object, words, beside) = match data {
        Some(d) => {
            let o = Json::parse(d).ok()?;
            // Anything but a string here is another writer's: no data, no error.
            let beside = o.get("data").and_then(Json::as_str).map(str::to_string);
            (o, words.to_string(), beside)
        }
        None if whole.starts_with('{') => {
            let o = Json::parse(whole).ok()?;
            let words = o.get("text").and_then(Json::as_str).unwrap_or_default();
            let words = words.to_string();
            (o, words, None)
        }
        None => return None,
    };
    let photo = object.get("photo")?;
    let number = |key: &str| photo.get(key)?.as_int().and_then(|n| u64::try_from(n).ok());
    let hash = |v: &Json| hex::decode_array::<32>(v.as_str()?).ok();
    let chunks = match photo.get("chunks")? {
        Json::Arr(list) => list.iter().map(hash).collect::<Option<Vec<_>>>()?,
        _ => return None,
    };
    let size = number("size")?;
    // Another member wrote this: nothing larger than a picture can be.
    if size > MAX_BLOB_BYTES as u64 || chunks.len() > MAX_BLOB_BYTES / 1024 {
        return None;
    }
    let thumb = photo
        .get("thumb")
        .and_then(Json::as_str)
        .map(|t| t.rsplit(',').next().unwrap_or(t))
        .filter(|t| t.len() <= MAX_THUMB.div_ceil(3) * 4)
        .and_then(base64_read);
    Some(Shot {
        words,
        data: beside,
        blob: BlobRef {
            epoch: Epoch(u32::try_from(number("epoch")?).ok()?),
            size,
            content: hash(photo.get("content")?)?,
            chunks,
        },
        thumb,
    })
}

/// A file the app names, no larger than `most`.
fn read_picture(path: &str, most: usize, param: &str) -> Result<Vec<u8>, Failure> {
    let file = fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Failure::new("file.not_found"),
        _ => Failure::new("file.not_allowed"),
    })?;
    let mut bytes = Vec::new();
    file.take(most as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::new("file.not_allowed"))?;
    if bytes.len() > most {
        return Err(Failure::new("file.too_large"));
    }
    if kind_of(&bytes).is_none() {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str(param),
        ));
    }
    Ok(bytes)
}

/// Seal the picture, keep its pieces here, and give the record to write. The
/// app's `data`, when it has some, goes beside the picture as a string, never
/// parsed (ADR-0073).
pub(crate) fn prepare(
    prof: &Profile,
    words: &str,
    picture: &str,
    thumb: &str,
    beside: Option<&str>,
) -> Result<String, Failure> {
    let picture = read_picture(picture, MAX_PICTURE, "photo_path")?;
    let thumb = read_picture(thumb, MAX_THUMB, "thumb_path")?;
    let (mime, _) = kind_of(&picture).ok_or(Failure::new("internal"))?;
    let (blob, chunks) = prof.blob_seal(&picture).map_err(|e| fail::of(&e))?;
    prof.stash_blob(&blob, &chunks).map_err(|e| fail::of(&e))?;
    let photo = Json::obj([
        ("epoch", Json::Int(i64::from(blob.epoch.0))),
        ("size", super::uint(blob.size)),
        ("content", Json::str(hex::encode(&blob.content))),
        (
            "chunks",
            Json::Arr(
                blob.chunks
                    .iter()
                    .map(|c| Json::str(hex::encode(c)))
                    .collect(),
            ),
        ),
        ("mediaType", Json::str(mime)),
        ("thumb", Json::str(base64_write(&thumb))),
    ]);
    let mut fields = vec![("photo".to_string(), photo)];
    if let Some(d) = beside {
        fields.push(("data".to_string(), Json::str(d)));
    }
    let data = Json::Obj(fields);
    Ok(format!("{words}{DATA_MARK}{data}"))
}

/// Write `bytes` as `name` in the pictures folder, and say where.
fn place(home: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, Failure> {
    let dir = home.join(FOLDER);
    let at = dir.join(name);
    if at.is_file() {
        return Ok(at);
    }
    let cannot = |_| Failure::new("file.not_allowed");
    kibiina_sync::private::make_dir(&dir).map_err(cannot)?;
    let part = dir.join(format!("{name}.{}.part", std::process::id()));
    let _ = fs::remove_file(&part);
    kibiina_sync::private::create_new(&part)
        .and_then(|mut f| f.write_all(bytes))
        .and_then(|()| fs::rename(&part, &at))
        .map_err(cannot)?;
    Ok(at)
}

/// Where the tiny copy of a record's picture is, for a list. None when the
/// record carried none or it cannot be written: the list still shows.
pub(crate) fn thumb_path(home: &Path, id: &EntryId, shot: &Shot) -> Option<String> {
    let thumb = shot.thumb.as_deref()?;
    let (_, ext) = kind_of(thumb)?;
    let at = place(home, &format!("t-{}.{ext}", hex::encode(&id.0)), thumb).ok()?;
    Some(at.to_string_lossy().into_owned())
}

/// The whole picture of a record, from here or else from a shared place.
pub(crate) fn get(w: &mut Worker, cx: &super::Cx, p: &Json) -> Result<Json, Failure> {
    let unknown = || Failure::with("request.bad_params", "param", Json::str("id"));
    let id = hex::decode_array::<32>(text(p, "id"))
        .map(EntryId)
        .map_err(|_| unknown())?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let home = w.home();
    let shared = std::sync::Arc::clone(&w.shared);
    let prof = w.profile()?;
    let shot = prof
        .note(&id)
        .map_err(|e| fail::of(&e))?
        .and_then(|n| of(n.text.as_deref()?))
        .ok_or_else(|| Failure::new("file.not_found"))?;
    let name = hex::encode(&shot.blob.content);
    let done = |at: PathBuf| {
        Ok(Json::obj([(
            "path",
            Json::str(at.to_string_lossy().into_owned()),
        )]))
    };
    for ext in ["jpg", "png", "webp"] {
        let at = home.join(FOLDER).join(format!("{name}.{ext}"));
        if at.is_file() {
            return done(at);
        }
    }
    cx.progress("fetch");
    let roads = road::roads(prof, &home);
    // The free places first, then the one that costs data.
    let mut stores: Vec<&dyn BlindStore> = Vec::new();
    stores.extend(
        roads
            .iter()
            .filter(|r| r.stats.is_none())
            .map(|r| r.store.as_ref()),
    );
    stores.extend(
        roads
            .iter()
            .filter(|r| r.stats.is_some())
            .map(|r| r.store.as_ref()),
    );
    let paid = roads.iter().find(|r| r.stats.is_some());
    let used = paid.map_or(0, road::moved);
    let bytes = prof.blob_fetch(&shot.blob, &stores);
    let spent = paid.map_or(0, road::moved) - used;
    if spent > 0 {
        shared.update_state(|s| s.add_used(spent));
    }
    let bytes = bytes
        .map_err(|e| fail::of(&e))?
        .ok_or_else(|| Failure::new("file.not_found"))?;
    let (_, ext) = kind_of(&bytes).ok_or_else(|| Failure::new("file.not_found"))?;
    done(place(&home, &format!("{name}.{ext}"), &bytes)?)
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_write(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= three.len() {
                out.push(char::from(BASE64[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64. None for anything else.
fn base64_read(text: &str) -> Option<Vec<u8>> {
    let body = text.trim_end_matches('=');
    if text.len() % 4 != 0 || text.len() - body.len() > 2 {
        return None;
    }
    let mut out = Vec::with_capacity(body.len() * 3 / 4);
    let (mut n, mut bits) = (0u32, 0);
    for c in body.bytes() {
        let v = BASE64.iter().position(|b| *b == c)?;
        n = (n << 6 | v as u32) & 0xfff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        assert_eq!(base64_write(b"Ma"), "TWE=");
        assert_eq!(base64_write(b"Man"), "TWFu");
        for len in 0..70usize {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + len) as u8).collect();
            assert_eq!(base64_read(&base64_write(&bytes)), Some(bytes), "{len}");
        }
        assert_eq!(base64_read("TWF"), None);
        assert_eq!(base64_read("TW!u"), None);
    }

    #[test]
    fn a_picture_is_read_from_either_layout_and_nothing_else() {
        let hash = "ab".repeat(32);
        let photo = format!(
            r#""photo":{{"epoch":0,"size":12,"content":"{hash}","chunks":["{hash}"],"thumb":"data:image/jpeg;base64,/9j/"}}"#
        );
        let ours = of(&format!("Cow 4{DATA_MARK}{{{photo}}}")).unwrap();
        assert_eq!(ours.words, "Cow 4");
        assert_eq!(ours.thumb, Some(vec![0xff, 0xd8, 0xff]));
        let browser = of(&format!(r#"{{"text":"Page 3",{photo}}}"#)).unwrap();
        assert_eq!(browser.words, "Page 3");
        assert_eq!(browser.blob, ours.blob);
        // Data beside the picture is read back as written, and anything that is
        // not a string is ignored: the words and the picture still show.
        let with = of(&format!(
            "Cow 4{DATA_MARK}{{{photo},\"data\":\"{{\\\"litres\\\":19}}\"}}"
        ))
        .unwrap();
        assert_eq!(with.words, "Cow 4");
        assert_eq!(with.data.as_deref(), Some("{\"litres\":19}"));
        assert_eq!(with.blob, ours.blob);
        assert_eq!(ours.data, None);
        for foreign in ["19", "{\"litres\":19}", "[1]", "null", "true"] {
            let seen = of(&format!("Cow 4{DATA_MARK}{{{photo},\"data\":{foreign}}}")).unwrap();
            assert_eq!(seen.words, "Cow 4", "{foreign}");
            assert_eq!(seen.data, None, "{foreign}");
            assert_eq!(seen.blob, ours.blob, "{foreign}");
        }
        assert_eq!(browser.data, None);
        for not in [
            "Cow 4 gave 19 litres".to_string(),
            "{not json".to_string(),
            format!("Cow 4{DATA_MARK}{{\"litres\":19}}"),
            photo.replace("\"size\":12", "\"size\":99999999999"),
        ] {
            assert!(of(&not).is_none(), "{not}");
        }
    }
}
