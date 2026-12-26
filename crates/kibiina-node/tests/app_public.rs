//! A website served to strangers behind a forwarder (ADR-0070).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kibiina_crypto::OsEntropy;
use kibiina_node::app::serve::Server;
use kibiina_node::app::{Carried, Installer, PackInput, ReleaseKey, SpareKey, pack};

static N: AtomicU32 = AtomicU32::new(0);

const HOST: &str = "example.com";

struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-public-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key() -> ReleaseKey {
    ReleaseKey::new(
        [7; 32],
        SpareKey::from_seed([107; 32]).keys_hash(),
        Vec::new(),
    )
}

fn site(version: u64) -> Carried {
    let index = format!(
        "<!doctype html><script src=/kibiina-start.js data-confirms-start></script>\
<script>go({version})</script>home v{version}"
    );
    let files: Vec<(String, Vec<u8>)> = [
        ("index.html", index.as_str()),
        ("about.html", "about page"),
        ("blog/first.html", "first post"),
        ("docs/index.html", "docs home"),
        ("404.html", "our own not found"),
        ("app.js", "plain script"),
        ("app.js.br", "small br copy"),
        ("app.js.gz", "small gz copy"),
        ("_next/static/chunk-1a2b.js", "hashed"),
    ]
    .iter()
    .map(|(p, b)| (p.to_string(), b.as_bytes().to_vec()))
    .collect();
    pack(
        &key(),
        &PackInput {
            app: "site",
            version,
            created_ms: version,
            prev: None,
            entry: "index.html",
            allow_secrets: &[],
        },
        files,
        &OsEntropy,
    )
    .unwrap()
}

/// A temporary folder with version 1 of the site installed and served.
fn served(name: &str) -> (Tmp, Server, SocketAddr) {
    let t = Tmp::new(name);
    let inst = Installer::open(&t.0, "site").unwrap();
    inst.install_carried(&site(1), Some(key().identity().fingerprint()))
        .unwrap();
    let srv = Server::start_public(t.0.clone(), "site", 0, &[HOST.to_string()]).unwrap();
    let addr = srv.addr();
    (t, srv, addr)
}

struct Answer {
    code: u16,
    head: String,
    body: String,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(": ")?;
            k.eq_ignore_ascii_case(name).then_some(v)
        })
    }
}

fn send(addr: SocketAddr, request: &str) -> Answer {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = out.split_once("\r\n\r\n").unwrap();
    Answer {
        code: head.split(' ').nth(1).unwrap().parse().unwrap(),
        head: head.to_string(),
        body: body.to_string(),
    }
}

fn get(addr: SocketAddr, path: &str, extra: &str) -> Answer {
    send(
        addr,
        &format!("GET {path} HTTP/1.1\r\nHost: {HOST}\r\n{extra}\r\n"),
    )
}

#[test]
fn only_the_named_host_is_answered() {
    let (_t, _srv, a) = served("hosts");
    assert_eq!(get(a, "/", "").code, 200);
    for host in ["example.com:443".to_string(), "EXAMPLE.com".to_string()] {
        let r = send(a, &format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"));
        assert_eq!(r.code, 200, "{host}");
    }
    for host in [
        "other.example".to_string(),
        format!("{a}"),
        format!("localhost:{}", a.port()),
    ] {
        let r = send(a, &format!("GET / HTTP/1.1\r\nHost: {host}\r\n\r\n"));
        assert_eq!(r.code, 421, "{host}");
    }
    assert_eq!(send(a, "GET / HTTP/1.1\r\n\r\n").code, 421);
}

#[test]
fn a_stranger_cannot_change_anything() {
    let (t, _srv, a) = served("readonly");
    let state = || std::fs::read(t.0.join("site").join("state")).unwrap();
    let before = state();
    for path in ["/.kibiina/started", "/.kibiina/starting", "/"] {
        let r = send(
            a,
            &format!(
                "POST {path} HTTP/1.1\r\nHost: {HOST}\r\nX-Kibiina-Release: 00\r\nContent-Length: 0\r\n\r\n"
            ),
        );
        assert_eq!(r.code, 405, "{path}");
    }
    // Openings that would count on the device itself are not counted here.
    for _ in 0..5 {
        get(a, "/", "Sec-Fetch-Mode: navigate\r\n");
    }
    assert!(!t.0.join("site").join("trial").exists());
    assert_eq!(state(), before);
}

#[test]
fn no_browser_is_given_a_worker_that_copies_the_site() {
    let (_t, _srv, a) = served("worker");
    let start = get(a, "/kibiina-start.js", "");
    assert_eq!(start.code, 200);
    assert!(start.body.contains("kibiinaStarted"));
    assert!(!start.body.contains("serviceWorker"));
    let worker = get(a, "/kibiina-sw.js", "");
    assert!(worker.body.contains("unregister"));
    assert!(!worker.body.contains("cache.put"));
}

#[test]
fn clean_addresses_find_their_pages_and_a_miss_gets_the_sites_own_page() {
    let (_t, _srv, a) = served("paths");
    for (path, body) in [
        ("/about", "about page"),
        ("/about/", "about page"),
        ("/about.html", "about page"),
        ("/blog/first", "first post"),
        ("/blog/first?x=1", "first post"),
        ("/docs", "docs home"),
        ("/docs/", "docs home"),
    ] {
        let r = get(a, path, "");
        assert_eq!((r.code, r.body.as_str()), (200, body), "{path}");
    }
    for path in ["/nothing", "/../state", "/%2e%2e/state", "/about.html/"] {
        let r = get(a, path, "");
        if path == "/about.html/" {
            // A trailing slash on a file name asks for a folder of that name.
            assert_eq!(r.code, 404, "{path}");
        } else {
            assert_eq!(
                (r.code, r.body.as_str()),
                (404, "our own not found"),
                "{path}"
            );
        }
    }
}

#[test]
fn inline_scripts_the_publisher_signed_are_named_in_the_policy() {
    let (_t, _srv, a) = served("policy");
    let r = get(a, "/", "");
    let csp = r.header("Content-Security-Policy").unwrap();
    assert_eq!(csp.matches("'sha256-").count(), 1, "{csp}");
    assert!(!csp.contains("script-src 'self' 'unsafe-inline'"));
    assert!(!csp.contains("http:"));
    let about = get(a, "/about", "");
    let plain = about.header("Content-Security-Policy").unwrap();
    assert!(!plain.contains("'sha256-"), "{plain}");
}

#[test]
fn a_file_the_visitor_holds_is_not_sent_again() {
    let (_t, _srv, a) = served("cache");
    let first = get(a, "/about", "");
    assert_eq!(first.header("Cache-Control"), Some("no-cache"));
    let tag = first.header("ETag").unwrap().to_string();
    let again = get(a, "/about", &format!("If-None-Match: {tag}\r\n"));
    assert_eq!((again.code, again.body.as_str()), (304, ""));
    assert!(again.header("Content-Length").is_none());
    let stale = get(a, "/about", "If-None-Match: \"00\"\r\n");
    assert_eq!(stale.code, 200);

    let hashed = get(a, "/_next/static/chunk-1a2b.js", "");
    assert!(
        hashed
            .header("Cache-Control")
            .unwrap()
            .contains("immutable")
    );
    let other = get(a, "/app.js", "");
    assert_eq!(other.header("Cache-Control"), Some("public, max-age=3600"));
}

#[test]
fn a_smaller_copy_is_sent_to_a_browser_that_can_read_it() {
    let (_t, _srv, a) = served("small");
    for (offer, coding, body) in [
        ("gzip, deflate, br", Some("br"), "small br copy"),
        ("gzip", Some("gzip"), "small gz copy"),
        ("br;q=0, gzip", Some("gzip"), "small gz copy"),
        ("identity", None, "plain script"),
    ] {
        let r = get(a, "/app.js", &format!("Accept-Encoding: {offer}\r\n"));
        assert_eq!(r.header("Content-Encoding"), coding, "{offer}");
        assert_eq!(r.body, body, "{offer}");
        assert_eq!(r.header("Vary"), Some("Accept-Encoding"));
        assert!(
            r.header("Content-Type")
                .unwrap()
                .starts_with("text/javascript")
        );
    }
    let br = get(a, "/app.js", "Accept-Encoding: br\r\n");
    let plain = get(a, "/app.js", "");
    assert_ne!(br.header("ETag"), plain.header("ETag"));
}

#[test]
fn head_says_the_length_and_sends_nothing() {
    let (_t, _srv, a) = served("head");
    let r = send(a, &format!("HEAD /about HTTP/1.1\r\nHost: {HOST}\r\n\r\n"));
    assert_eq!((r.code, r.body.as_str()), (200, ""));
    assert_eq!(r.header("Content-Length"), Some("10"));
}

#[test]
fn a_new_version_is_served_without_a_restart_and_a_changed_file_is_not_served() {
    let (t, _srv, a) = served("update");
    let inst = Installer::open(&t.0, "site").unwrap();
    inst.install_carried(&site(2), None).unwrap();
    assert!(get(a, "/", "").body.contains("home v2"));

    for f in std::fs::read_dir(t.0.join("site").join("objects")).unwrap() {
        let p = f.unwrap().path();
        if std::fs::read(&p).unwrap() == b"about page" {
            std::fs::write(&p, "someone else").unwrap();
        }
    }
    let r = get(a, "/about", "");
    assert_eq!(r.code, 503);
    assert!(!r.body.contains("someone else"));
}

#[test]
fn a_public_server_needs_a_real_host_name() {
    let t = Tmp::new("names");
    for hosts in [
        vec![],
        vec!["localhost".to_string()],
        vec!["a.example:443".to_string()],
    ] {
        assert!(Server::start_public(t.0.clone(), "site", 0, &hosts).is_err());
    }
}
