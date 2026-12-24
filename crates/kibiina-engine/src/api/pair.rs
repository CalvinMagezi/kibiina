//! Pairing by a scanned code (ADR-0053). The network side is in
//! [`kibiina_net::pair`]; here is what a request means, what a person is asked
//! and what goes back.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use kibiina_core::cbor::{Dec, Enc};
use kibiina_core::crypto::Entropy;
use kibiina_core::role::Role;
use kibiina_crypto::{OsEntropy, Suite, channel, hubkey};
use kibiina_net::HubUrl;
use kibiina_net::pair::{self, Dial, Host, Invitation, Joiner, Keys, PairError, Patience, Refusal};
use kibiina_node::code::{Invite, JoinRequest, Ticket, clean_pasted};

use super::{Cx, flag, name, nothing, sync, text, uint};
use crate::contract::Failure;
use crate::fail;
use crate::home::now_ms;
use crate::hub;
use crate::json::Json;
use crate::road;
use crate::serve::{Shared, Worker, held};

/// How long a code is good for. Long enough for slow hands, short enough that
/// a photograph of it is of little use.
const CODE_LIFE: Duration = Duration::from_secs(10 * 60);
/// How long the new device has to take what it was sent.
const DELIVERY: Duration = Duration::from_secs(90);
/// The largest first copy of the records sent while pairing. More arrives by
/// the usual sync.
const FIRST_COPY: usize = 24 << 20;
const MOST_ADDRESSES: usize = 3;
const PAYLOAD_VERSION: u64 = 1;

/// A code this device is showing.
pub(crate) struct Inviting {
    id: String,
    role: Role,
    invitation: Invitation,
}

/// A join this device is in the middle of.
pub(crate) struct Joining {
    for_id: i64,
    check_number: String,
    connected: AtomicBool,
    cancelled: AtomicBool,
    answer: Mutex<Option<bool>>,
}

/// What the pairing threads tell the app. A weak hold: the engine owns the
/// invitation, not the other way round.
struct Asked {
    shared: Weak<Shared>,
    for_id: i64,
    invite_id: String,
}

impl Host for Asked {
    fn request(&self, id: &str, code: &str, caller: [u8; 32]) -> bool {
        let Some(shared) = self.shared.upgrade() else {
            return false;
        };
        let hasher = Suite::default().hasher;
        let Ok(asked) = JoinRequest::from_code(&hasher, code) else {
            return false;
        };
        // The caller proved it holds the key the circle's keys will be sealed
        // to, so a request cannot be passed on by anyone else.
        if hubkey::public_in_agreement(&asked.agreement) != Some(caller)
            || name(&asked.label).is_err()
        {
            return false;
        }
        shared.event(
            "pair.request",
            Json::obj([
                ("for", Json::Int(self.for_id)),
                ("invite_id", Json::str(self.invite_id.clone())),
                ("request_id", Json::str(id)),
                ("device_name", Json::str(asked.label.clone())),
                ("check_number", Json::Str(asked.check_number(&hasher))),
            ]),
        );
        shared.event(
            "attention.raised",
            Json::obj([
                ("code", Json::str("join_request")),
                ("device_name", Json::Str(asked.label)),
            ]),
        );
        true
    }

    fn ended(&self, why: Refusal) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let why = match why {
            Refusal::Expired => "expired",
            Refusal::TooMany => "too_many",
            Refusal::WrongNumber => "wrong_number",
            _ => "refused",
        };
        shared.event(
            "pair.ended",
            Json::obj([
                ("for", Json::Int(self.for_id)),
                ("invite_id", Json::str(self.invite_id.clone())),
                ("why", Json::str(why)),
            ]),
        );
        clear_attention(&shared);
    }
}

fn clear_attention(shared: &Shared) {
    shared.event(
        "attention.cleared",
        Json::obj([("code", Json::str("join_request"))]),
    );
}

fn failure_of(e: PairError) -> Failure {
    Failure::new(match e {
        PairError::Cancelled => "cancelled",
        PairError::Unreachable | PairError::Lost => "network.none",
        PairError::Expired | PairError::Refused(Refusal::Expired | Refusal::TooMany) => {
            "code.expired"
        }
        PairError::Refused(Refusal::WrongNumber) => "code.wrong_number",
        PairError::Refused(_) => "code.refused",
    })
}

/// Put away any code being shown.
pub(crate) fn forget(shared: &Shared) {
    let gone = held(&shared.pairing).take();
    drop(gone);
}

fn current(shared: &Shared) -> Result<Arc<Inviting>, Failure> {
    held(&shared.pairing)
        .clone()
        .ok_or_else(|| Failure::new("code.expired"))
}

pub(crate) fn invite_start(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let role = Role::parse(text(p, "role")).ok_or_else(|| Failure::new("request.bad_params"))?;
    if !w.has_circle()? {
        return Err(Failure::new("circle.none"));
    }
    if !w.profile()?.is_admin() {
        return Err(Failure::new("role.not_allowed"));
    }
    // One code at a time.
    forget(&w.shared);
    let only = w.shared.pair_listen;
    let (listeners, port) = pair::listen(only).map_err(|e| {
        eprintln!("kibiina-engine: pairing cannot listen: {e}");
        Failure::new("network.none")
    })?;
    let addresses: Vec<SocketAddr> = match only {
        Some(at) => vec![SocketAddr::new(at.ip(), port)],
        None => kibiina_net::lan::room_addresses(MOST_ADDRESSES)
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect(),
    };
    if addresses.is_empty() {
        return Err(Failure::new("network.none"));
    }
    let (mut secret, mut psk, mut tag) = ([0u8; 32], [0u8; 32], [0u8; 4]);
    OsEntropy.fill(&mut secret);
    OsEntropy.fill(&mut psk);
    OsEntropy.fill(&mut tag);
    let invite_id = format!("inv-{}", kibiina_core::hex::encode(&tag));
    let host = Asked {
        shared: Arc::downgrade(&w.shared),
        for_id: cx.id,
        invite_id: invite_id.clone(),
    };
    let life = w.shared.code_life.unwrap_or(CODE_LIFE);
    let invitation = Invitation::open(listeners, Keys { secret, psk }, life, Arc::new(host))
        .map_err(|e| {
            eprintln!("kibiina-engine: pairing cannot start: {e}");
            Failure::new("internal")
        })?;
    let ticket = Ticket {
        secret: psk,
        inviter: channel::public_of(&secret),
        addresses,
    }
    .to_code(&Suite::default().hasher);
    // Capitals pack tighter in the picture; reading lowers them again.
    let qr = kibiina_qr::encode(&ticket.to_uppercase())
        .ok_or_else(|| Failure::new("internal"))?
        .rows();
    let expires = now_ms().saturating_add(u64::try_from(life.as_millis()).unwrap_or(0));
    *held(&w.shared.pairing) = Some(Arc::new(Inviting {
        id: invite_id.clone(),
        role,
        invitation,
    }));
    Ok(Json::obj([
        ("invite_id", Json::Str(invite_id)),
        ("ticket", Json::Str(ticket)),
        (
            "qr_rows",
            Json::Arr(qr.into_iter().map(Json::Str).collect()),
        ),
        ("expires_ms", uint(expires)),
    ]))
}

pub(crate) fn invite_cancel(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let asked = text(p, "invite_id");
    let ours = held(&w.shared.pairing)
        .as_ref()
        .is_some_and(|i| i.id == asked);
    if ours {
        forget(&w.shared);
        clear_attention(&w.shared);
    }
    Ok(nothing())
}

pub(crate) fn invite_refuse(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let inviting = current(&w.shared)?;
    if !inviting.invitation.refuse(text(p, "request_id")) {
        return Err(Failure::new("code.expired"));
    }
    Ok(nothing())
}

/// The line another device uses to reach this circle's keeper, if it has one.
fn keeper_line(w: &mut Worker) -> Result<Option<String>, Failure> {
    if let Some(line) = super::keeper::line(&w.shared) {
        return Ok(Some(line));
    }
    let home = w.home();
    let Some(address) = w.profile()?.hub().map(str::to_string) else {
        return Ok(None);
    };
    let secret = hub::secret::newest(&home);
    Ok(HubUrl::parse(&address)
        .ok()
        .zip(secret)
        .map(|(url, secret)| url.with_token(&secret)))
}

fn payload(invite: &str, line: &str, records: &[u8]) -> Vec<u8> {
    let mut e = Enc::new();
    e.array(4)
        .uint(PAYLOAD_VERSION)
        .text(invite)
        .text(line)
        .bytes(records);
    e.finish()
}

fn read_payload(bytes: &[u8]) -> Option<(String, String, Vec<u8>)> {
    let mut d = Dec::new(bytes);
    if d.array().ok()? != 4 || d.uint().ok()? != PAYLOAD_VERSION {
        return None;
    }
    let invite = d.text(kibiina_node::code::MAX_CODE_CHARS).ok()?.to_string();
    let line = d.text(1024).ok()?.to_string();
    let records = d.bytes(FIRST_COPY).ok()?.to_vec();
    d.end().ok()?;
    Some((invite, line, records))
}

pub(crate) fn invite_approve(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let request_id = text(p, "request_id").to_string();
    let inviting = current(&w.shared)?;
    let Some((code, _)) = inviting.invitation.request(&request_id) else {
        return Err(match inviting.invitation.closed() {
            Some(why) => failure_of(PairError::Refused(why)),
            None => Failure::new("code.expired"),
        });
    };
    clear_attention(&w.shared);
    // Nothing is written until the person at the new device has said yes too.
    cx.progress("wait_approval");
    inviting
        .invitation
        .wait_confirmed(&request_id, cx.stop)
        .map_err(failure_of)?;
    let hasher = Suite::default().hasher;
    let device = JoinRequest::from_code(&hasher, &code)
        .map_err(|e| fail::of(&e))?
        .device;
    let prof = w.profile()?;
    // A pairing cut after the device was let in does not add it twice.
    let invite = match prof.invite_again(&code).map_err(|e| fail::of(&e))? {
        Some(again) => again,
        None => prof
            .invite(&code, inviting.role, &[])
            .map_err(|e| fail::of(&e))?,
    };
    sync::changed(w, false, false);
    // So that the keeper lets the new device in before it calls.
    let home = w.home();
    if !road::roads(w.profile()?, &home).is_empty() {
        cx.progress("send");
        let _ = sync::round(w, cx.stop, &|s| cx.progress(s));
    }
    super::keeper::tick(w);
    let line = keeper_line(w)?.unwrap_or_default();
    let mut records = w.profile()?.export().map_err(|e| fail::of(&e))?;
    if records.len() > FIRST_COPY {
        records.clear();
    }
    cx.progress("send");
    inviting
        .invitation
        .deliver(
            &request_id,
            payload(&invite, &line, &records),
            DELIVERY,
            cx.stop,
        )
        // The device is listed by now, so say that rather than "no network".
        .map_err(|e| match e {
            PairError::Unreachable | PairError::Lost => Failure::new("code.not_delivered"),
            other => failure_of(other),
        })?;
    sync::changed(w, false, false);
    Ok(Json::obj([("device_id", Json::str(device.to_hex()))]))
}

/// The joiner's side, as the network threads see it.
struct Ui<'a> {
    cx: &'a Cx<'a>,
    joining: Arc<Joining>,
}

impl Joiner for Ui<'_> {
    fn connected(&self) {
        self.joining.connected.store(true, Ordering::SeqCst);
        self.cx.shared.event(
            "pair.check_number",
            Json::obj([
                ("for", Json::Int(self.joining.for_id)),
                ("check_number", Json::str(self.joining.check_number.clone())),
            ]),
        );
    }

    fn answer(&self) -> Option<bool> {
        *held(&self.joining.answer)
    }

    fn cancelled(&self) -> bool {
        self.joining.cancelled.load(Ordering::SeqCst) || self.cx.stop.load(Ordering::SeqCst)
    }
}

pub(crate) fn join_start(w: &mut Worker, cx: &Cx, p: &Json) -> Result<Json, Failure> {
    let code = clean_pasted(text(p, "ticket"));
    if !code.starts_with("kib1-pair-") {
        return Err(Failure::new(if code.starts_with("kib1-") {
            "code.wrong_kind"
        } else {
            "code.damaged"
        }));
    }
    let ticket = Ticket::from_code(&Suite::default().hasher, &code).map_err(|e| fail::of(&e))?;
    let device = name(text(p, "device_name"))?;
    if w.has_circle()? {
        return Err(Failure::new("circle.exists"));
    }
    let prof = w.profile()?;
    prof.rename_before_joining(&device)
        .map_err(|e| fail::of(&e))?;
    let request = prof.join_request_code();
    let secret = prof.channel_secret();
    let joining = Arc::new(Joining {
        for_id: cx.id,
        check_number: prof.join_check_number(),
        connected: AtomicBool::new(false),
        cancelled: AtomicBool::new(false),
        answer: Mutex::new(None),
    });
    *held(&w.shared.joining) = Some(Arc::clone(&joining));
    let result = receive(
        w,
        cx,
        &Dial {
            addresses: &ticket.addresses,
            inviter: ticket.inviter,
            psk: ticket.secret,
            secret,
            request: &request,
        },
        Arc::clone(&joining),
    );
    *held(&w.shared.joining) = None;
    result
}

/// Wait for the answer and take it in.
fn receive(
    w: &mut Worker,
    cx: &Cx,
    dial: &Dial<'_>,
    joining: Arc<Joining>,
) -> Result<Json, Failure> {
    cx.progress("connect");
    let ui = Ui { cx, joining };
    let (bytes, receipt) = pair::join(dial, &ui, Patience::default()).map_err(failure_of)?;
    let (invite, line, records) =
        read_payload(&bytes).ok_or_else(|| Failure::new("code.damaged"))?;
    cx.progress("fetch");
    let hasher = Suite::default().hasher;
    let circle = Invite::from_code(&hasher, &invite)
        .map_err(|e| fail::of(&e))?
        .tag;
    let home = w.home();
    let prof = w.profile()?;
    prof.join(&invite, None).map_err(|e| fail::of(&e))?;
    // From here the device is in. What follows also arrives by sync, so a
    // failure is logged and not reported as a failed join.
    cx.progress("check");
    if !records.is_empty()
        && let Err(e) = prof.import(&records)
    {
        eprintln!("kibiina-engine: the first copy did not read: {e}");
    }
    receipt.done();
    if !line.is_empty()
        && let Err(f) = super::keeper::use_line(prof, &home, &line)
    {
        eprintln!(
            "kibiina-engine: the keeper's line was not taken: {}",
            f.code
        );
    }
    sync::changed(w, true, true);
    Ok(Json::obj([("circle_name", Json::Str(circle))]))
}

fn joining(shared: &Shared) -> Option<Arc<Joining>> {
    held(&shared.joining).clone()
}

pub(crate) fn join_confirm(w: &mut Worker, p: &Json) -> Result<Json, Failure> {
    let target = super::number(p, "target");
    let join = joining(&w.shared)
        .filter(|j| target == u64::try_from(j.for_id).ok())
        .ok_or_else(|| Failure::with("request.bad_params", "param", Json::str("target")))?;
    *held(&join.answer) = Some(flag(p, "same") == Some(true));
    Ok(nothing())
}

pub(crate) fn join_state(w: &mut Worker) -> Result<Json, Failure> {
    let join = joining(&w.shared);
    let mut out = vec![("waiting".to_string(), Json::Bool(join.is_some()))];
    if let Some(j) = join.filter(|j| j.connected.load(Ordering::SeqCst)) {
        out.push((
            "check_number".to_string(),
            Json::str(j.check_number.clone()),
        ));
    }
    Ok(Json::Obj(out))
}

pub(crate) fn join_cancel(w: &mut Worker) -> Result<Json, Failure> {
    if let Some(j) = joining(&w.shared) {
        j.cancelled.store(true, Ordering::SeqCst);
    }
    Ok(nothing())
}
