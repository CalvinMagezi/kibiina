//! Finding a hub again after its address changed (ADR-0052). A device asks the
//! networks it is on; only a hub that holds the link secret answers. Nothing in
//! a packet names a circle, a person or a device, and nothing is sent unless a
//! device cannot reach the addresses it already has.
//!
//! The wire, over UDP, on the same port number as the hub's TCP port:
//!
//! * ask (32 bytes): 16 random bytes, then the first 16 bytes of
//!   `HMAC(key, "ask" || those)`.
//! * answer (18 bytes): the first 16 bytes of
//!   `HMAC(key, "here" || the random bytes || port)`, then the port.
//!
//! `key = HMAC(link secret, "kibiina-find/1" || hub public key)`.
//!
//! An answer only proposes an address. The secure hello of ADR-0023 still has
//! to work there, with the pinned hub key, so a false answer costs one failed
//! try and reveals nothing.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kibiina_core::crypto::Entropy;
use kibiina_crypto::OsEntropy;
use kibiina_crypto::mac::{ct_eq, hmac_sha256};

use crate::lan;
use crate::secrets::Secrets;

pub const ASK_LEN: usize = 32;
pub const ANSWER_LEN: usize = 18;
const LABEL: &[u8] = b"kibiina-find/1";
/// Answers in any one second, so a flood cannot make the hub busy or loud.
const PER_SECOND: u32 = 20;
/// Asks remembered, so the same one is not answered twice.
const SEEN: usize = 1024;
/// How long an answering thread waits before it looks whether to stop.
const TICK: Duration = Duration::from_millis(250);

fn key(hub_public: &[u8; 32], secret: &[u8; 32]) -> [u8; 32] {
    hmac_sha256(secret, &[LABEL, hub_public].concat())
}

fn tag(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 16] {
    let full = hmac_sha256(key, &parts.concat());
    let mut t = [0; 16];
    t.copy_from_slice(&full[..16]);
    t
}

fn ask(key: &[u8; 32], nonce: &[u8; 16]) -> [u8; ASK_LEN] {
    let mut p = [0; ASK_LEN];
    p[..16].copy_from_slice(nonce);
    p[16..].copy_from_slice(&tag(key, &[b"ask", nonce]));
    p
}

fn answer(key: &[u8; 32], nonce: &[u8; 16], port: u16) -> [u8; ANSWER_LEN] {
    let p = port.to_be_bytes();
    let mut a = [0; ANSWER_LEN];
    a[..16].copy_from_slice(&tag(key, &[b"here", nonce, &p]));
    a[16..].copy_from_slice(&p);
    a
}

/// How a device looks for its hub.
#[derive(Debug, Clone)]
pub struct Search {
    /// Where to ask. `None` asks every network this device is on.
    pub targets: Option<Vec<SocketAddr>>,
    /// The longest one search waits for an answer.
    pub wait: Duration,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            targets: None,
            wait: Duration::from_millis(1500),
        }
    }
}

/// One question of a search.
struct Question {
    key: [u8; 32],
    nonce: [u8; 16],
    packet: [u8; ASK_LEN],
    v4: bool,
}

/// What a search asks: for each secret, one question over IPv4 and another
/// over IPv6. A hub answers a question once, so with one for both, whichever
/// arrived first was the only one answered (G-512).
fn questions(hub_public: &[u8; 32], secrets: &[[u8; 32]]) -> Vec<Question> {
    secrets
        .iter()
        .flat_map(|s| [(s, true), (s, false)])
        .map(|(s, v4)| {
            let k = key(hub_public, s);
            let mut nonce = [0; 16];
            OsEntropy.fill(&mut nonce);
            Question {
                key: k,
                nonce,
                packet: ask(&k, &nonce),
                v4,
            }
        })
        .collect()
}

/// Ask for the hub with this public key, with every secret this device holds,
/// on the given ports. Returns the addresses that answered, the steadiest first
/// ([`unsteadiness`]) and otherwise in the order they did. Ends soon after the
/// first answer from a steady address, and a little later when only link-local
/// ones have answered.
pub fn search(
    hub_public: &[u8; 32],
    secrets: &[[u8; 32]],
    ports: &[u16],
    how: &Search,
) -> Vec<SocketAddr> {
    let v4 = client_socket((Ipv4Addr::UNSPECIFIED, 0).into()).ok();
    if let Some(s) = &v4 {
        let _ = s.set_broadcast(true);
    }
    let v6 = client_socket((std::net::Ipv6Addr::UNSPECIFIED, 0).into()).ok();
    if v4.is_none() && v6.is_none() {
        return Vec::new();
    }
    let targets: Vec<SocketAddr> = match &how.targets {
        Some(t) => t.clone(),
        None => ports.iter().flat_map(|p| lan::search_targets(*p)).collect(),
    };
    let asks = questions(hub_public, secrets);
    let send = || {
        for t in &targets {
            let sock = if t.is_ipv4() { &v4 } else { &v6 };
            let Some(sock) = sock else { continue };
            for q in asks.iter().filter(|q| q.v4 == t.is_ipv4()) {
                // A network that is down or refuses broadcast is not an error:
                // another may answer.
                let _ = sock.send_to(&q.packet, t);
            }
        }
    };
    // Wi-Fi drops broadcast often and nothing resends it, so ask three times.
    let mut later = VecDeque::from([Duration::from_millis(300), Duration::from_millis(900)]);
    let start = Instant::now();
    let mut end = start + how.wait;
    let mut found = Vec::new();
    send();
    while Instant::now() < end {
        if later.front().is_some_and(|d| start.elapsed() >= *d)
            && !found.iter().any(|a: &SocketAddr| steady(a.ip()))
        {
            later.pop_front();
            send();
        }
        for sock in [&v4, &v6].into_iter().flatten() {
            let mut buf = [0; 64];
            let Ok((n, from)) = sock.recv_from(&mut buf) else {
                continue;
            };
            if n != ANSWER_LEN {
                continue;
            }
            let port = u16::from_be_bytes([buf[16], buf[17]]);
            let ours = asks
                .iter()
                .any(|q| ct_eq(&answer(&q.key, &q.nonce, port)[..16], &buf[..16]));
            if !ours || port == 0 {
                continue;
            }
            let mut at = from;
            at.set_port(port);
            if !found.contains(&at) {
                // A moment more, in case a better way in answers too. From a
                // link-local address alone, long enough to ask again: the
                // other ask may have been lost (G-512).
                if steady(at.ip()) {
                    end = end.min(Instant::now() + Duration::from_millis(150));
                } else if found.is_empty() {
                    end = end.min(Instant::now() + Duration::from_millis(600));
                }
                found.push(at);
            }
        }
    }
    // Which answer came first is luck (G-826). The sort keeps that order
    // among equals.
    found.sort_by_key(|a| unsteadiness(a.ip()));
    found
}

fn steady(ip: IpAddr) -> bool {
    unsteadiness(ip) < 2
}

/// How likely an address is to stop working by itself. A link-local one is
/// made up by the device or, over IPv6, tied to a network card's number.
fn unsteadiness(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(a) if !a.is_link_local() => 0,
        IpAddr::V6(a) if !a.is_unicast_link_local() => 1,
        _ => 2,
    }
}

fn client_socket(bind: SocketAddr) -> io::Result<UdpSocket> {
    let s = UdpSocket::bind(bind)?;
    s.set_read_timeout(Some(Duration::from_millis(20)))?;
    Ok(s)
}

#[derive(Default)]
struct Guard {
    seen: HashSet<[u8; 16]>,
    order: VecDeque<[u8; 16]>,
    second: Option<Instant>,
    answered: u32,
}

impl Guard {
    /// May this ask be answered? Only asks that carry a right tag get here, so
    /// noise cannot push real ones out of the memory.
    fn take(&mut self, nonce: [u8; 16], now: Instant) -> bool {
        if self
            .second
            .is_none_or(|s| now.duration_since(s) >= Duration::from_secs(1))
        {
            self.second = Some(now);
            self.answered = 0;
        }
        if self.answered >= PER_SECOND || !self.seen.insert(nonce) {
            return false;
        }
        self.order.push_back(nonce);
        if self.order.len() > SEEN
            && let Some(old) = self.order.pop_front()
        {
            self.seen.remove(&old);
        }
        self.answered += 1;
        true
    }
}

struct Answering {
    hub_public: [u8; 32],
    secrets: Arc<Secrets>,
    port: u16,
    guard: Mutex<Guard>,
    stop: AtomicBool,
}

impl Answering {
    fn hear(&self, sock: &UdpSocket) {
        let mut buf = [0; 64];
        while !self.stop.load(Ordering::SeqCst) {
            let (n, from) = match sock.recv_from(&mut buf) {
                Ok(x) => x,
                Err(e) => {
                    if !matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) {
                        // A network that went away: wait, do not spin.
                        std::thread::sleep(TICK);
                    }
                    continue;
                }
            };
            if let Some(a) = self.answer_to(&buf[..n], from.ip()) {
                let _ = sock.send_to(&a, from);
            }
        }
    }

    /// The answer for a packet, or silence.
    fn answer_to(&self, packet: &[u8], from: IpAddr) -> Option<[u8; ANSWER_LEN]> {
        // A hub with a public address stays quiet to the internet: a device
        // that can see it there has its address already.
        if packet.len() != ASK_LEN || !lan::is_near(from) {
            return None;
        }
        let nonce: [u8; 16] = packet[..16].try_into().ok()?;
        let k = self
            .secrets
            .all()
            .iter()
            .map(|s| key(&self.hub_public, s))
            .find(|k| ct_eq(&ask(k, &nonce)[16..], &packet[16..]))?;
        let ok = self
            .guard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take(nonce, Instant::now());
        ok.then(|| answer(&k, &nonce, self.port))
    }
}

/// The hub's side: threads that answer until this is dropped.
pub struct Responder {
    shared: Arc<Answering>,
    threads: Vec<JoinHandle<()>>,
}

impl Responder {
    /// Answer on these sockets that the hub with this key listens on `port`.
    pub fn start(
        sockets: Vec<UdpSocket>,
        hub_public: [u8; 32],
        secrets: Arc<Secrets>,
        port: u16,
    ) -> Responder {
        let shared = Arc::new(Answering {
            hub_public,
            secrets,
            port,
            guard: Mutex::new(Guard::default()),
            stop: AtomicBool::new(false),
        });
        let threads = sockets
            .into_iter()
            .filter_map(|s| {
                s.set_read_timeout(Some(TICK)).ok()?;
                let shared = shared.clone();
                std::thread::Builder::new()
                    .name("kibiina-hub-find".into())
                    .stack_size(256 * 1024)
                    .spawn(move || shared.hear(&s))
                    .ok()
            })
            .collect();
        Responder { shared, threads }
    }

    /// The sockets a hub on the network listens on: IPv4, and IPv6 beside it.
    /// A system with no IPv6 gets the first alone.
    pub fn sockets(port: u16) -> io::Result<Vec<UdpSocket>> {
        let mut out = vec![UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?];
        if let Ok(v6) = lan::udp_v6_only(port) {
            out.push(v6);
        }
        Ok(out)
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// What a hub does with a packet that came from `from`, for the fuzzers. The
/// secret and key are fixed; `forge` builds a right question for them.
#[cfg(feature = "fuzzing")]
pub mod fuzzing {
    use std::net::IpAddr;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    use super::{ASK_LEN, Answering, Guard, ask, key};
    use crate::secrets::Secrets;

    const HUB: [u8; 32] = [7; 32];
    const SECRET: [u8; 32] = [1; 32];

    pub fn answers(packet: &[u8], from: IpAddr) -> Option<Vec<u8>> {
        let hub = Answering {
            hub_public: HUB,
            secrets: Arc::new(Secrets::in_memory(SECRET)),
            port: 8787,
            guard: Mutex::new(Guard::default()),
            stop: AtomicBool::new(false),
        };
        hub.answer_to(packet, from).map(|a| a.to_vec())
    }

    pub fn forge(nonce: [u8; 16]) -> [u8; ASK_LEN] {
        ask(&key(&HUB, &SECRET), &nonce)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUB: [u8; 32] = [7; 32];

    fn responder(secrets: Arc<Secrets>, port: u16) -> (Responder, SocketAddr) {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = s.local_addr().unwrap();
        (Responder::start(vec![s], HUB, secrets, port), at)
    }

    fn how(at: SocketAddr) -> Search {
        Search {
            targets: Some(vec![at]),
            wait: Duration::from_millis(1200),
        }
    }

    #[test]
    fn the_steadiest_address_comes_first() {
        let mut found: Vec<IpAddr> = ["fe80::1", "169.254.1.2", "fd00::1", "192.168.1.9"]
            .iter()
            .map(|a| a.parse().unwrap())
            .collect();
        found.sort_by_key(|a| unsteadiness(*a));
        let order: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_eq!(order, ["192.168.1.9", "fd00::1", "fe80::1", "169.254.1.2"]);
    }

    #[test]
    fn only_a_holder_of_a_secret_gets_an_answer() {
        let secrets = Arc::new(Secrets::in_memory([1; 32]));
        secrets.add(1, [2; 32]).unwrap();
        let (_r, at) = responder(secrets, 9000);
        let want: SocketAddr = "127.0.0.1:9000".parse().unwrap();
        // The newest secret, an earlier one, and one the hub never had among
        // others.
        assert_eq!(search(&HUB, &[[2; 32]], &[], &how(at)), [want]);
        assert_eq!(search(&HUB, &[[1; 32]], &[], &how(at)), [want]);
        assert_eq!(search(&HUB, &[[9; 32], [2; 32]], &[], &how(at)), [want]);
        assert!(search(&HUB, &[[9; 32]], &[], &how(at)).is_empty());
        // The right secret for another hub.
        assert!(search(&[8; 32], &[[2; 32]], &[], &how(at)).is_empty());
    }

    #[test]
    fn a_false_answer_is_not_taken() {
        // Something on the port that answers every ask with noise, and with a
        // copy of the ask.
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = s.local_addr().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let t = std::thread::spawn(move || {
            let mut buf = [0; 64];
            if let Ok((n, from)) = s.recv_from(&mut buf) {
                let _ = s.send_to(&[0x55; ANSWER_LEN], from);
                let _ = s.send_to(&buf[..ANSWER_LEN.min(n)], from);
            }
        });
        assert!(search(&HUB, &[[2; 32]], &[], &how(at)).is_empty());
        t.join().unwrap();
    }

    #[test]
    fn a_hub_answers_over_both_families_of_one_search() {
        let a = Answering {
            hub_public: HUB,
            secrets: Arc::new(Secrets::in_memory([1; 32])),
            port: 8787,
            guard: Mutex::new(Guard::default()),
            stop: AtomicBool::new(false),
        };
        let asked = questions(&HUB, &[[1; 32]]);
        assert_eq!(asked.len(), 2);
        assert_ne!(asked[0].v4, asked[1].v4);
        let near: IpAddr = "192.168.1.9".parse().unwrap();
        for q in &asked {
            assert!(a.answer_to(&q.packet, near).is_some());
        }
    }

    #[test]
    fn the_same_ask_is_answered_once_and_the_internet_not_at_all() {
        let a = Answering {
            hub_public: HUB,
            secrets: Arc::new(Secrets::in_memory([1; 32])),
            port: 8787,
            guard: Mutex::new(Guard::default()),
            stop: AtomicBool::new(false),
        };
        let k = key(&HUB, &[1; 32]);
        let near: IpAddr = "192.168.1.9".parse().unwrap();
        let packet = ask(&k, &[3; 16]);
        assert!(
            a.answer_to(&packet, "203.0.113.9".parse().unwrap())
                .is_none()
        );
        assert_eq!(a.answer_to(&packet, near), Some(answer(&k, &[3; 16], 8787)));
        assert!(a.answer_to(&packet, near).is_none(), "a replay");
        // Never larger than what was asked, so it cannot be used to flood.
        const { assert!(ANSWER_LEN < ASK_LEN) };
        for bad in [&packet[..31], &[0u8; 32][..], &[]] {
            assert!(a.answer_to(bad, near).is_none());
        }
    }

    #[test]
    fn a_flood_of_right_asks_gets_twenty_answers_a_second() {
        let mut g = Guard::default();
        let now = Instant::now();
        let taken = (0..100u8).filter(|i| g.take([*i; 16], now)).count();
        assert_eq!(taken, PER_SECOND as usize);
        assert!(g.take([200; 16], now + Duration::from_secs(1)));
    }
}
