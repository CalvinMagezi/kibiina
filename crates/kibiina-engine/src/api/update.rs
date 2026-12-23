//! Updating the app itself (ADR-0057). A build arrives as a signed release, in
//! the circle or as one file. Here it is checked against the publisher this
//! program was built to trust, kept, and handed to the app to install. The
//! engine never installs anything: each system does that its own way.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use kibiina_node::app::{Carried, Installed, Installer, Refusal, follow};
use kibiina_sync::BlindStore;

use super::{Cx, flag, nothing, number, sync, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::json::Json;
use crate::road::{self, Watched};
use crate::serve::{Worker, held};
use crate::update::{is_own_release, release_name};

/// Where verified files wait for the app to install them.
const READY: &str = "ready";
/// A file larger than any release can be is not read.
const MOST: u64 = 65 << 20;

/// What this program is and who may replace it.
struct Us {
    name: &'static str,
    build: u64,
    pin: [u8; 32],
    root: PathBuf,
    inst: Installer,
}

/// `None` when this build cannot update itself: it was built with no publisher,
/// or the app never said what it is.
fn us(w: &Worker) -> Result<Option<Us>, Failure> {
    let (Some(pin), Some(app)) = (w.shared.pin, held(&w.shared.app).clone()) else {
        return Ok(None);
    };
    let Some(name) = release_name(&app.kind) else {
        return Ok(None);
    };
    // A new publisher built into a new build starts a new record.
    let folder = kibiina_core::hex::encode(&pin[..8]);
    let root = w.home().join("updates").join(folder);
    let inst = Installer::open(&root, name)
        .map_err(refused)?
        .above(app.build);
    Ok(Some(Us {
        name,
        build: app.build,
        pin,
        root,
        inst,
    }))
}

fn need(w: &Worker) -> Result<Us, Failure> {
    us(w)?.ok_or(Failure::new("update.off"))
}

fn refused(r: Refusal) -> Failure {
    match r {
        Refusal::NoPin => Failure::new("update.off"),
        Refusal::WrongPublisher { .. } | Refusal::ReplacedKey | Refusal::NotApproved => {
            Failure::new("update.untrusted")
        }
        Refusal::Damaged(why) => {
            eprintln!("kibiina-engine: a damaged update: {why}");
            Failure::new("update.damaged")
        }
        Refusal::FileMismatch(_) | Refusal::OtherApp { .. } => Failure::new("update.damaged"),
        Refusal::OlderThanSeen { .. }
        | Refusal::AlreadyCurrent
        | Refusal::WentBackFrom { .. }
        | Refusal::SameNumberOtherRelease { .. } => Failure::new("update.old"),
        Refusal::MissingFiles(_) => Failure::new("update.not_here"),
        Refusal::NothingBefore => Failure::new("update.none"),
        Refusal::Road(why) => {
            eprintln!("kibiina-engine: an update road failed: {why}");
            Failure::new("keeper.unreachable")
        }
        Refusal::PortTaken(..) | Refusal::Disk(_) => {
            eprintln!("kibiina-engine: could not keep an update: {r}");
            Failure::new("internal")
        }
    }
}

/// A verified release that waits to be installed.
fn ready(us: &Us) -> Result<Option<Installed>, Failure> {
    let current = us.inst.current().map_err(refused)?;
    match current {
        Some(i) if i.opened.manifest.version > us.build => Ok(Some(i)),
        Some(_) => {
            // It is installed. A phone has little room, so let the bytes go.
            let _ = us.inst.forget_files();
            let _ = fs::remove_dir_all(us.root.join(READY));
            Ok(None)
        }
        None => Ok(None),
    }
}

/// A newer release in the circle whose files are not here yet: its number and
/// the bytes to fetch.
fn found(w: &mut Worker, us: &Us) -> Result<Option<(u64, u64)>, Failure> {
    if !w.has_circle()? {
        return Ok(None);
    }
    match w.profile()?.app_peek(&us.inst, Some(us.pin)) {
        Ok(f) => Ok(f),
        Err(Refusal::NoPin) => Ok(None),
        Err(e) => Err(refused(e)),
    }
}

/// The highest version above this build that was tried and put aside.
fn failed_version(us: &Us) -> Option<u64> {
    let v = fs::read_to_string(us.root.join("failed"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    (v > us.build).then_some(v)
}

/// The attention codes about updates that hold now.
pub(crate) fn codes(w: &mut Worker) -> Vec<&'static str> {
    let mut out = Vec::new();
    let Ok(Some(us)) = us(w) else {
        return out;
    };
    let waiting = ready(&us).ok().flatten().is_some() || matches!(found(w, &us), Ok(Some(_)));
    if waiting {
        out.push("update_ready");
    }
    if failed_version(&us).is_some() {
        out.push("update_rolled_back");
    }
    out
}

pub(crate) fn status(w: &mut Worker) -> Result<Json, Failure> {
    let build = held(&w.shared.app).as_ref().map_or(0, |a| a.build);
    let mut out = vec![("build".to_string(), uint(build))];
    let Some(us) = us(w)? else {
        out.push(("state".into(), Json::str("off")));
        return Ok(Json::Obj(out));
    };
    let newer = found(w, &us)?;
    let waiting = ready(&us)?;
    let (state, version, bytes) = match (newer, waiting) {
        (Some((v, bytes)), _) => ("found", Some(v), Some(bytes)),
        (None, Some(i)) => (
            "ready",
            Some(i.opened.manifest.version),
            Some(i.opened.manifest.total_bytes()),
        ),
        (None, None) => ("none", None, None),
    };
    out.push(("state".into(), Json::str(state)));
    if let Some(v) = version {
        out.push(("version".into(), uint(v)));
    }
    if let Some(b) = bytes {
        out.push(("bytes".into(), uint(b)));
    }
    if let Some(v) = failed_version(&us) {
        out.push(("failed_version".into(), uint(v)));
    }
    Ok(Json::Obj(out))
}

/// Fetch a release the circle carries. Nothing is fetched above the size the
/// person agreed to.
pub(crate) fn download(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let agreed = number(p, "agreed_bytes").unwrap_or(0);
    let us = need(w)?;
    let Some((_, bytes)) = found(w, &us)? else {
        // Already here: say which.
        let i = ready(&us)?.ok_or(Failure::new("update.none"))?;
        return Ok(version_of(i.opened.manifest.version));
    };
    if bytes > agreed {
        return Err(Failure::with("confirm.needed", "bytes", uint(bytes)));
    }
    cx.progress("connect");
    let home = w.home();
    let prof = w.profile()?;
    // Places that cost no data come first.
    let mut roads = road::roads(prof, &home);
    roads.sort_by_key(|r| r.stats.is_some());
    let step = |s: &'static str| {
        if s == "fetch" {
            cx.progress(s);
        }
    };
    let watched: Vec<Watched> = roads
        .iter()
        .map(|r| Watched {
            inner: r.store.as_ref(),
            stop: cx.stop,
            step: &step,
        })
        .collect();
    let stores: Vec<&dyn BlindStore> = watched.iter().map(|w| w as &dyn BlindStore).collect();
    let before: u64 = roads.iter().map(road::moved).sum();
    let result = prof.app_update_over(&us.inst, &stores, Some(us.pin));
    let used = roads.iter().map(road::moved).sum::<u64>() - before;
    if used > 0 {
        w.shared.update_state(|s| s.add_used(used));
    }
    cx.check()?;
    let report = result.map_err(refused)?;
    use kibiina_node::app::Outcome;
    match report.outcome {
        Outcome::Updated { to, .. } => {
            changed(w);
            Ok(version_of(to))
        }
        Outcome::Waiting { .. } => Err(Failure::new("update.not_here")),
        // It went while we looked.
        Outcome::UpToDate => {
            let i = ready(&us)?.ok_or(Failure::new("update.none"))?;
            Ok(version_of(i.opened.manifest.version))
        }
    }
}

fn version_of(v: u64) -> Json {
    Json::obj([("version", uint(v))])
}

fn changed(w: &mut Worker) {
    w.shared.event("status.changed", nothing());
    let _ = super::status::attention(w);
}

fn read_capped(path: &Path) -> Result<Vec<u8>, Failure> {
    let file = fs::File::open(path).map_err(|e| fail::file(&e))?;
    let meta = file.metadata().map_err(|e| fail::file(&e))?;
    if !meta.is_file() {
        return Err(Failure::new("file.not_found"));
    }
    let mut bytes = Vec::new();
    file.take(MOST + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| fail::file(&e))?;
    if bytes.len() as u64 > MOST {
        return Err(Failure::new("file.too_large"));
    }
    Ok(bytes)
}

/// Read a `.kibapp` file that came by any road. One for this kind of device is
/// kept, ready to install. With `pass_on` it is also put into the circle, so
/// that devices which cannot reach the sender still get it, of any kind.
pub(crate) fn open(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let pass_on = flag(p, "pass_on").unwrap_or(false);
    let us = need(w)?;
    cx.progress("check");
    let bytes = read_capped(Path::new(text(p, "path")))?;
    let carried = Carried::decode(&bytes).map_err(|_| Failure::new("update.damaged"))?;
    drop(bytes);
    let opened = carried
        .release
        .open()
        .map_err(|e| refused(Refusal::not_opened(e)))?
        .ok_or(Failure::new("update.damaged"))?;
    let name = opened.manifest.app.clone();
    if !is_own_release(&name) {
        return Err(Failure::new("update.untrusted"));
    }
    // Only our publisher, following the keys it moved to itself.
    let want = follow(us.pin, &name, &carried.changes).pin;
    if opened.identity.fingerprint() != want {
        return Err(Failure::new("update.untrusted"));
    }
    carried
        .check_files(&opened)
        .map_err(|_| Failure::new("update.damaged"))?;
    // Asked first, so that nothing is kept when the whole request cannot be done.
    if pass_on && !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    let for_this_device = name == us.name;
    let mut stale = false;
    if for_this_device {
        // The same file opened again while it waits to be installed is fine.
        let waiting = ready(&us)?.is_some_and(|i| i.opened.id == opened.id);
        match us.inst.install_carried(&carried, Some(us.pin)) {
            Ok(_) => {}
            Err(Refusal::AlreadyCurrent) if waiting => {}
            // Sending an old one on to devices that are older still is fine.
            Err(e @ (Refusal::OlderThanSeen { .. } | Refusal::AlreadyCurrent)) => {
                if !pass_on {
                    return Err(refused(e));
                }
                stale = true;
            }
            Err(e) => return Err(refused(e)),
        }
    }
    let mut passed_on = false;
    if pass_on {
        cx.check()?;
        cx.progress("write");
        w.profile()?.app_put(&carried).map_err(|e| fail::of(&e))?;
        passed_on = true;
        sync::changed(w, false, true);
    }
    changed(w);
    Ok(Json::obj([
        ("for_this_device", Json::Bool(for_this_device && !stale)),
        ("version", uint(opened.manifest.version)),
        ("passed_on", Json::Bool(passed_on)),
    ]))
}

/// Write the verified files where the app can install them from.
pub(crate) fn prepare(w: &mut Worker) -> Result<Json, Failure> {
    let us = need(w)?;
    let i = ready(&us)?.ok_or(Failure::new("update.none"))?;
    let folder = us.root.join(READY);
    us.inst.export(&i, &folder).map_err(refused)?;
    Ok(Json::obj([
        ("folder", Json::str(folder.to_string_lossy().into_owned())),
        ("file", Json::str(i.opened.manifest.entry.clone())),
        ("version", uint(i.opened.manifest.version)),
    ]))
}

/// The app tried a version and it did not work. It is not offered again.
pub(crate) fn failed(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let version = number(p, "version").unwrap_or(0);
    let us = need(w)?;
    if version <= us.build {
        return Err(Failure::new("update.none"));
    }
    us.inst.put_aside(version).map_err(refused)?;
    let _ = us.inst.forget_files();
    let _ = fs::remove_dir_all(us.root.join(READY));
    fs::write(us.root.join("failed"), version.to_string()).map_err(|e| fail::file(&e))?;
    changed(w);
    Ok(nothing())
}
