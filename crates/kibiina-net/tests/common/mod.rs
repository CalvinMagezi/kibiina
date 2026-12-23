//! Helpers shared by the hub tests: a throwaway folder, a hub on a free port,
//! a raw HTTP call for the cases the client would never make, and a proxy that
//! cuts the link on purpose.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kibiina_crypto::mac::sha256;
use kibiina_net::auth::{self, Covered};
use kibiina_net::{HttpStore, Hub, HubConfig, HubHandle, HubUrl, Retry};

pub const TOKEN: &str = "test-token-0123456789-abcdef";

static N: AtomicU32 = AtomicU32::new(0);

pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "kibiina-net-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    pub fn path(&self, sub: &str) -> PathBuf {
        self.0.join(sub)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn quiet(mut cfg: HubConfig) -> HubConfig {
    cfg.log = Arc::new(|_| {});
    // Tests turn callers away hundreds of times. The real wait is tested by itself.
    cfg.fail_delay = Duration::from_millis(5);
    cfg
}

pub fn hub_with(dir: PathBuf, edit: impl FnOnce(&mut HubConfig)) -> HubHandle {
    let mut cfg = quiet(HubConfig::new(dir, TOKEN));
    edit(&mut cfg);
    Hub::bind("127.0.0.1:0".parse().unwrap(), cfg)
        .unwrap()
        .spawn()
}

pub fn hub(dir: PathBuf) -> HubHandle {
    hub_with(dir, |_| {})
}

pub fn url(addr: SocketAddr) -> HubUrl {
    HubUrl::parse(&format!("http://{addr}")).unwrap()
}

pub fn client(addr: SocketAddr) -> HttpStore {
    HttpStore::with_retry(url(addr), TOKEN, Retry::instant())
}

/// A name shaped like a segment's.
pub fn name(n: u64) -> String {
    format!("0123456789abcdef/fedcba9876543210/{n:016x}-{n:016x}.seg")
}

pub fn bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

pub struct Raw {
    pub code: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Raw {
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
}

/// Send exactly the bytes given and read one answer (to the end of the
/// connection or the body length). For requests a good client never makes.
pub fn raw_bytes(addr: SocketAddr, request: &[u8]) -> Raw {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(request).unwrap();
    read_answer(&mut s)
}

pub fn read_answer(s: &mut TcpStream) -> Raw {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).into_owned();
            let mut lines = head.split("\r\n");
            let code = lines
                .next()
                .unwrap()
                .split(' ')
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
                .collect();
            let len: usize = headers
                .iter()
                .find(|(k, _)| k == "content-length")
                .map_or(0, |(_, v)| v.parse().unwrap());
            while buf.len() < i + 4 + len {
                let n = s.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            return Raw {
                code,
                headers,
                body: buf[i + 4..].to_vec(),
            };
        }
        let n = s.read(&mut tmp).unwrap_or(0);
        if n == 0 {
            panic!(
                "connection closed with no answer; got {:?}",
                String::from_utf8_lossy(&buf)
            );
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

/// A well-formed, properly proved request, with `extra` headers that are also
/// covered when they are the ones the proof names.
pub fn signed(
    addr: SocketAddr,
    method: &str,
    target: &str,
    cov: &Covered,
    extra: &[(&str, &str)],
    body: &[u8],
) -> Raw {
    signed_with(addr, TOKEN, method, target, cov, extra, body)
}

pub fn signed_with(
    addr: SocketAddr,
    token: &str,
    method: &str,
    target: &str,
    cov: &Covered,
    extra: &[(&str, &str)],
    body: &[u8],
) -> Raw {
    let key = auth::derive_key(token);
    let mut req = format!("{method} {target} HTTP/1.1\r\nhost: {addr}\r\nconnection: close\r\n");
    req.push_str(&format!(
        "authorization: {}\r\n",
        auth::header_value(&key, method, target, cov)
    ));
    if let Some(n) = cov.content_length {
        req.push_str(&format!("content-length: {n}\r\n"));
    }
    if let Some(s) = &cov.sha256 {
        req.push_str(&format!("x-kibiina-sha256: {s}\r\n"));
    }
    if let Some(n) = cov.total {
        req.push_str(&format!("x-kibiina-total: {n}\r\n"));
    }
    if let Some(n) = cov.offset {
        req.push_str(&format!("x-kibiina-offset: {n}\r\n"));
    }
    for (k, v) in extra {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    let mut all = req.into_bytes();
    all.extend_from_slice(body);
    raw_bytes(addr, &all)
}

pub fn hexs(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn put_cov(body: &[u8]) -> Covered {
    Covered {
        content_length: Some(body.len() as u64),
        sha256: Some(hexs(&sha256(body))),
        total: None,
        offset: None,
    }
}

/// A TCP proxy that cuts each connection after it has carried a number of
/// bytes, one number per connection in turn, then lets later ones through.
/// `cut_up` counts bytes toward the hub, `cut_down` toward the client.
pub struct Flaky {
    pub addr: SocketAddr,
    pub connections: Arc<AtomicU32>,
    /// Every byte that crossed the proxy, both ways: what a watcher on the
    /// Wi-Fi would see.
    pub seen: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
}

impl Flaky {
    pub fn start(to: SocketAddr, cut_up: Vec<usize>, cut_down: Vec<usize>) -> Flaky {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (c2, s2, seen2) = (connections.clone(), stop.clone(), seen.clone());
        let plan = Arc::new(Mutex::new((cut_up, cut_down)));
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s2.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(client) = conn else { continue };
                let i = c2.fetch_add(1, Ordering::SeqCst) as usize;
                let (up, down) = {
                    let p = plan.lock().unwrap();
                    (p.0.get(i).copied(), p.1.get(i).copied())
                };
                let Ok(server) = TcpStream::connect(to) else {
                    continue;
                };
                let (c_r, s_w) = (client.try_clone().unwrap(), server.try_clone().unwrap());
                let (s_r, c_w) = (server, client);
                let (a, b) = (seen2.clone(), seen2.clone());
                std::thread::spawn(move || pipe(c_r, s_w, up, a));
                std::thread::spawn(move || pipe(s_r, c_w, down, b));
            }
        });
        Flaky {
            addr,
            connections,
            seen,
            stop,
        }
    }
}

impl Drop for Flaky {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

fn pipe(mut from: TcpStream, mut to: TcpStream, cut: Option<usize>, seen: Arc<Mutex<Vec<u8>>>) {
    let mut left = cut.unwrap_or(usize::MAX);
    let mut buf = [0u8; 2048];
    while let Ok(n) = from.read(&mut buf) {
        if n == 0 {
            break;
        }
        let send = n.min(left);
        seen.lock().unwrap().extend_from_slice(&buf[..send]);
        if to.write_all(&buf[..send]).is_err() {
            break;
        }
        left -= send;
        if left == 0 {
            break;
        }
    }
    let _ = to.shutdown(std::net::Shutdown::Both);
    let _ = from.shutdown(std::net::Shutdown::Both);
}

/// The secure road: a hub that speaks only it, and the keys a device needs.
pub struct Secure {
    pub hub_secret: [u8; 32],
    pub psk: [u8; 32],
    pub secrets: Arc<kibiina_net::Secrets>,
    pub roster: Arc<kibiina_net::Roster>,
}

/// The hub's key for a new link secret, in tests.
pub const BOX_SECRET: [u8; 32] = [43; 32];
/// The hub's post-quantum key, in tests.
pub const KEM_SECRET: [u8; 32] = [44; 32];

impl Secure {
    pub fn new() -> Self {
        Secure {
            hub_secret: [41; 32],
            psk: [42; 32],
            secrets: Arc::new(kibiina_net::Secrets::in_memory([42; 32])),
            roster: Arc::new(kibiina_net::Roster::in_memory()),
        }
    }

    pub fn hub_public(&self) -> [u8; 32] {
        kibiina_crypto::channel::public_of(&self.hub_secret)
    }

    pub fn config(&self, claim_open: bool) -> kibiina_net::SecureConfig {
        kibiina_net::SecureConfig {
            hub_secret: self.hub_secret,
            secrets: self.secrets.clone(),
            box_secret: BOX_SECRET,
            roster: self.roster.clone(),
            claim_open,
            expect: None,
            kem_secret: Some(KEM_SECRET),
            require_pq: false,
        }
    }

    /// The khub:// address a device is given (secret left out, as it is stored).
    pub fn url(&self, addr: SocketAddr) -> HubUrl {
        HubUrl::parse(&format!(
            "khub://{}@{addr}",
            kibiina_core::hex::encode(&self.hub_public())
        ))
        .unwrap()
    }

    pub fn link(&self, device_secret: [u8; 32]) -> kibiina_net::Link {
        kibiina_net::Link {
            device_secret,
            hub_public: self.hub_public(),
            psk: self.psk,
            older: Vec::new(),
        }
    }

    pub fn client(&self, addr: SocketAddr, device_secret: [u8; 32]) -> HttpStore {
        HttpStore::secure_with_retry(self.url(addr), self.link(device_secret), Retry::instant())
    }
}

/// A device secret for tests, and its public key.
pub fn device(n: u8) -> ([u8; 32], [u8; 32]) {
    let s = [n; 32];
    (s, kibiina_crypto::channel::public_of(&s))
}
