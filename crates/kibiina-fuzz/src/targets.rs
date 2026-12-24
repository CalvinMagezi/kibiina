//! One function per parser. Each takes any bytes and must return. A function
//! panics only when a rule is broken: a decoder that said yes to something it
//! would not write back byte for byte, a path that could leave its folder, or
//! two replicas of the same entries that disagree.
//!
//! The libFuzzer binaries in `fuzz/` and the property tests in `tests/` call
//! these same functions, so a crash found by one replays in the other.

use kibiina_backup::words;
use kibiina_core::cbor::Dec;
use kibiina_core::circle::Circle;
use kibiina_core::codec::{decode_entry, decode_header, encode_entry, encode_header};
use kibiina_core::crypto::{Hasher, KeyAgreement, Signer};
use kibiina_core::entry::EntryClass;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::{
    Control, KIND_ADD, KIND_CARRY, KIND_CREATE, KIND_PIN, KIND_RECOVERY, KIND_REMOVE, KIND_ROLE,
    KIND_ROTATE, KIND_STORE,
};
use kibiina_core::role::Role;
use kibiina_crypto::{Ed25519Signer, Suite};
use kibiina_net::HubUrl;
use kibiina_net::auth::Covered;
use kibiina_net::http::{HeadError, MAX_HEAD, MAX_HEADERS, Timed, read_body, read_head};
use kibiina_net::pair::Msg;
use kibiina_node::app::Choice;
use kibiina_node::blob::{BlobRef, CHUNK_BYTES, MAX_BLOB_BYTES, open_blob, seal_blob};
use kibiina_node::bundle::{decode_bundle, encode_bundle};
use kibiina_node::checkpoint::{Checkpoint, verify};
use kibiina_node::code::{Invite, JoinRequest, Ticket, base32_decode, base32_encode};
use kibiina_node::fuzzing as private;
use kibiina_node::keep::{KIND_FILE, KIND_GONE, check_path};
use kibiina_node::keep_big::{MAX_BIG_BYTES, PART_BYTES};
use kibiina_sync::{SegmentName, decode_segment, parse_segment, validate_name};
use kibiina_testkit::{Dev, TestEntropy, epoch_key, fixture};

/// A target: a name and the function the fuzzer calls.
pub type Target = (&'static str, fn(&[u8]));

/// Every target, in one list, so the tests and the script cannot miss one.
pub const TARGETS: &[Target] = &[
    ("engine_line", crate::engine::engine_line),
    ("engine_session", crate::engine::engine_session),
    ("find_packet", crate::engine::find_packet),
    ("cbor", cbor),
    ("header", header),
    ("entry", entry),
    ("control", control),
    ("segment", segment),
    ("segment_sealed", segment_sealed),
    ("segment_name", segment_name),
    ("bundle", bundle),
    ("request_text", request_text),
    ("request_body", request_body),
    ("invite_text", invite_text),
    ("invite_body", invite_body),
    ("checkpoint_text", checkpoint_text),
    ("checkpoint_body", checkpoint_body),
    ("proof", proof),
    ("pointer", pointer),
    ("blob", blob),
    ("blob_round_trip", blob_round_trip),
    ("keep_record", keep_record),
    ("keep_big", keep_big),
    ("app_manifest", crate::appread::manifest),
    ("app_release", crate::appread::release),
    ("app_file", crate::appread::carried),
    ("app_key_change", crate::appread::key_change),
    ("app_entry", crate::appread::entry),
    ("app_pin", crate::appread::pin),
    ("keep_path", keep_path),
    ("store_name", store_name),
    ("base32", base32),
    ("words", words_phrase),
    ("hub_url", hub_url),
    ("hub_head", hub_head),
    ("ingest", ingest),
    ("hub_roster", crate::hubroad::hub_roster),
    ("hub_channel", crate::hubroad::hub_channel),
    ("hub_serve", crate::hubroad::hub_serve),
    ("snapshot_note", crate::readers::snapshot_note),
    ("snapshot_plan", crate::readers::snapshot_plan),
    ("snapshot_audit", crate::readers::snapshot_audit),
    ("code_noise", crate::readers::code_noise),
    ("code_file", crate::readers::code_file),
    ("app_choice", app_choice),
    ("ticket_text", ticket_text),
    ("ticket_body", ticket_body),
    ("pair_msg", pair_msg),
    ("qr", qr),
];

/// Run the target called `name`. Panics on an unknown name, so a typo in a
/// fuzz binary fails the first time it is built and run.
pub fn run(name: &str, data: &[u8]) {
    let (_, f) = TARGETS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no fuzz target called {name}"));
    f(data);
}

fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// Read any one value with the strict reader. Returns the bytes it took, or
/// `None` at the first refusal. Depth and count are bounded so the walk itself
/// cannot be the slow part.
fn walk(d: &mut Dec, data: &[u8], depth: u32, budget: &mut u32) -> Option<()> {
    if *budget == 0 || depth > 16 {
        return None;
    }
    *budget -= 1;
    let at = d.position();
    match data.get(at)? >> 5 {
        0 => {
            d.uint().ok()?;
        }
        2 => {
            d.bytes(1 << 20).ok()?;
        }
        3 => {
            d.text(1 << 20).ok()?;
        }
        4 => {
            let n = d.array().ok()?;
            for _ in 0..n.min(64) {
                walk(d, data, depth + 1, budget)?;
            }
            if n > 64 {
                return None;
            }
        }
        5 => {
            let n = d.map().ok()?;
            for _ in 0..n.min(32) {
                walk(d, data, depth + 1, budget)?;
                walk(d, data, depth + 1, budget)?;
            }
            if n > 32 {
                return None;
            }
        }
        _ => {
            if !d.null() {
                return None;
            }
        }
    }
    Some(())
}

/// The strict CBOR reader: whatever it accepts, the writer must write back
/// to the same bytes (one value, one byte string).
pub fn cbor(data: &[u8]) {
    let mut d = Dec::new(data);
    let mut budget = 256;
    if walk(&mut d, data, 0, &mut budget).is_some() {
        let used = &data[..d.position()];
        let mut again = Dec::new(used);
        let mut b2 = 256;
        assert!(walk(&mut again, used, 0, &mut b2).is_some());
        assert_eq!(again.position(), used.len());
    }
}

pub fn header(data: &[u8]) {
    if let Ok(h) = decode_header(data) {
        assert_eq!(encode_header(&h), data, "a header has one byte string");
    }
}

pub fn entry(data: &[u8]) {
    let suite = Suite::default();
    if let Ok(e) = decode_entry(data, &suite.hasher) {
        assert_eq!(encode_entry(&e), data, "an entry has one byte string");
    }
}

const KINDS: [&str; 9] = [
    KIND_CREATE,
    KIND_ADD,
    KIND_REMOVE,
    KIND_PIN,
    KIND_ROLE,
    KIND_ROTATE,
    KIND_STORE,
    KIND_RECOVERY,
    KIND_CARRY,
];

/// The first byte picks the control kind, the rest is the payload.
pub fn control(data: &[u8]) {
    let Some((&k, payload)) = data.split_first() else {
        return;
    };
    let kind = KINDS.get(usize::from(k) % (KINDS.len() + 1)).copied();
    let kind = kind.unwrap_or("circle.unknown");
    if let Ok(c) = Control::decode(kind, payload) {
        assert_eq!(c.kind(), kind);
        assert_eq!(c.encode(), payload, "a control payload has one byte string");
    }
}

fn some_name(selector: u8) -> SegmentName {
    let (first, last) = match selector % 6 {
        0 => (1, 1),
        1 => (1, 3),
        2 => (4, 4),
        3 => (7, 9),
        4 => (1, 500),
        _ => (u64::MAX - 1, u64::MAX),
    };
    SegmentName {
        circle_tag: "0123456789abcdef".into(),
        author_tag: "fedcba9876543210".into(),
        first_seq: first,
        last_seq: last,
    }
}

/// The inside of a segment, after the box is open. First byte picks the name.
pub fn segment(data: &[u8]) {
    let Some((&n, plain)) = data.split_first() else {
        return;
    };
    let name = some_name(n);
    let suite = Suite::default();
    if let Ok(s) = parse_segment(plain, &name, &suite.hasher) {
        assert_eq!(s.entries.len() as u64, name.last_seq - name.first_seq + 1);
        let mut prev = s.first_prev;
        for (i, e) in s.entries.iter().enumerate() {
            assert_eq!(e.header.seq, name.first_seq + i as u64);
            assert_eq!(e.header.prev, prev);
            prev = Some(e.id);
        }
    }
}

/// The outside of a segment: any bytes in the place of a sealed file.
pub fn segment_sealed(data: &[u8]) {
    let Some((&n, sealed)) = data.split_first() else {
        return;
    };
    let suite = Suite::default();
    let _ = decode_segment(
        sealed,
        &some_name(n),
        &epoch_key(0),
        &suite.aead,
        &suite.hasher,
    );
}

pub fn segment_name(data: &[u8]) {
    let t = text(data);
    if let Ok(n) = SegmentName::parse(&t) {
        assert_eq!(n.format(), t, "a segment name has one spelling");
    }
}

pub fn bundle(data: &[u8]) {
    if let Ok(files) = decode_bundle(data) {
        assert_eq!(encode_bundle(&files), data, "a bundle has one byte string");
    }
}

pub fn request_text(data: &[u8]) {
    let _ = JoinRequest::from_code(&Suite::default().hasher, &text(data));
}

/// Wrap `body` as a code of `kind` with a correct check, so the reader gets
/// past the checksum and meets the bytes behind it.
pub fn wrapped(kind: &str, body: &[u8]) -> String {
    private::wrap(&Suite::default().hasher, kind, body.to_vec())
}

pub fn request_body(data: &[u8]) {
    let h = Suite::default().hasher;
    if let Ok(r) = JoinRequest::from_code(&h, &wrapped("req", data)) {
        assert_eq!(r.to_code(&h), wrapped("req", data));
    }
}

pub fn invite_text(data: &[u8]) {
    let _ = Invite::from_code(&Suite::default().hasher, &text(data));
}

pub fn invite_body(data: &[u8]) {
    let h = Suite::default().hasher;
    if let Ok(i) = Invite::from_code(&h, &wrapped("inv", data)) {
        assert_eq!(i.to_code(&h), wrapped("inv", data));
    }
}

/// A scanned or pasted pairing code (ADR-0053): anything a camera may read.
pub fn ticket_text(data: &[u8]) {
    let _ = Ticket::from_code(&Suite::default().hasher, &text(data));
}

pub fn ticket_body(data: &[u8]) {
    let h = Suite::default().hasher;
    if let Ok(t) = Ticket::from_code(&h, &wrapped("pair", data)) {
        // Read, written and read again, it is the same ticket.
        assert_eq!(Ticket::from_code(&h, &t.to_code(&h)).as_ref(), Ok(&t));
    }
}

/// A message from the other side of a pairing.
pub fn pair_msg(data: &[u8]) {
    if let Some(m) = Msg::decode(data) {
        assert_eq!(m.encode(), data);
    }
}

/// Drawing never fails on any text, and says no only when it is too long.
pub fn qr(data: &[u8]) {
    let text = text(data);
    match kibiina_qr::encode(&text) {
        Some(q) => assert_eq!(q.size(), usize::from(q.version()) * 4 + 17),
        None => assert!(text.len() > 1600),
    }
}

pub fn checkpoint_text(data: &[u8]) {
    let _ = Checkpoint::from_code(&text(data));
}

pub fn checkpoint_body(data: &[u8]) {
    if let Ok(c) = Checkpoint::from_code(&wrapped("chk", data)) {
        assert_eq!(c.to_code(), wrapped("chk", data));
        let _ = c.signature_ok();
        let _ = c.durable();
    }
}

/// A checkpoint that is correctly signed by a throwaway key over whatever heads
/// the proof claims, so `verify` gets past the signature and the root.
pub fn proof(data: &[u8]) {
    let _ = proof_verdict(data);
}

/// What `verify` says about this proof, for a checkpoint that matches its heads.
pub fn proof_verdict(
    data: &[u8],
) -> Result<kibiina_node::checkpoint::Verified, kibiina_core::error::Error> {
    let mut d = Dec::new(data);
    let heads = (|| {
        if d.array().ok()? != 2 {
            return None;
        }
        private::get_heads(&mut d).ok()
    })()
    .unwrap_or_default();
    let signer = Ed25519Signer::from_seed([0x42; 32]);
    let root = private::heads_root(&heads);
    let count = heads.iter().fold(0u64, |a, (_, s, _)| a.wrapping_add(*s));
    let circle = CircleId([9; 32]);
    let signature = signer.sign(&private::statement(&circle, 1, count, &root));
    let cp = Checkpoint {
        circle,
        moment_ms: 1,
        count,
        root,
        signer: signer.device_id(),
        signature,
        pq: None,
    };
    let verdict = verify(&cp, data);
    // And the same proof against a checkpoint that does not match it.
    let _ = verify(&Checkpoint { count: 0, ..cp }, data);
    verdict
}

/// A recovery pointer: any plaintext, sealed to a fixed throwaway key.
pub fn pointer(data: &[u8]) {
    let suite = Suite::default();
    let secret = [7u8; 32];
    // Both suites: the first byte of a key names the suite.
    for n in [1u8, 2] {
        if let Some(public) = suite.boxes.agreement_public_in(&secret, n) {
            let entropy = TestEntropy::new(data.len() as u64 + 1);
            if let Some(sealed) = suite.boxes.seal_to(&public, data, &entropy) {
                let _ = kibiina_sync::fuzzing::open_pointer(&suite.boxes, &secret, &sealed);
            }
        }
    }
    // And the raw bytes, which are almost never a box.
    let _ = kibiina_sync::fuzzing::open_pointer(&suite.boxes, &secret, data);
}

/// A picture reference and its pieces, with the claims taken from the input.
/// The pieces are hashed honestly, so the reader reaches the opening step.
pub fn blob(data: &[u8]) {
    let suite = Suite::default();
    if data.len() < 45 {
        return;
    }
    let size = u64::from_be_bytes(data[..8].try_into().unwrap());
    let epoch = u32::from_be_bytes(data[8..12].try_into().unwrap());
    let content: [u8; 32] = data[12..44].try_into().unwrap();
    let mut pieces: Vec<Vec<u8>> = Vec::new();
    let mut rest = &data[44..];
    while let Some((&n, tail)) = rest.split_first() {
        let n = usize::from(n).min(tail.len());
        pieces.push(tail[..n].to_vec());
        rest = &tail[n..];
    }
    let chunks = pieces
        .iter()
        .map(|p| {
            suite
                .hasher
                .hash(kibiina_node::blob::LABEL_BLOB_CHUNK, &[p])
        })
        .collect();
    let r = BlobRef {
        epoch: Epoch(epoch),
        size,
        content,
        chunks,
    };
    let _ = open_blob(&suite.hasher, &suite.aead, &epoch_key(0), &r, &pieces);
}

/// Seal then open: the picture comes back exactly, or sealing said no.
pub fn blob_round_trip(data: &[u8]) {
    let suite = Suite::default();
    let data = &data[..data.len().min(3 * CHUNK_BYTES + 5)];
    let key = epoch_key(0);
    match seal_blob(&suite.hasher, &suite.aead, &key, Epoch(0), data) {
        Ok((r, sealed)) => {
            assert!(data.len() <= MAX_BLOB_BYTES && !data.is_empty());
            let pieces: Vec<Vec<u8>> = sealed.into_iter().map(|(_, c)| c).collect();
            let back = open_blob(&suite.hasher, &suite.aead, &key, &r, &pieces).unwrap();
            assert_eq!(back, data);
        }
        Err(_) => assert!(data.is_empty()),
    }
}

/// What an admin says about a circle app, as another member wrote it.
pub fn app_choice(data: &[u8]) {
    if let Ok(c) = Choice::decode(data) {
        assert_eq!(c.encode(), data, "a choice has one byte string");
    }
}

/// The record a kept file leaves in the log. First bit picks file or removal.
pub fn keep_record(data: &[u8]) {
    let Some((&k, payload)) = data.split_first() else {
        return;
    };
    let kind = if k & 1 == 0 { KIND_FILE } else { KIND_GONE };
    if let Ok((path, file)) = private::keep_decode(kind, payload) {
        assert!(check_path(&path).is_ok());
        match (kind, file) {
            (KIND_GONE, f) => assert!(f.is_none()),
            (_, Some(f)) => {
                assert!(f.size <= MAX_BLOB_BYTES as u64);
                assert_eq!(f.chunks.len() as u64, f.size.div_ceil(CHUNK_BYTES as u64));
            }
            (_, None) => panic!("a file record has a file"),
        }
    }
}

/// The records of a file bigger than one blob (ADR-0036). The first bit picks
/// the entry in the log or the manifest it points at; for a manifest the next
/// four bytes say how big the file is.
pub fn keep_big(data: &[u8]) {
    let Some((&k, rest)) = data.split_first() else {
        return;
    };
    if k & 1 == 0 {
        if let Ok((path, big)) = private::keep_big_decode(rest) {
            assert!(check_path(&path).is_ok());
            assert!(big.total > PART_BYTES as u64 && big.total <= MAX_BIG_BYTES);
            assert!(big.manifest.size >= 1 && big.manifest.size <= MAX_BLOB_BYTES as u64);
            assert!(!big.manifest.chunks.is_empty());
        }
        return;
    }
    if rest.len() < 4 {
        return;
    }
    let span = MAX_BIG_BYTES - PART_BYTES as u64;
    let total =
        PART_BYTES as u64 + 1 + u64::from(u32::from_be_bytes(rest[..4].try_into().unwrap())) % span;
    if let Ok(parts) = private::keep_big_manifest(&rest[4..], total) {
        assert_eq!(parts.iter().map(|p| p.size).sum::<u64>(), total);
        assert!(parts.len() as u64 == total.div_ceil(PART_BYTES as u64));
        let (last, full) = parts.split_last().unwrap();
        assert!(full.iter().all(|p| p.size == PART_BYTES as u64));
        assert!(last.size >= 1 && last.size <= PART_BYTES as u64);
    }
}

/// A path the owner's folder may be written to: whatever passes must stay
/// inside the folder it is joined to.
pub fn keep_path(data: &[u8]) {
    use std::path::{Component, Path};
    let t = text(data);
    if check_path(&t).is_ok() {
        let p = Path::new(&t);
        assert!(p.is_relative(), "{t:?} is not relative");
        for c in p.components() {
            assert!(matches!(c, Component::Normal(_)), "{t:?} has {c:?}");
        }
        assert!(
            Path::new("/some/folder")
                .join(p)
                .starts_with("/some/folder")
        );
        assert!(!t.contains('\\') && !t.contains(':') && !t.contains('\0'));
    }
}

pub fn store_name(data: &[u8]) {
    let t = text(data);
    if validate_name(&t).is_ok() {
        assert!(!t.starts_with('/') && !t.contains("//"));
        assert!(t.len() <= 200);
        assert!(t.split('/').all(|s| !s.starts_with('.')));
    }
}

pub fn base32(data: &[u8]) {
    let t = text(data);
    if let Some(b) = base32_decode(&t) {
        assert_eq!(base32_decode(&base32_encode(&b)), Some(b));
    }
    // And every byte string has a text form that reads back.
    assert_eq!(base32_decode(&base32_encode(data)), Some(data.to_vec()));
}

pub fn words_phrase(data: &[u8]) {
    let t = text(data);
    if let Ok(e) = words::decode(&t) {
        assert_eq!(words::decode(&words::canonical(&e)), Ok(e));
    }
}

/// How many devices the `ingest` target writes with.
const DEVICES: usize = 4;

/// Hostile but signed input, applied to a replica, in the order the bytes say.
/// The fixture's devices write with real signatures, so entries get past every
/// check and meet the membership rules with whatever payloads the bytes carry.
/// After each run the replica is rebuilt in another order and must agree.
/// A hub address as a person pastes it. Whatever it accepts must print back
/// to an address that reads as the same hub, and the printed form without a
/// token must never carry one (it is the form kept in files and logs).
pub fn hub_url(data: &[u8]) {
    let line = text(data);
    let Ok(u) = HubUrl::parse(&line) else { return };
    let bare = HubUrl::parse(&u.without_token()).expect("a printed address reads back");
    assert_eq!(
        (&bare.host, bare.port, &bare.token),
        (&u.host, u.port, &None)
    );
    // A secure address (`khub://<hub key>@host`) keeps an `@` after the hub's
    // public key, which is not a secret. What must never appear is a `:token`
    // in front of it. The plain form has no `@` at all (G-317).
    let shown = u.without_token();
    match shown.split_once('@') {
        None => assert!(shown.starts_with("http://"), "{shown}"),
        Some((front, _)) => {
            let key = front.strip_prefix("khub://").expect("only khub has an @");
            assert!(!key.contains(':'), "a token is in the shown form: {shown}");
        }
    }
    if let Some(t) = &u.token {
        let full =
            HubUrl::parse(&u.with_token(t)).expect("a printed address with token reads back");
        assert_eq!(full, u);
    }
}

/// A byte source that never waits, so the head reader can be fed bytes.
struct Mem(std::io::Cursor<Vec<u8>>);

impl std::io::Read for Mem {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(b)
    }
}

impl std::io::BufRead for Mem {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.0.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.0.consume(n)
    }
}

impl Timed for Mem {
    fn set_read_limit(&self, _: std::time::Duration) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a hub reads first from a stranger: a request head, then a body of the
/// length the head claims. The head stays inside its bounds, the covered
/// numbers read without a panic, and a body that arrives is the length asked.
pub fn hub_head(data: &[u8]) {
    use std::time::Duration;
    let mut r = Mem(std::io::Cursor::new(data.to_vec()));
    let head = match read_head(&mut r, Duration::from_secs(1)) {
        Ok(h) => h,
        Err(HeadError::Closed | HeadError::Bad(_) | HeadError::TimedOut | HeadError::Io(_)) => {
            return;
        }
    };
    assert!(head.headers.len() <= MAX_HEADERS);
    let size: usize = head.first.len()
        + head
            .headers
            .iter()
            .map(|(k, v)| k.len() + v.len())
            .sum::<usize>();
    assert!(size <= MAX_HEAD, "a head over the bound was accepted");
    assert!(
        head.headers
            .iter()
            .all(|(k, _)| k.bytes().all(|b| !b.is_ascii_uppercase()))
    );
    let _ = Covered::from_head(&head);
    let Ok(Some(len)) = head.content_length() else {
        return;
    };
    let want = len.min(1 << 20);
    let mut got = 0u64;
    let done = read_body(
        &mut r,
        want,
        Duration::from_secs(1),
        Duration::from_secs(1),
        |c| {
            got += c.len() as u64;
            Ok(())
        },
    );
    if done.is_ok() {
        assert_eq!(got, want);
    } else {
        assert!(got < want);
    }
}

pub fn ingest(data: &[u8]) {
    let suite = Suite::default();
    let crypto = suite.crypto();
    let f = fixture();
    let mut devs: Vec<Dev> = vec![Dev::new(1), Dev::new(2), Dev::new(3), Dev::new(4)];
    // The fixture's own owner and recovery are devices 1 and 2: same seeds.
    debug_assert_eq!(devs[0].id(), f.owner.id());
    let mut circle = f.replica();
    circle.ingest(&crypto, 1, f.genesis.clone()).unwrap();
    // The genesis was written by the fixture's owner, so `devs[0]` carries on from it.
    devs[0].seq = 1;
    devs[0].prev = Some(f.genesis.id);
    let mut known: Vec<EntryId> = vec![f.genesis.id];
    let mut accepted = vec![f.genesis.clone()];
    let mut history: Vec<Vec<(u64, Option<EntryId>)>> = vec![Vec::new(); DEVICES];
    let mut now = 1_000u64;

    let mut rest = data;
    let mut take = |n: usize| -> Vec<u8> {
        let n = n.min(rest.len());
        let (a, b) = rest.split_at(n);
        rest = b;
        a.to_vec()
    };
    let mut ops = 0;
    loop {
        let head = take(4);
        if head.len() < 4 || ops >= 48 {
            break;
        }
        ops += 1;
        let (op, who, a, b) = (
            head[0] % 8,
            usize::from(head[1]) % DEVICES,
            head[2],
            head[3],
        );
        let epoch = u32::from(a % 3);
        let pick = |i: u8| {
            let i = usize::from(i) % (known.len() + 1);
            known.get(i).copied()
        };
        let control_head = pick(b);
        let remember = |devs: &Vec<Dev>, h: &mut Vec<Vec<(u64, Option<EntryId>)>>| {
            for (i, d) in devs.iter().enumerate() {
                h[i].push((d.seq, d.prev));
            }
        };
        remember(&devs, &mut history);
        let made = match op {
            // Raw bytes through the whole front door.
            0 => {
                let raw = take(usize::from(a) * 3);
                let _ = circle.ingest_bytes(&crypto, now, &raw);
                None
            }
            // A control entry with any payload at all.
            1 => {
                let kind = KINDS
                    .get(usize::from(a) / 3 % KINDS.len())
                    .copied()
                    .unwrap_or(KIND_ADD);
                let payload = take(usize::from(b));
                Some(devs[who].entry(
                    f.circle,
                    EntryClass::Control,
                    kind,
                    &payload,
                    epoch,
                    control_head,
                ))
            }
            // A data entry.
            2 => {
                let kind = ["farm.note", "farm.milk", "", "circle.x"][usize::from(b) % 4];
                let payload = take(usize::from(a));
                Some(devs[who].entry(
                    f.circle,
                    EntryClass::Data,
                    kind,
                    &payload,
                    epoch,
                    control_head,
                ))
            }
            // A well formed control payload with numbers taken from the bytes.
            3 => {
                let target = devs[usize::from(b) % DEVICES].id();
                let agreement = devs[usize::from(b) % DEVICES].agreement.clone();
                let pin = u64::from(a).wrapping_mul(0x0101_0101_0101) % 40;
                let role = [Role::Admin, Role::Writer, Role::Contributor, Role::Reader]
                    [usize::from(a) % 4];
                let c = match (a / 4) % 7 {
                    0 => Control::Add {
                        device: target,
                        agreement: agreement.clone(),
                        role,
                        label: "device".into(),
                        allowed_kinds: vec!["farm.note".into()],
                        sealed_keys: vec![(Epoch(0), vec![1; 80])],
                        checks: Vec::new(),
                    },
                    1 => Control::Remove {
                        device: target,
                        pin,
                        new_epoch: Epoch(u32::from(b) % 4),
                    },
                    2 => Control::Pin {
                        device: target,
                        pin,
                        reason: "fuzz".into(),
                    },
                    3 => Control::RoleChange {
                        device: target,
                        role,
                        allowed_kinds: vec![],
                        pin,
                    },
                    4 => Control::Rotate {
                        new_epoch: Epoch(u32::from(b) % 4),
                        sealed_keys: vec![(target, vec![2; 80])],
                        check: None,
                    },
                    5 => Control::Carry {
                        device: target,
                        sealed_keys: vec![(Epoch(u32::from(b) % 4), vec![3; 80])],
                        checks: Vec::new(),
                    },
                    _ => Control::RecoveryReplace {
                        device: target,
                        agreement,
                        pin,
                    },
                };
                Some(devs[who].control(f.circle, &c, epoch, control_head))
            }
            // Go back one entry and write another in its place: a fork.
            4 => {
                if let Some(&(seq, prev)) =
                    history[who].get(usize::from(a) % (history[who].len().max(1)))
                {
                    devs[who].seq = seq;
                    devs[who].prev = prev;
                }
                None
            }
            // Time passes, in either direction.
            5 => {
                now = now
                    .wrapping_add(u64::from(a) * 100_000)
                    .wrapping_sub(u64::from(b) * 1_000);
                None
            }
            // A key arrives late.
            6 => {
                let key = epoch_key(u32::from(a % 3));
                circle.add_epoch_key(&suite.aead, Epoch(u32::from(a % 3)), key);
                None
            }
            // An old entry again.
            _ => {
                if let Some(e) = accepted.get(usize::from(a) % accepted.len()) {
                    let _ = circle.ingest(&crypto, now, e.clone());
                }
                None
            }
        };
        if let Some(e) = made {
            let bytes = encode_entry(&e);
            if circle.ingest_bytes(&crypto, now, &bytes).is_ok() {
                known.push(e.id);
                accepted.push(e);
            }
        }
        // Every question the rest of the program asks must have an answer.
        let _ = circle.valid_replay().len();
        let _ = circle.state_hash(&suite.hasher);
        for e in &accepted {
            let _ = circle.status(&e.id);
        }
    }
    // Every key arrives in the end: what was waiting must open the same way.
    for e in 0..3 {
        circle.add_epoch_key(&suite.aead, Epoch(e), epoch_key(e));
    }
    converges(&circle, &accepted);
}

/// The same entries, handed over author by author in the other direction,
/// must be judged the same (spec 02: judged by seq, not by arrival).
fn converges(circle: &Circle, accepted: &[kibiina_core::Entry]) {
    let suite = Suite::default();
    let crypto = suite.crypto();
    let mut other = Circle::new(circle.id());
    for e in 0..3 {
        other.add_epoch_key(&suite.aead, Epoch(e), epoch_key(e));
    }
    let mut by_author: std::collections::BTreeMap<DeviceId, Vec<&kibiina_core::Entry>> =
        Default::default();
    for e in accepted {
        by_author.entry(e.header.author).or_default().push(e);
    }
    for chain in by_author.values().rev() {
        for e in chain {
            other
                .ingest(&crypto, 1, (*e).clone())
                .expect("entries a replica took are taken by another");
        }
    }
    for e in accepted {
        let (a, b) = (circle.status(&e.id), other.status(&e.id));
        assert_eq!(a, b, "two replicas judged {:?} differently", e.header.kind);
    }
    assert_eq!(
        circle.state_hash(&suite.hasher),
        other.state_hash(&suite.hasher)
    );
}
