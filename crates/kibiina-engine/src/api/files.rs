//! Kept folders and files: keeping, fetching, older versions and tidying.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kibiina_node::keep::{Needed, Roads};
use kibiina_node::keep_history::Brought;
use kibiina_node::keep_sweep::SweepOptions;
use kibiina_node::{Profile, skip_code};
use kibiina_sync::BlindStore;

use super::{Cx, confirmed, flag, nothing, number, size, sync, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::road::{self, Road, Watched};
use crate::serve::{Worker, held};

/// A circle, or the code that says there is none.
fn circle(w: &mut Worker) -> Result<&mut Profile, Failure> {
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    w.profile()
}

fn folder(p: &Json) -> Result<PathBuf, Failure> {
    let path = PathBuf::from(text(p, "folder"));
    if path.as_os_str().is_empty() || !path.is_absolute() {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("folder"),
        ));
    }
    Ok(path)
}

/// Bytes free where `path` is, or would be once made. `None` where the system
/// cannot be asked, and then nothing is checked.
pub(super) fn free_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let real = path
            .ancestors()
            .find(|p| !p.as_os_str().is_empty() && p.exists())
            .unwrap_or(Path::new("."));
        let v = rustix::fs::statvfs(real).ok()?;
        Some(v.f_bavail.saturating_mul(v.f_frsize))
    }
    #[cfg(windows)]
    {
        let real = path
            .ancestors()
            .find(|p| !p.as_os_str().is_empty() && p.exists())
            .unwrap_or(Path::new("."));
        fs4::available_space(real).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

pub(crate) fn list(w: &mut Worker) -> Result<Json, Failure> {
    let folders = held(&w.shared.state).folders.clone();
    let p = circle(w)?;
    let unsent = p.sent_through().map_err(|e| fail::of(&e))?;
    let me = p.device_id();
    let files = p
        .kept_files()
        .map_err(|e| fail::of(&e))?
        .into_iter()
        .map(|f| {
            let state = if f.changed_twice {
                "changed_twice"
            } else if f.author == me && f.seq > unsent {
                "not_sent"
            } else {
                "kept"
            };
            Json::obj([
                ("path", Json::Str(f.path)),
                ("bytes", uint(f.bytes)),
                ("ms", uint(f.ms)),
                ("state", Json::str(state)),
            ])
        })
        .collect();
    Ok(Json::obj([
        (
            "folders",
            Json::Arr(folders.into_iter().map(Json::Str).collect()),
        ),
        ("files", Json::Arr(files)),
    ]))
}

pub(crate) fn keep(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let root = folder(p)?;
    if !root.is_dir() {
        return Err(Failure::new("file.not_found"));
    }
    let prune = flag(p, "prune").unwrap_or(false);
    let prof = circle(w)?;
    cx.progress("write");
    let r = prof.keep_folder(&root, prune).map_err(|e| fail::of(&e))?;
    let files = r.added + r.changed + r.unchanged;
    let shown = root.to_string_lossy().into_owned();
    w.shared.update_state(|s| {
        s.folders.retain(|f| *f != shown);
        s.folders.push(shown.clone());
    });
    sync::changed(w, false, true);
    Ok(Json::obj([
        ("files", size(files)),
        ("bytes", uint(r.bytes_sealed)),
        (
            "skipped",
            skipped(r.skipped.into_iter().map(|(p, why)| (p, skip_code(&why)))),
        ),
    ]))
}

/// The files left out, each with its `skip.<why>` code.
fn skipped(all: impl Iterator<Item = (String, &'static str)>) -> Json {
    Json::Arr(
        all.map(|(path, why)| Json::obj([("path", Json::Str(path)), ("why", Json::str(why))]))
            .collect(),
    )
}

/// The roads of a fetch: the free ones first, then the one that costs data.
struct Ways {
    roads: Vec<Road>,
}

impl Ways {
    fn new(p: &Profile, home: &Path) -> Self {
        Self {
            roads: road::roads(p, home),
        }
    }

    fn free(&self) -> Vec<&dyn BlindStore> {
        self.roads
            .iter()
            .filter(|r| r.stats.is_none())
            .map(|r| r.store.as_ref())
            .collect()
    }

    fn paid(&self) -> Option<&Road> {
        self.roads.iter().find(|r| r.stats.is_some())
    }
}

pub(crate) fn fetch_plan(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let root = folder(p)?;
    let home = w.home();
    let prof = circle(w)?;
    let ways = Ways::new(prof, &home);
    let free = ways.free();
    let mut cost = Needed { files: 0, bytes: 0 };
    let roads = Roads {
        free: &free,
        paid: ways.paid().map(|r| r.store.as_ref()),
        room: None,
    };
    // Saying no fetches nothing, and tells what saying yes would take.
    let r = prof
        .keep_fetch_asking(&root, &roads, &mut |n| {
            cost = Needed {
                files: n.files,
                bytes: n.bytes,
            };
            false
        })
        .map_err(|e| fail::of(&e))?;
    debug_assert!(r.is_none());
    let mut out = vec![
        ("files".to_string(), size(cost.files)),
        ("bytes".to_string(), uint(cost.bytes)),
    ];
    if let Some(n) = free_bytes(&root) {
        out.push(("free_bytes".to_string(), uint(n)));
    }
    Ok(Json::Obj(out))
}

pub(crate) fn fetch(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let root = folder(p)?;
    let agreed = number(p, "agreed_bytes").unwrap_or(0);
    let home = w.home();
    let shared = std::sync::Arc::clone(&w.shared);
    let prof = circle(w)?;
    let ways = Ways::new(prof, &home);
    let used = ways.paid().map_or(0, road::moved);
    let step = |s: &'static str| {
        if s == "fetch" {
            cx.progress(s);
        }
    };
    let watched: Vec<Watched> = ways
        .free()
        .into_iter()
        .map(|inner| Watched {
            inner,
            stop: cx.stop,
            step: &step,
        })
        .collect();
    let free: Vec<&dyn BlindStore> = watched.iter().map(|w| w as &dyn BlindStore).collect();
    let paid = ways.paid().map(|r| Watched {
        inner: r.store.as_ref(),
        stop: cx.stop,
        step: &step,
    });
    let roads = Roads {
        free: &free,
        paid: paid.as_ref().map(|w| w as &dyn BlindStore),
        room: Some(&free_bytes),
    };
    let mut over = None;
    let has_paid = paid.is_some();
    let r = prof
        .keep_fetch_asking(&root, &roads, &mut |n| {
            let go = !has_paid || n.bytes <= agreed;
            if !go {
                over = Some(n.bytes);
            }
            go
        })
        .map_err(|e| fail::of(&e))?;
    if let Some(bytes) = over {
        return Err(Failure::with("confirm.needed", "bytes", uint(bytes)));
    }
    let r = r.ok_or_else(|| Failure::new("internal"))?;
    let spent = ways.paid().map_or(0, road::moved) - used;
    if spent > 0 {
        shared.update_state(|s| s.add_used(spent));
    }
    if r.written == 0 {
        if let Some(n) = r.no_room.first() {
            return Err(Failure::with("disk.full", "needed_bytes", uint(n.need)));
        }
    }
    let left = r
        .skipped
        .into_iter()
        .map(|(p, why)| (p, skip_code(&why)))
        .chain(r.waiting.into_iter().map(|p| (p, "not_available")))
        .chain(r.no_room.into_iter().map(|n| (n.path, "too_large")));
    Ok(Json::obj([
        ("files", size(r.written)),
        ("skipped", skipped(left)),
    ]))
}

pub(crate) fn versions(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let prof = circle(w)?;
    let names = prof.names().map_err(|e| fail::of(&e))?;
    let all = prof
        .keep_versions(text(p, "path"))
        .map_err(|e| fail::of(&e))?;
    if all.is_empty() {
        return Err(Failure::new("file.not_found"));
    }
    let versions = all
        .into_iter()
        .rev()
        .map(|v| {
            Json::obj([
                ("version", Json::Str(v.name)),
                ("ms", uint(v.wall_ms)),
                ("bytes", uint(v.size.unwrap_or(0))),
                (
                    "device_name",
                    Json::str(names.get(&v.author).cloned().unwrap_or_default()),
                ),
            ])
        })
        .collect();
    Ok(Json::obj([("versions", Json::Arr(versions))]))
}

pub(crate) fn bring_back(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let dest = PathBuf::from(text(p, "to"));
    if !dest.is_absolute() {
        return Err(Failure::with(
            "request.bad_params",
            "param",
            Json::str("to"),
        ));
    }
    let home = w.home();
    let prof = circle(w)?;
    let ways = Ways::new(prof, &home);
    let free = ways.free();
    cx.progress("fetch");
    let roads = Roads {
        free: &free,
        paid: ways.paid().map(|r| r.store.as_ref()),
        room: Some(&free_bytes),
    };
    let got = prof
        .keep_bring_back(
            text(p, "path"),
            text(p, "version"),
            &dest,
            &roads,
            &mut |_| true,
        )
        .map_err(|e| fail::of(&e))?;
    match got {
        Brought::Written => Ok(nothing()),
        Brought::Declined => Err(Failure::new("cancelled")),
        Brought::NoRoom(need, _) => Err(Failure::with("disk.full", "needed_bytes", uint(need))),
        Brought::Retired(_) | Brought::NotHere => Err(Failure::new("file.not_found")),
    }
}

/// How old a sealed copy must be before tidying gives it back.
const TIDY_DAYS: u64 = 1;

pub(crate) fn tidy(w: &mut Worker, cx: &Cx, p: &Json, apply: bool) -> Result<Json, Failure> {
    let age = Duration::from_secs(
        number(p, "days")
            .unwrap_or(TIDY_DAYS)
            .saturating_mul(86_400),
    );
    let home = w.home();
    let prof = circle(w)?;
    let ways = Ways::new(prof, &home);
    if ways.roads.is_empty() {
        return Err(Failure::new("keeper.unreachable"));
    }
    if apply {
        cx.progress("check");
    }
    let stores: Vec<&dyn BlindStore> = ways.roads.iter().map(|r| r.store.as_ref()).collect();
    let r = if apply {
        prof.keep_free_sent(&stores, age)
    } else {
        prof.keep_free_plan(&stores, age)
    }
    .map_err(|e| fail::of(&e))?;
    Ok(if apply {
        Json::obj([("freed_bytes", uint(r.bytes)), ("unsent", size(r.unsent))])
    } else {
        Json::obj([
            ("bytes", uint(r.bytes)),
            ("unsent", size(r.unsent)),
            ("too_new", size(r.too_new)),
        ])
    })
}

/// The folder a sweep works on: the keeper's store, or else the shared folder.
fn swept(p: &Profile, home: &Path) -> Result<PathBuf, Failure> {
    let own = home.join("hub-store");
    if own.is_dir() {
        return Ok(own);
    }
    p.folder()
        .map(Path::to_path_buf)
        .ok_or_else(|| Failure::new("file.not_found"))
}

fn options(keep: Option<u64>, days: Option<u64>, apply: bool) -> SweepOptions {
    SweepOptions {
        keep_versions: usize::try_from(keep.unwrap_or(3)).unwrap_or(3).max(1),
        keep_days: days.unwrap_or(14),
        apply,
        ..Default::default()
    }
}

pub(crate) fn sweep_plan(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let (keep, days) = (number(p, "keep"), number(p, "days"));
    let home = w.home();
    let prof = circle(w)?;
    let dir = swept(prof, &home)?;
    let r = prof
        .keep_sweep(&dir, &options(keep, days, false))
        .map_err(|e| fail::of(&e))?;
    if !r.blocked.is_empty() {
        return Err(Failure::new("home.damaged"));
    }
    let id = format!("plan-{}", crate::home::now_ms());
    w.sweep_plan = Some((id.clone(), keep, days));
    Ok(Json::obj([
        ("plan_id", Json::Str(id)),
        ("versions", size(r.versions_retired)),
        ("bytes", uint(r.bytes)),
    ]))
}

pub(crate) fn sweep(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let plan = w
        .sweep_plan
        .clone()
        .filter(|(id, _, _)| id == text(p, "plan_id"))
        .ok_or_else(|| Failure::with("request.bad_params", "param", Json::str("plan_id")))?;
    confirmed(p)?;
    let home = w.home();
    let prof = circle(w)?;
    let dir = swept(prof, &home)?;
    cx.progress("write");
    let r = prof
        .keep_sweep(&dir, &options(plan.1, plan.2, true))
        .map_err(|e| fail::of(&e))?;
    if !r.blocked.is_empty() {
        return Err(Failure::new("home.damaged"));
    }
    w.sweep_plan = None;
    sync::changed(w, false, true);
    Ok(Json::obj([("freed_bytes", uint(r.bytes))]))
}
