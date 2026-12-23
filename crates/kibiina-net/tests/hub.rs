//! The hub and its client, over real sockets on loopback.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

use common::*;
use kibiina_net::auth::{self, Covered};
use kibiina_net::{HttpStore, Hub, HubConfig, Retry};
use kibiina_sync::BlindStore;

#[test]
fn write_once_read_and_list() {
    let t = Tmp::new("basic");
    let h = hub(t.path("store"));
    let c = client(h.addr());
    let (a, b) = (name(1), name(2));
    assert_eq!(c.get(&a).unwrap(), None);
    assert!(c.put_if_absent(&a, b"first").unwrap());
    assert!(
        !c.put_if_absent(&a, b"second").unwrap(),
        "a taken name is never replaced"
    );
    assert_eq!(c.get(&a).unwrap().unwrap(), b"first");
    assert!(c.put_if_absent(&b, b"other").unwrap());
    assert_eq!(
        c.list("0123456789abcdef/").unwrap(),
        vec![a.clone(), b.clone()]
    );
    assert_eq!(
        c.list("0123456789abcdef/fedcba9876543210/0000000000000002")
            .unwrap(),
        vec![b]
    );
    assert_eq!(c.list("ffffffffffffffff/").unwrap(), Vec::<String>::new());
    // The files on disk are exactly what was written.
    assert_eq!(std::fs::read(t.path("store").join(&a)).unwrap(), b"first");
    // Names that break the rules never leave the client.
    assert!(c.put_if_absent("../x", b"x").is_err());
    assert!(c.get("A/B").is_err());
    assert!(c.list("../").is_err());
}

#[test]
fn a_big_object_goes_in_pieces_and_comes_back_whole() {
    let t = Tmp::new("big");
    let h = hub(t.path("store"));
    let mut retry = Retry::instant();
    retry.piece = 10_000;
    let c = HttpStore::with_retry(url(h.addr()), TOKEN, retry);
    let data = bytes(95_000, 7);
    assert!(c.put_if_absent(&name(9), &data).unwrap());
    assert_eq!(c.get(&name(9)).unwrap().unwrap(), data);
    // No staging file is left behind, and the quota counts the bytes once.
    let hidden: Vec<_> = std::fs::read_dir(t.path("store"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "left over: {hidden:?}");
    assert_eq!(h.used(), data.len() as u64);
}

#[test]
fn a_cut_upload_resumes_from_where_it_stopped() {
    let t = Tmp::new("resume-up");
    let h = hub(t.path("store"));
    // The first three connections die after carrying 30 KB, 25 KB and 40 KB
    // toward the hub. A 200 KB object in 20 KB pieces still arrives whole.
    let flaky = Flaky::start(h.addr(), vec![30_000, 25_000, 40_000], vec![]);
    let mut retry = Retry::instant();
    retry.piece = 20_000;
    let c = HttpStore::with_retry(url(flaky.addr), TOKEN, retry);
    let data = bytes(200_000, 3);
    assert!(c.put_if_absent(&name(5), &data).unwrap());
    assert_eq!(std::fs::read(t.path("store").join(name(5))).unwrap(), data);
    let s = c.stats().snapshot();
    // Each cut cost a new connection (some were noticed at once and replaced
    // without a pause, which is not counted as a retry).
    assert!(
        flaky.connections.load(std::sync::atomic::Ordering::SeqCst) >= 4,
        "the cuts were felt: {s:?}"
    );
    // Resuming means little is sent twice: at most the pieces that were cut.
    assert!(
        s.sent < data.len() as u64 + 3 * 20_000 + 20_000,
        "sent {} for {} bytes",
        s.sent,
        data.len()
    );
    assert_eq!(h.used(), data.len() as u64);
}

#[test]
fn a_cut_download_continues_with_a_range() {
    let t = Tmp::new("resume-down");
    let h = hub(t.path("store"));
    let data = bytes(300_000, 11);
    assert!(client(h.addr()).put_if_absent(&name(6), &data).unwrap());
    // Answers are cut after 100 KB, 80 KB and 120 KB.
    let flaky = Flaky::start(h.addr(), vec![], vec![100_000, 80_000, 120_000]);
    let c = HttpStore::with_retry(url(flaky.addr), TOKEN, Retry::instant());
    assert_eq!(c.get(&name(6)).unwrap().unwrap(), data);
    let s = c.stats().snapshot();
    assert!(s.retries >= 2, "{s:?}");
    // Not three whole copies: each try carried on from the byte it had.
    assert!(
        s.received < data.len() as u64 + 40_000,
        "received {} for {} bytes",
        s.received,
        data.len()
    );
}

#[test]
fn a_listing_that_has_not_changed_costs_almost_nothing() {
    let t = Tmp::new("etag");
    let h = hub(t.path("store"));
    let c = client(h.addr());
    for i in 1..=40 {
        c.put_if_absent(&name(i), b"x").unwrap();
    }
    let first = c.list("0123456789abcdef/").unwrap();
    assert_eq!(first.len(), 40);
    let before = c.stats().snapshot();
    let second = c.list("0123456789abcdef/").unwrap();
    let after = c.stats().snapshot();
    assert_eq!(first, second);
    let cost = (after.sent - before.sent) + (after.received - before.received);
    assert!(cost < 600, "an unchanged poll cost {cost} bytes");
    // A new name changes the answer.
    c.put_if_absent(&name(41), b"x").unwrap();
    assert_eq!(c.list("0123456789abcdef/").unwrap().len(), 41);
}

#[test]
fn the_quota_stops_writes_and_gives_room_back_when_a_write_fails() {
    let t = Tmp::new("quota");
    let h = hub_with(t.path("store"), |c| c.max_bytes = 1000);
    let c = client(h.addr());
    assert!(c.put_if_absent(&name(1), &bytes(600, 1)).unwrap());
    let e = c
        .put_if_absent(&name(2), &bytes(600, 2))
        .unwrap_err()
        .to_string();
    assert!(e.contains("full"), "{e}");
    assert_eq!(h.used(), 600);
    // A taken name does not eat quota.
    assert!(!c.put_if_absent(&name(1), &bytes(600, 9)).unwrap());
    assert_eq!(h.used(), 600);
    // What fits still goes in.
    assert!(c.put_if_absent(&name(3), &bytes(300, 3)).unwrap());
    // The count survives a restart, because it is read from the folder.
    drop(h);
    let h2 = hub_with(t.path("store"), |c| c.max_bytes = 1000);
    assert_eq!(h2.used(), 900);
    let (used, max) = client(h2.addr()).status().unwrap();
    assert_eq!((used, max), (900, 1000));
}

#[test]
fn many_pieces_in_flight_cannot_pass_the_quota() {
    let t = Tmp::new("quota-race");
    let h = hub_with(t.path("store"), |c| c.max_bytes = 50_000);
    let addr = h.addr();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            std::thread::spawn(move || {
                let c = client(addr);
                c.put_if_absent(&name(100 + i), &bytes(20_000, i as u8))
                    .is_ok()
            })
        })
        .collect();
    let ok = handles
        .into_iter()
        .map(|j| j.join().unwrap())
        .filter(|x| *x)
        .count();
    assert!(ok <= 2, "{ok} writes of 20 KB passed a 50 KB quota");
    assert!(h.used() <= 50_000);
    let on_disk: u64 = std::fs::read_dir(t.path("store").join("0123456789abcdef/fedcba9876543210"))
        .map(|d| d.flatten().map(|e| e.metadata().unwrap().len()).sum())
        .unwrap_or(0);
    assert_eq!(on_disk, h.used());
}

#[test]
fn no_proof_no_service() {
    let t = Tmp::new("auth");
    let h = hub(t.path("store"));
    let a = h.addr();
    // Nothing at all.
    let r = raw_bytes(
        a,
        format!("GET /?list= HTTP/1.1\r\nhost: {a}\r\n\r\n").as_bytes(),
    );
    assert_eq!(r.code, 401);
    // The wrong token.
    let r = signed_with(
        a,
        "another-token-0123456789",
        "GET",
        "/?list=",
        &Covered::default(),
        &[],
        b"",
    );
    assert_eq!(r.code, 401);
    // The right token, but a request tampered after proving: another name.
    let body = b"abc";
    let cov = put_cov(body);
    let r = signed(a, "PUT", "/aa/bb", &cov, &[("if-none-match", "*")], body);
    assert_eq!(r.code, 201);
    let key = auth::derive_key(TOKEN);
    let proof = auth::header_value(&key, "GET", "/aa/bb", &Covered::default());
    let r = raw_bytes(
        a,
        format!("GET /aa/cc HTTP/1.1\r\nhost: {a}\r\nauthorization: {proof}\r\n\r\n").as_bytes(),
    );
    assert_eq!(r.code, 401, "a proof for one name does not open another");
    // A body that does not match the digest the proof covers is refused and kept out.
    let mut bad = put_cov(b"abc");
    bad.content_length = Some(3);
    let r = signed(a, "PUT", "/aa/dd", &bad, &[("if-none-match", "*")], b"abd");
    assert_eq!(r.code, 422);
    assert!(!t.path("store").join("aa/dd").exists());
    // The plain browser token is taken on loopback, and gets the same answers.
    let r = raw_bytes(
        a,
        format!("GET /aa/bb HTTP/1.1\r\nhost: {a}\r\nauthorization: Bearer {TOKEN}\r\n\r\n")
            .as_bytes(),
    );
    assert_eq!((r.code, r.body.as_slice()), (200, &b"abc"[..]));
}

#[test]
fn off_loopback_the_plain_token_is_refused_unless_asked_for() {
    let t = Tmp::new("bearer");
    let mut cfg = quiet(HubConfig::new(t.path("store"), TOKEN));
    cfg.log = std::sync::Arc::new(|_| {});
    let h = Hub::bind("0.0.0.0:0".parse().unwrap(), cfg)
        .unwrap()
        .spawn();
    let a: std::net::SocketAddr = format!("127.0.0.1:{}", h.addr().port()).parse().unwrap();
    let bearer =
        format!("GET /?status HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {TOKEN}\r\n\r\n");
    assert_eq!(raw_bytes(a, bearer.as_bytes()).code, 401);
    // The proof works, and any Host is fine because the proof is the lock.
    let r = signed(a, "GET", "/?status", &Covered::default(), &[], b"");
    assert_eq!(r.code, 200);
    drop(h);
    let mut cfg = quiet(HubConfig::new(t.path("store"), TOKEN));
    cfg.allow_bearer = true;
    let h = Hub::bind("0.0.0.0:0".parse().unwrap(), cfg)
        .unwrap()
        .spawn();
    let a: std::net::SocketAddr = format!("127.0.0.1:{}", h.addr().port()).parse().unwrap();
    assert_eq!(raw_bytes(a, bearer.as_bytes()).code, 200);
}

#[test]
fn a_short_token_is_refused_at_start() {
    let t = Tmp::new("short");
    let cfg = quiet(HubConfig::new(t.path("store"), "short"));
    assert!(Hub::bind("127.0.0.1:0".parse().unwrap(), cfg).is_err());
}

#[test]
fn web_pages_and_rebinding_get_nothing() {
    let t = Tmp::new("web");
    let h = hub(t.path("store"));
    let a = h.addr();
    // A page in a browser sends Origin. Even with a valid proof it is refused.
    let r = signed(
        a,
        "GET",
        "/?status",
        &Covered::default(),
        &[("origin", "https://evil.example")],
        b"",
    );
    assert_eq!(r.code, 403);
    // A rebinding attack arrives with its own Host.
    let key = auth::derive_key(TOKEN);
    let proof = auth::header_value(&key, "GET", "/?status", &Covered::default());
    let r = raw_bytes(
        a,
        format!("GET /?status HTTP/1.1\r\nhost: evil.example\r\nauthorization: {proof}\r\n\r\n")
            .as_bytes(),
    );
    assert_eq!(r.code, 403);
    // A name we were told about is allowed.
    drop(h);
    let h = hub_with(t.path("store"), |c| {
        c.allowed_hosts = vec!["hub.example".into()]
    });
    let a = h.addr();
    let r = raw_bytes(
        a,
        format!(
            "GET /?status HTTP/1.1\r\nhost: hub.example:8787\r\nauthorization: {proof}\r\n\r\n"
        )
        .as_bytes(),
    );
    assert_eq!(r.code, 200);
}

/// G-138, G-143. A tunnel, a VPN or one carrier address is shared by many
/// people. A stranger's wrong tries must not close the door on the rest.
#[test]
fn wrong_tokens_do_not_shut_out_the_right_one_on_the_same_address() {
    let t = Tmp::new("no-lockout");
    let h = hub(t.path("store"));
    let a = h.addr();
    for _ in 0..11 {
        let r = signed_with(
            a,
            "wrong-token-0123456789",
            "GET",
            "/?status",
            &Covered::default(),
            &[],
            b"",
        );
        assert_eq!(r.code, 401);
    }
    let r = signed(a, "GET", "/?status", &Covered::default(), &[], b"");
    assert_eq!(r.code, 200);
}

#[test]
fn bad_requests_get_short_answers_and_store_nothing() {
    let t = Tmp::new("bad");
    let h = hub(t.path("store"));
    let a = h.addr();
    let put = |target: &str, cov: &Covered, extra: &[(&str, &str)], body: &[u8]| {
        signed(a, "PUT", target, cov, extra, body)
    };
    let body = b"abc";
    let cov = put_cov(body);
    // Names outside the rules, including a path out of the folder.
    for bad in ["/..%2Fx", "/a/../b", "/.hidden", "/A", "/a//b", "/a%00b"] {
        let r = put(bad, &cov, &[("if-none-match", "*")], body);
        assert_eq!(r.code, 400, "{bad}");
    }
    // Overwrite is not a thing the contract has.
    assert_eq!(put("/ok/name", &cov, &[], body).code, 400);
    assert_eq!(
        put("/ok/name", &cov, &[("if-none-match", "\"x\"")], body).code,
        400
    );
    // No digest from a proved client.
    let mut no_sha = cov.clone();
    no_sha.sha256 = None;
    assert_eq!(
        put("/ok/name", &no_sha, &[("if-none-match", "*")], body).code,
        400
    );
    // Too big: refused from the head, without reading the body.
    let mut huge = cov.clone();
    huge.content_length = Some(kibiina_net::MAX_OBJECT + 1);
    assert_eq!(
        put("/ok/name", &huge, &[("if-none-match", "*")], b"").code,
        413
    );
    // A pieced upload that does not fit its own total.
    let mut off = cov.clone();
    off.total = Some(10);
    off.offset = Some(9);
    assert_eq!(
        put("/ok/name", &off, &[("if-none-match", "*")], body).code,
        400
    );
    // Chunked bodies are not read.
    let r = put(
        "/ok/name",
        &cov,
        &[("if-none-match", "*"), ("transfer-encoding", "chunked")],
        body,
    );
    assert_eq!(r.code, 411);
    // Verbs we do not have.
    assert_eq!(
        signed(a, "DELETE", "/ok/name", &Covered::default(), &[], b"").code,
        405
    );
    assert_eq!(
        signed(a, "POST", "/ok/name", &Covered::default(), &[], b"").code,
        405
    );
    // A listing prefix that tries to climb.
    assert_eq!(
        signed(a, "GET", "/?list=../", &Covered::default(), &[], b"").code,
        400
    );
    assert_eq!(
        signed(a, "GET", "/?list=a/../b", &Covered::default(), &[], b"").code,
        400
    );
    // Nothing was stored by any of that.
    assert_eq!(h.used(), 0);
    let left: Vec<_> = std::fs::read_dir(t.path("store"))
        .unwrap()
        .flatten()
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_huge_head_and_a_garbage_head_are_cut_off() {
    let t = Tmp::new("head");
    let h = hub(t.path("store"));
    let a = h.addr();
    let mut big = b"GET / HTTP/1.1\r\nx: ".to_vec();
    big.extend(std::iter::repeat_n(b'a', 20_000));
    big.extend(b"\r\n\r\n");
    assert_eq!(raw_bytes(a, &big).code, 400);
    assert_eq!(raw_bytes(a, b"GET /\r\n\r\n").code, 400);
    assert_eq!(raw_bytes(a, b"GET / HTTP/1.0\r\n\r\n").code, 400);
    let mut s = TcpStream::connect(a).unwrap();
    s.write_all(&[0xff, 0xfe, b'\r', b'\n', b'\r', b'\n'])
        .unwrap();
    assert_eq!(read_answer(&mut s).code, 400);
}

#[test]
fn a_slow_client_does_not_hold_a_connection() {
    let t = Tmp::new("slow");
    let h = hub_with(t.path("store"), |c| {
        c.head_timeout = Duration::from_millis(300)
    });
    let mut s = TcpStream::connect(h.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(b"GET /?sta").unwrap(); // and then nothing
    let mut buf = Vec::new();
    let started = std::time::Instant::now();
    let _ = s.read_to_end(&mut buf); // the hub hangs up
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "held for {:?}",
        started.elapsed()
    );
}

const STATUS: &[u8] = b"GET /?status HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";

/// A connection that has proved itself and is kept open.
fn proved(addr: std::net::SocketAddr) -> TcpStream {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let key = auth::derive_key(TOKEN);
    let proof = auth::header_value(&key, "GET", "/?status", &Covered::default());
    let request =
        format!("GET /?status HTTP/1.1\r\nhost: 127.0.0.1\r\nauthorization: {proof}\r\n\r\n");
    s.write_all(request.as_bytes()).unwrap();
    s
}

/// True when the hub hung up on a connection that said nothing.
fn hung_up(s: &mut TcpStream, within: Duration) -> bool {
    s.set_read_timeout(Some(within)).unwrap();
    matches!(s.read(&mut [0u8; 1]), Ok(0))
}

#[test]
fn a_full_hub_tells_a_proved_caller_to_wait() {
    let t = Tmp::new("conns");
    let h = hub_with(t.path("store"), |c| c.max_connections = 3);
    let mut held: Vec<TcpStream> = (0..3).map(|_| proved(h.addr())).collect();
    for s in &mut held {
        assert_eq!(read_answer(s).code, 200);
    }
    assert_eq!(read_answer(&mut proved(h.addr())).code, 503);
    drop(held);
}

/// G-595: callers that say nothing fill only the waiting room, and the oldest
/// of them makes way, so they never keep a real device out.
#[test]
fn silent_callers_do_not_keep_a_real_one_out() {
    let t = Tmp::new("silent");
    let h = hub_with(t.path("store"), |c| c.max_connections = 3);
    let mut held: Vec<TcpStream> = (0..3)
        .map(|_| TcpStream::connect(h.addr()).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    for _ in 0..5 {
        assert_eq!(read_answer(&mut proved(h.addr())).code, 200);
    }
    // More silent ones push out the first.
    let _more = TcpStream::connect(h.addr()).unwrap();
    assert!(hung_up(&mut held[0], Duration::from_secs(2)));
}

/// G-224: one device on the network, or one tunnel, must not hold every slot,
/// and a device that shares its address still gets in.
#[test]
fn one_address_cannot_take_every_slot_and_shuts_nobody_out() {
    let t = Tmp::new("per-address");
    let mut cfg = quiet(HubConfig::new(t.path("store"), TOKEN));
    cfg.max_connections = 8;
    cfg.max_per_address = 2;
    // Not loopback only, so the limit applies (the peer is this machine).
    let h = Hub::bind("0.0.0.0:0".parse().unwrap(), cfg)
        .unwrap()
        .spawn();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], h.addr().port()));
    let mut held: Vec<TcpStream> = (0..2).map(|_| TcpStream::connect(addr).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(100));
    // A third from the same address takes the oldest one's place.
    let mut extra = proved(addr);
    assert_eq!(read_answer(&mut extra).code, 200);
    assert!(hung_up(&mut held[0], Duration::from_secs(2)));
    // Proved connections from one address are capped too, newest first.
    let mut second = proved(addr);
    assert_eq!(read_answer(&mut second).code, 200);
    assert_eq!(read_answer(&mut proved(addr)).code, 200);
    assert!(hung_up(&mut extra, Duration::from_secs(2)));
    let _ = second.write_all(STATUS);
}

#[test]
fn a_hub_on_loopback_does_not_limit_an_address() {
    let t = Tmp::new("per-address-loop");
    let h = hub_with(t.path("store"), |c| {
        c.max_per_address = 1;
        c.max_connections = 8;
    });
    let held: Vec<TcpStream> = (0..4)
        .map(|_| TcpStream::connect(h.addr()).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let mut s = TcpStream::connect(h.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s.write_all(b"GET /?status HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: x\r\n\r\n")
        .unwrap();
    assert_ne!(read_answer(&mut s).code, 503);
    drop(held);
}

#[test]
fn half_sent_uploads_are_dropped_after_their_time() {
    let t = Tmp::new("sweep");
    let store = t.path("store");
    std::fs::create_dir_all(&store).unwrap();
    let old = store.join(".part-aaaa");
    let fresh = store.join(".part-bbbb");
    std::fs::write(&old, bytes(100, 1)).unwrap();
    std::fs::write(&fresh, bytes(50, 2)).unwrap();
    let f = std::fs::OpenOptions::new().write(true).open(&old).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(2 * 3600))
        .unwrap();
    // Windows does not let a name go while the file is still open.
    drop(f);
    let h = hub(store.clone());
    assert!(!old.exists());
    assert!(fresh.exists());
    assert_eq!(h.used(), 50);
}

#[test]
fn a_hub_that_lies_in_a_listing_is_not_believed() {
    // Something that is not a hub answers with a path that climbs.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let body = br#"["ok/name","../../etc/passwd"]"#;
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(body);
        }
    });
    let c = HttpStore::with_retry(url(addr), TOKEN, Retry::instant());
    assert!(c.list("ok/").is_err());
}

#[test]
fn an_unreachable_hub_gives_up_in_plain_words() {
    // A port nobody listens on.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let mut retry = Retry::instant();
    retry.attempts = 3;
    let c = HttpStore::with_retry(url(addr), TOKEN, retry);
    let e = c.list("aa/").unwrap_err().to_string();
    assert!(
        e.contains("cannot reach the hub") && e.contains("Nothing is lost"),
        "{e}"
    );
    assert_eq!(c.stats().snapshot().retries, 2);
}

/// G-283: a person on a link that is down is told, on every wait, that the
/// hub is not answering and how many tries are left. Before this the client
/// slept in silence for half a minute.
#[test]
fn a_hub_that_does_not_answer_is_said_on_every_wait() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    let mut retry = Retry::instant();
    retry.attempts = 4;
    let said = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = said.clone();
    let c =
        HttpStore::with_retry(url(addr), TOKEN, retry).with_notice(std::sync::Arc::new(move |m| {
            sink.lock().unwrap().push(m.to_string())
        }));
    assert!(c.list("aa/").is_err());
    let said = said.lock().unwrap();
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(
        said[0].contains("slow or out of reach")
            && said[0].contains("cannot reach the hub")
            && said[0].contains("try 2 of up to 4"),
        "{}",
        said[0]
    );
    assert!(said[2].contains("try 4 of up to 4"), "{}", said[2]);
    // The long advice stays in the final error, not in each wait.
    assert!(!said[0].contains("Nothing is lost"), "{}", said[0]);
}

#[test]
fn the_wrong_token_is_said_plainly_and_not_retried() {
    let t = Tmp::new("wrongtok");
    let h = hub(t.path("store"));
    let c = HttpStore::with_retry(url(h.addr()), "not-the-token-0123456789", Retry::instant());
    let e = c.list("aa/").unwrap_err().to_string();
    assert!(e.contains("did not accept this device's token"), "{e}");
    assert_eq!(c.stats().snapshot().requests, 1);
}

/// A hub whose folder refuses hard links (Android, Termux, G-270): the name is
/// given by a claim and a rename, and the answers do not change.
#[test]
fn a_hub_without_hard_links_writes_once_and_keeps_the_first() {
    let t = Tmp::new("nolinks");
    let h = hub_with(t.path("store"), |c| c.use_links = false);
    let mut retry = Retry::instant();
    retry.piece = 10_000;
    let c = HttpStore::with_retry(url(h.addr()), TOKEN, retry);
    let a = name(1);
    assert!(c.put_if_absent(&a, b"first").unwrap());
    assert!(!c.put_if_absent(&a, b"second").unwrap());
    assert_eq!(c.get(&a).unwrap().unwrap(), b"first");
    // A big object goes in pieces and is named once the last one lands.
    let data = bytes(95_000, 3);
    assert!(c.put_if_absent(&name(2), &data).unwrap());
    assert_eq!(c.get(&name(2)).unwrap().unwrap(), data);
    assert!(!c.put_if_absent(&name(2), b"other").unwrap());
    assert_eq!(c.get(&name(2)).unwrap().unwrap(), data);
    let hidden: Vec<_> = std::fs::read_dir(t.path("store"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "no staging file is left: {hidden:?}");
}

#[test]
fn two_writers_cannot_both_win_one_name_without_hard_links() {
    for round in 0..5u64 {
        let t = Tmp::new("nolinks-race");
        let h = hub_with(t.path("store"), |c| c.use_links = false);
        let addr = h.addr();
        let n = name(100 + round);
        let threads: Vec<_> = (0..8u8)
            .map(|i| {
                let n = n.clone();
                std::thread::spawn(move || {
                    let c = HttpStore::with_retry(url(addr), TOKEN, Retry::instant());
                    let body = vec![i; 2_000 + usize::from(i)];
                    let mut tries = 0;
                    loop {
                        match c.put_if_absent(&n, &body) {
                            Ok(won) => return (won, body),
                            // A loser may be told to send again; it did not win.
                            Err(_) if tries < 5 => tries += 1,
                            Err(e) => panic!("{e}"),
                        }
                    }
                })
            })
            .collect();
        let results: Vec<(bool, Vec<u8>)> =
            threads.into_iter().map(|j| j.join().unwrap()).collect();
        let winners: Vec<_> = results.iter().filter(|(won, _)| *won).collect();
        assert_eq!(winners.len(), 1, "round {round}");
        let c = client(addr);
        assert_eq!(c.get(&n).unwrap().unwrap(), winners[0].1);
    }
}

/// The plain road's wait, and the caps that bound how fast anyone can try: one
/// address holds at most `max_per_address` connections, waiting ones included.
#[test]
fn a_wrong_token_is_answered_only_after_the_wait() {
    let t = Tmp::new("wrong-waits");
    let wait = std::time::Duration::from_millis(400);
    let h = hub_with(t.path("store"), |c| c.fail_delay = wait);
    let start = std::time::Instant::now();
    let r = signed_with(
        h.addr(),
        "wrong-token-0123456789",
        "GET",
        "/?status",
        &Covered::default(),
        &[],
        b"",
    );
    assert_eq!(r.code, 401);
    assert!(start.elapsed() >= wait, "{:?}", start.elapsed());
}

/// G-309: a link that is down ends in an error when the time is up, even with
/// tries left. Before this only the number of tries counted, so a connect or a
/// read that timed out every time kept a phone waiting for minutes.
#[test]
fn a_silent_hub_is_given_up_on_when_the_time_is_up() {
    // Accepts (in the listen queue) and never answers.
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let mut retry = Retry::instant();
    retry.attempts = 100;
    retry.io_timeout = Duration::from_millis(100);
    retry.give_up_after = Duration::from_millis(350);
    let c = HttpStore::with_retry(url(addr), TOKEN, retry);
    let e = c.list("aa/").unwrap_err().to_string();
    assert!(e.contains("Gave up after"), "{e}");
    let tries = c.stats().snapshot().requests;
    assert!((2..10).contains(&tries), "{tries}");
    drop(l);
}

/// G-309: the limit counts time with nothing getting through, not the length of
/// the call. A download that keeps moving through many cuts is finished, however
/// long it has been going.
#[test]
fn a_download_that_keeps_moving_is_not_cut_off_by_the_time_limit() {
    let t = Tmp::new("slow-but-moving");
    let h = hub(t.path("store"));
    let data = bytes(400_000, 13);
    assert!(client(h.addr()).put_if_absent(&name(8), &data).unwrap());
    let flaky = Flaky::start(h.addr(), vec![], vec![50_000; 7]);
    let mut retry = Retry::instant();
    // Each wait is longer than half the limit, so seven of them together are far
    // over it. Only a stall that does not move may count against it.
    retry.base = Duration::from_millis(60);
    retry.max = Duration::from_millis(60);
    retry.give_up_after = Duration::from_millis(100);
    let c = HttpStore::with_retry(url(flaky.addr), TOKEN, retry);
    assert_eq!(c.get(&name(8)).unwrap().unwrap(), data);
    assert!(c.stats().snapshot().retries >= 6);
}
