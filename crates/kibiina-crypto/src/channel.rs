//! The secure channel of the hub road (ADR-0023).
//!
//! One standard construction, from one audited crate: the Noise Protocol
//! Framework pattern `Noise_IKpsk0_25519_ChaChaPoly_SHA256`, run by `snow`
//! (which had a Trail of Bits review in 2024). Nothing here is a cipher, a hash
//! or a key exchange of ours. This file only fixes the choices and gives the
//! hub and its client a small surface to call.
//!
//! What each part is for:
//!
//! * `IK`: the device knows the hub's public key (it is in the link line) and
//!   sends its own, hidden, in the first message. One round trip, no more. The
//!   hub learns which device is calling before it answers, so it can say
//!   nothing at all to a device that is not on its roster.
//! * `psk0`: a 32-byte secret, also in the link line, is mixed in before
//!   anything else. Every key after that depends on it as well as on the
//!   Diffie-Hellman results. A recorder who later owns a quantum computer
//!   still cannot read the road without the secret, and cannot pose as the hub.
//!   This is the cheap half of a post-quantum hybrid. The other half (a
//!   lattice KEM that stays safe if the secret leaks) is phase 2 in ADR-0023.
//! * `25519`, `ChaChaPoly`, `SHA256`: the same primitives the rest of the
//!   command already carries. No AES, so no hardware dependence on cheap phones.
//!
//! The Diffie-Hellman key of a device is the X25519 key inside its agreement
//! key, the one the circle log already records for it (`crate::hubkey`). That
//! ties the road to circle membership (ADR-0023 point 3).

use std::fmt;
use std::sync::Arc;

use snow::{Builder, HandshakeState, StatelessTransportState};

pub const PATTERN: &str = "Noise_IKpsk0_25519_ChaChaPoly_SHA256";
const PROLOGUE: &[u8] = b"kibiina-hub-channel/1";
/// The pairing road (ADR-0053). Another prologue, so a handshake made for one
/// road never completes on the other.
pub const PAIR_PROLOGUE: &[u8] = b"kibiina-pair/1";
/// One sealed frame holds at most this many plaintext bytes (Noise allows
/// 65,535 bytes a message, and 16 of them are the tag).
pub const MAX_PLAIN: usize = 65_535 - 16;

#[derive(Debug, PartialEq, Eq)]
pub enum ChannelError {
    /// The first message did not decrypt: wrong hub, wrong secret, or noise.
    Handshake,
    /// A frame did not decrypt or came out of order.
    Frame,
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChannelError::Handshake => f.write_str("the secure handshake failed"),
            ChannelError::Frame => f.write_str("a secure frame was damaged or out of order"),
        }
    }
}

impl std::error::Error for ChannelError {}

pub use crate::hubkey::public_of;

fn builder<'a>(prologue: &'a [u8], secret: &'a [u8; 32], psk: &'a [u8; 32]) -> Builder<'a> {
    Builder::new(PATTERN.parse().expect("the pattern name is valid"))
        .prologue(prologue)
        .expect("a prologue can be set")
        .psk(0, psk)
        .expect("psk slot 0 exists in IKpsk0")
        .local_private_key(secret)
        .expect("a 32 byte key fits")
}

/// The device side of the handshake.
pub struct Initiator(HandshakeState);

impl Initiator {
    /// Make the first message. `hub_public` is the key from the link line.
    pub fn start(
        local_secret: &[u8; 32],
        hub_public: &[u8; 32],
        psk: &[u8; 32],
    ) -> Result<(Self, Vec<u8>), ChannelError> {
        Self::start_for(PROLOGUE, local_secret, hub_public, psk)
    }

    /// The same, for another road (see [`PAIR_PROLOGUE`]).
    pub fn start_for(
        prologue: &[u8],
        local_secret: &[u8; 32],
        hub_public: &[u8; 32],
        psk: &[u8; 32],
    ) -> Result<(Self, Vec<u8>), ChannelError> {
        let mut hs = builder(prologue, local_secret, psk)
            .remote_public_key(hub_public)
            .map_err(|_| ChannelError::Handshake)?
            .build_initiator()
            .map_err(|_| ChannelError::Handshake)?;
        let mut out = vec![0u8; 256];
        let n = hs
            .write_message(&[], &mut out)
            .map_err(|_| ChannelError::Handshake)?;
        out.truncate(n);
        Ok((Self(hs), out))
    }

    /// Read the hub's answer. An error means the hub is not the one we pinned
    /// or does not hold the secret.
    pub fn finish(mut self, reply: &[u8]) -> Result<Session, ChannelError> {
        let mut scratch = [0u8; 64];
        self.0
            .read_message(reply, &mut scratch)
            .map_err(|_| ChannelError::Handshake)?;
        Session::from(self.0)
    }
}

/// The hub side of the handshake.
pub struct Responder(HandshakeState);

impl Responder {
    pub fn new(hub_secret: &[u8; 32], psk: &[u8; 32]) -> Result<Self, ChannelError> {
        Self::new_for(PROLOGUE, hub_secret, psk)
    }

    /// The same, for another road (see [`PAIR_PROLOGUE`]).
    pub fn new_for(
        prologue: &[u8],
        secret: &[u8; 32],
        psk: &[u8; 32],
    ) -> Result<Self, ChannelError> {
        builder(prologue, secret, psk)
            .build_responder()
            .map(Self)
            .map_err(|_| ChannelError::Handshake)
    }

    /// Read a device's first message. Nothing has been sent back yet: the hub
    /// looks at [`Caller::device`] and decides whether to answer.
    pub fn read(mut self, first: &[u8]) -> Result<Caller, ChannelError> {
        let mut scratch = [0u8; 64];
        self.0
            .read_message(first, &mut scratch)
            .map_err(|_| ChannelError::Handshake)?;
        let device: [u8; 32] = self
            .0
            .get_remote_static()
            .and_then(|s| s.try_into().ok())
            .ok_or(ChannelError::Handshake)?;
        Ok(Caller { hs: self.0, device })
    }
}

/// A device that has proved it holds the secret and the key it names.
pub struct Caller {
    hs: HandshakeState,
    device: [u8; 32],
}

impl Caller {
    /// The device's agreement public key, to look up on the roster.
    pub fn device(&self) -> [u8; 32] {
        self.device
    }

    /// Answer, and start the session.
    pub fn accept(mut self) -> Result<(Session, Vec<u8>), ChannelError> {
        let mut out = vec![0u8; 128];
        let n = self
            .hs
            .write_message(&[], &mut out)
            .map_err(|_| ChannelError::Handshake)?;
        out.truncate(n);
        Ok((Session::from(self.hs)?, out))
    }
}

/// A finished handshake. Split it into the two directions, so the reading half
/// and the writing half can live in different places.
pub struct Session {
    state: Arc<StatelessTransportState>,
}

impl Session {
    fn from(hs: HandshakeState) -> Result<Self, ChannelError> {
        hs.into_stateless_transport_mode()
            .map(|s| Self { state: Arc::new(s) })
            .map_err(|_| ChannelError::Handshake)
    }

    pub fn split(self) -> (Sender, Receiver) {
        (
            Sender {
                state: self.state.clone(),
                n: 0,
            },
            Receiver {
                state: self.state,
                n: 0,
            },
        )
    }
}

/// Seals frames. Each frame uses the next counter, so a frame cannot be
/// replayed, dropped or reordered without the receiver noticing.
pub struct Sender {
    state: Arc<StatelessTransportState>,
    n: u64,
}

impl Sender {
    pub fn seal(&mut self, plain: &[u8]) -> Result<Vec<u8>, ChannelError> {
        if plain.len() > MAX_PLAIN {
            return Err(ChannelError::Frame);
        }
        let mut out = vec![0u8; plain.len() + 16];
        let n = self
            .state
            .write_message(self.n, plain, &mut out)
            .map_err(|_| ChannelError::Frame)?;
        out.truncate(n);
        self.n += 1;
        Ok(out)
    }
}

pub struct Receiver {
    state: Arc<StatelessTransportState>,
    n: u64,
}

impl Receiver {
    pub fn open(&mut self, frame: &[u8]) -> Result<Vec<u8>, ChannelError> {
        if frame.len() < 16 {
            return Err(ChannelError::Frame);
        }
        let mut out = vec![0u8; frame.len()];
        let n = self
            .state
            .read_message(self.n, frame, &mut out)
            .map_err(|_| ChannelError::Frame)?;
        out.truncate(n);
        self.n += 1;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PSK: [u8; 32] = [7; 32];

    fn pair() -> ([u8; 32], [u8; 32], [u8; 32], [u8; 32]) {
        let hub = [11u8; 32];
        let dev = [22u8; 32];
        (hub, public_of(&hub), dev, public_of(&dev))
    }

    type Halves = (Sender, Receiver);

    fn connect(
        hub: &[u8; 32],
        hub_pub: &[u8; 32],
        dev: &[u8; 32],
        psk_dev: &[u8; 32],
        psk_hub: &[u8; 32],
    ) -> Result<(Halves, Halves, [u8; 32]), ChannelError> {
        let (init, first) = Initiator::start(dev, hub_pub, psk_dev)?;
        let caller = Responder::new(hub, psk_hub)?.read(&first)?;
        let who = caller.device();
        let (hub_side, reply) = caller.accept()?;
        let dev_side = init.finish(&reply)?;
        Ok((dev_side.split(), hub_side.split(), who))
    }

    #[test]
    fn a_device_and_the_hub_talk_and_the_hub_learns_who_called() {
        let (hub, hub_pub, dev, dev_pub) = pair();
        let ((mut ds, mut dr), (mut hs, mut hr), who) =
            connect(&hub, &hub_pub, &dev, &PSK, &PSK).unwrap();
        assert_eq!(who, dev_pub);
        let f = ds.seal(b"GET /?status").unwrap();
        assert_eq!(hr.open(&f).unwrap(), b"GET /?status");
        let g = hs.seal(b"200 ok").unwrap();
        assert_eq!(dr.open(&g).unwrap(), b"200 ok");
        // The first message is 96 bytes and the answer 48: that is the whole
        // cost of the handshake on the wire, in one round trip.
        let (_, first) = Initiator::start(&dev, &hub_pub, &PSK).unwrap();
        assert_eq!(first.len(), 96);
    }

    #[test]
    fn a_wrong_hub_key_is_caught_by_the_device() {
        let (hub, _hub_pub, dev, _) = pair();
        let imposter_pub = public_of(&[99u8; 32]);
        // The device pins one key, the answerer holds another: the answerer
        // cannot even read the first message.
        let r = connect(&hub, &imposter_pub, &dev, &PSK, &PSK);
        assert_eq!(r.err(), Some(ChannelError::Handshake));
    }

    #[test]
    fn the_two_roads_do_not_mix() {
        let (hub, hub_pub, dev, _) = pair();
        let (_, first) = Initiator::start_for(PAIR_PROLOGUE, &dev, &hub_pub, &PSK).unwrap();
        assert!(Responder::new(&hub, &PSK).unwrap().read(&first).is_err());
    }

    #[test]
    fn a_wrong_secret_gets_no_answer() {
        let (hub, hub_pub, dev, _) = pair();
        let r = connect(&hub, &hub_pub, &dev, &[8; 32], &PSK);
        assert_eq!(r.err(), Some(ChannelError::Handshake));
    }

    #[test]
    fn frames_cannot_be_replayed_dropped_reordered_or_changed() {
        let (hub, hub_pub, dev, _) = pair();
        let ((mut ds, _), (_, mut hr), _) = connect(&hub, &hub_pub, &dev, &PSK, &PSK).unwrap();
        let f1 = ds.seal(b"one").unwrap();
        let f2 = ds.seal(b"two").unwrap();
        // Out of order: the counter does not match.
        assert!(hr.open(&f2).is_err());
        assert_eq!(hr.open(&f1).unwrap(), b"one");
        // Replay of a frame already taken.
        assert!(hr.open(&f1).is_err());
        assert_eq!(hr.open(&f2).unwrap(), b"two");
        // One flipped bit.
        let mut f3 = ds.seal(b"three").unwrap();
        f3[3] ^= 1;
        assert!(hr.open(&f3).is_err());
        assert!(hr.open(&[0u8; 5]).is_err());
    }

    #[test]
    fn a_frame_may_be_the_largest_noise_allows() {
        let (hub, hub_pub, dev, _) = pair();
        let ((mut ds, _), (_, mut hr), _) = connect(&hub, &hub_pub, &dev, &PSK, &PSK).unwrap();
        let big = vec![5u8; MAX_PLAIN];
        let f = ds.seal(&big).unwrap();
        assert_eq!(f.len(), 65_535);
        assert_eq!(hr.open(&f).unwrap(), big);
        assert!(ds.seal(&vec![0u8; MAX_PLAIN + 1]).is_err());
    }
}
