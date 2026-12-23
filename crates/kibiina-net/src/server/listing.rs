//! `GET /?list=`: the names under a prefix, in pages, with an `ETag` so that
//! a poll that finds nothing new costs a few hundred bytes (`docs/HUB.md`).

use std::fs;
use std::io;
use std::path::Path;

use kibiina_crypto::mac::Sha256Stream;
use kibiina_sync::{newest_per_dir, validate_name};

use super::{Out, Shared, path_of, pct_decode};
use crate::http::{Head, MORE_HEADER, hex};

/// A listing prefix: whole segments, then maybe the start of one.
fn prefix_ok(p: &str) -> bool {
    if p.len() > 200 {
        return false;
    }
    let mut segs = p.split('/').peekable();
    while let Some(seg) = segs.next() {
        let last = segs.peek().is_none();
        if seg.is_empty() {
            if last {
                break;
            }
            return false;
        }
        if seg.starts_with('.')
            || !seg.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
            })
        {
            return false;
        }
    }
    true
}

/// The most names one page holds, whatever a caller asks for.
const MAX_PAGE: usize = 1_000;

/// What a listing call asks for: `list=<prefix>[&after=<name>][&limit=<n>][&heads=1]`.
pub(super) struct ListAsk {
    prefix: String,
    /// Only names that sort after this one. Empty for all.
    after: String,
    /// The most names in the answer. `None` (an older caller) is all of them.
    limit: Option<usize>,
    /// Only the last name of each directory (G-155).
    heads: bool,
}

impl ListAsk {
    pub(super) fn parse(query: &str) -> Option<ListAsk> {
        let mut ask = ListAsk {
            prefix: String::new(),
            after: String::new(),
            limit: None,
            heads: false,
        };
        for part in query.split('&') {
            match part.split_once('=')? {
                ("list", v) => ask.prefix = pct_decode(v)?,
                ("after", v) => ask.after = pct_decode(v)?,
                ("limit", v) => {
                    let n: usize = v.parse().ok()?;
                    ask.limit = Some(n.clamp(1, MAX_PAGE));
                }
                ("heads", "1") => ask.heads = true,
                _ => return None,
            }
        }
        // `after` is only compared, never opened, but hold it to the same size.
        (ask.after.len() <= 200).then_some(ask)
    }
}

/// Every well-named regular file under `dir`, as names relative to `root`.
/// A directory whose every name sorts before `after` is not opened.
fn walk(dir: &Path, base: &str, after: &str, out: &mut Vec<String>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(items) = fs::read_dir(dir) else { return };
    for it in items.flatten() {
        let Ok(name) = it.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(kind) = it.file_type() else { continue };
        let full = format!("{base}{name}");
        if kind.is_dir() {
            let inside = format!("{full}/");
            if inside.as_str() < after && !after.starts_with(&inside) {
                continue;
            }
            walk(&it.path(), &inside, after, out, depth + 1);
        } else if kind.is_file() && full.as_str() > after && validate_name(&full).is_ok() {
            out.push(full);
        }
    }
}

pub(super) fn list(sh: &Shared, out: &mut Out, head: &Head, ask: &ListAsk) -> io::Result<bool> {
    let prefix = ask.prefix.as_str();
    if !prefix_ok(prefix) {
        out.text(400, "bad prefix", true)?;
        return Ok(false);
    }
    let dir_part = prefix.rsplit_once('/').map_or("", |(d, _)| d);
    let base = if dir_part.is_empty() {
        String::new()
    } else {
        format!("{dir_part}/")
    };
    let start = if dir_part.is_empty() {
        sh.cfg.dir.clone()
    } else {
        path_of(&sh.cfg.dir, dir_part)
    };
    let mut names = Vec::new();
    // The newest of a directory is the newest of all of it, so look past
    // `after` only once the heads are known.
    let skip = if ask.heads { "" } else { ask.after.as_str() };
    walk(&start, &base, skip, &mut names, 0);
    names.retain(|n| n.starts_with(prefix));
    if ask.heads {
        names = newest_per_dir(names);
        names.retain(|n| n.as_str() > ask.after.as_str());
    } else {
        names.sort();
    }
    let more = ask.limit.is_some_and(|l| names.len() > l);
    if let Some(l) = ask.limit {
        names.truncate(l);
    }
    // Names hold only a-z 0-9 . _ - and /, so no escaping is ever needed.
    let mut json = String::from("[");
    for (i, n) in names.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push('"');
        json.push_str(n);
        json.push('"');
    }
    json.push(']');
    // The tag covers "there is more" too: a full page whose names did not
    // change may have gained a page behind it.
    let mut tagged = Sha256Stream::new();
    tagged.update(json.as_bytes());
    if more {
        tagged.update(b"+");
    }
    let etag = format!("\"{}\"", hex(&tagged.finish()));
    // A poll that finds nothing new costs a few hundred bytes, not the list.
    if head.header("if-none-match") == Some(etag.as_str()) {
        out.send(304, &[("etag", etag)], b"", false)?;
        return Ok(true);
    }
    let mut extra = vec![("content-type", "application/json".into()), ("etag", etag)];
    if more {
        extra.push((MORE_HEADER, "1".into()));
    }
    out.send(200, &extra, json.as_bytes(), false)?;
    Ok(true)
}
