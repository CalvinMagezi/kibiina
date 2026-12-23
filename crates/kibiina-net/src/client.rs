//! The client: a [`BlindStore`] that lives on a hub. Made for a poor road:
//!
//! * One connection is kept for a whole sync, so a round does not pay a new
//!   handshake for every name.
//! * A listing that has not changed costs a few hundred bytes (`ETag`).
//! * A long listing comes in pages, so a cut costs one page and not the whole
//!   list (G-158), and a caught-up device asks only for what is after what it
//!   holds, or just for the newest name of each directory (G-155).
//! * A download that breaks is continued from the byte where it stopped.
//! * A large upload goes in pieces, and after a break the hub is asked how
//!   much arrived. Nothing already sent is sent twice.
//! * Every write and read carries its SHA-256, so a flipped bit is caught
//!   before it becomes a name that can never be written again.
//! * Retries wait longer each time and give up after several tries in a row
//!   that moved nothing, or when about 45 seconds pass with nothing getting
//!   through (G-309). A transfer that keeps moving is never cut off. A failed
//!   round costs nothing but time.
//! * It counts the bytes it used, so a person on paid data can be told.
//! * To a hub with a post-quantum key it pays for X-Wing once, and its later
//!   connections cost no extra byte (ADR-0056).
//! * On the secure road it tries where the hub last answered, then every
//!   address in the link line, and then asks the networks it is on where the
//!   hub went (ADR-0052). A wrong machine at an old address costs one try.

use std::collections::HashMap;
use std::io::BufReader;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use kibiina_core::crypto::Entropy as _;
use kibiina_crypto::mac::sha256;
use kibiina_crypto::{OsEntropy, hybrid};
use kibiina_sync::{BlindStore, NoRoom, StoreError, newest_per_dir, validate_name};

use crate::auth::{self, Covered};
use crate::book::AddressBook;
use crate::find::{self, Search};
use crate::http::{
    Head, HeadError, MORE_HEADER, WHY_HEADER, hex, read_body, read_head, write_message,
};
use crate::lan;
use crate::pq::{self, PqCache};
use crate::roster::{self, Level};
use crate::share::Kind;
use crate::url::HubUrl;
use crate::wire::{self, Link, Tap, Wire};

/// How patient the client is.
#[derive(Debug, Clone)]
pub struct Retry {
    /// Tries in a row that move nothing before giving up.
    pub attempts: u32,
    /// The longest a call goes on with nothing getting through, however many
    /// tries are left. Time spent moving bytes does not count (G-309).
    pub give_up_after: Duration,
    /// First wait; doubles each time.
    pub base: Duration,
    pub max: Duration,
    pub connect_timeout: Duration,
    /// How long one read or write may wait.
    pub io_timeout: Duration,
    /// Objects larger than this go in pieces of this size.
    pub piece: usize,
    /// After the hub turned an upload away for want of room, how long this
    /// client sends no more of that kind. A loop that stays on would otherwise
    /// spend paid data on the same refusal every round (ADR-0045).
    pub hold_off: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 6,
            give_up_after: Duration::from_secs(45),
            base: Duration::from_secs(1),
            max: Duration::from_secs(20),
            connect_timeout: Duration::from_secs(10),
            io_timeout: Duration::from_secs(30),
            piece: 256 * 1024,
            hold_off: Duration::from_secs(3600),
        }
    }
}

impl Retry {
    /// No waiting, for tests.
    pub fn instant() -> Self {
        Self {
            base: Duration::from_millis(1),
            max: Duration::from_millis(5),
            connect_timeout: Duration::from_secs(2),
            io_timeout: Duration::from_secs(5),
            hold_off: Duration::ZERO,
            ..Self::default()
        }
    }
}

/// What the client used, in bytes on the wire (heads included).
#[derive(Debug, Default)]
pub struct Stats {
    pub(crate) sent: AtomicU64,
    pub(crate) received: AtomicU64,
    requests: AtomicU64,
    retries: AtomicU64,
    /// The hub answered to the newest link secret (ADR-0043).
    newest: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatsSnapshot {
    pub sent: u64,
    pub received: u64,
    pub requests: u64,
    pub retries: u64,
}

impl Stats {
    pub fn answered_newest(&self) -> bool {
        self.newest.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> StatsSnapshot {
        StatsSnapshot {
            sent: self.sent.load(Ordering::Relaxed),
            received: self.received.load(Ordering::Relaxed),
            requests: self.requests.load(Ordering::Relaxed),
            retries: self.retries.load(Ordering::Relaxed),
        }
    }
}

/// Why one exchange did not finish.
struct Fail {
    /// Worth trying again.
    transient: bool,
    msg: String,
    /// Body bytes that arrived before it broke, and the status they came with.
    partial: Vec<u8>,
    code: Option<u16>,
    wait: Option<Duration>,
}

impl Fail {
    fn transient(msg: impl Into<String>) -> Self {
        Fail {
            transient: true,
            msg: msg.into(),
            partial: Vec::new(),
            code: None,
            wait: None,
        }
    }
    fn fatal(msg: impl Into<String>) -> Self {
        Fail {
            transient: false,
            ..Fail::transient(msg)
        }
    }
}

/// What one connect has tried so far.
struct Attempts {
    last: String,
    /// An address answered and the hello did not work.
    refused: Option<Fail>,
    tried: Vec<SocketAddr>,
}

/// The tries in a row that moved nothing, and since when.
#[derive(Default)]
struct Stall {
    tries: u32,
    since: Option<Instant>,
}

impl Stall {
    /// Something got through, so the count and the clock start again.
    fn moved(&mut self) {
        *self = Stall::default();
    }
}

struct Req {
    method: &'static str,
    target: String,
    cov: Covered,
    if_none_match: Option<String>,
    range_from: Option<u64>,
    body: Vec<u8>,
}

impl Req {
    fn get(target: String) -> Req {
        Req {
            method: "GET",
            target,
            cov: Covered::default(),
            if_none_match: None,
            range_from: None,
            body: Vec::new(),
        }
    }
}

struct Reply {
    code: u16,
    head: Head,
    body: Vec<u8>,
}

/// An address on a network close by answers in milliseconds or not at all, so
/// when there are other places to try, do not wait the whole connect time.
const NEAR_CONNECT: Duration = Duration::from_secs(4);
/// One search answers every try made in this long after it.
const SEARCH_EVERY: Duration = Duration::from_secs(10);
/// The most a response body may hold. Segments are at most 8 MiB open.
const MAX_REPLY: u64 = 17 << 20;
const MAX_LIST_BYTES: u64 = 8 << 20;
/// Names asked for at once. About 15 KB of answer, so that a page gets through
/// between two cuts of a poor link.
const LIST_PAGE: usize = 200;
/// Pages kept to be asked about again with their `ETag`. A loop that stays on
/// asks after a newer name each time, so the old ones are dropped now and then.
const MAX_CACHED_PAGES: usize = 512;

pub struct HttpStore {
    url: HubUrl,
    key: [u8; 32],
    /// The secure road, when the link line has the hub's key (ADR-0023).
    link: Option<Link>,
    retry: Retry,
    conn: Mutex<Option<BufReader<Wire>>>,
    /// Pages of listings already seen, by the target that asked for them.
    lists: Mutex<HashMap<String, Page>>,
    /// Set when the hub is from before paged listings and refused one.
    whole_lists: AtomicBool,
    /// The kinds the hub had no room for, when, and why.
    refused: Mutex<HashMap<Kind, (Instant, NoRoom)>>,
    stats: Arc<Stats>,
    /// Told a plain sentence each time a try fails and the client waits.
    notice: Option<Notice>,
    /// The secret the hub last answered to (ADR-0043).
    opened_with: Mutex<Option<[u8; 32]>>,
    /// Where the hub has answered before (ADR-0052).
    book: Option<AddressBook>,
    /// How to look for a hub that moved. `None` never looks.
    search: Option<Search>,
    searched: Mutex<Option<(Instant, Vec<SocketAddr>)>>,
    /// What is known of the hub's post-quantum side, when its line names a key.
    pq: Option<PqCache>,
}

/// Why one hello did not make a channel.
enum Hello {
    Dial(String),
    Refused(std::io::Error),
    /// The hub's post-quantum key is not the one the line names.
    WrongKey,
}

/// What became of a link secret offered to the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretSent {
    /// The hub holds it now.
    Taken,
    /// The hub already holds one drawn after more removals.
    Older,
    /// The hub is from before it could be told (ADR-0043).
    NotSupported,
}

const SECRET_MAGIC: &str = "kibiina-hub-secret/1";

/// What is sealed to the hub's key.
fn secret_message(removals: u64, secret: &[u8; 32]) -> Vec<u8> {
    format!(
        "{SECRET_MAGIC}\n{removals}\n{}\n",
        kibiina_core::hex::encode(secret)
    )
    .into_bytes()
}

pub(crate) fn parse_secret(plain: &[u8]) -> Option<(u64, [u8; 32])> {
    let text = std::str::from_utf8(plain).ok()?;
    let mut lines = text.lines();
    if lines.next()? != SECRET_MAGIC {
        return None;
    }
    let removals = lines.next()?.parse().ok()?;
    let secret = kibiina_core::hex::decode_array::<32>(lines.next()?).ok()?;
    lines.next().is_none().then_some((removals, secret))
}

/// Where the client says it is waiting (G-283). The command prints it, so a
/// person on a slow link sees a word before the tries run out.
pub type Notice = Arc<dyn Fn(&str) + Send + Sync>;

impl HttpStore {
    /// `token` is the hub's shared secret. It is not kept in the address.
    pub fn new(url: HubUrl, token: &str) -> Self {
        Self::with_retry(url, token, Retry::default())
    }

    pub fn with_retry(url: HubUrl, token: &str, retry: Retry) -> Self {
        Self {
            url,
            key: auth::derive_key(token),
            link: None,
            retry,
            conn: Mutex::new(None),
            lists: Mutex::new(HashMap::new()),
            whole_lists: AtomicBool::new(false),
            refused: Mutex::new(HashMap::new()),
            stats: Arc::new(Stats::default()),
            notice: None,
            opened_with: Mutex::new(None),
            book: None,
            search: None,
            searched: Mutex::new(None),
            pq: None,
        }
    }

    /// Remember where the hub answers, and try those places first. Used on the
    /// secure road only, where the hello proves who answered.
    pub fn with_book(mut self, book: AddressBook) -> Self {
        self.book = Some(book);
        self
    }

    /// Look for the hub on the networks this device is on when no address it
    /// has works. Secure road only.
    pub fn with_search(mut self, search: Search) -> Self {
        self.search = Some(search);
        self
    }

    /// Say it, in one plain sentence, each time a try failed and the client
    /// is about to wait and try again.
    pub fn with_notice(mut self, notice: Notice) -> Self {
        self.notice = Some(notice);
        self
    }

    /// A client for the secure road: the device's own key, the hub's pinned
    /// key and the secret from the link line. No token is sent, because the
    /// handshake already says who is calling.
    pub fn secure(url: HubUrl, link: Link) -> Self {
        Self::secure_with_retry(url, link, Retry::default())
    }

    pub fn secure_with_retry(url: HubUrl, link: Link, retry: Retry) -> Self {
        let pq = url.kem.map(|_| PqCache::in_memory(link.hub_public));
        let mut s = Self::with_retry(url, "unused-on-the-secure-road", retry);
        s.link = Some(link);
        s.pq = pq;
        s
    }

    /// Keep what is learnt of the hub's post-quantum key between runs, so it is
    /// paid for once and not on every start (ADR-0056).
    pub fn with_pq_cache(mut self, cache: PqCache) -> Self {
        if self.url.kem.is_some() {
            self.pq = Some(cache);
        }
        self
    }

    /// Send the roster of devices the hub talks to (an admin device only).
    /// `Ok(false)` means the hub holds one this new or newer.
    pub fn send_roster(
        &self,
        version: u64,
        devices: &[([u8; 32], Level)],
    ) -> Result<bool, StoreError> {
        let body = roster::render_devices(devices).into_bytes();
        let target = format!("/?roster={version}");
        let reply = self.run_raw(|_| {
            let mut r = Req::get(target.clone());
            r.method = "PUT";
            r.cov.content_length = Some(body.len() as u64);
            r.body = body.clone();
            r
        })?;
        match reply.code {
            200 => Ok(true),
            409 => Ok(false),
            403 => Err(io_err(
                "this device is not an admin of the hub, so it cannot change who may use it",
            )),
            c => Err(io_err(&format!("the hub answered {c} to the roster"))),
        }
    }

    /// Give the hub a new link secret (an admin device only). It is sealed
    /// with X-Wing to a key the hub offers inside the channel, so a recording
    /// of this call does not give it away to someone who knows the old secret.
    pub fn send_secret(&self, removals: u64, secret: &[u8; 32]) -> Result<SecretSent, StoreError> {
        let key = self.run_raw(|_| Req::get("/?secret-key".into()))?;
        match key.code {
            200 => {}
            400 | 404 => return Ok(SecretSent::NotSupported),
            403 => return Err(io_err("this device is not an admin of the hub")),
            c => return Err(io_err(&format!("the hub answered {c}"))),
        }
        let body = hybrid::seal_to(&key.body, &secret_message(removals, secret), &OsEntropy)
            .ok_or_else(|| io_err("the hub's key for a new secret was not understood"))?;
        let reply = self.run_raw(|_| {
            let mut r = Req::get("/?secret".into());
            r.method = "PUT";
            r.cov.content_length = Some(body.len() as u64);
            r.body = body.clone();
            r
        })?;
        match reply.code {
            200 => Ok(SecretSent::Taken),
            409 => Ok(SecretSent::Older),
            c => Err(io_err(&format!("the hub answered {c} to the new secret"))),
        }
    }

    /// The link secret the hub last answered to, once a connection was made.
    fn opened_with(&self) -> Option<[u8; 32]> {
        *self.opened_with.lock().unwrap()
    }

    pub fn stats(&self) -> Arc<Stats> {
        self.stats.clone()
    }

    pub fn address(&self) -> String {
        self.url.without_token()
    }

    /// Ask the hub how full it is: `(bytes used, limit or 0)`.
    pub fn status(&self) -> Result<(u64, u64), StoreError> {
        let reply = self.run(|_| Req::get("/?status".into()))?;
        let text = String::from_utf8_lossy(&reply.body).into_owned();
        let num = |key: &str| -> Option<u64> {
            let at = text.find(&format!("\"{key}\":"))? + key.len() + 3;
            let digits: String = text[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        };
        match (num("used"), num("max")) {
            (Some(u), Some(m)) => Ok((u, m)),
            _ => Err(io_err("the hub's answer was not what a Kibiina hub says")),
        }
    }

    fn connect(&self) -> Result<BufReader<Wire>, Fail> {
        let mut at = Attempts {
            last: String::from("no address"),
            refused: None,
            tried: Vec::new(),
        };
        let secure = self.link.is_some();
        let book = self.book.as_ref().filter(|_| secure);
        let mut seen = book.map(AddressBook::load).unwrap_or_default();
        let searching = secure && self.search.is_some();
        let several = searching || seen.len() > 1 || !self.url.others.is_empty();
        // Where it answered last, before any name is looked up.
        if let Some(a) = seen.first().copied()
            && let Some(wire) = self.attempt(a, several, &mut at)
        {
            return Ok(wire);
        }
        let mut line = Vec::new();
        for (host, port) in self.url.addresses() {
            match (host, port).to_socket_addrs() {
                Ok(a) => line.extend(a),
                Err(e) => at.last = format!("cannot find {host} ({e})"),
            }
        }
        let several = several || line.len() > 1;
        for a in line.iter().chain(seen.iter()).copied() {
            if let Some(wire) = self.attempt(a, several, &mut at) {
                return Ok(wire);
            }
        }
        if searching {
            seen.extend(line);
            for a in self.look(&seen) {
                if let Some(wire) = self.attempt(a, true, &mut at) {
                    if let Some(say) = &self.notice {
                        say(&format!("found the hub at a new address, {a}"));
                    }
                    return Ok(wire);
                }
            }
        }
        Err(at.refused.unwrap_or_else(|| {
            Fail::transient(format!(
                "cannot reach the hub at {} ({})",
                self.url.authority(),
                at.last
            ))
        }))
    }

    /// One address, once for each connect. A machine that answers there and is
    /// not our hub (a router gave the old address away) does not end the
    /// search.
    fn attempt(&self, a: SocketAddr, several: bool, at: &mut Attempts) -> Option<BufReader<Wire>> {
        if at.tried.contains(&a) {
            return None;
        }
        at.tried.push(a);
        let patience = if several && lan::is_near(a.ip()) {
            self.retry.connect_timeout.min(NEAR_CONNECT)
        } else {
            self.retry.connect_timeout
        };
        match self.open(&a, patience) {
            Ok(Ok((wire, fresh))) => {
                let _ = wire.set_read_timeout(Some(self.retry.io_timeout));
                if self.link.is_some()
                    && let Some(book) = &self.book
                {
                    book.remember(a);
                }
                let mut conn = BufReader::with_capacity(32 * 1024, wire);
                if let Some(secret) = fresh
                    && let Err(e) = self.learn_resume(&mut conn, &secret)
                {
                    at.last = e;
                    return None;
                }
                Some(conn)
            }
            Ok(Err(e)) => {
                at.last = e;
                None
            }
            Err(f) => {
                at.refused = Some(f);
                None
            }
        }
    }

    /// Ask the networks this device is on where the hub is.
    fn look(&self, known: &[SocketAddr]) -> Vec<SocketAddr> {
        let (Some(how), Some(link)) = (&self.search, &self.link) else {
            return Vec::new();
        };
        // A hub on this machine does not move, and one only ever reached out on
        // the internet is not on this network. A name that did not resolve may
        // well be a local one.
        let pointless = how.targets.is_none()
            && !known.is_empty()
            && known
                .iter()
                .all(|a| a.ip().is_loopback() || !lan::is_near(a.ip()));
        if pointless {
            return Vec::new();
        }
        let mut searched = self.searched.lock().unwrap();
        if let Some((when, found)) = &*searched
            && when.elapsed() < SEARCH_EVERY
        {
            return found.clone();
        }
        let mut ports: Vec<u16> = self.url.addresses().map(|(_, p)| p).collect();
        ports.extend(known.iter().map(SocketAddr::port));
        ports.sort_unstable();
        ports.dedup();
        ports.truncate(3);
        let mut secrets = vec![link.psk];
        secrets.extend(link.older.iter().copied());
        let found = find::search(&link.hub_public, &secrets, &ports, how);
        *searched = Some((Instant::now(), found.clone()));
        found
    }

    /// Inside a channel just opened with X-Wing, take the secret that lets the
    /// next connection skip it (ADR-0056).
    fn learn_resume(&self, conn: &mut BufReader<Wire>, secret: &[u8; 32]) -> Result<(), String> {
        let (reply, keep) = self
            .exchange_on(conn, &Req::get("/?resume".into()))
            .map_err(|f| f.msg)?;
        if !keep {
            return Err("the hub closed the connection".into());
        }
        if reply.code == 200
            && let Ok(resume) = <[u8; 32]>::try_from(reply.body.as_slice())
            && let Some(pq) = &self.pq
        {
            pq.keep_resume(secret, resume);
        }
        Ok(())
    }

    /// Connect to one address. The inner error means this address could not be
    /// reached; the outer one that it answered and the hello did not work. With
    /// the wire comes the link secret it used, when the hello was a fresh
    /// post-quantum one.
    #[allow(clippy::type_complexity)]
    fn open(
        &self,
        a: &SocketAddr,
        patience: Duration,
    ) -> Result<Result<(Wire, Option<[u8; 32]>), String>, Fail> {
        let dial = || -> Result<TcpStream, String> {
            let s = TcpStream::connect_timeout(a, patience).map_err(|e| e.to_string())?;
            let _ = s.set_nodelay(true);
            let _ = s.set_write_timeout(Some(self.retry.io_timeout));
            // The hello is a few hundred bytes. A hub that has not answered it
            // in the time allowed to connect is not going to, so do not wait as
            // long as for a file (G-309).
            let hello = self.retry.connect_timeout.min(self.retry.io_timeout);
            let _ = s.set_read_timeout(Some(hello));
            Ok(s)
        };
        let Some(l) = &self.link else {
            return Ok(dial().map(|s| (Wire::plain(s, Some(self.stats.clone())), None)));
        };
        // Start with the one that worked last, then the newest, then the rest.
        let mut secrets = vec![l.psk];
        secrets.extend(l.older.iter().copied());
        if let Some(at) = self
            .opened_with()
            .and_then(|w| secrets.iter().position(|s| *s == w))
        {
            secrets.swap(0, at);
        }
        let mut refused = String::new();
        for secret in &secrets {
            match self.hello(l, secret, &dial) {
                Ok(done) => {
                    *self.opened_with.lock().unwrap() = Some(*secret);
                    if *secret == l.psk {
                        self.stats.newest.store(true, Ordering::Relaxed);
                    }
                    return Ok(Ok(done));
                }
                Err(Hello::Dial(e)) => return Ok(Err(e)),
                Err(Hello::Refused(e)) => {
                    let slow = matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    );
                    refused = e.to_string();
                    // A hub that does not know a secret hangs up. One that
                    // says nothing at all would say nothing to the next too.
                    if slow {
                        break;
                    }
                }
                Err(Hello::WrongKey) => {
                    return Err(Fail::fatal(
                        "the hub sent a post-quantum key that is not the one in the line. Do not \
                         trust this road: run `kibiina link` with the line the hub prints now",
                    ));
                }
            }
        }
        Err(Fail::transient(format!(
            "the secure hello to the hub failed ({refused}). The hub may be off, may not have \
             this device on its list yet (a device that is an admin adds it when it runs \
             `kibiina sync`), or the link line may be wrong or out of date (the hub's secret \
             changes after a device is removed: run `kibiina link` with the line the hub prints now)"
        )))
    }

    /// One secret, one way to the hub. A line with no post-quantum key takes
    /// the plain hello. One with a key never does: it resumes from an earlier
    /// post-quantum channel, or does X-Wing in full.
    fn hello(
        &self,
        l: &Link,
        secret: &[u8; 32],
        dial: &dyn Fn() -> Result<TcpStream, String>,
    ) -> Result<(Wire, Option<[u8; 32]>), Hello> {
        let tap = || {
            dial()
                .map(|s| Tap::new(s, Some(self.stats.clone())))
                .map_err(Hello::Dial)
        };
        let (Some(want), Some(cache)) = (self.url.kem, &self.pq) else {
            let wire = wire::connect(tap()?, l, secret).map_err(Hello::Refused)?;
            return Ok((wire, None));
        };
        if let Some(resume) = cache.resume(secret) {
            let psk = pq::psk_from_resume(secret, &resume);
            match wire::connect(tap()?, l, &psk) {
                Ok(wire) => return Ok((wire, None)),
                // Silence would only be met with silence again.
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(Hello::Refused(e));
                }
                Err(_) => {}
            }
        }
        let public = match cache.public(&want) {
            Some(p) => p,
            None => {
                let mut nonce = [0u8; 16];
                OsEntropy.fill(&mut nonce);
                let p = wire::ask_key(tap()?, secret, nonce).map_err(Hello::Refused)?;
                if pq::fingerprint(&p) != want {
                    return Err(Hello::WrongKey);
                }
                cache.keep_public(&p);
                p
            }
        };
        let (ct, shared) = pq::encapsulate(&public).ok_or(Hello::WrongKey)?;
        let psk = pq::psk_from_kem(secret, &shared, &ct);
        let wire = wire::connect_with(tap()?, l, &psk, Some(&ct)).map_err(Hello::Refused)?;
        Ok((wire, Some(*secret)))
    }

    /// One request and its answer, on the kept connection. A kept connection
    /// that the hub closed while we were idle is replaced once, silently.
    fn exchange(&self, req: &Req) -> Result<Reply, Fail> {
        let mut guard = self.conn.lock().unwrap();
        let mut reused = guard.is_some();
        loop {
            let mut conn = match guard.take() {
                Some(c) => c,
                None => self.connect()?,
            };
            match self.exchange_on(&mut conn, req) {
                Ok((reply, keep)) => {
                    if keep {
                        *guard = Some(conn);
                    }
                    return Ok(reply);
                }
                // A big body is not sent twice on a guess: the caller asks the hub first.
                Err(f)
                    if reused
                        && f.transient
                        && f.partial.is_empty()
                        && f.code.is_none()
                        && req.body.len() < 4096 =>
                {
                    reused = false; // try once on a fresh connection
                }
                Err(f) => return Err(f),
            }
        }
    }

    fn exchange_on(&self, c: &mut BufReader<Wire>, req: &Req) -> Result<(Reply, bool), Fail> {
        self.stats.requests.fetch_add(1, Ordering::Relaxed);
        let mut h: Vec<(&str, String)> = vec![
            ("host", self.url.authority()),
            (
                "user-agent",
                format!("kibiina/{}", env!("CARGO_PKG_VERSION")),
            ),
        ];
        // The secure road proves the caller in the handshake. Spending 90
        // bytes on every request to say it again would cost a person on
        // paid data for nothing.
        if self.link.is_none() {
            h.push((
                "authorization",
                auth::header_value(&self.key, req.method, &req.target, &req.cov),
            ));
        }
        if let Some(n) = req.cov.content_length {
            h.push(("content-length", n.to_string()));
        }
        if let Some(s) = &req.cov.sha256 {
            h.push(("x-kibiina-sha256", s.clone()));
        }
        if let Some(n) = req.cov.total {
            h.push(("x-kibiina-total", n.to_string()));
        }
        if let Some(n) = req.cov.offset {
            h.push(("x-kibiina-offset", n.to_string()));
        }
        if let Some(e) = &req.if_none_match {
            h.push(("if-none-match", e.clone()));
        }
        if let Some(n) = req.range_from {
            h.push(("range", format!("bytes={n}-")));
        }
        let first = format!("{} {} HTTP/1.1", req.method, req.target);
        write_message(c.get_mut(), &first, &h, &req.body)
            .map_err(|e| Fail::transient(format!("the connection broke while sending ({e})")))?;
        let head = read_head(c, self.retry.io_timeout).map_err(|e| match e {
            HeadError::Closed => Fail::transient("the hub closed the connection"),
            HeadError::TimedOut => Fail::transient("the hub did not answer in time"),
            HeadError::Bad(why) => {
                Fail::fatal(format!("the hub's answer was not understood ({why})"))
            }
            HeadError::Io(e) => Fail::transient(format!("the connection broke ({e})")),
        })?;
        let code: u16 = head
            .first
            .strip_prefix("HTTP/1.1 ")
            .and_then(|r| r.get(..3))
            .and_then(|c| c.parse().ok())
            .ok_or_else(|| Fail::fatal("the hub's answer was not understood"))?;
        if head.header("transfer-encoding").is_some() {
            return Err(Fail::fatal(
                "the hub's answer used chunked encoding, which this build does not read",
            ));
        }
        let len = head
            .content_length()
            .map_err(|_| Fail::fatal("the hub's answer had a bad length"))?
            .unwrap_or(0);
        let cap = if req.target.starts_with("/?list") {
            MAX_LIST_BYTES
        } else {
            MAX_REPLY
        };
        if len > cap {
            return Err(Fail::fatal(
                "the hub's answer is larger than any a hub should send",
            ));
        }
        let mut body = Vec::with_capacity(len.min(1 << 20) as usize);
        let res = read_body(
            c,
            len,
            self.retry.io_timeout,
            Duration::from_secs(15 * 60),
            |chunk| {
                body.extend_from_slice(chunk);
                Ok(())
            },
        );
        if let Err(e) = res {
            let mut f = Fail::transient(format!("the connection broke while receiving ({e})"));
            f.partial = body;
            f.code = Some(code);
            return Err(f);
        }
        let keep = !head
            .header("connection")
            .is_some_and(|v| v.eq_ignore_ascii_case("close"));
        let wait = head
            .header("retry-after")
            .and_then(|v| v.parse::<u64>().ok())
            .map(|s| Duration::from_secs(s.min(60)));
        let reply = Reply { code, head, body };
        // Statuses that mean "not now" are failures the caller may retry; the
        // others are answers.
        if matches!(code, 429 | 500 | 502 | 503 | 504) {
            let mut f = Fail::transient(format!("the hub said {code}"));
            f.wait = wait;
            f.code = Some(code);
            return Err(f);
        }
        Ok((reply, keep))
    }

    /// Run a request until it gets an answer, waiting longer each time. `build`
    /// makes the request for each try.
    fn run(&self, build: impl FnMut(u32) -> Req) -> Result<Reply, StoreError> {
        let r = self.run_raw(build)?;
        self.definite(r)
    }

    /// Like [`Self::run`], but the refusals come back as replies.
    fn run_raw(&self, mut build: impl FnMut(u32) -> Req) -> Result<Reply, StoreError> {
        let mut stall = Stall::default();
        let mut n = 0u32;
        loop {
            let req = build(n);
            let started = Instant::now();
            match self.exchange(&req) {
                Ok(r) => return Ok(r),
                Err(f) if f.transient => self.pause(&mut stall, started, &f)?,
                Err(f) => return Err(io_err(&f.msg)),
            }
            n += 1;
        }
    }

    /// Count a try that moved nothing, then sleep before the next one. Gives up
    /// when too many tries moved nothing, or too long passed. `started` is when
    /// the try began, so a connect that times out counts against the limit.
    fn pause(&self, stall: &mut Stall, started: Instant, f: &Fail) -> Result<(), StoreError> {
        stall.tries += 1;
        let stuck = stall.tries;
        let since = *stall.since.get_or_insert(started);
        let backoff = self
            .retry
            .base
            .saturating_mul(1u32 << (stuck - 1).min(10))
            .min(self.retry.max);
        let wait = f.wait.unwrap_or(backoff);
        // Always one more try: a single long send may break after the limit
        // with most of it already on the hub.
        let too_long = stuck >= 2 && since.elapsed() + wait >= self.retry.give_up_after;
        if stuck >= self.retry.attempts || too_long {
            return Err(io_err(&format!(
                "{}. Gave up after {stuck} tries. Nothing is lost: this device keeps its records and tries again next time",
                f.msg
            )));
        }
        self.stats.retries.fetch_add(1, Ordering::Relaxed);
        if let Some(say) = &self.notice {
            say(&format!(
                "The hub is slow or out of reach ({}). Trying again in {} seconds (try {} of up to {}).",
                short_reason(&f.msg),
                wait.as_secs().max(1),
                stuck + 1,
                self.retry.attempts
            ));
        }
        std::thread::sleep(wait);
        Ok(())
    }

    /// Turn the statuses that mean "you may not" into plain words.
    fn definite(&self, r: Reply) -> Result<Reply, StoreError> {
        match r.code {
            401 => Err(io_err(
                "the hub did not accept this device's token. Link this device to the hub again",
            )),
            403 if self.link.is_some() => Err(io_err(
                "the hub no longer has this device on its list. If it was removed from the circle that is right. If not, ask someone who looks after the circle",
            )),
            403 => Err(io_err("the hub refused this request")),
            // Only fixed words are ever shown, whatever the hub wrote.
            507 => Err(StoreError::NoRoom(match r.head.header(WHY_HEADER) {
                Some("share") => NoRoom::Share,
                Some("records-only") => NoRoom::KeptForRecords,
                _ => NoRoom::Full,
            })),
            413 => Err(io_err("the hub refused a file as too big")),
            _ => Ok(r),
        }
    }

    /// One page of a listing, by its whole target. `Ok(None)` when the hub
    /// refused the request as badly formed.
    fn page(&self, target: &str) -> Result<Option<Page>, StoreError> {
        let cached = self.lists.lock().unwrap().get(target).cloned();
        let reply = self.run(|_| {
            let mut r = Req::get(target.to_string());
            r.if_none_match = cached.as_ref().map(|p| p.etag.clone());
            r
        })?;
        match reply.code {
            304 => cached
                .map(Some)
                .ok_or_else(|| io_err("the hub said nothing changed, but nothing was asked")),
            200 => {
                let page = Page {
                    etag: reply.head.header("etag").unwrap_or_default().to_string(),
                    names: parse_names(&reply.body)?,
                    more: reply.head.header(MORE_HEADER).is_some(),
                };
                if !page.etag.is_empty() {
                    let mut lists = self.lists.lock().unwrap();
                    if lists.len() >= MAX_CACHED_PAGES {
                        lists.clear();
                    }
                    lists.insert(target.to_string(), page.clone());
                }
                Ok(Some(page))
            }
            400 => Ok(None),
            c => Err(io_err(&format!("the hub answered {c} to a listing"))),
        }
    }

    /// The names under `prefix` that sort after `after`, page by page. Each page
    /// is its own request with its own tries, so what arrived stays. With
    /// `heads`, only the newest name of each directory.
    fn listing(&self, prefix: &str, after: &str, heads: bool) -> Result<Vec<String>, StoreError> {
        // A prefix we would not send is a prefix with nothing under it.
        let plain = |s: &str| {
            s.len() <= 200
                && s.bytes().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || matches!(b, b'.' | b'_' | b'-' | b'/')
                })
        };
        if !plain(prefix) {
            return Err(StoreError::BadName(prefix.to_string()));
        }
        if !plain(after) {
            return Err(StoreError::BadName(after.to_string()));
        }
        let bad = || io_err("the hub's listing was not what a Kibiina hub sends");
        let mut names: Vec<String> = Vec::new();
        let mut cursor = after.to_string();
        let mut held = 0u64;
        while !self.whole_lists.load(Ordering::Relaxed) {
            // Names use only a-z 0-9 . _ - and /, which need no escaping.
            let mut target = format!("/?list={prefix}");
            if !cursor.is_empty() {
                target.push_str("&after=");
                target.push_str(&cursor);
            }
            target.push_str(&format!("&limit={LIST_PAGE}"));
            if heads {
                target.push_str("&heads=1");
            }
            let Some(page) = self.page(&target)? else {
                // A hub from before pages takes the prefix and nothing else.
                self.whole_lists.store(true, Ordering::Relaxed);
                names.clear();
                break;
            };
            // Each name after the one before, so the pages cannot go round.
            for n in &page.names {
                if !n.starts_with(prefix) || *n <= cursor {
                    return Err(bad());
                }
                cursor.clone_from(n);
                held += n.len() as u64 + 3;
            }
            if held > MAX_LIST_BYTES || (page.more && page.names.is_empty()) {
                return Err(bad());
            }
            let more = page.more;
            names.extend(page.names);
            if !more {
                return Ok(names);
            }
        }
        let Some(page) = self.page(&format!("/?list={prefix}"))? else {
            return Err(io_err("the hub answered 400 to a listing"));
        };
        let mut names = page.names;
        names.retain(|n| n.starts_with(prefix) && n.as_str() > after);
        Ok(names)
    }
}

#[derive(Debug, Clone)]
struct Page {
    etag: String,
    names: Vec<String>,
    more: bool,
}

/// The first clause of a failure, for a person: the long advice stays in the
/// final error.
fn short_reason(msg: &str) -> &str {
    let end = msg.find(". ").unwrap_or(msg.len());
    &msg[..end]
}

fn io_err(msg: &str) -> StoreError {
    StoreError::Io(msg.to_string())
}

/// A listing: a JSON array of names, each checked against the naming rules, so
/// a hub (or something pretending to be one) cannot put a path in our hands.
fn parse_names(body: &[u8]) -> Result<Vec<String>, StoreError> {
    let bad = || io_err("the hub's listing was not what a Kibiina hub sends");
    let text = std::str::from_utf8(body).map_err(|_| bad())?.trim();
    let inner = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .ok_or_else(bad)?
        .trim();
    let mut names = Vec::new();
    if inner.is_empty() {
        return Ok(names);
    }
    for item in inner.split(',') {
        let n = item
            .trim()
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .ok_or_else(bad)?;
        validate_name(n).map_err(|_| bad())?;
        names.push(n.to_string());
    }
    Ok(names)
}

impl BlindStore for HttpStore {
    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.listing(prefix, "", false)
    }

    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        self.listing(prefix, after, false)
    }

    fn answers_heads(&self) -> bool {
        true
    }

    fn heads(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        // Worked out again here: a hub from before `heads` sends every name.
        Ok(newest_per_dir(self.listing(prefix, "", true)?))
    }

    fn place(&self) -> String {
        format!("hub:{}", self.url.without_token())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        validate_name(name)?;
        let target = format!("/{name}");
        let mut have: Vec<u8> = Vec::new();
        let mut want_sha: Option<String> = None;
        let mut stall = Stall::default();
        let mut total_tries = 0u32;
        loop {
            total_tries += 1;
            if total_tries > 400 {
                return Err(io_err("the download kept breaking"));
            }
            let mut req = Req::get(target.clone());
            req.range_from = (!have.is_empty()).then_some(have.len() as u64);
            let started = Instant::now();
            let outcome = self.exchange(&req);
            match outcome {
                Ok(r) => {
                    let r = self.definite(r)?;
                    match r.code {
                        404 if have.is_empty() => return Ok(None),
                        200 => {
                            // The whole thing, whatever we held before.
                            have = r.body;
                        }
                        206 => {
                            let from = r
                                .head
                                .header("content-range")
                                .and_then(|v| v.strip_prefix("bytes "))
                                .and_then(|v| v.split('-').next())
                                .and_then(|v| v.parse::<usize>().ok());
                            if from != Some(have.len()) {
                                have.clear();
                                continue; // ask for all of it again
                            }
                            have.extend_from_slice(&r.body);
                        }
                        c => return Err(io_err(&format!("the hub answered {c} to a read"))),
                    }
                    want_sha = r
                        .head
                        .header("x-kibiina-sha256")
                        .map(str::to_string)
                        .or(want_sha);
                    // A hub that sends a digest lets us catch a bad copy here.
                    if let Some(w) = &want_sha
                        && *w != hex(&sha256(&have))
                    {
                        have.clear();
                        want_sha = None;
                        self.pause(
                            &mut stall,
                            started,
                            &Fail::transient("a download arrived damaged"),
                        )?;
                        continue;
                    }
                    return Ok(Some(have));
                }
                Err(f) if f.transient => {
                    let before = have.len();
                    match f.code {
                        Some(200) => have = f.partial.clone(),
                        Some(206) => have.extend_from_slice(&f.partial),
                        _ => {}
                    }
                    let mut from = started;
                    if have.len() > before {
                        stall.moved(); // keep going, and time the next stall from now
                        from = Instant::now();
                    }
                    self.pause(&mut stall, from, &f)?;
                }
                Err(f) => return Err(io_err(&f.msg)),
            }
        }
    }

    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        validate_name(name)?;
        let kind = Kind::of(name);
        if let Some((at, why)) = self.refused.lock().unwrap().get(&kind)
            && at.elapsed() < self.retry.hold_off
        {
            return Err(StoreError::NoRoom(*why));
        }
        let sent = self.send_object(name, bytes);
        if let Err(StoreError::NoRoom(why)) = &sent {
            self.refused
                .lock()
                .unwrap()
                .insert(kind, (Instant::now(), *why));
        }
        sent
    }
}

impl HttpStore {
    /// One object, whole or in pieces, until the hub has it or says why not.
    fn send_object(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        let total = bytes.len() as u64;
        let sha = hex(&sha256(bytes));
        let target = format!("/{name}");
        let mut offset = 0u64;
        let mut stall = Stall::default();
        let mut tries = 0u32;
        // After a break in a large upload, ask how much arrived before sending
        // more: a question of a few hundred bytes, not a piece sent twice.
        let mut probe = false;
        loop {
            tries += 1;
            if tries > 2000 {
                return Err(io_err("the upload kept breaking"));
            }
            let end = (offset + self.retry.piece as u64).min(total);
            let whole = offset == 0 && end == total;
            let (end, whole) = if probe { (offset, false) } else { (end, whole) };
            let req = Req {
                method: "PUT",
                target: target.clone(),
                cov: Covered {
                    content_length: Some(end - offset),
                    sha256: Some(sha.clone()),
                    total: (!whole).then_some(total),
                    offset: (!whole).then_some(offset),
                },
                if_none_match: Some("*".into()),
                range_from: None,
                body: bytes[offset as usize..end as usize].to_vec(),
            };
            let have_header = |r: &Reply| {
                r.head
                    .header("x-kibiina-have")
                    .and_then(|v| v.parse::<u64>().ok())
            };
            let started = Instant::now();
            match self.exchange(&req) {
                Ok(r) => {
                    let r = self.definite(r)?;
                    match r.code {
                        201 => return Ok(true),
                        412 => return Ok(false),
                        202 | 409 => {
                            probe = false;
                            let Some(have) = have_header(&r).filter(|h| *h <= total) else {
                                return Err(io_err(
                                    "the hub's answer to an upload was not understood",
                                ));
                            };
                            if have > offset {
                                stall.moved();
                            } else {
                                let f = Fail::transient("the upload did not move");
                                self.pause(&mut stall, started, &f)?;
                            }
                            offset = have;
                        }
                        422 => {
                            // Damaged on the way. The hub dropped what it held.
                            offset = 0;
                            let f = Fail::transient("an upload arrived damaged");
                            self.pause(&mut stall, started, &f)?;
                        }
                        c => return Err(io_err(&format!("the hub answered {c} to an upload"))),
                    }
                }
                Err(f) if f.transient => {
                    self.pause(&mut stall, started, &f)?;
                    // A piece may have landed, or half of it, even though the
                    // answer did not arrive. A small object has no half to keep.
                    probe = total > self.retry.piece as u64;
                }
                Err(f) => return Err(io_err(&f.msg)),
            }
        }
    }
}
