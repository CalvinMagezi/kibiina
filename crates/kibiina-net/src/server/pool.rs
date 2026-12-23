//! Who holds the hub's connections (ADR-0056).
//!
//! There are two rooms. A new connection waits in the first until it has proved
//! itself: a frame that opens under the channel's keys, or a request with a
//! good proof. Then it moves to the second. A stranger can only ever fill the
//! first, and a full first room makes way for the newcomer by shutting the
//! oldest waiter. So a crowd of silent or lying callers cannot keep the
//! circle's own devices out, and neither can one that shares their address
//! behind a phone company.
//!
//! Between the two is a landing for a caller whose hello was good and whose
//! first frame has not arrived. Strangers cannot push it out, so under a flood
//! a real device only has to get its first packet in.
//!
//! A replayed hello gets no further than the landing: whoever recorded it
//! cannot seal the frame that would move it on.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Who a proved connection belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Who {
    /// A device on the secure road.
    Device([u8; 32]),
    /// An address on the plain road, which has one key for everybody.
    Address(IpAddr),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Limits {
    /// The most proved connections, and apart from them the most waiting ones.
    pub connections: usize,
    /// The most waiting connections from one address, and proved ones on the
    /// plain road. 0 is no limit. Not applied on a hub only this machine
    /// reaches.
    pub per_address: usize,
    /// The most proved connections one device holds. 0 is no limit.
    pub per_device: usize,
    /// How long a connection may wait to prove itself before it may be shut to
    /// make room, however much room there is.
    pub patience: Duration,
}

struct Held {
    id: u64,
    from: IpAddr,
    since: Instant,
    sock: TcpStream,
    shut: Arc<AtomicBool>,
}

impl Held {
    fn shut(&self) {
        self.shut.store(true, Ordering::SeqCst);
        let _ = self.sock.shutdown(Shutdown::Both);
    }
}

#[derive(Default)]
struct Rooms {
    waiting: Vec<Held>,
    greeted: Vec<([u8; 32], Held)>,
    proved: Vec<(Who, Held)>,
    /// Threads still running, shut connections included.
    threads: usize,
    next: u64,
}

pub(super) struct Pool {
    limits: Limits,
    rooms: Mutex<Rooms>,
}

/// One connection's place. It is given back when dropped, even by a panic.
pub(super) struct Place {
    pool: Arc<Pool>,
    id: u64,
    shut: Arc<AtomicBool>,
}

/// Callers behind one home router share an IPv4 address. One machine on IPv6
/// may use any address of its /64, so the whole /64 counts as one.
pub(super) fn group(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V4(v) => IpAddr::V4(v),
        IpAddr::V6(v) => {
            let s = v.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
    }
}

impl Pool {
    pub(super) fn new(limits: Limits) -> Arc<Pool> {
        Arc::new(Pool {
            limits,
            rooms: Mutex::new(Rooms::default()),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Rooms> {
        self.rooms.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The most threads at once. Shut connections take a moment to end, so
    /// there is slack above the two rooms.
    fn most_threads(&self) -> usize {
        self.limits.connections.saturating_mul(3)
    }

    /// Let a new connection wait. `None` when the hub cannot take even that.
    pub(super) fn admit(self: &Arc<Self>, stream: &TcpStream, limited: bool) -> Option<Place> {
        let from = group(
            stream
                .peer_addr()
                .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |a| a.ip()),
        );
        let sock = stream.try_clone().ok()?;
        let mut r = self.lock();
        if r.threads >= self.most_threads() {
            return None;
        }
        // Waiters that have had their time.
        let now = Instant::now();
        r.waiting.retain(|h| {
            let late = now.duration_since(h.since) > self.limits.patience;
            if late {
                h.shut();
            }
            !late
        });
        r.greeted.retain(|(_, h)| {
            let late = now.duration_since(h.since) > self.limits.patience;
            if late {
                h.shut();
            }
            !late
        });
        let cap = self.limits.per_address;
        if limited && cap > 0 && r.waiting.iter().filter(|h| h.from == from).count() >= cap {
            // The newcomer takes the place of this address's oldest waiter.
            if let Some(i) = r.waiting.iter().position(|h| h.from == from) {
                r.waiting.remove(i).shut();
            }
        }
        if r.waiting.len() >= self.limits.connections {
            // The oldest waiter of whoever holds the most places makes way.
            let crowd = r
                .waiting
                .iter()
                .map(|h| {
                    let held = r.waiting.iter().filter(|o| o.from == h.from).count();
                    (held, h.from)
                })
                .max_by_key(|(held, _)| *held)
                .map(|(_, from)| from);
            if let Some(i) = crowd.and_then(|c| r.waiting.iter().position(|h| h.from == c)) {
                r.waiting.remove(i).shut();
            }
        }
        r.next += 1;
        r.threads += 1;
        let id = r.next;
        let shut = Arc::new(AtomicBool::new(false));
        r.waiting.push(Held {
            id,
            from,
            since: now,
            sock,
            shut: shut.clone(),
        });
        Some(Place {
            pool: self.clone(),
            id,
            shut,
        })
    }
}

impl Place {
    /// Shut to make room for another.
    pub(super) fn is_shut(&self) -> bool {
        self.shut.load(Ordering::SeqCst)
    }

    /// Wait, but no longer than it takes to be shut.
    pub(super) fn sleep(&self, how_long: Duration) {
        let until = Instant::now() + how_long;
        while !self.is_shut() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(20)));
        }
    }

    /// This caller's hello was good and it is on the list. It waits for its
    /// first frame where strangers cannot push it out. False when it was
    /// already shut to make room.
    pub(super) fn greet(&self, device: [u8; 32]) -> bool {
        let mut r = self.pool.lock();
        let Some(i) = r.waiting.iter().position(|h| h.id == self.id) else {
            return false;
        };
        let held = r.waiting.remove(i);
        let cap = self.pool.limits.per_device;
        if cap > 0 && r.greeted.iter().filter(|(d, _)| *d == device).count() >= cap {
            if let Some(i) = r.greeted.iter().position(|(d, _)| *d == device) {
                r.greeted.remove(i).1.shut();
            }
        }
        if r.greeted.len() >= self.pool.limits.connections {
            r.greeted.remove(0).1.shut();
        }
        r.greeted.push((device, held));
        true
    }

    /// This connection has proved who it is. `Ok` when it has a place among the
    /// proved, or already had one. The newest connection of a device wins: an
    /// old one left by a dropped link is shut.
    pub(super) fn prove(&self, who: Who, limited: bool) -> io::Result<()> {
        let mut r = self.pool.lock();
        if r.proved.iter().any(|(_, h)| h.id == self.id) {
            return Ok(());
        }
        let cap = match who {
            Who::Device(_) => self.pool.limits.per_device,
            Who::Address(_) if limited => self.pool.limits.per_address,
            Who::Address(_) => 0,
        };
        if cap > 0 && r.proved.iter().filter(|(w, _)| *w == who).count() >= cap {
            if let Some(i) = r.proved.iter().position(|(w, _)| *w == who) {
                r.proved.remove(i).1.shut();
            }
        }
        if r.proved.len() >= self.pool.limits.connections {
            return Err(io::Error::other("the hub is full"));
        }
        let held = if let Some(i) = r.greeted.iter().position(|(_, h)| h.id == self.id) {
            r.greeted.remove(i).1
        } else if let Some(i) = r.waiting.iter().position(|h| h.id == self.id) {
            r.waiting.remove(i)
        } else {
            return Err(io::Error::other("shut to make room"));
        };
        r.proved.push((who, held));
        Ok(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut r = self.pool.lock();
        r.threads = r.threads.saturating_sub(1);
        r.waiting.retain(|h| h.id != self.id);
        r.greeted.retain(|(_, h)| h.id != self.id);
        r.proved.retain(|(_, h)| h.id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn one_ipv6_machine_counts_once() {
        let g = |s: &str| group(s.parse().unwrap());
        assert_eq!(g("2001:db8:1:2::1"), g("2001:db8:1:2:ffff::9"));
        assert_ne!(g("2001:db8:1:2::1"), g("2001:db8:1:3::1"));
        assert_eq!(g("::ffff:192.0.2.7"), g("192.0.2.7"));
    }

    fn pair(l: &TcpListener) -> (TcpStream, TcpStream) {
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (c, l.accept().unwrap().0)
    }

    fn pool(connections: usize, per_address: usize, per_device: usize) -> Arc<Pool> {
        Pool::new(Limits {
            connections,
            per_address,
            per_device,
            patience: Duration::from_secs(60),
        })
    }

    #[test]
    fn a_full_waiting_room_makes_way_and_the_proved_are_left_alone() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = pool(2, 0, 0);
        let conns: Vec<_> = (0..5).map(|_| pair(&l)).collect();
        let first = p.admit(&conns[0].1, true).unwrap();
        first.prove(Who::Device([1; 32]), true).unwrap();
        let second = p.admit(&conns[1].1, true).unwrap();
        let third = p.admit(&conns[2].1, true).unwrap();
        assert!(!second.is_shut() && !third.is_shut());
        let fourth = p.admit(&conns[3].1, true).unwrap();
        assert!(second.is_shut(), "the oldest waiter goes");
        assert!(!first.is_shut() && !third.is_shut() && !fourth.is_shut());
        // A shut connection cannot move on.
        assert!(second.prove(Who::Device([2; 32]), true).is_err());
        // Full of proved ones: the next to prove is told so.
        third.prove(Who::Device([3; 32]), true).unwrap();
        assert!(fourth.prove(Who::Device([4; 32]), true).is_err());
    }

    #[test]
    fn strangers_cannot_push_out_a_caller_whose_hello_was_good() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = pool(2, 0, 0);
        let conns: Vec<_> = (0..6).map(|_| pair(&l)).collect();
        let real = p.admit(&conns[0].1, true).unwrap();
        assert!(real.greet([1; 32]));
        let crowd: Vec<_> = conns[1..5]
            .iter()
            .map(|c| p.admit(&c.1, true).unwrap())
            .collect();
        assert!(!real.is_shut());
        assert!(crowd[0].is_shut() && crowd[1].is_shut());
        assert!(!crowd[0].greet([2; 32]), "a shut caller goes no further");
        real.prove(Who::Device([1; 32]), true).unwrap();
    }

    #[test]
    fn a_device_keeps_only_its_newest_connections() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = pool(8, 1, 2);
        let conns: Vec<_> = (0..4).map(|_| pair(&l)).collect();
        let places: Vec<_> = conns[..3]
            .iter()
            .map(|c| {
                let place = p.admit(&c.1, true).unwrap();
                place.prove(Who::Device([1; 32]), true).unwrap();
                place
            })
            .collect();
        assert!(places[0].is_shut());
        assert!(!places[1].is_shut() && !places[2].is_shut());
        // Proving twice changes nothing.
        places[2].prove(Who::Device([1; 32]), true).unwrap();
        assert!(!places[1].is_shut());
    }

    #[test]
    fn places_come_back_and_threads_are_counted() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let p = pool(1, 0, 0);
        let conns: Vec<_> = (0..4).map(|_| pair(&l)).collect();
        // Shut connections still have a thread until they are dropped.
        let a = p.admit(&conns[0].1, true).unwrap();
        let b = p.admit(&conns[1].1, true).unwrap();
        let c = p.admit(&conns[2].1, true).unwrap();
        assert!(p.admit(&conns[3].1, true).is_none());
        drop(a);
        drop(b);
        drop(c);
        assert!(p.admit(&conns[3].1, true).is_some());
    }
}
