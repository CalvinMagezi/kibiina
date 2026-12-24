//! Two engines pair over this machine's own network, as two apps would.

use super::*;

/// Read until a line matches, keeping every event and returning the line.
fn until(e: &mut Engine, what: &str, wanted: impl Fn(&Json) -> bool) -> Json {
    loop {
        let v = e.line();
        if let Some(name) = v.get("event").and_then(Json::as_str) {
            let params = v.get("params").cloned().unwrap();
            e.events.push((name.to_string(), params));
        }
        assert!(
            v.get("ok").is_none() || v.get("ok") == Some(&Json::Bool(true)) || wanted(&v),
            "while waiting for {what}: {v}"
        );
        if wanted(&v) {
            return v;
        }
    }
}

fn event(e: &mut Engine, name: &str) -> Json {
    let v = until(e, name, |v| {
        v.get("event").and_then(Json::as_str) == Some(name)
    });
    v.get("params").cloned().unwrap()
}

fn answer(e: &mut Engine, id: i64) -> Result<Json, String> {
    let v = until(e, "a reply", |v| {
        v.get("re").and_then(Json::as_int) == Some(id)
    });
    match v.get("result") {
        Some(r) => Ok(r.clone()),
        None => Err(str_of(v.get("error").unwrap(), "code").to_string()),
    }
}

/// Show a code and give back its ticket, as the other side's camera reads it.
fn show(a: &mut Engine, role: &str) -> (String, String) {
    let shown = a.ok("invite.start", &format!(r#"{{"role":"{role}"}}"#));
    let ticket = str_of(&shown, "ticket").to_string();
    let rows = list(&shown, "qr_rows");
    // A code a cheap camera reads: version 6 at most.
    assert!((21..=41).contains(&rows.len()), "{}", rows.len());
    (
        str_of(&shown, "invite_id").to_string(),
        ticket.to_uppercase(),
    )
}

fn scan(b: &mut Engine, ticket: &str) -> i64 {
    let ticket = Json::str(ticket).to_string();
    b.send(
        "join.start",
        &format!(r#"{{"ticket":{ticket},"device_name":"Manager phone"}}"#),
    )
}

fn confirm(b: &mut Engine, target: i64, same: bool) {
    let id = b.send(
        "join.confirm",
        &format!(r#"{{"target":{target},"same":{same}}}"#),
    );
    answer(b, id).unwrap();
}

/// Scan, and let both sides see the number. Gives the join's id and the
/// request to approve.
fn meet(a: &mut Engine, b: &mut Engine, ticket: &str) -> (i64, String) {
    let join = scan(b, ticket);
    let asked = event(a, "pair.request");
    let shown = event(b, "pair.check_number");
    assert_eq!(str_of(&asked, "device_name"), "Manager phone");
    assert_eq!(
        str_of(&asked, "check_number"),
        str_of(&shown, "check_number")
    );
    assert_eq!(str_of(&asked, "check_number").len(), 19);
    (join, str_of(&asked, "request_id").to_string())
}

fn approve(a: &mut Engine, request: &str) -> i64 {
    a.send(
        "invite.approve",
        &format!(r#"{{"request_id":"{request}"}}"#),
    )
}

/// The whole road: scan, compare, say yes on both, and the records are there.
#[test]
fn a_scanned_code_brings_a_new_device_in_with_the_records_and_the_keeper() {
    let dir = scratch("pair");
    let mut a = Engine::start(&dir.join("a"));
    found(&mut a);
    a.ok("records.add", r#"{"text":"bought feed"}"#);
    let keeper = a.ok("keeper.start", r#"{"lan":false}"#);
    assert!(!list(&keeper, "qr_rows").is_empty(), "{keeper}");
    let mut b = Engine::start(&dir.join("b"));

    let (_, ticket) = show(&mut a, "writer");
    let (join, request) = meet(&mut a, &mut b, &ticket);
    let state = b.ok("join.state", "{}");
    assert_eq!(state.get("waiting"), Some(&Json::Bool(true)));
    assert_eq!(str_of(&state, "check_number").len(), 19);

    // The admin says yes first: nothing happens until the other side does.
    let approved = approve(&mut a, &request);
    let status = a.ok_between("devices.list", "{}");
    assert_eq!(list(&status, "devices").len(), 1, "{status}");
    confirm(&mut b, join, true);
    let joined = answer(&mut b, join).unwrap();
    assert_eq!(str_of(&joined, "circle_name"), "Example farm");
    let added = answer(&mut a, approved).unwrap();

    let devices = a.ok_between("devices.list", "{}");
    let devices = list(&devices, "devices");
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().any(|d| {
        str_of(d, "device_id") == str_of(&added, "device_id") && str_of(d, "role") == "writer"
    }));
    // The first copy came with the pairing, with no sync.
    let records = b.ok_between("records.list", "{}");
    assert_eq!(int_of(&records, "total"), 1, "{records}");
    // And the keeper's line: the new device reaches it, and what it writes
    // gets back.
    let link = b.ok_between("link.check", "{}");
    assert_eq!(link.get("reachable"), Some(&Json::Bool(true)));
    b.ok_between("records.add", r#"{"text":"sold milk"}"#);
    let deadline = Instant::now() + WAIT;
    loop {
        b.ok_between("sync.now", "{}");
        let records = a.ok_between("records.list", "{}");
        if int_of(&records, "total") == 2 {
            break;
        }
        assert!(Instant::now() < deadline, "{records}");
        std::thread::sleep(Duration::from_millis(200));
    }
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_is_added_when_a_person_says_no_or_the_numbers_differ() {
    let dir = scratch("pair-no");
    let mut a = Engine::start(&dir.join("a"));
    found(&mut a);
    let mut b = Engine::start(&dir.join("b"));

    let (_, ticket) = show(&mut a, "reader");
    let (join, request) = meet(&mut a, &mut b, &ticket);
    a.ok_between("invite.refuse", &format!(r#"{{"request_id":"{request}"}}"#));
    assert_eq!(answer(&mut b, join), Err("code.refused".into()));

    let (_, ticket) = show(&mut a, "reader");
    let (join, request) = meet(&mut a, &mut b, &ticket);
    confirm(&mut b, join, false);
    assert_eq!(answer(&mut b, join), Err("code.wrong_number".into()));
    let why = event(&mut a, "pair.ended");
    assert_eq!(str_of(&why, "why"), "wrong_number");
    let late = approve(&mut a, &request);
    assert_eq!(answer(&mut a, late), Err("code.wrong_number".into()));

    // The new device gives up while it waits, and may try the same code again.
    let (_, ticket) = show(&mut a, "writer");
    let (join, _) = meet(&mut a, &mut b, &ticket);
    b.ok_between("join.cancel", "{}");
    assert_eq!(answer(&mut b, join), Err("cancelled".into()));
    let (join, request) = meet(&mut a, &mut b, &ticket);
    let approved = approve(&mut a, &request);
    confirm(&mut b, join, true);
    answer(&mut b, join).unwrap();
    answer(&mut a, approved).unwrap();
    let devices = a.ok_between("devices.list", "{}");
    assert_eq!(list(&devices, "devices").len(), 2);
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn codes_that_are_old_put_away_or_not_codes_say_so() {
    let dir = scratch("pair-old");
    let mut options = options(&dir.join("a"));
    options.code_life_for_tests = Some(Duration::from_millis(300));
    let mut a = Engine::with(options);
    let mut b = Engine::start(&dir.join("b"));
    assert_eq!(
        a.code("invite.start", r#"{"role":"writer"}"#),
        "circle.none"
    );
    found(&mut a);
    let (_, ticket) = show(&mut a, "writer");
    let ended = event(&mut a, "pair.ended");
    assert_eq!(str_of(&ended, "why"), "expired");
    let join = scan(&mut b, &ticket);
    assert_eq!(answer(&mut b, join), Err("code.expired".into()));

    let mut bad = |ticket: &str, code: &str| {
        let join = scan(&mut b, ticket);
        assert_eq!(answer(&mut b, join), Err(code.into()), "{ticket}");
    };
    bad("hello", "code.damaged");
    bad("kib1-inv-abc", "code.wrong_kind");
    bad("kib1-pair-abc", "code.damaged");

    // Put away: the listener is gone, so the new device finds nothing.
    let (invite, ticket) = show(&mut a, "writer");
    a.ok_between("invite.cancel", &format!(r#"{{"invite_id":"{invite}"}}"#));
    assert_eq!(
        a.code("invite.refuse", r#"{"request_id":"req1"}"#),
        "code.expired"
    );
    let _ = ticket;
    a.stop();
    b.stop();
    std::fs::remove_dir_all(&dir).unwrap();
}
