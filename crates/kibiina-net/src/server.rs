//! The hub: a blind store served over HTTP. It keeps named byte strings in a
//! folder and knows nothing about circles, keys or what the bytes mean
//! (ADR-0010, ADR-0021). The wire contract is in `docs/HUB.md`.
//!
//! Safe by default, because a hub on a spare phone or an old laptop is a thing
//! people forget is running:
//!
//! * Every request needs the token's proof (see [`crate::auth`]) or, on the
//!   secure road, a device on the roster (see [`crate::roster`], ADR-0023).
//!   There is no open mode.
//! * It binds to the address it is given, and the CLI gives loopback unless
//!   the person asks for the network. Opened to the network on IPv4, it opens
//!   the same port to IPv6 neighbours, and answers a device that lost its
//!   address and holds the link secret (see [`crate::find`], ADR-0052).
//! * A quota (`max_bytes`) with its last part kept for records, a share for
//!   each member device (see [`crate::share`], ADR-0045), a size cap per
//!   object, a cap on connections,
//!   timeouts on every read, and a wait before a wrong proof or a failed hello
//!   is turned away. No address is ever shut out (ADR-0047).
//! * It never deletes, never overwrites, and never follows a link out of its
//!   folder.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use kibiina_crypto::hybrid;
use kibiina_crypto::mac::{Sha256Stream, sha256};
use kibiina_sync::{Links, place_new, validate_name};

use crate::auth::{self, Covered, MIN_TOKEN, Verdict};
use crate::find::Responder;
use crate::http::{Head, HeadError, hex, read_body, read_head, skip_body, write_message};
use crate::lan;
use crate::roster::{self, Level, Roster, RosterError};
use crate::secrets::{Secrets, SecretsError};
use crate::share::{self, Kind, Ledger, Shares};
use crate::wire::{self, Tap, Wire};

mod listing;
mod room;
use listing::{ListAsk, list};
use room::{Caller, takes_a_directory};

/// A sealed link secret is about 1.2 KB.
const MAX_SEALED_SECRET: u64 = 2048;
/// The fewest bytes of a device's channel key that can name the hub's owner
/// (`SecureConfig::expect`). 64 bits: too many to make a key that fits.
pub const MIN_EXPECT: usize = 8;
/// The largest object, in bytes. A segment is at most 8 MiB open (spec 05).
pub const MAX_OBJECT: u64 = 16 << 20;
/// How long a caller that is turned away is held first (the default).
const FAIL_DELAY: Duration = Duration::from_secs(2);
/// The same caller is written to the log once in this long.
const LOG_EVERY: Duration = Duration::from_secs(60);
/// A half-sent upload is kept this long, then dropped.
const PART_TTL: Duration = Duration::from_secs(3600);
/// A body this small is read and thrown away after an early answer, so the
/// connection can carry on. A larger one closes the connection. It covers one
/// piece of an upload and one piece of a kept file: closing on a sender that is
/// still writing can lose the answer that says why it was refused.
const SKIP_LIMIT: u64 = 320 * 1024;

/// The secure road of ADR-0023: a Noise channel, and a roster of devices.
pub struct SecureConfig {
    /// The hub's own agreement secret. Its public half is in the link line.
    pub hub_secret: [u8; 32],
    /// The secrets the hub answers to, the newest of them in the link line.
    pub secrets: Arc<Secrets>,
    /// The hub's key for receiving a new link secret (X-Wing, ADR-0043).
    pub box_secret: [u8; 32],
    /// Who may call. The hub keeps it, and admins and the runner replace it.
    pub roster: Arc<Roster>,
    /// A hub with an empty roster belongs to the first device that gets
    /// through the handshake. False refuses everyone until the roster is set.
    pub claim_open: bool,
    /// The start of the channel key of the only device that may claim an empty
    /// hub (G-142). `None` lets any device with the link line claim it. The
    /// caller must give enough bytes that nobody can make a key that fits:
    /// see [`MIN_EXPECT`].
    pub expect: Option<Vec<u8>>,
}

/// Whether a device that lost the hub's address can ask for it (ADR-0052).
/// Only ever on the secure road: the question is proved with the link secret.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Discover {
    /// When the hub listens beyond this device.
    #[default]
    Auto,
    Off,
    /// On this address only. For tests.
    At(SocketAddr),
}

pub struct HubConfig {
    /// The folder that holds everything.
    pub dir: PathBuf,
    /// The shared secret. At least [`MIN_TOKEN`] characters.
    pub token: String,
    /// Stop taking writes past this many bytes (the answer is 507). 0 means no limit.
    pub max_bytes: u64,
    /// The end of `max_bytes` that only records may use, so pictures cannot
    /// stop the milk records from being backed up (ADR-0045). `None` is 128 MiB,
    /// or an eighth of a small limit.
    pub records_room: Option<u64>,
    /// What each member device may store on the secure road (ADR-0045).
    pub shares: Shares,
    /// Accept the browser's `Authorization: Bearer`. Always on for loopback.
    pub allow_bearer: bool,
    /// The secure road. With it set, a connection that opens with the secure
    /// hello is served on it.
    pub secure: Option<SecureConfig>,
    /// Serve the plain road with the shared token as well. Turn it off to speak
    /// only the secure road.
    pub allow_plain: bool,
    pub discover: Discover,
    /// Try a hard link to give an upload its name. Turn it off for a folder
    /// that refuses links (Android, Termux, some shares): the hub then goes
    /// straight to a claim and a rename. With it on, a refused link falls back
    /// by itself, so this only saves the failed try (G-270).
    pub use_links: bool,
    /// Extra `Host` names to accept on loopback (a tunnel's name).
    pub allowed_hosts: Vec<String>,
    pub max_connections: usize,
    /// Connections one address may hold at once, so a single device on the
    /// network cannot take every slot and leave the farm's own devices waiting
    /// (G-224). 0 means no limit. Not applied to a hub that listens on loopback
    /// only, where every connection comes from this machine or its tunnel.
    pub max_per_address: usize,
    /// How long a wrong proof, a failed hello or a device that is not on the
    /// list is held before it is turned away. The connection keeps its slot
    /// meanwhile, so the caps on connections also cap how fast anyone can try.
    pub fail_delay: Duration,
    /// How long a request head may take to arrive.
    pub head_timeout: Duration,
    /// How long a quiet connection is kept for the next request.
    pub idle_timeout: Duration,
    /// How long one read of a body may wait.
    pub read_timeout: Duration,
    /// How long a whole body may take. A farm link is poor.
    pub body_timeout: Duration,
    /// Where one-line notices go.
    pub log: Arc<dyn Fn(&str) + Send + Sync>,
}

impl HubConfig {
    pub fn new(dir: impl Into<PathBuf>, token: impl Into<String>) -> Self {
        Self {
            dir: dir.into(),
            token: token.into(),
            max_bytes: 1 << 30,
            records_room: None,
            shares: Shares::default(),
            allow_bearer: false,
            secure: None,
            allow_plain: true,
            discover: Discover::Auto,
            use_links: true,
            allowed_hosts: Vec::new(),
            max_connections: 64,
            max_per_address: 16,
            fail_delay: FAIL_DELAY,
            head_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(30),
            read_timeout: Duration::from_secs(30),
            body_timeout: Duration::from_secs(15 * 60),
            log: Arc::new(|m| eprintln!("kibiina hub: {m}")),
        }
    }
}

struct Shared {
    /// When each unlisted key was last written to the log.
    strangers: Mutex<HashMap<[u8; 32], Instant>>,
    /// When each address that sent a wrong proof or hello was last written to
    /// the log. For the log only: it decides nothing.
    wrong: Mutex<HashMap<IpAddr, Instant>>,
    cfg: HubConfig,
    key: [u8; 32],
    loopback: bool,
    bearer: bool,
    used: Mutex<u64>,
    ledger: Ledger,
    /// When each refusal for room was last written to the log.
    refusals: Mutex<HashMap<([u8; 32], Kind), Instant>>,
    busy: Mutex<HashSet<String>>,
    connections: AtomicUsize,
    per_address: Mutex<HashMap<IpAddr, usize>>,
    tmp_n: AtomicU64,
    stop: AtomicBool,
}

impl Shared {
    fn log(&self, m: &str) {
        (self.cfg.log)(m);
    }

    fn release(&self, n: u64) {
        let mut used = self.used.lock().unwrap();
        *used = used.saturating_sub(n);
    }

    /// A wrong proof or a hello that failed. The caller is held for
    /// `fail_delay` and then turned away. Nothing is remembered against its
    /// address: many people share one behind a tunnel, a VPN or a phone
    /// company, and one stranger must not close the door on them (G-138,
    /// G-143, ADR-0047).
    fn turn_away(&self, ip: IpAddr) {
        if once_a_minute(&self.wrong, ip) {
            self.log(&format!(
                "{ip}: a try with a wrong key or link secret was turned away. Each one is slowed, and nobody is shut out"
            ));
        }
        std::thread::sleep(self.cfg.fail_delay);
    }

    /// A caller that passed the handshake but is not on the roster. It holds
    /// the link line's secret, so it is no guesser. It is held like any other
    /// caller turned away, so a removed device in a loop costs the hub little,
    /// and it is logged once a minute for each key.
    fn turn_away_stranger(&self, device: &[u8; 32], ip: IpAddr) {
        if once_a_minute(&self.strangers, *device) {
            let waiting = self
                .cfg
                .secure
                .as_ref()
                .is_some_and(|s| s.expect.is_some() && s.roster.is_empty());
            let why = if waiting {
                "this hub has no owner yet and waits for the device named with --expect"
            } else {
                "it is not on this hub's list. A new or restored device is listed when an admin device runs `kibiina sync`"
            };
            self.log(&format!(
                "{ip}: device {} got no answer: {why}",
                hex(&device[..6])
            ));
        }
        std::thread::sleep(self.cfg.fail_delay);
    }
}

/// True when `key` has not been logged in the last [`LOG_EVERY`]. The map is
/// bounded: a flood of new keys goes unlogged rather than filling memory.
fn once_a_minute<K: std::hash::Hash + Eq>(seen: &Mutex<HashMap<K, Instant>>, key: K) -> bool {
    let now = Instant::now();
    let mut m = seen.lock().unwrap_or_else(|e| e.into_inner());
    if m.len() > 256 {
        m.retain(|_, t| now.duration_since(*t) < LOG_EVERY);
        if m.len() > 256 {
            return false;
        }
    }
    if m.get(&key)
        .is_some_and(|t| now.duration_since(*t) < LOG_EVERY)
    {
        return false;
    }
    m.insert(key, now);
    true
}

pub struct Hub {
    listener: TcpListener,
    /// IPv6 beside an IPv4 hub that is open to the network. Takes neighbours
    /// only.
    beside: Option<TcpListener>,
    /// Where asks for this hub arrive.
    finders: Vec<UdpSocket>,
    shared: Arc<Shared>,
}

/// A running hub in a background thread, for tests and for a device that does
/// other work too.
pub struct HubHandle {
    addr: SocketAddr,
    find: Option<SocketAddr>,
    beside: bool,
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    responder: Option<Responder>,
}

impl HubHandle {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Where the hub answers a device that looks for it, if it does.
    pub fn find_addr(&self) -> Option<SocketAddr> {
        self.find
    }

    /// Bytes held now, for tests.
    pub fn used(&self) -> u64 {
        *self.shared.used.lock().unwrap()
    }

    /// The roster of the secure road, for the device that runs the hub.
    pub fn roster(&self) -> Option<Arc<Roster>> {
        self.shared.cfg.secure.as_ref().map(|s| s.roster.clone())
    }

    pub fn stop(mut self) {
        self.shut();
    }

    fn shut(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.responder = None;
        // Wake the accept calls. A hub listening on every address is reached on
        // this machine's own: Windows refuses a connection to `0.0.0.0`, and
        // the wait for the accept would then never end (G-517).
        let mut wake = self.addr;
        if wake.ip().is_unspecified() {
            wake.set_ip(match wake {
                SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
            });
        }
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(1));
        if self.beside {
            let v6 = SocketAddr::new(Ipv6Addr::LOCALHOST.into(), self.addr.port());
            let _ = TcpStream::connect_timeout(&v6, Duration::from_secs(1));
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for HubHandle {
    fn drop(&mut self) {
        self.shut();
    }
}

impl Hub {
    pub fn bind(addr: SocketAddr, cfg: HubConfig) -> io::Result<Hub> {
        if !cfg.allow_plain && cfg.secure.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a hub with no plain road needs the secure road",
            ));
        }
        if let Some(e) = cfg.secure.as_ref().and_then(|s| s.expect.as_ref())
            && !(MIN_EXPECT..=32).contains(&e.len())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the expected device number must be {MIN_EXPECT} to 32 bytes"),
            ));
        }
        if cfg.token.len() < MIN_TOKEN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the token must be at least {MIN_TOKEN} characters"),
            ));
        }
        fs::create_dir_all(&cfg.dir)?;
        let listener = TcpListener::bind(addr)?;
        let loopback = listener.local_addr()?.ip().is_loopback();
        let (ledger, warning) = Ledger::open(cfg.shares.file.clone());
        if let Some(w) = warning {
            (cfg.log)(w);
        }
        let shared = Arc::new(Shared {
            ledger,
            refusals: Mutex::new(HashMap::new()),
            key: auth::derive_key(&cfg.token),
            bearer: cfg.allow_bearer || loopback,
            loopback,
            used: Mutex::new(0),
            busy: Mutex::new(HashSet::new()),
            wrong: Mutex::new(HashMap::new()),
            strangers: Mutex::new(HashMap::new()),
            connections: AtomicUsize::new(0),
            per_address: Mutex::new(HashMap::new()),
            tmp_n: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            cfg,
        });
        sweep_parts(&shared);
        let total = size_of(&shared.cfg.dir);
        *shared.used.lock().unwrap() = total;
        let port = listener.local_addr()?.port();
        // Only the secure road goes to IPv6 by itself: a router that lets the
        // internet in over IPv6 must not find the shared-token road there.
        let beside = (addr.is_ipv4() && addr.ip().is_unspecified() && !shared.cfg.allow_plain)
            .then(|| lan::listen_v6_only(port).ok())
            .flatten();
        let finders = shared.finders(port);
        Ok(Hub {
            listener,
            beside,
            finders,
            shared,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.listener
            .local_addr()
            .expect("a bound listener has an address")
    }

    /// Serve until the process ends.
    pub fn serve(self) {
        let port = self.local_addr().port();
        let _responder = self.shared.respond(self.finders, port);
        if let Some(l) = self.beside {
            let sh = self.shared.clone();
            let _ = std::thread::Builder::new()
                .name("kibiina-hub-v6".into())
                .spawn(move || accept_loop(&l, &sh, true));
        }
        accept_loop(&self.listener, &self.shared, false);
    }

    /// Serve in a background thread.
    pub fn spawn(self) -> HubHandle {
        let addr = self.local_addr();
        let find = self.finders.first().and_then(|s| s.local_addr().ok());
        let responder = self.shared.respond(self.finders, addr.port());
        let beside = self.beside.is_some();
        let threads = [(Some(self.listener), false), (self.beside, true)]
            .into_iter()
            .filter_map(|(l, near_only)| l.map(|l| (l, near_only)))
            .map(|(l, near_only)| {
                let sh = self.shared.clone();
                std::thread::Builder::new()
                    .name("kibiina-hub".into())
                    .spawn(move || accept_loop(&l, &sh, near_only))
                    .expect("a thread can be started")
            })
            .collect();
        HubHandle {
            addr,
            find,
            beside,
            shared: self.shared,
            threads,
            responder,
        }
    }
}

impl Shared {
    /// The sockets asks for this hub arrive on. A hub that cannot open them
    /// still serves every device that knows where it is.
    fn finders(&self, port: u16) -> Vec<UdpSocket> {
        if self.cfg.secure.is_none() {
            return Vec::new();
        }
        let sockets = match self.cfg.discover {
            Discover::Off => return Vec::new(),
            Discover::Auto if self.loopback => return Vec::new(),
            Discover::Auto => Responder::sockets(port),
            Discover::At(a) => UdpSocket::bind(a).map(|s| vec![s]),
        };
        sockets.unwrap_or_else(|e| {
            self.log(&format!(
                "cannot answer devices that look for this hub ({e}). A device whose address for it is old needs the new line"
            ));
            Vec::new()
        })
    }

    fn respond(&self, sockets: Vec<UdpSocket>, port: u16) -> Option<Responder> {
        let sc = self.cfg.secure.as_ref()?;
        (!sockets.is_empty()).then(|| {
            Responder::start(
                sockets,
                kibiina_crypto::channel::public_of(&sc.hub_secret),
                sc.secrets.clone(),
                port,
            )
        })
    }
}

/// A connection's place among the hub's limits, given back when the thread
/// ends, even if it panics: a slot that leaked would be lost until restart.
struct Slot {
    sh: Arc<Shared>,
    ip: Option<IpAddr>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.sh.connections.fetch_sub(1, Ordering::SeqCst);
        if let Some(ip) = self.ip {
            let mut m = self
                .sh
                .per_address
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(n) = m.get_mut(&ip) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    m.remove(&ip);
                }
            }
        }
    }
}

/// Take a slot for a new connection, or say why not.
fn take_slot(sh: &Arc<Shared>, stream: &TcpStream) -> Option<Slot> {
    if sh.connections.fetch_add(1, Ordering::SeqCst) >= sh.cfg.max_connections {
        sh.connections.fetch_sub(1, Ordering::SeqCst);
        return None;
    }
    let mut ip = None;
    if sh.cfg.max_per_address > 0 && !sh.loopback {
        if let Ok(peer) = stream.peer_addr() {
            let mut m = sh.per_address.lock().unwrap_or_else(|e| e.into_inner());
            let n = m.entry(peer.ip()).or_insert(0);
            if *n >= sh.cfg.max_per_address {
                drop(m);
                sh.connections.fetch_sub(1, Ordering::SeqCst);
                return None;
            }
            *n += 1;
            ip = Some(peer.ip());
        }
    }
    Some(Slot { sh: sh.clone(), ip })
}

fn accept_loop(listener: &TcpListener, sh: &Arc<Shared>, near_only: bool) {
    for conn in listener.incoming() {
        if sh.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(mut stream) = conn else { continue };
        // The person asked for their own network, not for the internet.
        if near_only && !stream.peer_addr().is_ok_and(|a| lan::is_near(a.ip())) {
            continue;
        }
        let _ = stream.set_nodelay(true);
        let Some(slot) = take_slot(sh, &stream) else {
            let _ = write_message(
                &mut stream,
                "HTTP/1.1 503 Service Unavailable",
                &[
                    ("retry-after", "5".into()),
                    ("content-length", "0".into()),
                    ("connection", "close".into()),
                ],
                b"",
            );
            continue;
        };
        let sh = sh.clone();
        // A failed spawn drops the closure, and with it the slot.
        let _ = std::thread::Builder::new()
            .name("kibiina-hub-conn".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                handle(&sh, stream);
                drop(slot);
            });
    }
}

struct Out<'a> {
    w: &'a mut Wire,
}

impl Out<'_> {
    fn send(
        &mut self,
        code: u16,
        extra: &[(&str, String)],
        body: &[u8],
        close: bool,
    ) -> io::Result<()> {
        let reason = match code {
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            204 => "No Content",
            206 => "Partial Content",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            409 => "Conflict",
            411 => "Length Required",
            412 => "Precondition Failed",
            413 => "Payload Too Large",
            416 => "Range Not Satisfiable",
            426 => "Upgrade Required",
            422 => "Unprocessable Content",
            429 => "Too Many Requests",
            503 => "Service Unavailable",
            507 => "Insufficient Storage",
            _ => "Error",
        };
        let mut headers: Vec<(&str, String)> = vec![
            ("content-length", body.len().to_string()),
            ("cache-control", "no-store".into()),
            ("x-content-type-options", "nosniff".into()),
            (
                "connection",
                if close { "close" } else { "keep-alive" }.into(),
            ),
        ];
        headers.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
        write_message(self.w, &format!("HTTP/1.1 {code} {reason}"), &headers, body)
    }

    fn text(&mut self, code: u16, msg: &str, close: bool) -> io::Result<()> {
        self.send(
            code,
            &[("content-type", "text/plain".into())],
            msg.as_bytes(),
            close,
        )
    }
}

fn handle(sh: &Arc<Shared>, stream: TcpStream) {
    let Ok(peer) = stream.peer_addr() else { return };
    let ip = peer.ip();
    let secure_hello = match &sh.cfg.secure {
        Some(_) => match wire::peek_is_secure(&stream, sh.cfg.head_timeout) {
            Ok(b) => b,
            Err(_) => return,
        },
        None => false,
    };
    let (mut wire, who) = if secure_hello {
        match meet(sh, stream, ip) {
            Some((w, d)) => (w, Some(d)),
            None => return,
        }
    } else {
        (Wire::plain(stream, None), None)
    };
    let Ok(mut writer) = wire.take_writer() else {
        return;
    };
    let _ = writer.set_write_timeout(Some(sh.cfg.read_timeout));
    let mut reader = BufReader::with_capacity(32 * 1024, wire);
    if who.is_none() && !sh.cfg.allow_plain {
        let _ = Out { w: &mut writer }.text(
            426,
            "this hub speaks only the secure road: link with the khub:// line it printed",
            true,
        );
        writer.close_gently();
        return;
    }
    for n in 0..1000 {
        if sh.stop.load(Ordering::SeqCst) {
            break;
        }
        let within = if n == 0 {
            sh.cfg.head_timeout
        } else {
            sh.cfg.idle_timeout
        };
        let head = match read_head(&mut reader, within) {
            Ok(h) => h,
            Err(HeadError::Bad(why)) => {
                let _ = Out { w: &mut writer }.text(400, why, true);
                break;
            }
            Err(_) => break,
        };
        match one_request(sh, &mut reader, &mut writer, &head, ip, who.as_ref()) {
            Ok(true) => {}
            Ok(false) | Err(_) => break,
        }
    }
    writer.close_gently();
}

/// The secure hello. A device that cannot get through the handshake, or is not
/// on the roster, gets no answer: the hub says nothing a scanner could use.
fn meet(sh: &Arc<Shared>, stream: TcpStream, ip: IpAddr) -> Option<(Wire, [u8; 32])> {
    let sc = sh.cfg.secure.as_ref()?;
    let _ = stream.set_write_timeout(Some(sh.cfg.read_timeout));
    // Kept open while a bad hello waits, so the caller learns nothing sooner.
    let held = stream.try_clone();
    let hello = match wire::hear(Tap::new(stream, None), &sc.hub_secret, &sc.secrets.all()) {
        Ok(h) => h,
        Err(_) => {
            sh.turn_away(ip);
            drop(held);
            return None;
        }
    };
    let device = hello.device();
    if sc.roster.level(&device).is_none() {
        let may_claim = sc.claim_open && sc.expect.as_ref().is_none_or(|e| device.starts_with(e));
        if may_claim && sc.roster.claim(device).unwrap_or(false) {
            sh.log(&format!(
                "the first device to link is now the owner of this hub: {}",
                hex(&device[..6])
            ));
        } else {
            // A device just restored or just invited looks exactly like this
            // until an admin device has told the hub about it.
            sh.turn_away_stranger(&device, ip);
            return None;
        }
    }
    match hello.accept() {
        Ok(w) => Some((w, device)),
        Err(_) => None,
    }
}

/// Answer one request. `Ok(true)` keeps the connection for the next one.
fn one_request(
    sh: &Arc<Shared>,
    r: &mut BufReader<Wire>,
    w: &mut Wire,
    head: &Head,
    ip: IpAddr,
    who: Option<&[u8; 32]>,
) -> io::Result<bool> {
    let mut out = Out { w };
    let mut parts = head.first.split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        out.text(400, "bad request line", true)?;
        return Ok(false);
    };
    if !matches!(method, "GET" | "PUT") {
        out.text(405, "no", true)?;
        return Ok(false);
    }
    if !target.starts_with('/') || target.bytes().any(|b| b <= 0x20 || b == 0x7f || b == b'#') {
        out.text(400, "bad target", true)?;
        return Ok(false);
    }
    // A page in a browser always sends Origin. Native clients never do, so a
    // request with one is somebody's web page, and gets nothing.
    if head.header("origin").is_some() {
        out.text(403, "not for web pages", true)?;
        return Ok(false);
    }
    // On loopback the Host must name this machine, or a web page could reach
    // the hub by DNS rebinding. The proof would stop it anyway; this is the
    // second lock.
    if sh.loopback && who.is_none() {
        let host = head.header("host").unwrap_or("").to_ascii_lowercase();
        let name = host
            .rsplit_once(':')
            .filter(|(h, p)| !h.ends_with(']') || p.parse::<u16>().is_ok());
        let name = name.map_or(host.as_str(), |(h, _)| h);
        let ok = matches!(name, "127.0.0.1" | "localhost" | "[::1]")
            || sh
                .cfg
                .allowed_hosts
                .iter()
                .any(|h| h.eq_ignore_ascii_case(name));
        if !ok {
            out.text(403, "unknown host", true)?;
            return Ok(false);
        }
    }
    // On the secure road the handshake already proved who is calling. The
    // roster is looked at on every request, so a device removed from it loses
    // a connection that is already open.
    let level = match (who, sh.cfg.secure.as_ref()) {
        (Some(d), Some(sc)) => match sc.roster.level(d) {
            Some(l) => Some(l),
            None => {
                out.text(403, "this device is not on the hub's list", true)?;
                return Ok(false);
            }
        },
        _ => None,
    };
    let verdict = if level.is_some() {
        Verdict::Channel
    } else {
        auth::check(&sh.key, &sh.cfg.token, sh.bearer, method, target, head)
    };
    if verdict == Verdict::No {
        sh.turn_away(ip);
        out.send(
            401,
            &[("www-authenticate", auth::SCHEME.into())],
            b"token needed",
            true,
        )?;
        return Ok(false);
    }
    let cov = match Covered::from_head(head) {
        Ok(c) => c,
        Err(_) => {
            out.text(400, "bad length", true)?;
            return Ok(false);
        }
    };
    if head.header("transfer-encoding").is_some() {
        out.text(411, "send a Content-Length", true)?;
        return Ok(false);
    }
    let member = who.filter(|_| level == Some(Level::Member)).copied();
    let caller = Caller {
        device: who.copied(),
        member,
    };
    let (raw_path, query) = target.split_once('?').unwrap_or((target, ""));
    let Some(path) = pct_decode(&raw_path[1..]) else {
        out.text(400, "bad name", true)?;
        return Ok(false);
    };
    match (method, path.as_str(), query) {
        // A GET has no body we read. A client that sent one is wrong.
        ("GET", _, _) if cov.content_length.unwrap_or(0) > 0 => {
            out.text(400, "a GET has no body", true)?;
            Ok(false)
        }
        ("GET", "", q) if q.starts_with("list=") => {
            let Some(ask) = ListAsk::parse(q) else {
                out.text(400, "bad listing", true)?;
                return Ok(false);
            };
            list(sh, &mut out, head, &ask)
        }
        ("GET", "", "status") => {
            let used = *sh.used.lock().unwrap();
            let mut body = format!(
                "{{\"hub\":\"kibiina\",\"version\":\"{}\",\"used\":{used},\"max\":{}",
                env!("CARGO_PKG_VERSION"),
                sh.cfg.max_bytes
            );
            // What this caller could still send, for a person who asks.
            if let Some(device) = member {
                for (field, kind) in [
                    ("pictures_left", Kind::Pictures),
                    ("records_left", Kind::Records),
                ] {
                    let limit = sh.cfg.shares.limit(&device, kind);
                    if limit > 0 {
                        let left = sh.ledger.left(&device, kind, limit, share::today());
                        body.push_str(&format!(",\"{field}\":{left}"));
                    }
                }
            }
            body.push('}');
            out.send(
                200,
                &[("content-type", "application/json".into())],
                body.as_bytes(),
                false,
            )?;
            Ok(true)
        }
        ("GET", "", "roster") => roster_get(sh, &mut out, level),
        ("PUT", "", q) if q.starts_with("roster=") => {
            roster_put(sh, r, &mut out, who, level, &cov, &q[7..])
        }
        ("GET", "", "secret-key") => secret_key(sh, &mut out, level),
        ("PUT", "", "secret") => secret_put(sh, r, &mut out, level, &cov),
        ("GET", name, "") => get(sh, &mut out, head, name),
        ("PUT", name, "") => put(
            sh,
            r,
            &mut out,
            head,
            &cov,
            name,
            verdict != Verdict::Bearer,
            &caller,
        ),
        _ => {
            out.text(400, "unknown request", true)?;
            Ok(false)
        }
    }
}

/// `GET /?roster`: an admin reads the roster.
fn roster_get(sh: &Shared, out: &mut Out, level: Option<Level>) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can read the roster", true)?;
        return Ok(false);
    };
    out.send(
        200,
        &[("content-type", "text/plain".into())],
        sc.roster.text().as_bytes(),
        false,
    )?;
    Ok(true)
}

/// `PUT /?roster=<version>`: an admin replaces the roster (docs/HUB.md).
fn roster_put(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    who: Option<&[u8; 32]>,
    level: Option<Level>,
    cov: &Covered,
    version: &str,
) -> io::Result<bool> {
    let (Some(who), Some(Level::Admin), Some(sc)) = (who, level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the roster", true)?;
        return Ok(false);
    };
    let (Ok(version), Some(len)) = (version.parse::<u64>(), cov.content_length) else {
        out.text(400, "send a version and a Content-Length", true)?;
        return Ok(false);
    };
    if len > roster::MAX_BODY {
        out.text(413, "too big", true)?;
        return Ok(false);
    }
    let mut body = Vec::with_capacity(len as usize);
    read_body(r, len, sh.cfg.read_timeout, sh.cfg.read_timeout * 4, |c| {
        body.extend_from_slice(c);
        Ok(())
    })?;
    let devices = std::str::from_utf8(&body)
        .map_err(|_| RosterError::Bad("not text"))
        .and_then(roster::parse_devices);
    let result = devices.and_then(|d| sc.roster.replace(Some(who), version, d));
    match result {
        Ok(()) => {
            sh.log(&format!(
                "the roster is now version {version} ({} devices)",
                sc.roster.len()
            ));
            out.send(
                200,
                &[("x-kibiina-roster-version", version.to_string())],
                b"",
                false,
            )?;
            Ok(true)
        }
        Err(RosterError::Stale { held }) => {
            out.send(
                409,
                &[("x-kibiina-roster-version", held.to_string())],
                b"a roster this new or newer is already held",
                false,
            )?;
            Ok(true)
        }
        Err(RosterError::Refused(why)) => {
            out.text(403, why, false)?;
            Ok(true)
        }
        Err(RosterError::Bad(why)) => {
            out.text(400, why, false)?;
            Ok(true)
        }
    }
}

/// `GET /?secret-key`: the key an admin seals a new link secret to.
fn secret_key(sh: &Shared, out: &mut Out, level: Option<Level>) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the secret", true)?;
        return Ok(false);
    };
    out.send(
        200,
        &[("content-type", "application/octet-stream".into())],
        &hybrid::public_from_secret(&sc.box_secret),
        false,
    )?;
    Ok(true)
}

/// `PUT /?secret`: an admin gives the hub a new link secret, sealed with
/// X-Wing to the key above. The channel alone would hand it to whoever recorded
/// it and knows the old secret (ADR-0043).
fn secret_put(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    level: Option<Level>,
    cov: &Covered,
) -> io::Result<bool> {
    let (Some(Level::Admin), Some(sc)) = (level, sh.cfg.secure.as_ref()) else {
        out.text(403, "only an admin device can change the secret", true)?;
        return Ok(false);
    };
    let Some(len) = cov.content_length else {
        out.text(400, "send a Content-Length", true)?;
        return Ok(false);
    };
    if len > MAX_SEALED_SECRET {
        out.text(413, "too big", true)?;
        return Ok(false);
    }
    let mut body = Vec::with_capacity(len as usize);
    read_body(r, len, sh.cfg.read_timeout, sh.cfg.read_timeout * 4, |c| {
        body.extend_from_slice(c);
        Ok(())
    })?;
    let Some((removals, secret)) =
        hybrid::open_sealed(&sc.box_secret, &body).and_then(|p| crate::client::parse_secret(&p))
    else {
        out.text(400, "that is not a secret for this hub", false)?;
        return Ok(true);
    };
    match sc.secrets.add(removals, secret) {
        Ok(new) => {
            if new {
                sh.log(
                    "the hub's secret changed. Devices move to it by themselves; a new device needs the new line",
                );
            }
            out.send(200, &[], b"", false)?;
        }
        Err(SecretsError::Stale { .. }) => {
            out.send(409, &[], b"a newer secret is already held", false)?;
        }
        Err(SecretsError::Save) => {
            out.text(403, "the hub could not save the secret", false)?;
        }
    }
    Ok(true)
}

fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn path_of(root: &Path, name: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    p.extend(name.split('/'));
    p
}

fn size_of(dir: &Path) -> u64 {
    let mut total = 0;
    let Ok(items) = fs::read_dir(dir) else {
        return 0;
    };
    for it in items.flatten() {
        let Ok(kind) = it.file_type() else { continue };
        if kind.is_dir() {
            total += size_of(&it.path());
        } else if kind.is_file() {
            total += it.metadata().map_or(0, |m| m.len());
        }
    }
    total
}

/// Drop half-sent uploads older than [`PART_TTL`].
fn sweep_parts(sh: &Shared) {
    let Ok(items) = fs::read_dir(&sh.cfg.dir) else {
        return;
    };
    for it in items.flatten() {
        let name = it.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".part-") && !name.starts_with(".tmp-") {
            continue;
        }
        // Asked of the file itself: on Windows the entry from the listing can
        // hold the size and time from before the file was last written.
        let Ok(m) = fs::symlink_metadata(it.path()) else {
            continue;
        };
        let age = m
            .modified()
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .unwrap_or_default();
        if age > PART_TTL && fs::remove_file(it.path()).is_ok() {
            sh.release(m.len());
            if let Some(key) = name.strip_prefix(".part-") {
                sh.ledger.forget(key);
            }
        }
    }
}

fn get(sh: &Shared, out: &mut Out, head: &Head, name: &str) -> io::Result<bool> {
    if validate_name(name).is_err() {
        out.text(400, "bad name", true)?;
        return Ok(false);
    }
    let path = path_of(&sh.cfg.dir, name);
    let bytes = match fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= MAX_OBJECT => fs::read(&path),
        Ok(_) | Err(_) => {
            out.text(404, "none", false)?;
            return Ok(true);
        }
    };
    let Ok(bytes) = bytes else {
        out.text(404, "none", false)?;
        return Ok(true);
    };
    let total = bytes.len() as u64;
    let digest = hex(&sha256(&bytes));
    // A client that lost the link part-way asks for the rest: `bytes=N-`.
    let from = head
        .header("range")
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.strip_suffix('-'))
        .and_then(|n| n.parse::<u64>().ok());
    let common = |extra: &mut Vec<(&str, String)>| {
        extra.push(("content-type", "application/octet-stream".into()));
        extra.push(("accept-ranges", "bytes".into()));
        extra.push(("x-kibiina-sha256", digest.clone()));
    };
    match from {
        Some(n) if n >= total => {
            out.send(
                416,
                &[("content-range", format!("bytes */{total}"))],
                b"",
                false,
            )?;
        }
        Some(n) if n > 0 => {
            let mut h = vec![("content-range", format!("bytes {n}-{}/{total}", total - 1))];
            common(&mut h);
            out.send(206, &h, &bytes[n as usize..], false)?;
        }
        _ => {
            let mut h = Vec::new();
            common(&mut h);
            out.send(200, &h, &bytes, false)?;
        }
    }
    Ok(true)
}

fn exists(sh: &Shared, name: &str) -> bool {
    fs::symlink_metadata(path_of(&sh.cfg.dir, name)).is_ok()
}

fn full_error(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::StorageFull
}

/// A write that has to stop early says so, and drops the body if it is small
/// enough to read through, so the connection can go on.
fn early(
    r: &mut BufReader<Wire>,
    out: &mut Out,
    code: u16,
    extra: &[(&str, String)],
    msg: &str,
    body_len: u64,
    sh: &Shared,
) -> io::Result<bool> {
    let keep = body_len <= SKIP_LIMIT && skip_body(r, body_len, sh.cfg.read_timeout).is_ok();
    let mut h = vec![("content-type", "text/plain".to_string())];
    h.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    out.send(code, &h, msg.as_bytes(), !keep)?;
    Ok(keep)
}

#[allow(clippy::too_many_arguments)]
fn put(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    head: &Head,
    cov: &Covered,
    name: &str,
    proved: bool,
    caller: &Caller,
) -> io::Result<bool> {
    if validate_name(name).is_err() || takes_a_directory(name) {
        out.text(400, "bad name", true)?;
        return Ok(false);
    }
    if head.header("if-none-match") != Some("*") {
        out.text(400, "put-if-absent only: send If-None-Match: *", true)?;
        return Ok(false);
    }
    let Some(len) = cov.content_length else {
        out.text(411, "send a Content-Length", true)?;
        return Ok(false);
    };
    let total = cov.total.unwrap_or(len);
    let offset = cov.offset.unwrap_or(0);
    let whole = offset == 0 && total == len;
    let digest_ok =
        |d: &str| d.len() == 64 && d.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if total == 0 || total > MAX_OBJECT {
        out.text(413, "too big", true)?;
        return Ok(false);
    }
    if offset > total || len > total - offset {
        out.text(400, "the piece does not fit", true)?;
        return Ok(false);
    }
    // A proved client always names what it is sending, so a flipped bit on a
    // bad link can never become a stored name that nobody may write again.
    let sha = cov.sha256.as_deref();
    if sha.is_some_and(|d| !digest_ok(d)) || (sha.is_none() && (proved || !whole)) {
        out.text(400, "send X-Kibiina-Sha256", true)?;
        return Ok(false);
    }
    if exists(sh, name) {
        return early(r, out, 412, &[], "taken", len, sh);
    }
    if whole {
        put_whole(sh, r, out, caller, name, len, sha)
    } else {
        put_piece(
            sh,
            r,
            out,
            caller,
            name,
            len,
            total,
            offset,
            sha.unwrap_or_default(),
        )
    }
}

fn link_into_place(sh: &Shared, tmp: &Path, name: &str) -> io::Result<bool> {
    let target = path_of(&sh.cfg.dir, name);
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let links = if sh.cfg.use_links {
        Links::Try
    } else {
        Links::Never
    };
    place_new(tmp, &target, links)
}

#[allow(clippy::too_many_arguments)]
fn put_whole(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    caller: &Caller,
    name: &str,
    len: u64,
    sha: Option<&str>,
) -> io::Result<bool> {
    let kind = Kind::of(name);
    let n = sh.tmp_n.fetch_add(1, Ordering::Relaxed);
    let held = format!("whole-{n}");
    if let Err(why) = sh.hold_share(&held, caller, kind, len) {
        return sh.refuse(r, out, why, caller, kind, len);
    }
    if let Err(why) = sh.reserve(len, kind) {
        sh.ledger.forget(&held);
        return sh.refuse(r, out, why, caller, kind, len);
    }
    let tmp = sh.cfg.dir.join(format!(".tmp-{}-{n}", std::process::id()));
    let result = (|| -> io::Result<Option<[u8; 32]>> {
        let mut f = File::create(&tmp)?;
        let mut h = Sha256Stream::new();
        read_body(r, len, sh.cfg.read_timeout, sh.cfg.body_timeout, |c| {
            h.update(c);
            f.write_all(c)
        })?;
        f.sync_all()?;
        Ok(Some(h.finish()))
    })();
    let digest = match result {
        Ok(d) => d,
        Err(e) => {
            // The link broke or the disk is full. Nothing was named, so
            // nothing is half-written: the client sends it again.
            let _ = fs::remove_file(&tmp);
            sh.release(len);
            sh.ledger.forget(&held);
            if full_error(&e) {
                out.text(507, "the hub has no room", true)?;
            }
            return Ok(false);
        }
    };
    if let (Some(want), Some(got)) = (sha, digest)
        && want != hex(&got)
    {
        let _ = fs::remove_file(&tmp);
        sh.release(len);
        sh.ledger.forget(&held);
        out.text(422, "the bytes do not match their digest", true)?;
        return Ok(false);
    }
    let linked = link_into_place(sh, &tmp, name);
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(true) => {
            sh.share_done(&held);
            out.text(201, "written", false)?;
        }
        Ok(false) => {
            sh.release(len);
            sh.ledger.forget(&held);
            out.text(412, "taken", false)?;
        }
        Err(e) => {
            sh.release(len);
            sh.ledger.forget(&held);
            let code = if full_error(&e) { 507 } else { 500 };
            out.text(code, "the hub could not keep that", true)?;
            return Ok(false);
        }
    }
    Ok(true)
}

/// A large object arrives in pieces, each added to a hidden file named by the
/// object's own digest. A cut link loses at most one piece, and the client asks
/// how much arrived and sends the rest.
#[allow(clippy::too_many_arguments)]
fn put_piece(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    caller: &Caller,
    name: &str,
    len: u64,
    total: u64,
    offset: u64,
    sha: &str,
) -> io::Result<bool> {
    let key = hex(&sha256(format!("part\n{name}\n{total}\n{sha}").as_bytes()));
    if !sh.busy.lock().unwrap().insert(key.clone()) {
        // The same upload is already running on another connection.
        return early(r, out, 503, &[("retry-after", "1".into())], "busy", len, sh);
    }
    let result = piece_locked(sh, r, out, caller, name, len, total, offset, sha, &key);
    sh.busy.lock().unwrap().remove(&key);
    result
}

#[allow(clippy::too_many_arguments)]
fn piece_locked(
    sh: &Shared,
    r: &mut BufReader<Wire>,
    out: &mut Out,
    caller: &Caller,
    name: &str,
    len: u64,
    total: u64,
    offset: u64,
    sha: &str,
    key: &str,
) -> io::Result<bool> {
    let part = sh.cfg.dir.join(format!(".part-{key}"));
    let have = fs::metadata(&part).map_or(0, |m| m.len());
    if have == 0 && len > 0 {
        sweep_parts(sh);
    }
    if offset != have {
        return early(
            r,
            out,
            409,
            &[("x-kibiina-have", have.to_string())],
            "send from where it stopped",
            len,
            sh,
        );
    }
    let mut written = 0u64;
    let kind = Kind::of(name);
    if len > 0 {
        // Judged on the whole object, so a person on paid data does not send
        // most of a large file before being told there is no room for it.
        let used = *sh.used.lock().unwrap();
        if let Some(why) = sh.no_room(used, total - have, kind) {
            return sh.refuse(r, out, why, caller, kind, len);
        }
        if let Err(why) = sh.hold_share(key, caller, kind, total) {
            return sh.refuse(r, out, why, caller, kind, len);
        }
        if let Err(why) = sh.reserve(len, kind) {
            return sh.refuse(r, out, why, caller, kind, len);
        }
        let outcome = (|| -> io::Result<()> {
            let mut f = OpenOptions::new().create(true).append(true).open(&part)?;
            let res = read_body(r, len, sh.cfg.read_timeout, sh.cfg.body_timeout, |c| {
                f.write_all(c)?;
                written += c.len() as u64;
                Ok(())
            });
            // Keep what did arrive, so the next try can start after it.
            let _ = f.sync_data();
            res
        })();
        if let Err(e) = outcome {
            sh.release(len - written);
            if full_error(&e) {
                out.text(507, "the hub has no room", true)?;
            }
            return Ok(false);
        }
    }
    let now_have = have + written;
    if now_have < total {
        out.send(202, &[("x-kibiina-have", now_have.to_string())], b"", false)?;
        return Ok(true);
    }
    // Complete. Check the whole against the digest the client promised.
    let ok = (|| -> io::Result<bool> {
        let mut f = File::open(&part)?;
        let mut h = Sha256Stream::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        Ok(hex(&h.finish()) == sha)
    })();
    match ok {
        Ok(true) => match link_into_place(sh, &part, name) {
            Ok(linked) => {
                let _ = fs::remove_file(&part);
                if linked {
                    sh.share_done(key);
                    out.text(201, "written", false)?;
                } else {
                    sh.ledger.forget(key);
                    sh.release(total);
                    out.text(412, "taken", false)?;
                }
                Ok(true)
            }
            Err(e) => {
                // Keep the staged bytes: the next try only has to link.
                let code = if full_error(&e) { 507 } else { 500 };
                out.text(code, "the hub could not keep that", true)?;
                Ok(false)
            }
        },
        Ok(false) | Err(_) => {
            let _ = fs::remove_file(&part);
            sh.ledger.forget(key);
            sh.release(total);
            out.text(422, "the bytes do not match their digest", true)?;
            Ok(false)
        }
    }
}
