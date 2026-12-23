use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kibiina_crypto::channel::public_of;

use super::*;

const SECRET: [u8; 32] = [3; 32];
const PSK: [u8; 32] = [5; 32];
const DEVICE: [u8; 32] = [9; 32];
const LONG: Duration = Duration::from_secs(60);

enum Seen {
    Request(String, String, [u8; 32]),
    Ended(Refusal),
}

struct Recorder(Mutex<Sender<Seen>>);

impl Host for Recorder {
    fn request(&self, id: &str, code: &str, caller: [u8; 32]) -> bool {
        let _ = self
            .0
            .lock()
            .unwrap()
            .send(Seen::Request(id.into(), code.into(), caller));
        !code.starts_with("bad")
    }
    fn ended(&self, why: Refusal) {
        let _ = self.0.lock().unwrap().send(Seen::Ended(why));
    }
}

fn invite(ttl: Duration) -> (Invitation, Receiver<Seen>, SocketAddr) {
    let (tx, rx) = channel();
    let (listeners, port) = listen(Some("127.0.0.1:0".parse().unwrap())).unwrap();
    let keys = Keys {
        secret: SECRET,
        psk: PSK,
    };
    let inv = Invitation::open(listeners, keys, ttl, Arc::new(Recorder(Mutex::new(tx)))).unwrap();
    (inv, rx, SocketAddr::from(([127, 0, 0, 1], port)))
}

#[derive(Default)]
struct Person {
    says: Mutex<Option<bool>>,
    cancel: AtomicBool,
    connected: AtomicUsize,
}

impl Person {
    fn saying(yes: bool) -> Arc<Self> {
        let p = Self::default();
        *p.says.lock().unwrap() = Some(yes);
        Arc::new(p)
    }
}

impl Joiner for Person {
    fn connected(&self) {
        self.connected.fetch_add(1, Ordering::SeqCst);
    }
    fn answer(&self) -> Option<bool> {
        *self.says.lock().unwrap()
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

const QUICK: Patience = Patience {
    first: Duration::from_millis(500),
    again: Duration::from_secs(20),
    all: LONG,
};

type Outcome = std::thread::JoinHandle<Result<Vec<u8>, PairError>>;

fn joiner(
    at: SocketAddr,
    psk: [u8; 32],
    device: [u8; 32],
    code: &str,
    who: Arc<Person>,
) -> Outcome {
    let code = code.to_string();
    std::thread::spawn(move || {
        let addresses = [at];
        let dial = Dial {
            addresses: &addresses,
            inviter: public_of(&SECRET),
            psk,
            secret: device,
            request: &code,
        };
        join(&dial, who.as_ref(), QUICK).map(|(payload, receipt)| {
            receipt.done();
            payload
        })
    })
}

fn asked(rx: &Receiver<Seen>) -> (String, String, [u8; 32]) {
    match rx.recv_timeout(LONG).expect("nothing asked") {
        Seen::Request(id, code, key) => (id, code, key),
        Seen::Ended(why) => panic!("ended: {why:?}"),
    }
}

fn ended(rx: &Receiver<Seen>) -> Refusal {
    loop {
        if let Seen::Ended(why) = rx.recv_timeout(LONG).expect("never ended") {
            return why;
        }
    }
}

fn big() -> Vec<u8> {
    (0..400_000u32).map(|i| (i % 251) as u8).collect()
}

#[test]
fn a_device_with_the_code_gets_the_answer_after_both_say_yes() {
    let (inv, rx, at) = invite(LONG);
    let who = Person::saying(true);
    let new = joiner(at, PSK, DEVICE, "the request", Arc::clone(&who));
    let (id, code, key) = asked(&rx);
    assert_eq!((code.as_str(), key), ("the request", public_of(&DEVICE)));
    assert_eq!(inv.request(&id), Some((code, key)));
    let stop = AtomicBool::new(false);
    inv.wait_confirmed(&id, &stop).unwrap();
    inv.deliver(&id, big(), LONG, &stop).unwrap();
    assert_eq!(new.join().unwrap().unwrap(), big());
    assert_eq!(who.connected.load(Ordering::SeqCst), 1);
    assert_eq!(inv.closed(), None);
}

#[test]
fn nothing_is_sent_before_the_new_device_says_yes() {
    let (inv, rx, at) = invite(LONG);
    let who = Arc::new(Person::default());
    let new = joiner(at, PSK, DEVICE, "r", Arc::clone(&who));
    let (id, ..) = asked(&rx);
    let stop = AtomicBool::new(false);
    assert_eq!(
        inv.deliver(&id, vec![1; 10], LONG, &stop),
        Err(PairError::Lost)
    );
    who.cancel.store(true, Ordering::SeqCst);
    assert_eq!(new.join().unwrap(), Err(PairError::Cancelled));
    // Given up: the code may be used again.
    let again = joiner(at, PSK, [8; 32], "r2", Person::saying(true));
    let (id, ..) = asked(&rx);
    inv.wait_confirmed(&id, &stop).unwrap();
    inv.deliver(&id, vec![2; 10], LONG, &stop).unwrap();
    assert_eq!(again.join().unwrap().unwrap(), vec![2; 10]);
}

#[test]
fn without_the_secret_a_caller_hears_nothing_and_the_code_is_burnt() {
    let (inv, rx, at) = invite(LONG);
    let new = joiner(at, [6; 32], DEVICE, "r", Person::saying(true));
    // The new device cannot tell a wrong code from no inviter at all.
    assert_eq!(new.join().unwrap(), Err(PairError::Unreachable));
    for _ in 0..MAX_BAD_TRIES {
        let mut s = TcpStream::connect(at).unwrap();
        let _ = s.write_all(&[0, 3, 1, 2, 3]);
        let mut back = Vec::new();
        let _ = s.read_to_end(&mut back);
        assert!(back.is_empty());
    }
    assert_eq!(ended(&rx), Refusal::TooMany);
    assert_eq!(inv.closed(), Some(Refusal::TooMany));
    let late = joiner(at, PSK, DEVICE, "r", Person::saying(true));
    assert_eq!(
        late.join().unwrap(),
        Err(PairError::Refused(Refusal::TooMany))
    );
}

#[test]
fn a_second_device_with_the_code_is_told_to_wait_its_turn() {
    let (inv, rx, at) = invite(LONG);
    let first = Arc::new(Person::default());
    let a = joiner(at, PSK, DEVICE, "mine", Arc::clone(&first));
    let (id, ..) = asked(&rx);
    let b = joiner(at, PSK, [8; 32], "theirs", Person::saying(true));
    assert_eq!(b.join().unwrap(), Err(PairError::Refused(Refusal::Busy)));
    assert!(inv.refuse(&id));
    assert_eq!(a.join().unwrap(), Err(PairError::Refused(Refusal::Refused)));
    assert_eq!(ended(&rx), Refusal::Refused);
    assert!(!inv.refuse("req9"));
}

#[test]
fn numbers_that_differ_end_the_code_for_everyone() {
    let (inv, rx, at) = invite(LONG);
    let a = joiner(at, PSK, DEVICE, "r", Person::saying(false));
    let (id, ..) = asked(&rx);
    assert_eq!(
        a.join().unwrap(),
        Err(PairError::Refused(Refusal::WrongNumber))
    );
    assert_eq!(ended(&rx), Refusal::WrongNumber);
    let stop = AtomicBool::new(false);
    assert_eq!(
        inv.wait_confirmed(&id, &stop),
        Err(PairError::Refused(Refusal::WrongNumber))
    );
}

#[test]
fn a_request_the_owner_will_not_take_is_turned_away() {
    let (inv, rx, at) = invite(LONG);
    let a = joiner(at, PSK, DEVICE, "bad one", Person::saying(true));
    assert_eq!(
        a.join().unwrap(),
        Err(PairError::Refused(Refusal::NotAccepted))
    );
    let _ = asked(&rx);
    assert_eq!(inv.closed(), None);
}

#[test]
fn an_old_code_says_it_is_old_and_a_code_put_away_says_so() {
    let (_inv, rx, at) = invite(Duration::from_millis(200));
    assert_eq!(ended(&rx), Refusal::Expired);
    let late = joiner(at, PSK, DEVICE, "r", Person::saying(true));
    assert_eq!(
        late.join().unwrap(),
        Err(PairError::Refused(Refusal::Expired))
    );

    let (inv, rx, at) = invite(LONG);
    let waiting = joiner(at, PSK, DEVICE, "r", Arc::new(Person::default()));
    let _ = asked(&rx);
    drop(inv);
    assert_eq!(
        waiting.join().unwrap(),
        Err(PairError::Refused(Refusal::Cancelled))
    );
}

/// A way to the inviter that drops the first connection part way through the
/// answer, as weak Wi-Fi does.
fn flaky(to: SocketAddr, cut_after: usize) -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    std::thread::spawn(move || {
        for client in l.incoming().flatten() {
            let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
            let server = TcpStream::connect(to).unwrap();
            let (mut up_from, mut up_to) =
                (client.try_clone().unwrap(), server.try_clone().unwrap());
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut up_from, &mut up_to);
            });
            std::thread::spawn(move || {
                let (mut from, mut to) = (server, client);
                let mut buf = [0; 1024];
                let mut passed = 0;
                while let Ok(n) = from.read(&mut buf) {
                    if n == 0 || to.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    passed += n;
                    if first && passed > cut_after {
                        break;
                    }
                }
                let _ = to.shutdown(Shutdown::Both);
                let _ = from.shutdown(Shutdown::Both);
            });
        }
    });
    (at, count)
}

#[test]
fn a_dropped_connection_is_taken_up_again() {
    let (inv, rx, at) = invite(LONG);
    let (through, count) = flaky(at, 100_000);
    let who = Person::saying(true);
    let new = joiner(through, PSK, DEVICE, "r", Arc::clone(&who));
    let (id, ..) = asked(&rx);
    let stop = AtomicBool::new(false);
    inv.wait_confirmed(&id, &stop).unwrap();
    inv.deliver(&id, big(), LONG, &stop).unwrap();
    assert_eq!(new.join().unwrap().unwrap(), big());
    assert_eq!(count.load(Ordering::SeqCst), 2);
    // Asked about once, and told "connected" once.
    assert_eq!(who.connected.load(Ordering::SeqCst), 1);
    assert!(rx.try_recv().is_err());
}

#[test]
fn messages_read_back_and_nothing_else_reads() {
    let all = [
        Msg::Request("kib1-req-x".into()),
        Msg::Confirm(true),
        Msg::Confirm(false),
        Msg::Done,
        Msg::Leave,
        Msg::Wait,
        Msg::Head(12),
        Msg::Part(vec![1, 2, 3]),
    ];
    for m in all
        .into_iter()
        .chain(REFUSALS.iter().map(|r| Msg::Refuse(*r)))
    {
        assert_eq!(Msg::decode(&m.encode()), Some(m));
    }
    for bad in [
        &[][..],
        &[0],
        &[2],
        &[2, 2],
        &[3, 0],
        &[18, 200],
        &[19, 1],
        &[19, 255, 0, 0, 0, 0, 0, 0, 0],
        &[99],
    ] {
        assert_eq!(Msg::decode(bad), None, "{bad:?}");
    }
}
