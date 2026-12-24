//! What each command does.

pub(crate) mod apps;
pub(crate) mod circle;
pub(crate) mod files;
pub(crate) mod keeper;
pub(crate) mod pair;
pub(crate) mod people;
pub(crate) mod photos;
pub(crate) mod records;
pub(crate) mod status;
pub(crate) mod sync;
pub(crate) mod transfer;
pub(crate) mod update;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kibiina_core::ids::DeviceId;

use crate::contract::Failure;
use crate::json::Json;
use crate::serve::{Shared, Worker};

/// The request being answered.
pub(crate) struct Cx<'a> {
    pub id: i64,
    pub stop: &'a AtomicBool,
    pub shared: Arc<Shared>,
}

impl Cx<'_> {
    pub fn progress(&self, step: &str) {
        self.progress_of(step, None, None);
    }

    pub fn progress_of(&self, step: &str, done: Option<u64>, total: Option<u64>) {
        let mut p = vec![
            ("for".to_string(), Json::Int(self.id)),
            ("step".to_string(), Json::str(step)),
        ];
        if let Some(d) = done {
            p.push(("done".into(), uint(d)));
        }
        if let Some(t) = total {
            p.push(("total".into(), uint(t)));
        }
        self.shared.event("progress", Json::Obj(p));
    }

    pub fn check(&self) -> Result<(), Failure> {
        if self.stop.load(Ordering::SeqCst) {
            Err(Failure::new("cancelled"))
        } else {
            Ok(())
        }
    }
}

pub(crate) fn uint(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

pub(crate) fn size(n: usize) -> Json {
    uint(n as u64)
}

pub(crate) fn nothing() -> Json {
    Json::Obj(Vec::new())
}

/// A param the contract has checked to be a string.
pub(crate) fn text<'a>(params: &'a Json, key: &str) -> &'a str {
    params.get(key).and_then(Json::as_str).unwrap_or_default()
}

pub(crate) fn text_opt<'a>(params: &'a Json, key: &str) -> Option<&'a str> {
    params.get(key).and_then(Json::as_str)
}

pub(crate) fn number(params: &Json, key: &str) -> Option<u64> {
    params
        .get(key)
        .and_then(Json::as_int)
        .and_then(|n| u64::try_from(n).ok())
}

pub(crate) fn flag(params: &Json, key: &str) -> Option<bool> {
    params.get(key).and_then(Json::as_bool)
}

pub(crate) fn texts(params: &Json, key: &str) -> Vec<String> {
    match params.get(key) {
        Some(Json::Arr(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

/// The person said yes, or the command is sent again with their answer.
pub(crate) fn confirmed(params: &Json) -> Result<(), Failure> {
    if flag(params, "confirm") == Some(true) {
        Ok(())
    } else {
        Err(Failure::with("confirm.needed", "bytes", Json::Int(0)))
    }
}

pub(crate) fn device_id(text: &str) -> Result<DeviceId, Failure> {
    kibiina_core::hex::decode_array::<32>(text)
        .map(DeviceId)
        .map_err(|_| Failure::new("device.unknown"))
}

/// A name a person typed: not empty, not too long to show, and one that tells
/// this device from the next (G-290).
pub(crate) fn name(text: &str) -> Result<String, Failure> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > 64 || t.eq_ignore_ascii_case("this device") {
        return Err(Failure::new("name.bad"));
    }
    Ok(t.to_string())
}

pub(crate) fn run(w: &mut Worker, cx: &Cx, cmd: &str, p: &Json) -> Result<Json, Failure> {
    match cmd {
        "engine.hello" => circle::hello(w, p),
        "update.status" => update::status(w),
        "update.download" => update::download(w, cx, p),
        "update.open" => update::open(w, cx, p),
        "update.prepare" => update::prepare(w),
        "update.failed" => update::failed(w, p),
        "engine.unlock" => circle::unlock(w, p),
        "circle.create" => circle::create(w, cx, p),
        "circle.status" => status::status(w),
        "circle.delete_preview" => circle::delete_preview(w),
        "circle.leave" => circle::leave(w, cx, p),
        "circle.delete_local" => circle::delete_local(w, p),
        "words.list" => circle::words_list(),
        "words.confirmed" => circle::words_confirmed(w),
        "words.test" => circle::words_test(w, cx, p),
        "words.new" => circle::words_new(w, cx),
        "restore.start" => circle::restore(w, cx, p),
        "keeper.start" => keeper::start(w, cx, p),
        "keeper.stop" => keeper::stop(w),
        "keeper.status" => keeper::status(w),
        "link.set" => keeper::link_set(w, cx, p),
        "link.check" => keeper::link_check(w),
        "invite.check_code" => people::check_code(p),
        "invite.with_code" => people::with_code(w, p),
        "invite.start" => pair::invite_start(w, cx, p),
        "invite.approve" => pair::invite_approve(w, cx, p),
        "invite.refuse" => pair::invite_refuse(w, p),
        "invite.cancel" => pair::invite_cancel(w, p),
        "join.start" => pair::join_start(w, cx, p),
        "join.confirm" => pair::join_confirm(w, p),
        "join.state" => pair::join_state(w),
        "join.cancel" => pair::join_cancel(w),
        "join.request_code" => people::request_code(w, p),
        "join.with_invite" => people::with_invite(w, cx, p),
        "devices.list" => people::list(w),
        "devices.remove" => people::remove(w, cx, p),
        "devices.set_role" => people::set_role(w, p),
        "devices.set_place" => people::set_place(w, p),
        "records.list" => records::list(w, p),
        "records.add" => records::add(w, p),
        "records.photo" => photos::get(w, cx, p),
        "files.list" => files::list(w),
        "files.keep" => files::keep(w, cx, p),
        "files.fetch_plan" => files::fetch_plan(w, p),
        "files.fetch" => files::fetch(w, cx, p),
        "files.versions" => files::versions(w, p),
        "files.bring_back" => files::bring_back(w, cx, p),
        "files.tidy_plan" => files::tidy(w, cx, p, false),
        "files.tidy" => files::tidy(w, cx, p, true),
        "files.sweep_plan" => files::sweep_plan(w, p),
        "files.sweep" => files::sweep(w, cx, p),
        "sync.now" => sync::now(w, cx),
        "sync.pause" => sync::pause(w, true),
        "sync.resume" => sync::pause(w, false),
        "host.state" => sync::host_state(w, p),
        "settings.get" => sync::settings(w),
        "settings.set" => sync::set_settings(w, p),
        "transfer.export" => transfer::export(w, cx, p),
        "transfer.import" => transfer::import(w, cx, p),
        "transfer.readable" => transfer::readable(w, cx, p),
        "doctor.run" => transfer::doctor(w, cx, p),
        "report.build" => transfer::report(w),
        "apps.list" => apps::list(w),
        "apps.install" => apps::install(w, cx, p),
        "apps.update" => apps::update(w, cx, p),
        "apps.rollback" => apps::rollback(w, p),
        "apps.remove" => apps::remove(w, p),
        "apps.add_file" => apps::add_file(w, cx, p),
        "apps.vouch" => apps::vouch(w, p),
        "apps.stop" => apps::stop(w, p),
        "apps.withdraw" => apps::withdraw(w, p),
        "apps.open" => apps::open(w, p),
        "apps.close" => apps::close(w, p),
        _ => Err(Failure::new("not_built")),
    }
}
