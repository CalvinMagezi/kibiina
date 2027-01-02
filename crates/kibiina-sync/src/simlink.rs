//! A pretend slow link around any blind store, on a virtual clock.
//!
//! Tests and the link-budget measurements need to know what a sync costs on the
//! links our people really have: slow, lossy, cut off in the middle of a
//! transfer, up for twenty seconds and gone for a minute. A real network
//! shaper (Linux `tc netem`) needs root and does not run on a laptop or in every
//! CI. This runs anywhere, takes no wall time and gives the same numbers every
//! time for the same seed.
//!
//! What it models, per request: a connection set-up when none is open (round
//! trips and certificate bytes), the request's headers and body going up at the
//! upload rate, the reply coming down at the download rate, one round trip of
//! delay, random packet loss (each lost packet is sent again and stalls the
//! transfer), a cut that drops the connection part way through, and a link that
//! flaps between up and down.
//!
//! What it does not model: TCP slow start and congestion windows (so large
//! transfers come out a little faster than real), a queue shared with other
//! apps, radio sleep, or a phone changing towers. Treat the figures as a floor
//! for time and a close guide for bytes.
//!
//! A cut that lands while the request is still going up leaves the store
//! untouched. One that lands while the reply is coming down leaves the write
//! done and the caller unsure, which is the case put-if-absent must survive.

use std::sync::Mutex;

use crate::blind::{BlindStore, StoreError};

/// How a link behaves. Rates are in bits per second, times in milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkProfile {
    pub name: &'static str,
    pub down_bps: u64,
    pub up_bps: u64,
    /// Round trip time with an idle link.
    pub rtt_ms: u64,
    /// Chance that one packet is lost, in parts per thousand.
    pub loss_permille: u32,
    /// Stall for each lost packet before it is sent again.
    pub loss_stall_ms: u64,
    /// Payload bytes in one packet.
    pub packet_bytes: u64,
    /// Headers the road adds to every request (up) and reply (down).
    pub request_overhead: u64,
    pub reply_overhead: u64,
    /// A new connection: bytes each way and round trips it takes.
    pub connect_up: u64,
    pub connect_down: u64,
    pub connect_rtts: u64,
    /// Mean bytes carried before the connection is cut. `None`: never.
    pub cut_every_bytes: Option<u64>,
    /// Link up for this long, then down for this long, over and over.
    pub flap: Option<(u64, u64)>,
    /// How long a caller waits on a dead link before giving up.
    pub timeout_ms: u64,
}

/// Headers and handshake that a plain HTTPS road adds. Estimates, not
/// measurements: see `docs/LINK-BUDGET.md` for how they were chosen.
const HTTP_REQUEST: u64 = 300;
const HTTP_REPLY: u64 = 200;
const TLS_UP: u64 = 700;
const TLS_DOWN: u64 = 3_000;

impl LinkProfile {
    fn base(name: &'static str, down_bps: u64, up_bps: u64, rtt_ms: u64, loss: u32) -> Self {
        Self {
            name,
            down_bps,
            up_bps,
            rtt_ms,
            loss_permille: loss,
            loss_stall_ms: rtt_ms * 2,
            packet_bytes: 1_400,
            request_overhead: HTTP_REQUEST,
            reply_overhead: HTTP_REPLY,
            connect_up: TLS_UP,
            connect_down: TLS_DOWN,
            connect_rtts: 3,
            cut_every_bytes: None,
            flap: None,
            timeout_ms: 15_000,
        }
    }

    /// Home fibre or office wifi. The baseline.
    pub fn fast() -> Self {
        Self::base("fast", 50_000_000, 20_000_000, 20, 0)
    }

    /// A decent 3G or weak 4G signal in a town.
    pub fn three_g() -> Self {
        Self::base("3G", 1_500_000, 500_000, 120, 10)
    }

    /// EDGE: about 50 kbit/s, 300 ms round trip, 5 in 100 packets lost.
    pub fn edge_2g() -> Self {
        Self::base("2G (EDGE)", 50_000, 50_000, 300, 50)
    }

    /// EDGE that also drops the connection about every 30 KB.
    pub fn edge_2g_cutting() -> Self {
        Self {
            name: "2G, cut about every 30 KB",
            cut_every_bytes: Some(30_000),
            ..Self::edge_2g()
        }
    }

    /// EDGE that drops the connection about every 100 KB: a bad day, not the worst.
    pub fn edge_2g_flaky() -> Self {
        Self {
            name: "2G, cut about every 100 KB",
            cut_every_bytes: Some(100_000),
            ..Self::edge_2g()
        }
    }

    /// A 3G link that is up 20 seconds and down 40, over and over.
    pub fn flapping_3g() -> Self {
        Self {
            name: "3G, up 20 s then down 40 s",
            flap: Some((20_000, 40_000)),
            ..Self::three_g()
        }
    }

    /// No headers and no handshake: the bytes a store call carries and nothing more.
    pub fn bare(self) -> Self {
        Self {
            request_overhead: 0,
            reply_overhead: 0,
            connect_up: 0,
            connect_down: 0,
            connect_rtts: 0,
            ..self
        }
    }
}

/// What the link has carried and how long it took, in virtual time.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct LinkStats {
    /// Virtual milliseconds since the link was made.
    pub elapsed_ms: f64,
    /// Bytes on the wire, headers, handshakes and resent packets included.
    pub wire_up: u64,
    pub wire_down: u64,
    /// Requests tried, and how many failed.
    pub requests: u64,
    pub failures: u64,
    pub cuts: u64,
    pub connects: u64,
    /// Bytes put on the wire by requests that then failed.
    pub wasted: u64,
    /// Packets sent again.
    pub resent: u64,
}

impl LinkStats {
    pub fn wire_total(&self) -> u64 {
        self.wire_up + self.wire_down
    }

    pub fn secs(&self) -> f64 {
        self.elapsed_ms / 1000.0
    }

    /// What happened since `earlier`.
    pub fn since(&self, e: &LinkStats) -> LinkStats {
        LinkStats {
            elapsed_ms: self.elapsed_ms - e.elapsed_ms,
            wire_up: self.wire_up - e.wire_up,
            wire_down: self.wire_down - e.wire_down,
            requests: self.requests - e.requests,
            failures: self.failures - e.failures,
            cuts: self.cuts - e.cuts,
            connects: self.connects - e.connects,
            wasted: self.wasted - e.wasted,
            resent: self.resent - e.resent,
        }
    }
}

struct State {
    now_ms: f64,
    connected: bool,
    rng: u64,
    until_cut: u64,
    stats: LinkStats,
    /// Wire bytes of the request in flight, to count as wasted if it fails.
    in_flight: u64,
}

impl State {
    fn rand(&mut self) -> u64 {
        // xorshift64*: small, fixed and the same on every machine.
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_cut(&mut self, p: &LinkProfile) {
        self.until_cut = match p.cut_every_bytes {
            // Between half and one and a half times the mean.
            Some(mean) => mean / 2 + self.rand() % mean.max(1),
            None => u64::MAX,
        };
    }

    fn is_down(&self, p: &LinkProfile) -> bool {
        match p.flap {
            Some((up, down)) => (self.now_ms as u64) % (up + down) >= up,
            None => false,
        }
    }
}

/// Why a transfer stopped.
struct Stopped;

/// A slow, unreliable link in front of `S`. See the module notes.
pub struct SimLink<S> {
    inner: S,
    profile: LinkProfile,
    st: Mutex<State>,
}

impl<S: BlindStore> SimLink<S> {
    pub fn new(inner: S, profile: LinkProfile, seed: u64) -> Self {
        let mut st = State {
            now_ms: 0.0,
            connected: false,
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            until_cut: u64::MAX,
            stats: LinkStats::default(),
            in_flight: 0,
        };
        st.next_cut(&profile);
        Self {
            inner,
            profile,
            st: Mutex::new(st),
        }
    }

    pub fn inner(&self) -> &S {
        &self.inner
    }

    pub fn profile(&self) -> &LinkProfile {
        &self.profile
    }

    pub fn stats(&self) -> LinkStats {
        self.st.lock().expect("link lock").stats
    }

    /// Let time pass with nothing sent, as a caller does between tries.
    pub fn sleep(&self, ms: u64) {
        let mut st = self.st.lock().expect("link lock");
        st.now_ms += ms as f64;
        st.stats.elapsed_ms = st.now_ms;
    }

    /// Call `f` until it succeeds, waiting 1 s, 2 s, 4 s, up to a minute,
    /// between tries. Returns the result of the last try and the tries made.
    pub fn retry<T, E>(
        &self,
        max_tries: u32,
        mut f: impl FnMut() -> Result<T, E>,
    ) -> (Result<T, E>, u32) {
        let mut wait = 1_000;
        let mut tries = 0;
        loop {
            tries += 1;
            match f() {
                Ok(v) => return (Ok(v), tries),
                Err(e) if tries >= max_tries => return (Err(e), tries),
                Err(_) => {
                    self.sleep(wait);
                    wait = (wait * 2).min(60_000);
                }
            }
        }
    }

    /// Move `bytes` over the wire at `bps`, with loss, cuts and flaps.
    fn transfer(&self, st: &mut State, bytes: u64, bps: u64, up: bool) -> Result<(), Stopped> {
        let p = &self.profile;
        let mut left = bytes;
        while left > 0 {
            if st.is_down(p) {
                return Err(self.cut(st));
            }
            let chunk = left.min(p.packet_bytes);
            // A lost packet is sent again and stalls the transfer.
            let mut sent = chunk;
            while st.rand() % 1000 < u64::from(p.loss_permille) {
                sent += chunk;
                st.stats.resent += 1;
                st.now_ms += p.loss_stall_ms as f64;
            }
            let cut_here = st.until_cut < sent;
            let on_wire = if cut_here { st.until_cut } else { sent };
            st.now_ms += on_wire as f64 * 8000.0 / bps as f64;
            if up {
                st.stats.wire_up += on_wire;
            } else {
                st.stats.wire_down += on_wire;
            }
            st.in_flight += on_wire;
            if cut_here {
                return Err(self.cut(st));
            }
            st.until_cut -= sent;
            left -= chunk;
        }
        Ok(())
    }

    fn cut(&self, st: &mut State) -> Stopped {
        st.stats.cuts += 1;
        st.connected = false;
        st.next_cut(&self.profile);
        Stopped
    }

    /// One request: set up a connection if needed, send `up` bytes, let the
    /// store act, receive what it answers. A cut before the store acts leaves it
    /// untouched. A cut after leaves the action done.
    fn exchange<T>(
        &self,
        up: u64,
        act: impl FnOnce() -> Result<(T, u64), StoreError>,
    ) -> Result<T, StoreError> {
        let p = &self.profile;
        let mut st = self.st.lock().expect("link lock");
        st.stats.requests += 1;
        st.in_flight = 0;
        let fail = |st: &mut State, why: &str| {
            st.stats.failures += 1;
            st.stats.wasted += st.in_flight;
            st.stats.elapsed_ms = st.now_ms;
            Err(StoreError::Io(why.to_string()))
        };
        if st.is_down(p) {
            st.now_ms += p.timeout_ms as f64;
            st.connected = false;
            return fail(&mut st, "link down");
        }
        if !st.connected {
            st.stats.connects += 1;
            st.now_ms += (p.connect_rtts * p.rtt_ms) as f64;
            let ok = self
                .transfer(&mut st, p.connect_up, p.up_bps, true)
                .and_then(|()| self.transfer(&mut st, p.connect_down, p.down_bps, false));
            if ok.is_err() {
                return fail(&mut st, "link cut while connecting");
            }
            st.connected = true;
        }
        st.now_ms += p.rtt_ms as f64;
        if self
            .transfer(&mut st, up + p.request_overhead, p.up_bps, true)
            .is_err()
        {
            return fail(&mut st, "link cut while sending");
        }
        let (value, down) = match act() {
            Ok(v) => v,
            Err(e) => {
                st.stats.elapsed_ms = st.now_ms;
                return Err(e);
            }
        };
        if self
            .transfer(&mut st, down + p.reply_overhead, p.down_bps, false)
            .is_err()
        {
            return fail(&mut st, "link cut while receiving");
        }
        st.stats.elapsed_ms = st.now_ms;
        Ok(value)
    }
}

impl<S: BlindStore> SimLink<S> {
    fn listing(
        &self,
        up: usize,
        ask: impl FnOnce() -> Result<Vec<String>, StoreError>,
    ) -> Result<Vec<String>, StoreError> {
        self.exchange(up as u64, || {
            let names = ask()?;
            // A JSON array: each name in quotes with a comma.
            let n = names.iter().map(|n| n.len() as u64 + 3).sum::<u64>() + 2;
            Ok((names, n))
        })
    }
}

impl<S: BlindStore> BlindStore for SimLink<S> {
    fn there(&self) -> Result<bool, StoreError> {
        self.inner.there()
    }

    fn put_if_absent(&self, name: &str, bytes: &[u8]) -> Result<bool, StoreError> {
        self.exchange((name.len() + bytes.len()) as u64, || {
            Ok((self.inner.put_if_absent(name, bytes)?, 0))
        })
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.exchange(name.len() as u64, || {
            let got = self.inner.get(name)?;
            let n = got.as_ref().map_or(0, |b| b.len() as u64);
            Ok((got, n))
        })
    }

    fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.listing(prefix.len(), || self.inner.list(prefix))
    }

    fn list_after(&self, prefix: &str, after: &str) -> Result<Vec<String>, StoreError> {
        self.listing(prefix.len() + after.len(), || {
            self.inner.list_after(prefix, after)
        })
    }

    fn answers_heads(&self) -> bool {
        self.inner.answers_heads()
    }

    fn heads(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.listing(prefix.len(), || self.inner.heads(prefix))
    }

    fn place(&self) -> String {
        self.inner.place()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blind::MemBlindStore;

    fn link(p: LinkProfile) -> SimLink<MemBlindStore> {
        SimLink::new(MemBlindStore::new(), p, 7)
    }

    #[test]
    fn a_fast_link_is_fast_and_a_slow_one_is_slow() {
        let big = vec![9u8; 100_000];
        let f = link(LinkProfile::fast());
        f.put_if_absent("a/b", &big).unwrap();
        let s = link(LinkProfile::edge_2g());
        s.put_if_absent("a/b", &big).unwrap();
        // 100 KB at 50 kbit/s is 16 s before loss and headers.
        assert!(s.stats().secs() > 16.0, "{}", s.stats().secs());
        assert!(f.stats().secs() < 2.0, "{}", f.stats().secs());
        assert!(s.stats().wire_up > 100_000);
    }

    #[test]
    fn the_same_seed_gives_the_same_numbers() {
        let run = || {
            let l = link(LinkProfile::edge_2g_cutting());
            for i in 0..40 {
                let _ = l.put_if_absent(&format!("a/{i}"), &[1u8; 5_000]);
            }
            l.stats()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn bare_costs_exactly_the_payload_when_nothing_goes_wrong() {
        let l = link(LinkProfile::fast().bare());
        l.put_if_absent("a/b", &[0; 1000]).unwrap();
        assert_eq!(l.stats().wire_up, 3 + 1000);
        assert_eq!(l.stats().wire_down, 0);
    }

    #[test]
    fn loss_makes_a_transfer_longer_and_heavier() {
        let clean = link(LinkProfile {
            loss_permille: 0,
            ..LinkProfile::edge_2g()
        });
        let lossy = link(LinkProfile::edge_2g());
        for l in [&clean, &lossy] {
            l.put_if_absent("a/b", &[3u8; 60_000]).unwrap();
        }
        assert!(lossy.stats().resent > 0);
        assert!(lossy.stats().wire_up > clean.stats().wire_up);
        assert!(lossy.stats().secs() > clean.stats().secs());
    }

    #[test]
    fn a_cut_while_sending_writes_nothing_and_a_retry_finishes() {
        let l = link(LinkProfile {
            cut_every_bytes: Some(5_000),
            ..LinkProfile::fast()
        });
        let body = vec![5u8; 20_000];
        let (r, tries) = l.retry(50, || l.put_if_absent("a/b", &body));
        // Cuts keep landing in the middle of a 20 KB body, so this may need
        // many tries or give up. Whatever happened, no half file exists.
        match r {
            Ok(true) => assert_eq!(l.inner().get("a/b").unwrap().unwrap(), body),
            Ok(false) => unreachable!("nothing else wrote it"),
            Err(_) => assert_eq!(l.inner().get("a/b").unwrap(), None),
        }
        assert!(tries >= 2);
        assert!(l.stats().cuts >= 1);
        assert!(l.stats().wasted > 0);
    }

    #[test]
    fn a_flapping_link_fails_while_down_and_works_when_up() {
        let l = link(LinkProfile::flapping_3g());
        assert!(l.put_if_absent("a/b", b"x").unwrap()); // up at time zero
        l.sleep(25_000); // now inside the down window
        assert!(l.get("a/b").is_err());
        assert!(l.stats().failures >= 1);
        l.sleep(60_000);
        let (r, _) = l.retry(10, || l.get("a/b"));
        assert_eq!(r.unwrap().unwrap(), b"x");
    }

    #[test]
    fn a_failed_store_call_is_not_a_link_failure() {
        let l = link(LinkProfile::fast());
        assert!(matches!(
            l.put_if_absent("../bad", b"x"),
            Err(StoreError::BadName(_))
        ));
        assert_eq!(l.stats().failures, 0);
    }
}
