//! Pairing two devices in the same room (ADR-0053).
//!
//! The inviting device shows a code holding a one time secret, the key it will
//! answer with and where it listens. The new device reads it, connects, and
//! both run the same Noise handshake as the hub road (`IKpsk0`, another
//! prologue). The secret went from screen to camera, never over a network, so
//! recording the network and breaking X25519 later does not open the talk.
//!
//! The inviter answers only holders of the secret. The new device's handshake
//! key is the one inside its join request, so a request heard elsewhere cannot
//! be passed on by someone without that key. A person then compares the check
//! number on both screens, which catches a code that was photographed, and
//! only when both say it matches does anything get written.
//!
//! This module moves messages. What a request means, and what goes into the
//! answer, belong to the caller ([`Host`] and the payload of [`Invitation::deliver`]).

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use kibiina_crypto::channel::{self, Initiator, PAIR_PROLOGUE, Responder};

use crate::lan;

/// The largest answer, which carries a first copy of the records.
pub const MAX_PAYLOAD: usize = 32 << 20;
/// The longest join request taken. Real ones are about 2,400 letters.
pub const MAX_REQUEST: usize = 16 * 1024;
const CHUNK: usize = 60_000;
/// Wrong tries before a code is thrown away.
pub const MAX_BAD_TRIES: u32 = 10;
/// Callers handled at once.
const MAX_CALLERS: usize = 4;
/// How long a caller has to finish the handshake and ask.
const FIRST_WORDS: Duration = Duration::from_secs(10);
/// How often the inviter says it is still there.
const PING: Duration = Duration::from_secs(2);
/// Silence after which the new device connects again.
const QUIET: Duration = Duration::from_secs(10);
/// A delivery that was under way when the time ran out may still finish.
const GRACE: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(100);

/// Why the other side will not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The person said no.
    Refused,
    /// A person said the numbers differ.
    WrongNumber,
    Expired,
    /// Another device is being asked about.
    Busy,
    /// The code was put away.
    Cancelled,
    /// What was sent is not a request this circle takes.
    NotAccepted,
    /// Too many callers without the secret.
    TooMany,
}

const REFUSALS: [Refusal; 7] = [
    Refusal::Refused,
    Refusal::WrongNumber,
    Refusal::Expired,
    Refusal::Busy,
    Refusal::Cancelled,
    Refusal::NotAccepted,
    Refusal::TooMany,
];

/// Why a pairing stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairError {
    Refused(Refusal),
    /// The caller asked to stop.
    Cancelled,
    /// Nothing answered at any address.
    Unreachable,
    /// The connection went and did not come back.
    Lost,
    /// It took too long.
    Expired,
}

impl std::fmt::Display for PairError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(r) => write!(f, "the other device stopped the pairing: {r:?}"),
            Self::Cancelled => f.write_str("the pairing was cancelled"),
            Self::Unreachable => f.write_str("the other device did not answer"),
            Self::Lost => f.write_str("the connection to the other device was lost"),
            Self::Expired => f.write_str("the pairing took too long"),
        }
    }
}

impl std::error::Error for PairError {}

/// One message inside the channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// New device: its join request code.
    Request(String),
    /// New device: the numbers match, or not.
    Confirm(bool),
    /// New device: the answer arrived and was taken.
    Done,
    /// New device: giving up.
    Leave,
    /// Inviter: still here.
    Wait,
    Refuse(Refusal),
    /// Inviter: the answer is this long.
    Head(u64),
    Part(Vec<u8>),
}

impl Msg {
    pub fn encode(&self) -> Vec<u8> {
        let (tag, body): (u8, Vec<u8>) = match self {
            Msg::Request(code) => (1, code.clone().into_bytes()),
            Msg::Confirm(same) => (2, vec![u8::from(*same)]),
            Msg::Done => (3, Vec::new()),
            Msg::Leave => (4, Vec::new()),
            Msg::Wait => (17, Vec::new()),
            Msg::Refuse(r) => (
                18,
                vec![REFUSALS.iter().position(|x| x == r).unwrap_or(0) as u8],
            ),
            Msg::Head(n) => (19, n.to_be_bytes().to_vec()),
            Msg::Part(bytes) => (20, bytes.clone()),
        };
        let mut out = vec![tag];
        out.extend(body);
        out
    }

    /// `None` for anything [`Msg::encode`] would not write.
    pub fn decode(bytes: &[u8]) -> Option<Msg> {
        let (tag, body) = bytes.split_first()?;
        let bare = |m: Msg| body.is_empty().then_some(m);
        match *tag {
            1 if body.len() <= MAX_REQUEST => {
                String::from_utf8(body.to_vec()).ok().map(Msg::Request)
            }
            2 => match body {
                [0] => Some(Msg::Confirm(false)),
                [1] => Some(Msg::Confirm(true)),
                _ => None,
            },
            3 => bare(Msg::Done),
            4 => bare(Msg::Leave),
            17 => bare(Msg::Wait),
            18 => match body {
                [n] => REFUSALS.get(usize::from(*n)).map(|r| Msg::Refuse(*r)),
                _ => None,
            },
            19 => {
                let n = u64::from_be_bytes(body.try_into().ok()?);
                (n <= MAX_PAYLOAD as u64).then_some(Msg::Head(n))
            }
            20 if body.len() <= CHUNK => Some(Msg::Part(body.to_vec())),
            _ => None,
        }
    }
}

/// A two byte length, then that many bytes.
fn write_frame(stream: &mut TcpStream, frame: &[u8]) -> io::Result<()> {
    let n = u16::try_from(frame.len()).map_err(|_| io::Error::other("frame too long"))?;
    let mut all = n.to_be_bytes().to_vec();
    all.extend_from_slice(frame);
    stream.write_all(&all)
}

/// Frames from a stream whose reads time out, keeping what has come so far.
#[derive(Default)]
struct Frames {
    held: Vec<u8>,
}

impl Frames {
    /// The next whole frame, or `None` when none has come yet.
    fn poll(&mut self, stream: &mut TcpStream, max: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let [a, b, rest @ ..] = self.held.as_slice() {
                let n = usize::from(u16::from_be_bytes([*a, *b]));
                if n > max {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                if rest.len() >= n {
                    let frame = rest[..n].to_vec();
                    self.held.drain(..n + 2);
                    return Ok(Some(frame));
                }
            }
            let mut buf = [0; 4096];
            match stream.read(&mut buf) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.held.extend_from_slice(&buf[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// One frame before `deadline`.
    fn within(
        &mut self,
        stream: &mut TcpStream,
        max: usize,
        deadline: Instant,
        stop: &AtomicBool,
    ) -> io::Result<Vec<u8>> {
        while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
            if let Some(f) = self.poll(stream, max)? {
                return Ok(f);
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

fn ready(stream: &TcpStream) -> io::Result<()> {
    // Accepted sockets may inherit the listener's non-blocking mode.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(TICK))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    stream.set_nodelay(true)
}

struct Link {
    stream: TcpStream,
    frames: Frames,
    tx: channel::Sender,
    rx: channel::Receiver,
}

impl Link {
    fn send(&mut self, msg: &Msg) -> io::Result<()> {
        let sealed = self
            .tx
            .seal(&msg.encode())
            .map_err(|_| io::Error::other("cannot seal"))?;
        write_frame(&mut self.stream, &sealed)
    }

    /// The next message, or `None` when none has come yet. A frame that does
    /// not open or read ends the connection.
    fn poll(&mut self) -> io::Result<Option<Msg>> {
        let Some(frame) = self.frames.poll(&mut self.stream, usize::from(u16::MAX))? else {
            return Ok(None);
        };
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let plain = self.rx.open(&frame).map_err(|_| bad())?;
        Msg::decode(&plain).map(Some).ok_or_else(bad)
    }
}

/// What the inviter's owner decides. Called from the pairing threads.
pub trait Host: Send + Sync + 'static {
    /// A device that holds the code asks to join with this request. `caller` is
    /// the key it proved in the handshake. `true` keeps it waiting for a person;
    /// `false` turns it away.
    fn request(&self, id: &str, code: &str, caller: [u8; 32]) -> bool;
    /// The code is finished without anyone joining.
    fn ended(&self, why: Refusal);
}

/// The keys of one invitation. New ones for every code.
#[derive(Clone, Copy)]
pub struct Keys {
    /// The inviter's X25519 secret for this code only.
    pub secret: [u8; 32],
    pub psk: [u8; 32],
}

struct Asking {
    caller: [u8; 32],
    id: String,
    code: String,
    confirmed: bool,
    payload: Option<Arc<Vec<u8>>>,
    delivered: bool,
    /// Goes up when the device connects again; older connections then stop.
    connection: u64,
}

#[derive(Default)]
struct Desk {
    asking: Option<Asking>,
    closed: Option<Refusal>,
    bad_tries: u32,
    asked: u64,
}

struct Shared {
    desk: Mutex<Desk>,
    changed: Condvar,
    stop: AtomicBool,
    callers: AtomicUsize,
    keys: Keys,
    expires: Instant,
    host: Arc<dyn Host>,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Finish the code, once, and say why.
    fn close(&self, why: Refusal) {
        let first = {
            let mut d = self.desk();
            let first = d.closed.is_none();
            d.closed.get_or_insert(why);
            first
        };
        self.changed.notify_all();
        if first {
            self.host.ended(why);
        }
    }

    fn bad_try(&self) {
        let over = {
            let mut d = self.desk();
            d.bad_tries += 1;
            d.bad_tries >= MAX_BAD_TRIES && d.asking.as_ref().is_none_or(|a| !a.delivered)
        };
        if over {
            self.close(Refusal::TooMany);
        }
    }

    /// Time is up: close, unless the answer is already on its way.
    fn check_time(&self) {
        let now = Instant::now();
        if now < self.expires {
            return;
        }
        let going = self
            .desk()
            .asking
            .as_ref()
            .is_some_and(|a| a.payload.is_some());
        if !going || now >= self.expires + GRACE {
            let done = self.desk().asking.as_ref().is_some_and(|a| a.delivered);
            if !done {
                self.close(Refusal::Expired);
            }
        }
    }
}

/// A code being shown. Dropping it puts the code away.
pub struct Invitation {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    port: u16,
}

/// Listen for pairing on any free port, on IPv4 and IPv6, or at `only`.
pub fn listen(only: Option<SocketAddr>) -> io::Result<(Vec<TcpListener>, u16)> {
    let first = TcpListener::bind(only.unwrap_or_else(|| (Ipv4Addr::UNSPECIFIED, 0).into()))?;
    let port = first.local_addr()?.port();
    let mut all = vec![first];
    if only.is_none()
        && let Ok(v6) = lan::listen_v6_only(port)
    {
        all.push(v6);
    }
    Ok((all, port))
}

impl Invitation {
    pub fn open(
        listeners: Vec<TcpListener>,
        keys: Keys,
        ttl: Duration,
        host: Arc<dyn Host>,
    ) -> io::Result<Self> {
        let port = listeners
            .first()
            .ok_or_else(|| io::Error::other("nothing to listen on"))?
            .local_addr()?
            .port();
        let shared = Arc::new(Shared {
            desk: Mutex::new(Desk::default()),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
            callers: AtomicUsize::new(0),
            keys,
            expires: Instant::now() + ttl,
            host,
        });
        let mut threads = Vec::new();
        for l in listeners {
            l.set_nonblocking(true)?;
            let shared = Arc::clone(&shared);
            threads.push(
                std::thread::Builder::new()
                    .name("kibiina-pair".into())
                    .spawn(move || accept(&shared, &l))?,
            );
        }
        Ok(Self {
            shared,
            threads,
            port,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// The request a person is asked about, with the key its device proved.
    pub fn request(&self, id: &str) -> Option<(String, [u8; 32])> {
        let d = self.shared.desk();
        let a = d.asking.as_ref().filter(|a| a.id == id)?;
        d.closed.is_none().then(|| (a.code.clone(), a.caller))
    }

    /// Why the code is finished, if it is.
    pub fn closed(&self) -> Option<Refusal> {
        self.shared.desk().closed
    }

    /// Wait until `done` is true of the request `id`, the code is finished, or
    /// `until` passes.
    fn wait(
        &self,
        id: &str,
        stop: &AtomicBool,
        until: Option<Instant>,
        done: impl Fn(&Asking) -> bool,
    ) -> Result<(), PairError> {
        let mut d = self.shared.desk();
        loop {
            match d.asking.as_ref().filter(|a| a.id == id) {
                Some(a) if done(a) => return Ok(()),
                Some(_) => {}
                // It left, or the id was never asked about.
                None => return Err(d.closed.map_or(PairError::Lost, PairError::Refused)),
            }
            if let Some(why) = d.closed {
                return Err(PairError::Refused(why));
            }
            if stop.load(Ordering::SeqCst) {
                return Err(PairError::Cancelled);
            }
            if until.is_some_and(|t| Instant::now() >= t) {
                return Err(PairError::Lost);
            }
            d = self
                .shared
                .changed
                .wait_timeout(d, TICK)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Wait until the person at the new device says the numbers match.
    pub fn wait_confirmed(&self, id: &str, stop: &AtomicBool) -> Result<(), PairError> {
        self.wait(id, stop, None, |a| a.confirmed)
    }

    /// Hand the answer to the new device and wait until it says it has it.
    /// The answer stays for a device that has to connect again.
    pub fn deliver(
        &self,
        id: &str,
        payload: Vec<u8>,
        wait: Duration,
        stop: &AtomicBool,
    ) -> Result<(), PairError> {
        if payload.len() > MAX_PAYLOAD {
            return Err(PairError::Lost);
        }
        {
            let mut d = self.shared.desk();
            let a = d
                .asking
                .as_mut()
                .filter(|a| a.id == id && a.confirmed)
                .ok_or(PairError::Lost)?;
            a.payload = Some(Arc::new(payload));
        }
        self.wait(id, stop, Some(Instant::now() + wait), |a| a.delivered)
    }

    /// The person said no. The code is then finished.
    pub fn refuse(&self, id: &str) -> bool {
        let known = self.request(id).is_some();
        if known {
            self.shared.close(Refusal::Refused);
        }
        known
    }
}

impl Drop for Invitation {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.changed.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        // Connections notice `stop` within a tick and say goodbye.
        let start = Instant::now();
        while self.shared.callers.load(Ordering::SeqCst) > 0 && start.elapsed() < TICK * 20 {
            std::thread::sleep(TICK / 2);
        }
    }
}

fn accept(shared: &Arc<Shared>, listener: &TcpListener) {
    while !shared.stop.load(Ordering::SeqCst) {
        shared.check_time();
        match listener.accept() {
            Ok((stream, from)) => {
                // Pairing is for the room. A caller from the internet is not
                // answered at all.
                if !lan::is_near(from.ip()) || shared.callers.load(Ordering::SeqCst) >= MAX_CALLERS
                {
                    continue;
                }
                shared.callers.fetch_add(1, Ordering::SeqCst);
                let shared = Arc::clone(shared);
                let spawned = std::thread::Builder::new()
                    .name("kibiina-pair-caller".into())
                    .spawn({
                        let shared = Arc::clone(&shared);
                        move || {
                            serve_one(&shared, stream);
                            shared.callers.fetch_sub(1, Ordering::SeqCst);
                        }
                    });
                if spawned.is_err() {
                    shared.callers.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(_) => std::thread::sleep(TICK),
        }
    }
}

/// One connection from a caller, until it ends.
fn serve_one(shared: &Shared, mut stream: TcpStream) {
    if ready(&stream).is_err() {
        return;
    }
    let deadline = Instant::now() + FIRST_WORDS;
    let mut frames = Frames::default();
    let Ok(first) = frames.within(&mut stream, 256, deadline, &shared.stop) else {
        return;
    };
    let accepted = Responder::new_for(PAIR_PROLOGUE, &shared.keys.secret, &shared.keys.psk)
        .and_then(|r| r.read(&first))
        .and_then(|caller| {
            let key = caller.device();
            caller
                .accept()
                .map(|(session, reply)| (key, session, reply))
        });
    // A caller without the secret hears nothing.
    let Ok((caller, session, reply)) = accepted else {
        shared.bad_try();
        return;
    };
    if write_frame(&mut stream, &reply).is_err() {
        return;
    }
    let (tx, rx) = session.split();
    let mut link = Link {
        stream,
        frames,
        tx,
        rx,
    };
    let code = loop {
        match link.poll() {
            Ok(Some(Msg::Request(code))) => break code,
            Ok(None) if Instant::now() < deadline => {}
            _ => return,
        }
    };
    let connection = match seat(shared, caller, &code) {
        Ok(n) => n,
        Err(why) => {
            let _ = link.send(&Msg::Refuse(why));
            return;
        }
    };
    talk(shared, &mut link, caller, connection);
}

/// Give the request the one place there is, or say why not.
fn seat(shared: &Shared, caller: [u8; 32], code: &str) -> Result<u64, Refusal> {
    let id = {
        let mut d = shared.desk();
        if let Some(why) = d.closed {
            return Err(why);
        }
        match &mut d.asking {
            Some(a) if a.caller == caller && a.code == code => {
                a.connection += 1;
                return Ok(a.connection);
            }
            Some(_) => return Err(Refusal::Busy),
            None => {}
        }
        d.asked += 1;
        let id = format!("req{}", d.asked);
        // Held while the host looks at it, so a second caller waits its turn.
        d.asking = Some(Asking {
            caller,
            id: id.clone(),
            code: code.to_string(),
            confirmed: false,
            payload: None,
            delivered: false,
            connection: 1,
        });
        id
    };
    if shared.host.request(&id, code, caller) {
        Ok(1)
    } else {
        shared.desk().asking = None;
        shared.bad_try();
        Err(Refusal::NotAccepted)
    }
}

fn talk(shared: &Shared, link: &mut Link, caller: [u8; 32], connection: u64) {
    let mut sent = false;
    let mut pinged = Instant::now();
    let _ = link.send(&Msg::Wait);
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            let _ = link.send(&Msg::Refuse(Refusal::Cancelled));
            return;
        }
        let payload = {
            let d = shared.desk();
            let Some(a) = d.asking.as_ref().filter(|a| a.caller == caller) else {
                return;
            };
            if a.connection != connection {
                return;
            }
            // A finished delivery is not undone by the code running out.
            if let Some(why) = d.closed.filter(|_| !a.delivered) {
                drop(d);
                let _ = link.send(&Msg::Refuse(why));
                return;
            }
            a.payload.clone()
        };
        if let Some(payload) = payload.filter(|_| !sent) {
            sent = true;
            let all = link.send(&Msg::Head(payload.len() as u64)).and_then(|()| {
                payload
                    .chunks(CHUNK)
                    .try_for_each(|c| link.send(&Msg::Part(c.to_vec())))
            });
            if all.is_err() {
                return;
            }
        }
        if pinged.elapsed() >= PING {
            pinged = Instant::now();
            if link.send(&Msg::Wait).is_err() {
                return;
            }
        }
        let msg = match link.poll() {
            Ok(Some(m)) => m,
            Ok(None) => continue,
            // The request keeps its place: the device may connect again.
            Err(_) => return,
        };
        let mut d = shared.desk();
        let Some(a) = d.asking.as_mut().filter(|a| a.caller == caller) else {
            return;
        };
        match msg {
            Msg::Confirm(true) => a.confirmed = true,
            Msg::Confirm(false) => {
                drop(d);
                shared.close(Refusal::WrongNumber);
                let _ = link.send(&Msg::Refuse(Refusal::WrongNumber));
                return;
            }
            Msg::Done if sent => {
                a.delivered = true;
                drop(d);
                shared.changed.notify_all();
                return;
            }
            Msg::Leave if a.payload.is_none() => {
                // Nothing is written yet: the code may be tried again.
                d.asking = None;
                drop(d);
                shared.changed.notify_all();
                return;
            }
            _ => return,
        }
        drop(d);
        shared.changed.notify_all();
    }
}

/// What the new device's side needs.
pub struct Dial<'a> {
    pub addresses: &'a [SocketAddr],
    /// The inviter's key and secret, from the ticket.
    pub inviter: [u8; 32],
    pub psk: [u8; 32],
    /// The secret half of the key inside `request`.
    pub secret: [u8; 32],
    pub request: &'a str,
}

/// What the new device's owner sees and decides.
pub trait Joiner {
    /// The inviter has the request. Called once.
    fn connected(&self);
    /// Do the numbers match? `None` until the person has said.
    fn answer(&self) -> Option<bool>;
    fn cancelled(&self) -> bool;
}

/// How long the new device keeps trying.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// To reach the inviter the first time.
    pub first: Duration,
    /// To reach it again after a connection is lost.
    pub again: Duration,
    /// For the whole pairing.
    pub all: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            first: Duration::from_secs(20),
            again: Duration::from_secs(60),
            all: Duration::from_secs(15 * 60),
        }
    }
}

/// The way back to say the answer was taken.
pub struct Receipt(Link);

impl Receipt {
    pub fn done(mut self) {
        let _ = self.0.send(&Msg::Done);
        // Stay until the inviter has read it and closed, so that the message
        // is not thrown away with what it was still sending us.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            if self.0.poll().is_err() {
                break;
            }
        }
    }
}

fn connect(dial: &Dial<'_>, stop: &AtomicBool) -> Option<Link> {
    for at in dial.addresses {
        let Ok(mut stream) = TcpStream::connect_timeout(at, Duration::from_secs(3)) else {
            continue;
        };
        let Ok((start, first)) =
            Initiator::start_for(PAIR_PROLOGUE, &dial.secret, &dial.inviter, &dial.psk)
        else {
            return None;
        };
        if ready(&stream).is_err() || write_frame(&mut stream, &first).is_err() {
            continue;
        }
        let mut frames = Frames::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        let Ok(reply) = frames.within(&mut stream, 256, deadline, stop) else {
            continue;
        };
        // Something else on that port fails here.
        let Ok(session) = start.finish(&reply) else {
            continue;
        };
        let (tx, rx) = session.split();
        return Some(Link {
            stream,
            frames,
            tx,
            rx,
        });
    }
    None
}

/// Ask to join and wait for the answer. Connects again when the connection
/// drops, as a phone on weak Wi-Fi does.
pub fn join(
    dial: &Dial<'_>,
    ui: &dyn Joiner,
    patience: Patience,
) -> Result<(Vec<u8>, Receipt), PairError> {
    let start = Instant::now();
    let mut lost: Option<Instant> = None;
    let mut told = false;
    let never = AtomicBool::new(false);
    loop {
        if ui.cancelled() {
            return Err(PairError::Cancelled);
        }
        if start.elapsed() >= patience.all {
            return Err(PairError::Expired);
        }
        let Some(mut link) = connect(dial, &never) else {
            match lost {
                None if !told && start.elapsed() >= patience.first => {
                    return Err(PairError::Unreachable);
                }
                Some(at) if at.elapsed() >= patience.again => return Err(PairError::Lost),
                _ => {}
            }
            std::thread::sleep(TICK * 5);
            continue;
        };
        match exchange(&mut link, dial, ui, &mut told, start + patience.all)? {
            Some(payload) => return Ok((payload, Receipt(link))),
            None => {
                lost = Some(Instant::now());
                std::thread::sleep(TICK * 5);
            }
        }
    }
}

/// One connection's worth. `None` means connect again.
fn exchange(
    link: &mut Link,
    dial: &Dial<'_>,
    ui: &dyn Joiner,
    told: &mut bool,
    deadline: Instant,
) -> Result<Option<Vec<u8>>, PairError> {
    if link.send(&Msg::Request(dial.request.to_string())).is_err() {
        return Ok(None);
    }
    let mut said = false;
    let mut heard = Instant::now();
    let mut want: Option<usize> = None;
    let mut payload = Vec::new();
    loop {
        if ui.cancelled() {
            let _ = link.send(&Msg::Leave);
            return Err(PairError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(PairError::Expired);
        }
        if *told && !said {
            if let Some(same) = ui.answer() {
                said = true;
                if link.send(&Msg::Confirm(same)).is_err() {
                    return Ok(None);
                }
                if !same {
                    return Err(PairError::Refused(Refusal::WrongNumber));
                }
            }
        }
        let msg = match link.poll() {
            Ok(Some(m)) => m,
            Ok(None) if heard.elapsed() < QUIET => continue,
            _ => return Ok(None),
        };
        heard = Instant::now();
        match msg {
            Msg::Refuse(why) => return Err(PairError::Refused(why)),
            Msg::Wait => {
                if !*told {
                    *told = true;
                    ui.connected();
                }
            }
            // Only once the person has said yes.
            Msg::Head(n) if said && want.is_none() => want = Some(n as usize),
            Msg::Part(bytes) if want.is_some_and(|n| payload.len() + bytes.len() <= n) => {
                payload.extend(bytes);
            }
            _ => return Ok(None),
        }
        if want == Some(payload.len()) {
            return Ok(Some(payload));
        }
    }
}

#[cfg(test)]
mod tests;
