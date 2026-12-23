//! The secure road (ADR-0023): a hub that talks only to devices on its
//! roster, over a channel a watcher cannot read.

mod common;

use common::*;
use kibiina_net::{Hub, HubConfig, HubUrl, Level, Link, Retry};
use kibiina_sync::BlindStore;
use std::time::Duration;

/// A hub on the secure road only, with a roster that already has `admin`.
fn secure_hub(t: &Tmp, s: &Secure, admin: [u8; 32]) -> kibiina_net::HubHandle {
    s.roster
        .replace(None, 1, vec![(admin, Level::Admin)])
        .unwrap();
    hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
    })
}

#[test]
fn a_device_on_the_roster_stores_lists_and_reads() {
    let t = Tmp::new("sec-basic");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    let c = s.client(h.addr(), secret);
    let data = bytes(70_000, 9);
    assert!(c.put_if_absent(&name(1), &data).unwrap());
    assert!(!c.put_if_absent(&name(1), &data).unwrap());
    assert_eq!(c.get(&name(1)).unwrap().unwrap(), data);
    assert_eq!(c.list("0123456789abcdef/").unwrap(), vec![name(1)]);
    // A big object goes in pieces over the same channel, and arrives whole.
    let big = bytes(600_000, 4);
    assert!(c.put_if_absent(&name(2), &big).unwrap());
    assert_eq!(c.get(&name(2)).unwrap().unwrap(), big);
    assert_eq!(h.used(), (data.len() + big.len()) as u64);
}

#[test]
fn a_watcher_on_the_wifi_sees_no_names_and_no_bytes() {
    let t = Tmp::new("sec-watch");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    let watcher = Flaky::start(h.addr(), vec![], vec![]);
    let c = s.client(watcher.addr, secret);
    let data = b"MARKER-bytes-that-must-not-show-on-the-road".repeat(50);
    c.put_if_absent(&name(7), &data).unwrap();
    c.list("0123456789abcdef/").unwrap();
    let seen = watcher.seen.lock().unwrap().clone();
    assert!(seen.len() > data.len());
    for needle in [
        b"MARKER".as_slice(),
        b"fedcba9876543210",
        b"PUT ",
        b"HTTP/1.1",
        b"kibiina",
    ] {
        assert!(
            !seen.windows(needle.len()).any(|w| w == needle),
            "{:?} was visible on the road",
            String::from_utf8_lossy(needle)
        );
    }
    // Control: the same traffic on the plain road is readable. Without this
    // the checks above would pass for a proxy that recorded nothing.
    let plain = hub(t.path("plain"));
    let w2 = Flaky::start(plain.addr(), vec![], vec![]);
    client(w2.addr).put_if_absent(&name(7), &data).unwrap();
    let seen2 = w2.seen.lock().unwrap().clone();
    assert!(seen2.windows(6).any(|w| w == b"MARKER"));
}

#[test]
fn a_device_not_on_the_roster_gets_no_answer_at_all() {
    let t = Tmp::new("sec-stranger");
    let s = Secure::new();
    let (_, admin) = device(1);
    let h = secure_hub(&t, &s, admin);
    let (stranger, _) = device(2);
    let c = s.client(h.addr(), stranger);
    let err = c.list("0123456789abcdef/").unwrap_err().to_string();
    assert!(err.contains("secure hello"), "{err}");
    assert_eq!(h.used(), 0);
    // And the hub said nothing back: a raw listener of bytes gets silence.
    let first = kibiina_crypto::channel::Initiator::start(&device(2).0, &s.hub_public(), &s.psk)
        .unwrap()
        .1;
    let mut hello = b"KBN1".to_vec();
    hello.extend_from_slice(&(first.len() as u16).to_be_bytes());
    hello.extend_from_slice(&first);
    let mut sock = std::net::TcpStream::connect(h.addr()).unwrap();
    use std::io::{Read, Write};
    sock.set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    sock.write_all(&hello).unwrap();
    let mut got = Vec::new();
    let n = sock.read_to_end(&mut got).unwrap_or(0);
    assert_eq!(n, 0, "the hub answered a device it does not know");
}

#[test]
fn the_wrong_link_secret_or_a_different_hub_key_fails() {
    let t = Tmp::new("sec-wrong");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    // The right device with the wrong secret from the link line.
    let mut link = s.link(secret);
    link.psk = [1; 32];
    let c = kibiina_net::HttpStore::secure_with_retry(s.url(h.addr()), link, Retry::instant());
    assert!(c.list("x/").is_err());
    // The right device pinned to a hub key that is not this hub's: the device
    // never gets an answer it would trust.
    let mut link = s.link(secret);
    link.hub_public = kibiina_crypto::channel::public_of(&[77; 32]);
    let c = kibiina_net::HttpStore::secure_with_retry(s.url(h.addr()), link, Retry::instant());
    assert!(c.list("x/").is_err());
}

#[test]
fn taking_a_device_off_the_roster_cuts_a_connection_that_is_already_open() {
    let t = Tmp::new("sec-revoke");
    let s = Secure::new();
    let (a_sec, a_pub) = device(1);
    let (b_sec, b_pub) = device(2);
    let h = secure_hub(&t, &s, a_pub);
    s.roster
        .replace(None, 2, vec![(a_pub, Level::Admin), (b_pub, Level::Member)])
        .unwrap();
    let b = s.client(h.addr(), b_sec);
    assert!(b.put_if_absent(&name(1), b"first").unwrap());
    // The circle removes B. The hub's roster follows.
    s.roster
        .replace(None, 3, vec![(a_pub, Level::Admin)])
        .unwrap();
    let err = b
        .put_if_absent(&name(2), b"second")
        .unwrap_err()
        .to_string();
    assert!(err.contains("no longer has this device"), "{err}");
    // B cannot come back by connecting afresh either.
    let b2 = s.client(h.addr(), b_sec);
    assert!(b2.list("x/").is_err());
    // A still can, and what B stored before stays.
    let a = s.client(h.addr(), a_sec);
    assert_eq!(a.get(&name(1)).unwrap().unwrap(), b"first");
    assert!(a.get(&name(2)).unwrap().is_none());
}

#[test]
fn an_admin_device_sends_the_roster_and_nobody_else_can() {
    let t = Tmp::new("sec-roster");
    let s = Secure::new();
    let (a_sec, a_pub) = device(1);
    let (b_sec, b_pub) = device(2);
    let (_, c_pub) = device(3);
    let h = secure_hub(&t, &s, a_pub);
    let admin = s.client(h.addr(), a_sec);
    // The admin adds B.
    assert!(
        admin
            .send_roster(5, &[(a_pub, Level::Admin), (b_pub, Level::Member)])
            .unwrap()
    );
    let b = s.client(h.addr(), b_sec);
    assert!(b.put_if_absent(&name(1), b"from b").unwrap());
    // B is a member, not an admin: it cannot add C or itself as admin.
    let err = b
        .send_roster(9, &[(b_pub, Level::Admin), (c_pub, Level::Member)])
        .unwrap_err()
        .to_string();
    assert!(err.contains("not an admin"), "{err}");
    assert_eq!(s.roster.level(&c_pub), None);
    // An old roster sent again is refused, and nothing changes.
    assert!(!admin.send_roster(5, &[(a_pub, Level::Admin)]).unwrap());
    assert!(!admin.send_roster(4, &[(a_pub, Level::Admin)]).unwrap());
    assert_eq!(s.roster.level(&b_pub), Some(Level::Member));
    // A roster with no admin is refused, so the hub cannot be locked out.
    let err = admin.send_roster(6, &[(b_pub, Level::Member)]);
    assert!(err.is_err());
    assert_eq!(s.roster.level(&a_pub), Some(Level::Admin));
    // A newer one removes B, and B is out.
    assert!(admin.send_roster(7, &[(a_pub, Level::Admin)]).unwrap());
    assert!(b.put_if_absent(&name(2), b"late").is_err());
}

#[test]
fn a_hub_with_no_roster_belongs_to_the_first_device_through_and_only_that_one() {
    let t = Tmp::new("sec-claim");
    let s = Secure::new();
    let h = hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(true));
        c.allow_plain = false;
    });
    let (first, first_pub) = device(1);
    let (second, _) = device(2);
    let a = s.client(h.addr(), first);
    assert!(a.put_if_absent(&name(1), b"mine").unwrap());
    assert_eq!(s.roster.level(&first_pub), Some(Level::Admin));
    let b = s.client(h.addr(), second);
    assert!(b.list("x/").is_err());
}

#[test]
fn a_secure_hub_will_not_speak_the_plain_road_when_told_not_to() {
    let t = Tmp::new("sec-noplain");
    let s = Secure::new();
    let (_, p) = device(1);
    let h = secure_hub(&t, &s, p);
    let r = raw_bytes(
        h.addr(),
        b"GET /?status HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n",
    );
    assert_eq!(r.code, 426);
    assert!(client(h.addr()).list("x/").is_err());
    // Starting a hub with no road at all is refused.
    let mut cfg = HubConfig::new(t.path("other"), TOKEN);
    cfg.allow_plain = false;
    assert!(Hub::bind("127.0.0.1:0".parse().unwrap(), cfg).is_err());
}

#[test]
fn both_roads_can_share_a_port_while_a_hub_is_moved_over() {
    let t = Tmp::new("sec-both");
    let s = Secure::new();
    let (secret, public) = device(1);
    s.roster
        .replace(None, 1, vec![(public, Level::Admin)])
        .unwrap();
    let h = hub_with(t.path("store"), |c| c.secure = Some(s.config(false)));
    client(h.addr()).put_if_absent(&name(1), b"plain").unwrap();
    let c = s.client(h.addr(), secret);
    assert_eq!(c.get(&name(1)).unwrap().unwrap(), b"plain");
}

#[test]
fn a_cut_upload_resumes_over_the_secure_road_with_a_new_handshake() {
    let t = Tmp::new("sec-resume");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    let flaky = Flaky::start(h.addr(), vec![30_000, 25_000, 40_000], vec![]);
    let mut retry = Retry::instant();
    retry.piece = 20_000;
    let c = kibiina_net::HttpStore::secure_with_retry(s.url(flaky.addr), s.link(secret), retry);
    let data = bytes(200_000, 3);
    assert!(c.put_if_absent(&name(5), &data).unwrap());
    assert_eq!(std::fs::read(t.path("store").join(name(5))).unwrap(), data);
    let st = c.stats().snapshot();
    assert!(flaky.connections.load(std::sync::atomic::Ordering::SeqCst) >= 4);
    // Each cut costs one fresh handshake (about 150 bytes) and at most the
    // piece in flight, not the whole object.
    assert!(
        st.sent < data.len() as u64 + 4 * 20_000 + 4 * 400,
        "sent {} for {} bytes",
        st.sent,
        data.len()
    );
    assert_eq!(h.used(), data.len() as u64);
}

#[test]
fn a_round_with_nothing_new_is_cheap_on_the_secure_road() {
    let t = Tmp::new("sec-cheap");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    let c = s.client(h.addr(), secret);
    c.put_if_absent(&name(1), b"x").unwrap();
    c.list("0123456789abcdef/").unwrap();
    let before = c.stats().snapshot();
    c.list("0123456789abcdef/").unwrap();
    let after = c.stats().snapshot();
    let cost = (after.sent - before.sent) + (after.received - before.received);
    // A listing that has not changed: a 304 with no proof header to carry.
    assert!(cost < 500, "an unchanged listing cost {cost} bytes");
    // The whole first connection: hello (102) and answer (50) plus the work.
    assert!(after.sent + after.received < 2_000, "{after:?}");
}

/// G-297. A device that holds the link line but is not on the roster yet (one
/// just restored or just invited) must not shut the listed devices out. It used
/// to count as a failed try for its address, and ten of them closed the door on
/// everyone behind that address for a minute.
#[test]
fn an_unlisted_device_retrying_does_not_shut_out_the_listed_ones() {
    let t = Tmp::new("sec-no-lockout");
    let s = Secure::new();
    let (secret, public) = device(1);
    let h = secure_hub(&t, &s, public);
    let (stranger, _) = device(2);
    let c = s.client(h.addr(), stranger);
    for _ in 0..40 {
        assert!(c.list("0123456789abcdef/").is_err());
    }
    // The listed device, on the same address, still gets in.
    let ok = s.client(h.addr(), secret);
    ok.put_if_absent(&name(1), b"still open").unwrap();
    assert_eq!(ok.get(&name(1)).unwrap().unwrap(), b"still open");
    // The stranger is still refused, and so is a wrong link secret.
    assert!(c.list("0123456789abcdef/").is_err());
    let mut bad = s.link(secret);
    bad.psk = [3; 32];
    let guesser = kibiina_net::HttpStore::secure_with_retry(s.url(h.addr()), bad, Retry::instant());
    for _ in 0..3 {
        assert!(guesser.list("x/").is_err());
    }
    // G-138, G-143: and wrong secrets do not shut the address either.
    let after = s.client(h.addr(), secret);
    after.list("0123456789abcdef/").unwrap();
}

/// G-142: an owner who reads their number off their own screen and gives it to
/// the hub cannot be beaten to it by somebody else who was sent the line.
#[test]
fn a_hub_that_expects_an_owner_refuses_everyone_else_first() {
    let t = Tmp::new("sec-expect");
    let s = Secure::new();
    let (owner, owner_public) = device(1);
    let (other, other_public) = device(2);
    let h = hub_with(t.path("store"), |c| {
        let mut sc = s.config(true);
        sc.expect = Some(owner_public[..8].to_vec());
        c.secure = Some(sc);
        c.allow_plain = false;
    });
    // Somebody else with the link line gets there first, and gets nothing.
    assert!(s.client(h.addr(), other).list("x/").is_err());
    assert!(s.roster.is_empty());
    s.client(h.addr(), owner)
        .put_if_absent(&name(1), b"mine")
        .unwrap();
    assert_eq!(s.roster.level(&owner_public), Some(Level::Admin));
    assert_eq!(s.roster.level(&other_public), None);
}

#[test]
fn a_number_too_short_to_be_safe_is_refused_at_start() {
    let t = Tmp::new("sec-expect-short");
    let s = Secure::new();
    let mut cfg = HubConfig::new(t.path("store"), TOKEN);
    let mut sc = s.config(true);
    sc.expect = Some(vec![1; 4]);
    cfg.secure = Some(sc);
    assert!(Hub::bind("127.0.0.1:0".parse().unwrap(), cfg).is_err());
}

/// A wrong proof or hello is held before it is turned away, and the good
/// caller beside it is not.
#[test]
fn a_wrong_secret_waits_and_a_right_one_does_not() {
    let t = Tmp::new("sec-wait");
    let s = Secure::new();
    let (secret, public) = device(1);
    let wait = std::time::Duration::from_millis(400);
    s.roster
        .replace(None, 1, vec![(public, Level::Admin)])
        .unwrap();
    let h = hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
        c.fail_delay = wait;
    });
    let good = s.client(h.addr(), secret);
    let start = std::time::Instant::now();
    good.list("x/").unwrap();
    assert!(start.elapsed() < wait, "{:?}", start.elapsed());
    let mut bad = s.link(secret);
    bad.psk = [3; 32];
    let guesser = kibiina_net::HttpStore::secure_with_retry(s.url(h.addr()), bad, Retry::instant());
    let start = std::time::Instant::now();
    assert!(guesser.list("x/").is_err());
    assert!(start.elapsed() >= wait, "{:?}", start.elapsed());
}

/// G-309: a hub that takes the connection and never answers the hello is given
/// up on in the time allowed to connect, not the much longer time allowed for a
/// file. Before this each try cost 30 seconds.
#[test]
fn a_silent_hub_does_not_hold_the_hello_for_the_read_timeout() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = HubUrl::parse(&format!("http://{}", l.local_addr().unwrap())).unwrap();
    let mut retry = Retry::instant();
    retry.attempts = 1;
    retry.connect_timeout = Duration::from_millis(200);
    retry.io_timeout = Duration::from_secs(30);
    let link = Link {
        device_secret: [1; 32],
        hub_public: kibiina_crypto::channel::public_of(&[2; 32]),
        psk: [3; 32],
        older: Vec::new(),
    };
    let c = kibiina_net::HttpStore::secure_with_retry(url, link, retry);
    let t = std::time::Instant::now();
    let e = c.list("aa/").unwrap_err().to_string();
    assert!(e.contains("secure hello"), "{e}");
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    drop(l);
}
