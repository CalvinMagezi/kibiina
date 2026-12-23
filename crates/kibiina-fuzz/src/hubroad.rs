//! The hub's secure road (ADR-0023, PR 38): the roster a hub keeps, the Noise
//! channel, and a whole hub in this process that is sent hostile requests on
//! every road. See `docs/FUZZING.md`.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use kibiina_crypto::channel::{Initiator, Responder, public_of};
use kibiina_crypto::mac::sha256;
use kibiina_net::auth::{self, Covered};
use kibiina_net::roster::{self, Level, MAX_DEVICES, Roster};
use kibiina_net::wire::{self, Tap};
use kibiina_net::{Hub, HubConfig, HubHandle, Link, Secrets, SecureConfig};

use crate::take::{Take, damage};

const HUB_SECRET: [u8; 32] = [41; 32];
const PSK: [u8; 32] = [42; 32];
/// The hub's post-quantum key.
const KEM_SECRET: [u8; 32] = [29; 32];
const BOX_SECRET: [u8; 32] = [45; 32];
const DEVICE: [u8; 32] = [22; 32];
const TOKEN: &str = "fuzz-token-0123456789-abcdef";

fn key(n: u8) -> [u8; 32] {
    [n % 6 + 1; 32]
}

fn hex(b: &[u8]) -> String {
    kibiina_core::hex::encode(b)
}

static FILES: AtomicU64 = AtomicU64::new(0);

/// A file name that no other thread or process of this run uses.
fn scratch(what: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kibiina-fuzz-{what}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("f{}", FILES.fetch_add(1, Ordering::Relaxed)))
}

/// The devices a roster holds now, read back from its own text.
fn held_devices(r: &Roster) -> Vec<([u8; 32], Level)> {
    let text = r.text();
    let lines: Vec<_> = text.lines().skip(2).collect();
    roster::parse_devices(&lines.join("\n")).expect("a held roster reads back")
}

/// The roster: its body, its file, and the rules for replacing it.
///
/// Whatever the text, a roster that reads must write back to a roster that
/// reads the same. And after any run of claims and replacements: a roster sent
/// over the wire only replaces when an admin sends it with a higher version, it
/// always keeps an admin, a refusal changes nothing, and it is never longer
/// than `MAX_DEVICES`.
pub fn hub_roster(data: &[u8]) {
    let text = String::from_utf8_lossy(data).into_owned();
    if let Ok(d) = roster::parse_devices(&text) {
        assert!(d.len() <= MAX_DEVICES);
        let mut keys: Vec<_> = d.iter().map(|(k, _)| *k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), d.len(), "a device named twice was accepted");
        assert_eq!(
            roster::parse_devices(&roster::render_devices(&d)).unwrap(),
            d
        );
    }

    let path = scratch("roster");
    if std::fs::write(&path, data).is_ok() {
        if let Ok(r) = Roster::open(&path) {
            assert!(r.len() <= MAX_DEVICES);
            let canon = r.text();
            assert!(
                r.is_empty() || canon.contains(" admin\n"),
                "a roster with devices and no admin was loaded"
            );
            let again = scratch("roster");
            std::fs::write(&again, &canon).unwrap();
            let r2 = Roster::open(&again).expect("what a roster writes, it reads");
            assert_eq!(r2.text(), canon);
            assert_eq!(r2.version(), r.version());
            let _ = std::fs::remove_file(&again);
        }
        let _ = std::fs::remove_file(&path);
    }

    let r = Roster::in_memory();
    let mut t = Take::new(data);
    for _ in 0..12 {
        if t.is_done() {
            break;
        }
        let (held, held_text) = (r.version(), r.text());
        if t.u8() % 3 == 0 {
            let owner = key(t.u8());
            let was_empty = r.is_empty();
            assert_eq!(r.claim(owner).unwrap(), was_empty);
            if was_empty {
                assert_eq!(r.level(&owner), Some(Level::Admin));
            }
            continue;
        }
        let by = (t.u8() % 2 == 1).then(|| key(t.u8()));
        let version = match t.u8() % 4 {
            0 => t.u64(),
            1 => held.saturating_add(1),
            2 => held,
            _ => u64::MAX,
        };
        let n = match t.u8() % 6 {
            0 => MAX_DEVICES + 1,
            1 => MAX_DEVICES,
            k => usize::from(k) - 1,
        };
        let devices: Vec<([u8; 32], Level)> = (0..n)
            .map(|i| {
                let k = if n >= MAX_DEVICES {
                    [(i % 251) as u8; 32]
                } else {
                    key(t.u8())
                };
                (
                    k,
                    if t.u8() % 3 == 0 {
                        Level::Admin
                    } else {
                        Level::Member
                    },
                )
            })
            .collect();
        let sender_was_admin = by.is_some_and(|b| r.level(&b) == Some(Level::Admin));
        let before = held_devices(&r);
        match r.replace(by.as_ref(), version, devices.clone()) {
            Ok(()) => {
                assert!(n <= MAX_DEVICES);
                assert_eq!(r.version(), version);
                if by.is_some() {
                    assert!(
                        sender_was_admin,
                        "a device that was no admin replaced the roster"
                    );
                    // The one exception (ADR-0047): at the same version, the
                    // same devices with no level lowered.
                    let raised_only = version == held
                        && before.len() == r.len()
                        && before
                            .iter()
                            .all(|(k, l)| r.level(k).is_some_and(|n| n >= *l));
                    assert!(
                        version > held || raised_only,
                        "an old roster replaced a newer one"
                    );
                } else {
                    assert!(version >= held);
                }
                assert!(devices.iter().any(|(_, l)| *l == Level::Admin));
                // The last line for a key wins, and nothing else is on the roster.
                let mut last = std::collections::BTreeMap::new();
                for (k, l) in &devices {
                    last.insert(*k, *l);
                }
                assert_eq!(r.len(), last.len());
                for (k, l) in &last {
                    assert_eq!(r.level(k), Some(*l));
                }
            }
            Err(_) => {
                assert_eq!(r.version(), held);
                assert_eq!(r.text(), held_text, "a refused roster changed the roster");
            }
        }
    }
}

/// The Noise handshake and the frames after it. A first message, a reply or a
/// frame that is not exactly what an honest peer sent must be refused, and an
/// honest one must open. A frame cannot be replayed, dropped, reordered or
/// turned back at its sender.
pub fn hub_channel(data: &[u8]) {
    let hub_public = public_of(&HUB_SECRET);
    let mut t = Take::new(data);
    let device_secret = if t.u8() % 8 == 0 { [23u8; 32] } else { DEVICE };
    let device_psk = if t.u8() % 16 == 0 { [43u8; 32] } else { PSK };
    let hub_psk = if t.u8() % 16 == 0 { [44u8; 32] } else { PSK };
    let (init, first) =
        Initiator::start(&device_secret, &hub_public, &device_psk).expect("a hello is made");
    let ops = t.u8() % 4;
    let heard = damage(first.clone(), &mut t, ops);

    // Bytes from nowhere never get in.
    assert!(
        Responder::new(&HUB_SECRET, &PSK)
            .and_then(|r| r.read(data))
            .is_err()
    );

    let Ok(caller) = Responder::new(&HUB_SECRET, &hub_psk).and_then(|r| r.read(&heard)) else {
        assert!(
            heard != first || device_psk != hub_psk,
            "an honest hello was refused"
        );
        return;
    };
    assert!(heard == first && device_psk == hub_psk);
    assert_eq!(caller.device(), public_of(&device_secret));
    let (hub_session, reply) = caller.accept().expect("an answer is made");
    let ops = t.u8() % 4;
    let got = damage(reply.clone(), &mut t, ops);
    let Ok(device_session) = init.finish(&got) else {
        assert!(got != reply, "an honest answer was refused");
        return;
    };
    assert_eq!(got, reply);

    let (mut dev_tx, mut dev_rx) = device_session.split();
    let (mut hub_tx, mut hub_rx) = hub_session.split();
    let msgs: Vec<Vec<u8>> = (0..=t.u8() % 4)
        .map(|_| {
            let n = usize::from(t.u8());
            t.bytes(n)
        })
        .collect();
    let frames: Vec<Vec<u8>> = msgs.iter().map(|m| dev_tx.seal(m).unwrap()).collect();
    // The other direction opens in its own sequence, and a frame turned back at
    // its sender is refused.
    let back = hub_tx.seal(b"back").unwrap();
    assert!(
        dev_rx.open(&frames[0]).is_err(),
        "a frame was turned back at its sender"
    );
    assert_eq!(dev_rx.open(&back).unwrap(), b"back");

    let mut next = 0usize;
    for _ in 0..6 {
        let (op, k, bit) = (t.u8() % 4, usize::from(t.u8()) % frames.len(), t.u8());
        let mut f = frames[k].clone();
        match op {
            1 => {
                let at = usize::from(bit) % f.len();
                f[at] ^= 1 << (bit % 8);
            }
            2 => f.truncate(usize::from(bit) % f.len()),
            3 => f.push(bit),
            _ => {}
        }
        let honest = f == frames[k] && k == next;
        let r = hub_rx.open(&f);
        if honest {
            assert_eq!(r.expect("the next honest frame opens"), msgs[k]);
            next += 1;
        } else {
            assert!(r.is_err(), "a frame that is not the next honest one opened");
        }
    }
}

// ---- a whole hub, sent hostile requests --------------------------------------

static PANICKED: AtomicBool = AtomicBool::new(false);
static HOOK: Once = Once::new();

/// A panic in any thread, the hub's included, fails the input that caused it.
fn watch_panics() {
    HOOK.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICKED.store(true, Ordering::SeqCst);
            previous(info);
        }));
    });
}

struct Rig {
    hub: Option<HubHandle>,
    roster: Arc<Roster>,
    base: PathBuf,
    uses: u32,
}

static RIG: Mutex<Option<Rig>> = Mutex::new(None);

/// How many inputs one hub serves before it is replaced, so its folder and its
/// quota start empty again.
const REBUILD_AFTER: u32 = 4_000;

fn start_rig() -> Rig {
    let base = std::env::temp_dir().join(format!(
        "kibiina-fuzz-hub-{}-{}",
        std::process::id(),
        FILES.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let roster = Arc::new(Roster::in_memory());
    roster
        .replace(
            None,
            1,
            vec![
                (public_of(&DEVICE), Level::Admin),
                (public_of(&[23u8; 32]), Level::Member),
            ],
        )
        .unwrap();
    let mut cfg = HubConfig::new(base.join("hub"), TOKEN);
    cfg.max_bytes = 2 << 20;
    cfg.allow_bearer = true;
    cfg.fail_delay = Duration::ZERO;
    cfg.head_timeout = Duration::from_millis(250);
    cfg.idle_timeout = Duration::from_millis(250);
    cfg.read_timeout = Duration::from_millis(250);
    cfg.body_timeout = Duration::from_secs(2);
    cfg.log = Arc::new(|_| {});
    cfg.secure = Some(SecureConfig {
        hub_secret: HUB_SECRET,
        secrets: Arc::new(Secrets::in_memory(PSK)),
        box_secret: BOX_SECRET,
        roster: roster.clone(),
        claim_open: false,
        expect: None,
        kem_secret: Some(KEM_SECRET),
        require_pq: false,
    });
    let hub = Hub::bind("127.0.0.1:0".parse().unwrap(), cfg)
        .expect("the hub binds")
        .spawn();
    Rig {
        hub: Some(hub),
        roster,
        base,
        uses: 0,
    }
}

const NAMES: [&str; 4] = [
    "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000001.seg",
    "0123456789abcdef/fedcba9876543210/0000000000000002-0000000000000001.seg",
    "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000002.seg",
    "0123456789abcdef/ffffffffffffffff/0000000000000001-0000000000000001.seg",
];

/// A request from the bytes: mostly well formed, sometimes lying about itself.
/// With a key, the proof of the plain road is added.
fn request(t: &mut Take, addr: &str, proof_key: Option<&[u8; 32]>) -> Vec<u8> {
    let method =
        ["GET", "PUT", "PUT", "GET", "POST", "HEAD", "put", "GET"][usize::from(t.u8() % 8)];
    let printable = |t: &mut Take| -> String {
        let n = usize::from(t.u8() % 24);
        t.bytes(n)
            .iter()
            .map(|b| match b % 40 {
                0..=9 => (b'0' + b % 10) as char,
                10..=35 => (b'a' + (b % 40 - 10)) as char,
                36 => '%',
                37 => '/',
                38 => '.',
                _ => '-',
            })
            .collect()
    };
    let mut body = {
        let n = if t.u8() % 16 == 0 {
            usize::from(t.u16())
        } else {
            usize::from(t.u8())
        };
        t.bytes(n)
    };
    let target = match t.u8() % 12 {
        0..=4 => format!("/{}", NAMES[usize::from(t.u8()) % NAMES.len()]),
        5 => format!(
            "/?list={}",
            [
                "",
                "0123456789abcdef/",
                "%2e%2e/",
                "0123456789abcdef/fedcba9876543210/"
            ][usize::from(t.u8() % 4)]
        ),
        6 => "/?status".to_string(),
        7 => "/?roster".to_string(),
        8 => {
            // A roster body that is real: keys the hub knows, an admin first.
            let mut lines = format!("{} admin\n", hex(&public_of(&DEVICE)));
            for _ in 0..t.u8() % 3 {
                lines.push_str(&format!("{} member\n", hex(&public_of(&key(t.u8())))));
            }
            if t.u8() % 4 != 0 {
                body = lines.into_bytes();
            }
            format!("/?roster={}", t.u64() % 6)
        }
        9 => format!("/{}", printable(t)),
        10 => [
            "/../x",
            "/%2e%2e/%2e%2e/etc",
            "//",
            "/a%00b",
            "/%ff",
            "/?list=%ff",
            "/x?y?z",
        ][usize::from(t.u8() % 7)]
        .to_string(),
        _ => format!("/?{}", printable(t)),
    };
    let real_len = body.len() as u64;
    let sent_len = match t.u8() % 16 {
        0 => real_len + 1,
        1 => real_len.saturating_sub(1),
        2 => u64::from(t.u16()) << 16,
        3 => u64::MAX,
        _ => real_len,
    };
    let sha = match t.u8() % 8 {
        0 => None,
        1 => Some(printable(t)),
        2 => Some(hex(&sha256(&t.bytes(8)))),
        _ => Some(hex(&sha256(&body))),
    };
    let total = (t.u8() % 4 == 0).then(|| match t.u8() % 3 {
        0 => real_len.saturating_mul(2),
        1 => u64::from(t.u16()),
        _ => u64::MAX,
    });
    let offset = (total.is_some() && t.u8() % 2 == 0).then(|| u64::from(t.u16()) % 512);
    let covered = Covered {
        content_length: (method != "GET" || !body.is_empty()).then_some(sent_len),
        sha256: sha.clone(),
        total,
        offset,
    };
    let mut head = format!("{method} {target} HTTP/1.1\r\nHost: {addr}\r\n");
    if let Some(n) = covered.content_length {
        head.push_str(&format!("Content-Length: {n}\r\n"));
    }
    if let Some(s) = &sha {
        head.push_str(&format!("X-Kibiina-Sha256: {s}\r\n"));
    }
    if let Some(n) = total {
        head.push_str(&format!("X-Kibiina-Total: {n}\r\n"));
    }
    if let Some(n) = offset {
        head.push_str(&format!("X-Kibiina-Offset: {n}\r\n"));
    }
    if t.u8() % 4 != 0 {
        head.push_str("If-None-Match: *\r\n");
    }
    if t.u8() % 8 == 0 {
        head.push_str(&format!("Range: bytes={}-{}\r\n", t.u8(), t.u16()));
    }
    if let Some(k) = proof_key {
        head.push_str(&format!(
            "Authorization: {}\r\n",
            auth::header_value(k, method, &target, &covered)
        ));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(&body);
    out
}

/// What came back must be an HTTP answer, or nothing at all.
fn read_all(mut r: impl Read, what: &str) -> Vec<u8> {
    let start = Instant::now();
    let mut got = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                got.extend_from_slice(&buf[..n]);
                if got.len() > 4 << 20 {
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                panic!(
                    "the hub kept a connection open after {:?} ({what})",
                    start.elapsed()
                );
            }
            Err(_) => break,
        }
    }
    got
}

/// A hub in this process, sent bytes the way a stranger or a device on the
/// roster would. Four ways in: raw bytes on the plain road, a well formed
/// request with a correct proof, the same request inside the channel as an
/// admin or as a member, and a secure hello that is not one. Rules: no thread
/// panics, a connection ends, an answer is HTTP, nothing is written outside the
/// hub's folder, and a hello that fails gets no answer at all.
pub fn hub_serve(data: &[u8]) {
    watch_panics();
    let mut guard = RIG.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().is_none_or(|r| r.uses >= REBUILD_AFTER) {
        if let Some(mut old) = guard.take() {
            if let Some(h) = old.hub.take() {
                h.stop();
            }
            let _ = std::fs::remove_dir_all(&old.base);
        }
        *guard = Some(start_rig());
    }
    let rig = guard.as_mut().unwrap();
    rig.uses += 1;
    let addr = rig.hub.as_ref().unwrap().addr();
    let host = addr.to_string();
    let mut t = Take::new(data);
    let mode = t.u8() % 5;

    let tcp = TcpStream::connect(addr).expect("the hub answers a connection");
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = tcp.set_nodelay(true);
    let got = match mode {
        0 | 1 => {
            let bytes = if mode == 0 {
                t.rest()
            } else {
                request(&mut t, &host, Some(&auth::derive_key(TOKEN)))
            };
            let mut tcp = tcp;
            let _ = tcp.write_all(&bytes);
            let _ = tcp.shutdown(std::net::Shutdown::Write);
            read_all(&mut tcp, "plain")
        }
        2 | 3 => {
            let secret = if mode == 3 { [23u8; 32] } else { DEVICE };
            let link = Link {
                device_secret: secret,
                hub_public: public_of(&HUB_SECRET),
                psk: PSK,
                older: Vec::new(),
            };
            // A second handle, to close the sending half once the request is
            // out, so the hub does not wait for the next one.
            let close = tcp.try_clone().expect("a socket can be cloned");
            // An admin earlier in this run may have taken the device off the
            // roster, and then it gets no answer, which is right.
            let listed = rig.roster.level(&public_of(&secret)).is_some();
            let mut w = match wire::connect(Tap::new(tcp, None), &link, &link.psk) {
                Ok(w) => w,
                Err(e) => {
                    assert!(!listed, "a device on the roster did not get in: {e}");
                    return;
                }
            };
            // One request, then sometimes a second on the same connection.
            let mut bytes = request(&mut t, &host, None);
            if t.u8() % 3 == 0 {
                bytes.extend(request(&mut t, &host, None));
            }
            let _ = w.write_all(&bytes);
            let _ = w.flush();
            let _ = close.shutdown(std::net::Shutdown::Write);
            read_all(&mut w, "secure")
        }
        _ => {
            let mut tcp = tcp;
            let mut hello = wire::MAGIC.to_vec();
            hello.extend(t.rest());
            let _ = tcp.write_all(&hello);
            let _ = tcp.shutdown(std::net::Shutdown::Write);
            let got = read_all(&mut tcp, "hello");
            assert!(
                got.is_empty(),
                "a hello that failed was answered: {} bytes",
                got.len()
            );
            got
        }
    };
    assert!(
        got.is_empty() || got.starts_with(b"HTTP/1.1 "),
        "the hub answered with something that is not HTTP: {:?}",
        String::from_utf8_lossy(&got[..got.len().min(40)])
    );
    assert!(
        !PANICKED.load(Ordering::SeqCst),
        "a thread of the hub panicked"
    );
    let outside: Vec<_> = std::fs::read_dir(&rig.base)
        .map(|d| d.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default();
    assert!(
        outside.len() <= 1,
        "something was written outside the hub's folder: {outside:?}"
    );
}
