//! A hub on the open internet (ADR-0056): the post-quantum hello, what it
//! costs, and what a stranger gets. Everything here runs on loopback.

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use common::*;
use kibiina_net::wire::{self, Tap};
use kibiina_net::{HttpStore, Hub, HubConfig, HubHandle, HubKem, HubUrl, Level, PqCache, Retry};
use kibiina_sync::BlindStore;

/// A hub as `kibiina hub --public` sets it up, with one admin device.
fn public_hub(t: &Tmp, s: &Secure, edit: impl FnOnce(&mut HubConfig)) -> HubHandle {
    s.roster
        .replace(None, 1, vec![(device(1).1, Level::Admin)])
        .unwrap();
    hub_with(t.path("store"), |c| {
        let mut sc = s.config(false);
        sc.require_pq = true;
        c.secure = Some(sc);
        c.allow_plain = false;
        c.public = true;
        edit(c);
    })
}

/// The line a public hub prints, as the device keeps it.
fn pq_url(s: &Secure, addr: SocketAddr) -> HubUrl {
    let mut u = s.url(addr);
    u.kem = Some(HubKem::new(KEM_SECRET).fingerprint());
    u
}

fn pq_client(s: &Secure, t: &Tmp, addr: SocketAddr) -> HttpStore {
    HttpStore::secure_with_retry(pq_url(s, addr), s.link(device(1).0), Retry::instant())
        .with_pq_cache(PqCache::open(t.path("hub.pq"), s.hub_public()))
}

fn used(c: &HttpStore) -> u64 {
    let n = c.stats().snapshot();
    n.sent + n.received
}

#[test]
fn the_first_connection_pays_for_x_wing_and_later_ones_do_not() {
    let t = Tmp::new("pq-cost");
    let s = Secure::new();
    let h = public_hub(&t, &s, |_| {});
    let first = pq_client(&s, &t, h.addr());
    assert!(first.put_if_absent(&name(1), b"records").unwrap());
    // The key (1.2 KB) and one ciphertext (1.1 KB).
    let paid = used(&first);
    assert!((2_300..4_000).contains(&paid), "{paid}");
    drop(first);
    let later = pq_client(&s, &t, h.addr());
    assert_eq!(later.list("0123").unwrap(), vec![name(1)]);
    let paid = used(&later);
    assert!(paid < 800, "a later connection cost {paid} bytes");
}

/// What a line for a public hub looks like, and that it survives a round trip.
#[test]
fn the_line_names_the_post_quantum_key() {
    let s = Secure::new();
    let u = pq_url(&s, "127.0.0.1:8787".parse().unwrap());
    let line = u.with_token(&"a".repeat(64));
    let back = HubUrl::parse(&line).unwrap();
    assert_eq!(back.kem, u.kem);
    assert_eq!(back.hub_public, u.hub_public);
    assert!(HubUrl::parse(&line.replace('.', ".zz")).is_err());
}

#[test]
fn a_line_without_the_post_quantum_key_gets_nothing_from_a_public_hub() {
    let t = Tmp::new("pq-bare");
    let s = Secure::new();
    let h = public_hub(&t, &s, |_| {});
    // The right secret, the right device, and no X-Wing.
    let old = s.client(h.addr(), device(1).0);
    assert!(old.list("x/").is_err());
}

/// The same hub on a home network still takes a device linked by an older line.
#[test]
fn a_home_hub_takes_both_lines() {
    let t = Tmp::new("pq-home");
    let s = Secure::new();
    s.roster
        .replace(None, 1, vec![(device(1).1, Level::Admin)])
        .unwrap();
    let h = hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
    });
    s.client(h.addr(), device(1).0).list("x/").unwrap();
    pq_client(&s, &t, h.addr()).list("x/").unwrap();
}

#[test]
fn a_hub_that_offers_another_key_than_the_line_names_is_not_used() {
    let t = Tmp::new("pq-wrong-key");
    let s = Secure::new();
    let h = public_hub(&t, &s, |_| {});
    let mut url = pq_url(&s, h.addr());
    url.kem = Some(HubKem::new([9; 32]).fingerprint());
    let c = HttpStore::secure_with_retry(url, s.link(device(1).0), Retry::instant());
    let e = c.list("x/").unwrap_err().to_string();
    assert!(e.contains("post-quantum key"), "{e}");
}

/// Everything a stranger sends is met with silence: not one byte back.
#[test]
fn a_stranger_hears_nothing() {
    let t = Tmp::new("pq-silent");
    let s = Secure::new();
    let h = public_hub(&t, &s, |_| {});
    let mut wrong_ask = b"KBNK".to_vec();
    wrong_ask.extend_from_slice(&[7; 32]);
    let mut junk_hello = b"KBN2\x04\xc0".to_vec();
    junk_hello.extend_from_slice(&[3; 1216]);
    let tries: [&[u8]; 6] = [
        b"GET / HTTP/1.1\r\nhost: x\r\n\r\n",
        b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc",
        b"SSH-2.0-scanner\r\n",
        b"KBN1\x00\x60too short",
        &wrong_ask,
        &junk_hello,
    ];
    for t in tries {
        let mut c = TcpStream::connect(h.addr()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(t).unwrap();
        let _ = c.shutdown(std::net::Shutdown::Write);
        let mut got = Vec::new();
        let _ = c.read_to_end(&mut got);
        assert!(got.is_empty(), "{:?} got {} bytes", &t[..4], got.len());
    }
    // And the hub is as it was.
    pq_client(&s, &t_for(&t), h.addr()).list("x/").unwrap();
}

fn t_for(t: &Tmp) -> Tmp {
    Tmp::new(&format!(
        "{}-client",
        t.0.file_name().unwrap().to_string_lossy()
    ))
}

/// A recorder sends a real device's hello again. It takes no proved place,
/// because it cannot seal the frame that would.
#[test]
fn a_replayed_hello_keeps_nobody_out() {
    let t = Tmp::new("pq-replay");
    let s = Secure::new();
    let h = public_hub(&t, &s, |c| c.max_connections = 1);
    let tap = Flaky::start(h.addr(), vec![], vec![]);
    pq_client(&s, &t, h.addr()).list("x/").unwrap();
    pq_client(&s, &t, tap.addr).list("x/").unwrap();
    // The hello the device sent through the watcher: magic, length, message.
    let seen = tap.seen.lock().unwrap().clone();
    let at = seen.windows(4).position(|w| w == b"KBN1").unwrap();
    let len = usize::from(u16::from_be_bytes([seen[at + 4], seen[at + 5]]));
    let hello = &seen[at..at + 6 + len];
    let mut replays = Vec::new();
    for _ in 0..4 {
        let mut c = TcpStream::connect(h.addr()).unwrap();
        c.write_all(hello).unwrap();
        replays.push(c);
    }
    std::thread::sleep(Duration::from_millis(100));
    pq_client(&s, &t, h.addr()).list("x/").unwrap();
}

/// A crowd of silent connections, more than twice what the hub holds, and the
/// circle's device still gets through at once.
#[test]
fn a_crowd_does_not_keep_the_device_out() {
    let t = Tmp::new("pq-crowd");
    let s = Secure::new();
    let h = public_hub(&t, &s, |c| c.max_connections = 16);
    let crowd: Vec<TcpStream> = (0..40)
        .map(|_| TcpStream::connect(h.addr()).unwrap())
        .collect();
    let start = std::time::Instant::now();
    pq_client(&s, &t, h.addr()).list("x/").unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
    drop(crowd);
}

/// The second secret never travels in a channel made from the link secret
/// alone, which a quantum computer might one day open.
#[test]
fn the_resume_secret_is_only_given_inside_a_post_quantum_channel() {
    let t = Tmp::new("pq-resume-guard");
    let s = Secure::new();
    s.roster
        .replace(None, 1, vec![(device(1).1, Level::Admin)])
        .unwrap();
    let h = hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
    });
    let tap = Tap::new(TcpStream::connect(h.addr()).unwrap(), None);
    let mut road = wire::connect(tap, &s.link(device(1).0), &s.psk).unwrap();
    road.write_all(b"GET /?resume HTTP/1.1\r\nhost: x\r\n\r\n")
        .unwrap();
    road.flush().unwrap();
    let mut answer = [0u8; 256];
    let n = road.read(&mut answer).unwrap();
    assert!(
        answer[..n].starts_with(b"HTTP/1.1 403"),
        "{}",
        String::from_utf8_lossy(&answer[..n])
    );
}

/// After a removal the link secret changes (ADR-0043). A device that holds the
/// new one pays for X-Wing once more, and the removed device's second secret is
/// of no use for it.
#[test]
fn a_new_link_secret_needs_x_wing_again() {
    let t = Tmp::new("pq-rotate");
    let s = Secure::new();
    let h = public_hub(&t, &s, |_| {});
    pq_client(&s, &t, h.addr()).list("x/").unwrap();
    s.secrets.add(1, [77; 32]).unwrap();
    let mut link = s.link(device(1).0);
    link.psk = [77; 32];
    let c = HttpStore::secure_with_retry(pq_url(&s, h.addr()), link, Retry::instant())
        .with_pq_cache(PqCache::open(t.path("hub.pq"), s.hub_public()));
    c.list("x/").unwrap();
    // One ciphertext, and the key is already held.
    let paid = used(&c);
    assert!((1_100..2_300).contains(&paid), "{paid}");
}

#[test]
fn a_public_hub_cannot_be_started_with_an_open_door() {
    let t = Tmp::new("pq-misconfigured");
    let s = Secure::new();
    let bad: [fn(&mut HubConfig); 4] = [
        |c| c.allow_plain = true,
        |c| c.secure = None,
        |c| c.secure.as_mut().unwrap().require_pq = false,
        |c| c.secure.as_mut().unwrap().kem_secret = None,
    ];
    for break_it in bad {
        let mut c = HubConfig::new(t.path("store"), TOKEN);
        let mut sc = s.config(false);
        sc.require_pq = true;
        c.secure = Some(sc);
        c.allow_plain = false;
        c.public = true;
        break_it(&mut c);
        assert!(Hub::bind("127.0.0.1:0".parse().unwrap(), c).is_err());
    }
}
