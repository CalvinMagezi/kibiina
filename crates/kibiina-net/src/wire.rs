//! The stream under the HTTP code: a plain socket, or a socket inside the
//! secure channel of ADR-0023. Both give `Read` and `Write`, so the server and
//! the client run the same HTTP either way.
//!
//! On the secure road the first bytes are `KBN1`, a two byte length and the
//! handshake message. To a hub whose line names a post-quantum key (ADR-0056)
//! the first connection opens with `KBN2`, the X-Wing ciphertext in front of the
//! same message, after asking for that key with `KBNK`. After the handshake every frame is a two byte length and
//! a sealed body of up to 65,535 bytes. A head and its body are written with one
//! `flush`, so a small request is one frame and one packet.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use kibiina_crypto::channel::{self, MAX_PLAIN, Receiver, Sender, Session};

use crate::client::Stats;
use crate::pq::{self, HubKem};

/// How long, and how much, a closing hub reads of what a caller is still sending.
const LINGER: Duration = Duration::from_secs(1);
const LINGER_BYTES: usize = 1 << 20;

/// Sent first on the secure road. A plain HTTP request never starts with it.
pub const MAGIC: &[u8; 4] = b"KBN1";
/// A hello with a fresh X-Wing agreement in front of it (ADR-0056).
pub const MAGIC_KEM: &[u8; 4] = b"KBN2";
/// A question for the hub's X-Wing key: 16 random bytes and 16 of proof.
pub const MAGIC_ASK: &[u8; 4] = b"KBNK";
/// Handshake messages are small. Anything longer is not ours.
const MAX_HANDSHAKE: usize = 256;
/// Plain bytes held before a frame is cut without waiting for `flush`.
const WRITE_HOLD: usize = 32 * 1024;

/// A socket that counts the bytes that really cross the road.
pub struct Tap {
    tcp: TcpStream,
    stats: Option<Arc<Stats>>,
}

impl Tap {
    pub fn new(tcp: TcpStream, stats: Option<Arc<Stats>>) -> Self {
        Self { tcp, stats }
    }

    fn clone_tap(&self) -> io::Result<Tap> {
        Ok(Tap {
            tcp: self.tcp.try_clone()?,
            stats: self.stats.clone(),
        })
    }
}

impl Read for Tap {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self.tcp.read(b)?;
        if let Some(s) = &self.stats {
            s.received.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
}

impl Write for Tap {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.tcp.write(b)?;
        if let Some(s) = &self.stats {
            s.sent.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

/// The two halves of a secure stream live in different handles: one reads,
/// one writes. Each owns its own counter, so nothing is shared or locked.
pub struct Secure {
    tap: Tap,
    tx: Option<Sender>,
    rx: Option<Receiver>,
    /// A frame being read. Kept across a timeout, so a slow link never
    /// loses its place in the stream.
    partial: Vec<u8>,
    plain: Vec<u8>,
    pos: usize,
    out: Vec<u8>,
}

pub enum Wire {
    Plain(Tap),
    Secure(Box<Secure>),
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

impl Wire {
    pub fn plain(tcp: TcpStream, stats: Option<Arc<Stats>>) -> Wire {
        Wire::Plain(Tap::new(tcp, stats))
    }

    fn secure(tap: Tap, s: Session) -> Wire {
        let (tx, rx) = s.split();
        Wire::Secure(Box::new(Secure {
            tap,
            tx: Some(tx),
            rx: Some(rx),
            partial: Vec::new(),
            plain: Vec::new(),
            pos: 0,
            out: Vec::new(),
        }))
    }

    pub fn is_secure(&self) -> bool {
        matches!(self, Wire::Secure(_))
    }

    fn tcp(&self) -> &TcpStream {
        match self {
            Wire::Plain(t) => &t.tcp,
            Wire::Secure(s) => &s.tap.tcp,
        }
    }

    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        self.tcp().peer_addr()
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.tcp().set_read_timeout(d)
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.tcp().set_write_timeout(d)
    }

    /// Close so that the other end gets what was last said. A close with
    /// bytes still waiting to be read resets the connection, and on Windows a
    /// reset throws away an answer the caller has not read yet (G-523). So:
    /// say we are done, then read what is still coming, for a moment.
    pub fn close_gently(&self) {
        let tcp = self.tcp();
        let _ = tcp.shutdown(Shutdown::Write);
        let until = Instant::now() + LINGER;
        let mut sink = [0u8; 4096];
        let mut room = LINGER_BYTES;
        while room > 0 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || tcp.set_read_timeout(Some(left)).is_err() {
                break;
            }
            match (&mut &*tcp).read(&mut sink) {
                Ok(0) | Err(_) => break,
                Ok(n) => room = room.saturating_sub(n),
            }
        }
        let _ = tcp.shutdown(Shutdown::Both);
    }

    /// A second handle for writing, while this one is kept for reading. On the
    /// secure road the sending half moves to the new handle.
    pub fn take_writer(&mut self) -> io::Result<Wire> {
        match self {
            Wire::Plain(t) => Ok(Wire::Plain(t.clone_tap()?)),
            Wire::Secure(s) => Ok(Wire::Secure(Box::new(Secure {
                tap: s.tap.clone_tap()?,
                tx: s.tx.take(),
                rx: None,
                partial: Vec::new(),
                plain: Vec::new(),
                pos: 0,
                out: Vec::new(),
            }))),
        }
    }
}

impl Secure {
    fn send_held(&mut self) -> io::Result<()> {
        let Some(tx) = self.tx.as_mut() else {
            return Err(bad("this half of the stream cannot write"));
        };
        let held = std::mem::take(&mut self.out);
        for chunk in held.chunks(MAX_PLAIN) {
            let sealed = tx.seal(chunk).map_err(|_| bad("could not seal a frame"))?;
            let mut frame = Vec::with_capacity(2 + sealed.len());
            frame.extend_from_slice(&(sealed.len() as u16).to_be_bytes());
            frame.extend_from_slice(&sealed);
            self.tap.write_all(&frame)?;
        }
        Ok(())
    }

    /// Read until one whole frame is in `partial`, then open it into `plain`.
    /// `Ok(false)` is a clean close between frames.
    fn next_frame(&mut self) -> io::Result<bool> {
        loop {
            let need = if self.partial.len() < 2 {
                2
            } else {
                2 + usize::from(u16::from_be_bytes([self.partial[0], self.partial[1]]))
            };
            if self.partial.len() >= need && need > 2 {
                break;
            }
            let mut buf = [0u8; 4096];
            let want = (need - self.partial.len()).min(buf.len());
            let n = self.tap.read(&mut buf[..want])?;
            if n == 0 {
                return if self.partial.is_empty() {
                    Ok(false)
                } else {
                    Err(io::ErrorKind::UnexpectedEof.into())
                };
            }
            self.partial.extend_from_slice(&buf[..n]);
        }
        let Some(rx) = self.rx.as_mut() else {
            return Err(bad("this half of the stream cannot read"));
        };
        let opened = rx
            .open(&self.partial[2..])
            .map_err(|_| bad("a secure frame did not open"))?;
        self.partial.clear();
        self.plain = opened;
        self.pos = 0;
        Ok(true)
    }
}

impl Read for Wire {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(t) => t.read(b),
            Wire::Secure(s) => {
                while s.pos >= s.plain.len() {
                    if !s.next_frame()? {
                        return Ok(0);
                    }
                }
                let n = b.len().min(s.plain.len() - s.pos);
                b[..n].copy_from_slice(&s.plain[s.pos..s.pos + n]);
                s.pos += n;
                Ok(n)
            }
        }
    }
}

impl Write for Wire {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Wire::Plain(t) => t.write(b),
            Wire::Secure(s) => {
                s.out.extend_from_slice(b);
                if s.out.len() >= WRITE_HOLD {
                    s.send_held()?;
                }
                Ok(b.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Wire::Plain(t) => t.flush(),
            Wire::Secure(s) => {
                if !s.out.is_empty() {
                    s.send_held()?;
                }
                s.tap.flush()
            }
        }
    }
}

/// What a device needs to open the secure road to a hub.
#[derive(Clone)]
pub struct Link {
    /// The device's agreement secret. It never leaves the device.
    pub device_secret: [u8; 32],
    /// The hub's public key, pinned from the link line.
    pub hub_public: [u8; 32],
    /// The newest secret this device holds: the one from the link line, or
    /// one the circle has drawn since (ADR-0043).
    pub psk: [u8; 32],
    /// Earlier secrets, tried in turn if the hub does not answer to `psk`.
    /// Empty once the hub has answered to the newest.
    pub older: Vec<[u8; 32]>,
}

fn read_len_prefixed(r: &mut impl Read, most: usize) -> io::Result<Vec<u8>> {
    let mut l = [0u8; 2];
    r.read_exact(&mut l)?;
    let n = usize::from(u16::from_be_bytes(l));
    if n == 0 || n > most {
        return Err(bad("a handshake message of an odd size"));
    }
    let mut m = vec![0u8; n];
    r.read_exact(&mut m)?;
    Ok(m)
}

/// Open the secure road from the device side: one message out, one back.
pub fn connect(tap: Tap, link: &Link, psk: &[u8; 32]) -> io::Result<Wire> {
    connect_with(tap, link, psk, None)
}

/// [`connect`], with an X-Wing ciphertext in front of the message when `ct` is
/// given. `psk` must then already be made from what it agrees (ADR-0056).
pub(crate) fn connect_with(
    mut tap: Tap,
    link: &Link,
    psk: &[u8; 32],
    ct: Option<&[u8]>,
) -> io::Result<Wire> {
    let (init, first) = channel::Initiator::start(&link.device_secret, &link.hub_public, psk)
        .map_err(|e| bad(&e.to_string()))?;
    let (magic, ct) = match ct {
        Some(ct) => (MAGIC_KEM, ct),
        None => (MAGIC, &[][..]),
    };
    let mut hello = Vec::with_capacity(6 + ct.len() + first.len());
    hello.extend_from_slice(magic);
    hello.extend_from_slice(&((ct.len() + first.len()) as u16).to_be_bytes());
    hello.extend_from_slice(ct);
    hello.extend_from_slice(&first);
    tap.write_all(&hello)?;
    tap.flush()?;
    let reply = read_len_prefixed(&mut tap, MAX_HANDSHAKE)?;
    let session = init.finish(&reply).map_err(|e| bad(&e.to_string()))?;
    Ok(Wire::secure(tap, session))
}

/// Ask the hub for its X-Wing key. The answer is only worth anything if it
/// matches the fingerprint in the line, which the caller checks.
pub(crate) fn ask_key(
    mut tap: Tap,
    link_secret: &[u8; 32],
    nonce: [u8; 16],
) -> io::Result<Vec<u8>> {
    let mut ask = Vec::with_capacity(36);
    ask.extend_from_slice(MAGIC_ASK);
    ask.extend_from_slice(&nonce);
    ask.extend_from_slice(&pq::ask_proof(link_secret, &nonce));
    tap.write_all(&ask)?;
    tap.flush()?;
    read_len_prefixed(&mut tap, pq::PUBLIC_LEN)
}

/// How a caller's channel secret was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mix {
    /// The link secret alone (ADR-0023).
    Link,
    /// The link secret and what an earlier post-quantum channel handed over.
    Resume,
    /// The link secret and a fresh X-Wing agreement.
    Kem,
}

/// What the hub accepts from a caller.
pub(crate) struct Rules<'a> {
    pub hub_secret: &'a [u8; 32],
    /// Every link secret the hub answers to, newest first.
    pub secrets: &'a [[u8; 32]],
    pub kem: Option<&'a HubKem>,
    /// Refuse a channel made from the link secret alone.
    pub require_pq: bool,
}

/// What the hub learns from a first message, before it answers.
pub struct Hello {
    caller: channel::Caller,
    tap: Tap,
    mix: Mix,
    link_secret: [u8; 32],
}

impl Hello {
    /// The caller's agreement public key.
    pub fn device(&self) -> [u8; 32] {
        self.caller.device()
    }

    pub fn mix(&self) -> Mix {
        self.mix
    }

    /// The link secret this caller used.
    pub(crate) fn link_secret(&self) -> [u8; 32] {
        self.link_secret
    }

    /// Answer and start the session.
    pub fn accept(self) -> io::Result<Wire> {
        let mut tap = self.tap;
        let (session, reply) = self.caller.accept().map_err(|e| bad(&e.to_string()))?;
        let mut out = Vec::with_capacity(2 + reply.len());
        out.extend_from_slice(&(reply.len() as u16).to_be_bytes());
        out.extend_from_slice(&reply);
        tap.write_all(&out)?;
        tap.flush()?;
        Ok(Wire::secure(tap, session))
    }
}

/// What a caller turned out to want.
pub(crate) enum Heard {
    Hello(Box<Hello>),
    /// It asked for the X-Wing key and was given it. Nothing more to do.
    Told,
}

/// Read what a caller sends first. Nothing is sent back to a hello until the
/// hub decides to call [`Hello::accept`], and nothing at all to a caller that
/// does not hold a link secret. A hello is tried against each of the hub's
/// secrets, newest first.
pub(crate) fn hear(mut tap: Tap, rules: &Rules) -> io::Result<Heard> {
    let mut magic = [0u8; 4];
    tap.read_exact(&mut magic)?;
    let refused = || bad(&channel::ChannelError::Handshake.to_string());
    // Each way the channel secret may have been made, with the link secret it
    // came from.
    let mut ways: Vec<([u8; 32], [u8; 32], Mix)> = Vec::new();
    let first = if &magic == MAGIC {
        let first = read_len_prefixed(&mut tap, MAX_HANDSHAKE)?;
        for s in rules.secrets {
            if let Some(kem) = rules.kem {
                ways.push((pq::psk_from_resume(s, &kem.resume_for(s)), *s, Mix::Resume));
            }
            if !rules.require_pq {
                ways.push((*s, *s, Mix::Link));
            }
        }
        first
    } else if &magic == MAGIC_KEM {
        let kem = rules.kem.ok_or_else(refused)?;
        let mut all = read_len_prefixed(&mut tap, pq::CIPHERTEXT_LEN + MAX_HANDSHAKE)?;
        if all.len() <= pq::CIPHERTEXT_LEN {
            return Err(refused());
        }
        let first = all.split_off(pq::CIPHERTEXT_LEN);
        let shared = kem.decapsulate(&all).ok_or_else(refused)?;
        for s in rules.secrets {
            ways.push((pq::psk_from_kem(s, &shared, &all), *s, Mix::Kem));
        }
        first
    } else if &magic == MAGIC_ASK {
        let kem = rules.kem.ok_or_else(refused)?;
        let mut ask = [0u8; 32];
        tap.read_exact(&mut ask)?;
        let mut nonce = [0u8; 16];
        nonce.copy_from_slice(&ask[..16]);
        if !pq::ask_is_from_a_holder(rules.secrets, &nonce, &ask[16..]) {
            return Err(refused());
        }
        let public = kem.public();
        let mut out = Vec::with_capacity(2 + public.len());
        out.extend_from_slice(&(public.len() as u16).to_be_bytes());
        out.extend_from_slice(public);
        tap.write_all(&out)?;
        tap.flush()?;
        return Ok(Heard::Told);
    } else {
        return Err(bad("not a secure hello"));
    };
    let (caller, link_secret, mix) = ways
        .into_iter()
        .find_map(|(psk, link_secret, mix)| {
            channel::Responder::new(rules.hub_secret, &psk)
                .and_then(|r| r.read(&first))
                .ok()
                .map(|c| (c, link_secret, mix))
        })
        .ok_or_else(refused)?;
    Ok(Heard::Hello(Box::new(Hello {
        caller,
        tap,
        mix,
        link_secret,
    })))
}

/// Does this socket start a secure hello? Looks at the first bytes without
/// taking them. Waits for up to four, since a slow link may split them, and
/// stops waiting when `give_up` says so.
pub fn peek_is_secure(
    tcp: &TcpStream,
    within: Duration,
    give_up: impl Fn() -> bool,
) -> io::Result<bool> {
    let start = std::time::Instant::now();
    let mut b = [0u8; 4];
    loop {
        // A shut socket with part of the magic unread would be seen for ever.
        if give_up() {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let left = within
            .checked_sub(start.elapsed())
            .ok_or(io::ErrorKind::TimedOut)?;
        tcp.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let n = tcp.peek(&mut b)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        // A plain request starts with a method name, so one byte that is not
        // the first byte of the magic is already an answer.
        if b[..n.min(3)] != MAGIC[..n.min(3)] {
            return Ok(false);
        }
        if n == 4 {
            return Ok(matches!(b[3], b'1' | b'2' | b'K'));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
