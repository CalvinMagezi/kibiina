//! The door of the secure road: the hello, who is let in, and how a caller
//! who is not gets turned away (ADR-0023, ADR-0047, ADR-0056).

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Instant;

use super::{LOG_EVERY, Shared, pool::Place};
use crate::http::{hex, write_message};
use crate::wire::{self, Heard, Mix, Rules, Tap, Wire};

/// A device that is through the hello and on the roster.
#[derive(Debug, Clone, Copy)]
pub(super) struct Secured {
    /// Its channel key.
    pub(super) device: [u8; 32],
    /// How its channel secret was made.
    pub(super) mix: Mix,
    /// The link secret it used.
    pub(super) link_secret: [u8; 32],
}

pub(super) struct Entered {
    pub(super) wire: Wire,
    pub(super) caller: Secured,
}

/// The secure hello. A caller that cannot get through the handshake, or is not
/// on the roster, gets no answer: the hub says nothing a scanner could use.
pub(super) fn meet(sh: &Shared, stream: TcpStream, place: &Place) -> Option<Entered> {
    let sc = sh.cfg.secure.as_ref()?;
    let _ = stream.set_write_timeout(Some(sh.cfg.read_timeout));
    // Kept open while a bad hello waits, so the caller learns nothing sooner.
    let held = stream.try_clone();
    let secrets = sc.secrets.all();
    let rules = Rules {
        hub_secret: &sc.hub_secret,
        secrets: &secrets,
        kem: sh.kem.as_ref(),
        require_pq: sc.require_pq,
    };
    let hello = match wire::hear(Tap::new(stream, None), &rules) {
        Ok(Heard::Hello(h)) => h,
        // It asked for the hub's post-quantum key, and has it.
        Ok(Heard::Told) => return None,
        Err(_) => {
            // A connection the hub shut to make room is nobody's wrong try.
            if !place.is_shut() {
                sh.turn_away(place);
            }
            drop(held);
            return None;
        }
    };
    let caller = Secured {
        device: hello.device(),
        mix: hello.mix(),
        link_secret: hello.link_secret(),
    };
    let device = caller.device;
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
            sh.turn_away_stranger(&device, place);
            return None;
        }
    }
    if !place.greet(device) {
        return None;
    }
    match hello.accept() {
        Ok(wire) => Some(Entered { wire, caller }),
        Err(_) => None,
    }
}

/// The answer to a caller there is no room for.
pub(super) fn busy(w: &mut impl Write) -> io::Result<()> {
    write_message(
        w,
        "HTTP/1.1 503 Service Unavailable",
        &[
            ("retry-after", "5".into()),
            ("content-length", "0".into()),
            ("connection", "close".into()),
        ],
        b"",
    )
}

impl Shared {
    /// How long a caller that is turned away is held. A public hub holds
    /// nobody: the wait was to slow the guessing of a key a person picked, and
    /// a public hub takes none.
    fn hold(&self, place: &Place) {
        if !self.cfg.public {
            place.sleep(self.cfg.fail_delay);
        }
    }

    /// A wrong proof or a hello that failed. The caller is held for
    /// `fail_delay` and then turned away. Nothing is remembered against its
    /// address: many people share one behind a tunnel, a VPN or a phone
    /// company, and one stranger must not close the door on them (G-138,
    /// G-143, ADR-0047). The address is not written down either.
    pub(super) fn turn_away(&self, place: &Place) {
        let said = {
            let mut w = self.wrong.lock().unwrap_or_else(|e| e.into_inner());
            w.0 += 1;
            let now = Instant::now();
            if w.1.is_none_or(|t| now.duration_since(t) >= LOG_EVERY) {
                w.1 = Some(now);
                Some(std::mem::take(&mut w.0))
            } else {
                None
            }
        };
        if let Some(n) = said {
            let how_many = if n == 1 {
                "a try".to_string()
            } else {
                format!("{n} tries")
            };
            self.log(&format!(
                "{how_many} with a wrong key or link secret turned away. Nobody is shut out"
            ));
        }
        self.hold(place);
    }

    /// A caller that passed the handshake but is not on the roster. It holds
    /// the link line's secret, so it is no guesser. It is held like any other
    /// caller turned away, so a removed device in a loop costs the hub little,
    /// and it is logged once a minute for each key.
    pub(super) fn turn_away_stranger(&self, device: &[u8; 32], place: &Place) {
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
                "device {} got no answer: {why}",
                hex(&device[..6])
            ));
        }
        self.hold(place);
    }
}

/// True when `key` has not been logged in the last [`LOG_EVERY`]. The map is
/// bounded: a flood of new keys goes unlogged rather than filling memory.
pub(super) fn once_a_minute<K: std::hash::Hash + Eq>(
    seen: &Mutex<HashMap<K, Instant>>,
    key: K,
) -> bool {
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
