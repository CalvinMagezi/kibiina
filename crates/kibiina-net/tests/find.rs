//! A hub whose address changed is found again with no typing (ADR-0052).
//!
//! These run on loopback, so a "new address" is a new port and the question
//! goes straight to the hub's responder instead of to a broadcast address.
//! `scripts/lan-find-test.sh` does the same across real interfaces, with real
//! broadcast and real address changes.

mod common;

use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use kibiina_net::{
    AddressBook, Discover, HttpStore, Hub, HubConfig, HubHandle, Level, Retry, Search,
};
use kibiina_sync::BlindStore;

/// A secure-only hub that answers devices looking for it.
fn findable_hub(t: &Tmp, s: &Secure, admin: [u8; 32]) -> HubHandle {
    s.roster
        .replace(None, 1, vec![(admin, Level::Admin)])
        .unwrap();
    hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.allow_plain = false;
        c.discover = Discover::At("127.0.0.1:0".parse().unwrap());
    })
}

fn ask_at(at: SocketAddr) -> Search {
    Search {
        targets: Some(vec![at]),
        wait: Duration::from_millis(1200),
    }
}

/// A device linked to `linked`, which may have stopped being true since.
fn device_at(t: &Tmp, s: &Secure, linked: SocketAddr, search: Search) -> HttpStore {
    HttpStore::secure_with_retry(s.url(linked), s.link(device(1).0), Retry::instant())
        .with_book(AddressBook::new(t.path("seen"), s.hub_public()))
        .with_search(search)
}

fn nowhere() -> Search {
    // A socket that is open and never answers.
    let quiet = UdpSocket::bind("127.0.0.1:0").unwrap();
    let at = quiet.local_addr().unwrap();
    std::mem::forget(quiet);
    Search {
        targets: Some(vec![at]),
        wait: Duration::from_millis(100),
    }
}

#[test]
fn a_hub_that_moved_is_found_again_and_remembered() {
    let t = Tmp::new("find-moved");
    let s = Secure::new();
    let (_, public) = device(1);
    let first = findable_hub(&t, &s, public);
    let linked = first.addr();
    let c = device_at(&t, &s, linked, nowhere());
    let data = bytes(5_000, 3);
    c.put_if_absent(&name(1), &data).unwrap();
    drop(c);
    first.stop();

    // The router gave the old address to something else, and the hub came back
    // on another.
    let squatter = TcpListener::bind(linked).unwrap();
    std::thread::spawn(move || {
        for conn in squatter.incoming() {
            drop(conn);
        }
    });
    let second = findable_hub(&t, &s, public);
    assert_ne!(second.addr(), linked);

    let said = Arc::new(Mutex::new(Vec::new()));
    let sink = said.clone();
    let c = device_at(&t, &s, linked, ask_at(second.find_addr().unwrap()))
        .with_notice(Arc::new(move |m| sink.lock().unwrap().push(m.to_string())));
    assert_eq!(c.get(&name(1)).unwrap().unwrap(), data);
    assert!(
        said.lock()
            .unwrap()
            .iter()
            .any(|m| m.contains("new address")),
        "{:?}",
        said.lock().unwrap()
    );
    // The address the circle's notes are kept under does not change, so the
    // device does not send everything again.
    assert_eq!(c.place(), format!("hub:{}", s.url(linked).without_token()));

    // Next time it goes straight there, with nobody to ask.
    let c = device_at(&t, &s, linked, nowhere());
    assert_eq!(c.get(&name(1)).unwrap().unwrap(), data);
    assert_eq!(c.stats().snapshot().retries, 0);
}

#[test]
fn a_device_that_does_not_look_stays_lost() {
    let t = Tmp::new("find-off");
    let s = Secure::new();
    let h = findable_hub(&t, &s, device(1).1);
    let gone: SocketAddr = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let c = HttpStore::secure_with_retry(s.url(gone), s.link(device(1).0), Retry::instant());
    assert!(c.list("0123456789abcdef/").is_err());
    // And one whose question nobody answers says where it looked.
    let c = device_at(&t, &s, gone, nowhere());
    let err = c.list("0123456789abcdef/").unwrap_err().to_string();
    assert!(err.contains(&gone.to_string()), "{err}");
    drop(h);
}

#[test]
fn an_old_secret_still_finds_the_hub_after_it_changed() {
    let t = Tmp::new("find-old-secret");
    let s = Secure::new();
    let h = findable_hub(&t, &s, device(1).1);
    s.secrets.add(1, [77; 32]).unwrap();
    let gone: SocketAddr = "127.0.0.1:1".parse().unwrap();
    // The device still holds the first secret. Both the question and the hello
    // take it (ADR-0043).
    let c = device_at(&t, &s, gone, ask_at(h.find_addr().unwrap()));
    c.list("0123456789abcdef/").unwrap();
}

#[test]
fn a_hub_told_not_to_be_found_does_not_answer() {
    let t = Tmp::new("find-hidden");
    let s = Secure::new();
    let h = hub_with(t.path("store"), |c| {
        c.secure = Some(s.config(false));
        c.discover = Discover::Off;
    });
    assert_eq!(h.find_addr(), None);
    // Nor does a hub with only the old road, or one on this machine only.
    assert_eq!(hub(t.path("plain")).find_addr(), None);
    let auto = hub_with(t.path("auto"), |c| c.secure = Some(s.config(false)));
    assert_eq!(auto.find_addr(), None);
}

#[test]
fn a_hub_open_on_ipv4_answers_ipv6_neighbours_too() {
    if TcpListener::bind("[::1]:0").is_err() {
        return; // No IPv6 on this machine.
    }
    let t = Tmp::new("find-v6");
    let s = Secure::new();
    let (secret, public) = device(1);
    s.roster
        .replace(None, 1, vec![(public, Level::Admin)])
        .unwrap();
    let mut cfg = quiet(HubConfig::new(t.path("store"), TOKEN));
    cfg.secure = Some(s.config(false));
    cfg.allow_plain = false;
    cfg.discover = Discover::Off;
    let h = Hub::bind("0.0.0.0:0".parse().unwrap(), cfg)
        .unwrap()
        .spawn();
    let port = h.addr().port();
    for at in [format!("127.0.0.1:{port}"), format!("[::1]:{port}")] {
        s.client(at.parse().unwrap(), secret)
            .put_if_absent(&name(1), &bytes(10, 1))
            .unwrap();
    }
    h.stop();
}
