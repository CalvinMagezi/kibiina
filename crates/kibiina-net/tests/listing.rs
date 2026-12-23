//! Long listings and quiet syncs over a real hub on loopback: pages that resume
//! on a broken link (G-158, G-085), one question for "what is new" (G-155), and
//! hubs from before both.

mod common;

use std::io::{Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use kibiina_core::role::Role;
use kibiina_net::{HttpStore, Retry};
use kibiina_node::Profile;
use kibiina_sync::BlindStore;

const DIR: &str = "0123456789abcdef/fedcba9876543210/";

/// Files written straight into the hub's folder, to save a thousand uploads.
fn fill(dir: &std::path::Path, n: u64) -> Vec<String> {
    (1..=n)
        .map(|i| {
            let name = name(i);
            let p = dir.join(&name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
            name
        })
        .collect()
}

fn used(c: &HttpStore) -> (u64, u64) {
    let s = c.stats().snapshot();
    (s.sent + s.received, s.requests)
}

#[test]
fn a_long_listing_comes_in_pages_and_loses_nothing() {
    let t = Tmp::new("pages");
    let h = hub(t.path("store"));
    let all = fill(&t.path("store"), 1_000);
    let c = client(h.addr());
    assert_eq!(c.list("0123456789abcdef/").unwrap(), all);
    assert_eq!(used(&c).1, 5, "five pages of 200");
    // After a name: only what follows it.
    assert_eq!(c.list_after(DIR, &all[989]).unwrap(), all[990..].to_vec());
    assert!(c.list_after(DIR, &all[999]).unwrap().is_empty());
    // The newest of each directory is one name, whatever the directory holds.
    assert_eq!(
        c.heads("0123456789abcdef/").unwrap(),
        vec![all[999].clone()]
    );
}

#[test]
fn a_listing_longer_than_the_link_lasts_still_finishes() {
    let t = Tmp::new("pages-cut");
    let h = hub(t.path("store"));
    let all = fill(&t.path("store"), 1_000);
    // 74 KB of names, and every connection dies after 20 KB.
    let flaky = Flaky::start(h.addr(), vec![], vec![20_000; 40]);
    let c = HttpStore::with_retry(url(flaky.addr), TOKEN, Retry::instant());
    assert_eq!(c.list("0123456789abcdef/").unwrap(), all);
    // Each cut cost at most the page it broke.
    assert!(used(&c).0 < 180_000, "{} bytes", used(&c).0);
}

#[test]
fn a_page_that_did_not_change_is_not_sent_again() {
    let t = Tmp::new("pages-etag");
    let h = hub(t.path("store"));
    fill(&t.path("store"), 400);
    let c = client(h.addr());
    assert_eq!(c.list(DIR).unwrap().len(), 400);
    let before = used(&c).0;
    assert_eq!(c.list(DIR).unwrap().len(), 400);
    assert!(used(&c).0 - before < 1_200, "{}", used(&c).0 - before);
    // A full last page that gains a name behind it is not mistaken for the same.
    std::fs::write(t.path("store").join(name(401)), b"x").unwrap();
    assert_eq!(c.list(DIR).unwrap().len(), 401);
}

/// A hub from before pages: it takes `list=<prefix>` and calls anything more a
/// bad prefix. It sends the whole listing.
fn old_hub(names: Vec<String>) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let head = String::from_utf8_lossy(&buf[..n]).into_owned();
            let target = head.split(' ').nth(1).unwrap_or("").to_string();
            seen.lock().unwrap().push(target.clone());
            let (code, body) = if target.contains('&') {
                ("400 Bad Request", "bad prefix".to_string())
            } else {
                let quoted: Vec<_> = names.iter().map(|n| format!("\"{n}\"")).collect();
                ("200 OK", format!("[{}]", quoted.join(",")))
            };
            let _ = write!(
                s,
                "HTTP/1.1 {code}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (addr, asked)
}

#[test]
fn a_hub_from_before_pages_is_still_read() {
    let all: Vec<String> = (1..=5).map(name).collect();
    let (addr, asked) = old_hub(all.clone());
    let c = HttpStore::with_retry(url(addr), TOKEN, Retry::instant());
    assert_eq!(c.list_after(DIR, &all[2]).unwrap(), all[3..].to_vec());
    assert_eq!(c.heads(DIR).unwrap(), vec![all[4].clone()]);
    assert_eq!(c.list(DIR).unwrap(), all);
    // Refused once, then never asked again.
    let refused = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|t| t.contains('&'))
        .count();
    assert_eq!(refused, 1);
}

#[test]
fn pages_that_go_round_in_circles_are_not_believed() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let calls = Arc::new(AtomicU32::new(0));
    let counted = calls.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut s = s;
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            counted.fetch_add(1, Ordering::SeqCst);
            // The same page every time, and always "there is more".
            let body = format!("[\"{}\"]", name(1));
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nx-kibiina-more: 1\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let c = HttpStore::with_retry(url(addr), TOKEN, Retry::instant());
    assert!(c.list(DIR).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// What one `kibiina sync` with nothing new costs: a new client each time, as
/// each command is its own process.
fn idle_cost(h: std::net::SocketAddr, p: &mut Profile) -> (u64, u64) {
    let c = client(h);
    let r = p.sync_with(&c).unwrap();
    assert_eq!((r.stored, r.uploaded.len()), (0, 0));
    used(&c)
}

fn idle_after(records: usize) -> [(u64, u64); 2] {
    let t = Tmp::new("idle");
    let h = hub(t.path("hub"));
    let c = client(h.addr());
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    for i in 0..records {
        owner.add("farm.note", &format!("record {i}")).unwrap();
        owner.sync_with(&c).unwrap();
    }
    phone.sync_with(&c).unwrap();
    phone.add("farm.note", "from the phone").unwrap();
    phone.sync_with(&c).unwrap();
    owner.sync_with(&c).unwrap();
    owner.sync_with(&c).unwrap();
    [
        idle_cost(h.addr(), &mut owner),
        idle_cost(h.addr(), &mut phone),
    ]
}

#[test]
fn a_sync_with_nothing_new_is_one_small_request_however_long_the_history() {
    for records in [2, 150] {
        for (bytes, requests) in idle_after(records) {
            println!("{records} records: {bytes} bytes, {requests} requests");
            assert_eq!(requests, 1, "{records} records");
            assert!(bytes < 1_200, "{records} records: {bytes} bytes");
        }
    }
}

#[test]
fn news_is_still_found_after_a_quiet_sync() {
    let t = Tmp::new("news");
    let h = hub(t.path("hub"));
    let c = client(h.addr());
    let mut owner = Profile::open(&t.path("owner"), "owner laptop").unwrap();
    owner.init("farm").unwrap();
    let mut phone = Profile::open(&t.path("phone"), "farm phone").unwrap();
    let invite = owner
        .invite(&phone.join_request_code(), Role::Writer, &[])
        .unwrap();
    phone.join(&invite, None).unwrap();
    owner.sync_with(&c).unwrap();
    phone.sync_with(&c).unwrap();
    for i in 0..5 {
        owner
            .add("farm.note", &format!("from the owner {i}"))
            .unwrap();
        owner.sync_with(&c).unwrap();
        phone
            .add("farm.note", &format!("from the phone {i}"))
            .unwrap();
        phone.sync_with(&c).unwrap();
        owner.sync_with(&c).unwrap();
        assert_eq!(owner.state_hash().unwrap(), phone.state_hash().unwrap());
    }
}
