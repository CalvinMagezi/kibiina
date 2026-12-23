//! Generates and checks the conformance vectors in `conformance/vectors/`.
//!
//! `cargo test -p kibiina-crypto --test vectors` compares freshly generated
//! vectors with the committed files, byte for byte. To write them (only when a
//! format change is intended and the spec changed with it):
//! `KIBIINA_WRITE_VECTORS=1 cargo test -p kibiina-crypto --test vectors`.
//! All keys are throwaway test values.

mod common;

use std::fmt::Write as _;
use std::path::PathBuf;

use common::*;
use kibiina_core::codec::{encode_entry, encode_header};
use kibiina_core::crypto::{Hasher, Signer};
use kibiina_core::entry::{Entry, EntryClass, Header, Hlc};
use kibiina_core::error::Error;
use kibiina_core::hex;
use kibiina_core::hlc::HlcClock;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::log::{AllowAll, Ingested, Log};
use kibiina_core::seal::{LABEL_ENTRY_ID, entry_id, signing_message};
use kibiina_crypto::{Ed25519Signer, Suite};

enum J {
    S(String),
    N(u64),
    Null,
    A(Vec<J>),
    O(Vec<(&'static str, J)>),
}

fn s(v: &str) -> J {
    J::S(v.to_string())
}
fn hx(b: &[u8]) -> J {
    J::S(hex::encode(b))
}

fn render(j: &J, depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth + 1);
    let end = "  ".repeat(depth);
    match j {
        J::S(v) => write!(out, "\"{v}\"").unwrap(),
        J::N(v) => write!(out, "{v}").unwrap(),
        J::Null => out.push_str("null"),
        J::A(v) if v.is_empty() => out.push_str("[]"),
        J::A(v) => {
            out.push_str("[\n");
            for (i, x) in v.iter().enumerate() {
                out.push_str(&pad);
                render(x, depth + 1, out);
                out.push_str(if i + 1 < v.len() { ",\n" } else { "\n" });
            }
            write!(out, "{end}]").unwrap();
        }
        J::O(v) => {
            out.push_str("{\n");
            for (i, (k, x)) in v.iter().enumerate() {
                write!(out, "{pad}\"{k}\": ").unwrap();
                render(x, depth + 1, out);
                out.push_str(if i + 1 < v.len() { ",\n" } else { "\n" });
            }
            write!(out, "{end}}}").unwrap();
        }
    }
}

fn vector(id: &str, purpose: &str, inputs: J, expected: J) -> (String, String) {
    let j = J::O(vec![
        ("id", s(id)),
        ("purpose", s(purpose)),
        (
            "note",
            s("Keys and secrets in this file are throwaway test values."),
        ),
        ("format_version", J::N(1)),
        ("inputs", inputs),
        ("expected", expected),
    ]);
    let mut out = String::new();
    render(&j, 0, &mut out);
    out.push('\n');
    (id.to_string(), out)
}

/// A well-formed suite 1 key made of one repeated byte. Not a real key.
fn key(b: u8) -> Vec<u8> {
    [&[1u8][..], &[b; 32]].concat()
}

/// A suite 2 sized key made of one repeated byte. The right shape, not a real key.
fn key2(b: u8) -> Vec<u8> {
    [&[2u8][..], &vec![b; 1216]].concat()
}

fn err_name(e: &Error) -> &'static str {
    e.kind()
}

fn check_no(e: &Error) -> u64 {
    match e {
        Error::BadEncoding(_) | Error::UnknownVersion(_) | Error::UnknownSuite(_) => 1,
        Error::WrongCircle => 2,
        Error::BadId => 3,
        Error::BadSignature => 4,
        Error::NonContiguous { .. } | Error::BadChain { .. } | Error::Fork { .. } => 5,
        Error::NotPermitted => 6,
        Error::OpenFailed => 7,
        _ => 0,
    }
}

const NOW: u64 = 1_700_000_100_000;

fn sample_header(seq: u64, prev: Option<EntryId>) -> Header {
    Header {
        circle: CIRCLE,
        author: Ed25519Signer::from_seed([1; 32]).device_id(),
        seq,
        prev,
        epoch: Epoch(1),
        class: EntryClass::Data,
        hlc: Hlc {
            wall_ms: 1_700_000_000_000,
            counter: 3,
        },
        control_head: Some(EntryId([0xAB; 32])),
        kind: "farm.milk_sale".into(),
        schema: 1,
    }
}

fn context(circle: &CircleId, prior: &[&Entry]) -> J {
    J::O(vec![
        ("circle_hex", hx(&circle.0)),
        ("epoch", J::N(0)),
        ("epoch_key_hex", hx(&EPOCH_KEY)),
        ("now_ms", J::N(NOW)),
        (
            "prior_entries_hex",
            J::A(prior.iter().map(|e| hx(&encode_entry(e))).collect()),
        ),
    ])
}

/// Run the real implementation on a negative vector so the file records what
/// it does, not what we hoped.
fn outcome(circle: CircleId, prior: &[&Entry], bad: &Entry) -> Error {
    let suite = Suite::default();
    let mut log = Log::new(circle);
    log.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    for p in prior {
        log.ingest(&suite.crypto(), &AllowAll, NOW, (*p).clone())
            .unwrap();
    }
    // Through the bytes, as a replica receives it: the id is derived on decode.
    log.ingest_bytes(&suite.crypto(), &AllowAll, NOW, &encode_entry(bad))
        .unwrap_err()
}

fn negative_entry(
    id: &str,
    purpose: &str,
    circle: CircleId,
    prior: &[&Entry],
    bad: &Entry,
) -> (String, String) {
    let e = outcome(circle, prior, bad);
    vector(
        id,
        purpose,
        J::O(vec![
            ("entry_hex", hx(&encode_entry(bad))),
            ("context", context(&circle, prior)),
        ]),
        J::O(vec![
            ("accepted", J::S("false".into())),
            ("error", s(err_name(&e))),
            ("check", J::N(check_no(&e))),
        ]),
    )
}

/// An entry every replica keeps and none can open: check 7 holds it, it never
/// refuses it (ADR-0039).
fn unopened_entry(
    id: &str,
    purpose: &str,
    circle: CircleId,
    prior: &[&Entry],
    bad: &Entry,
) -> (String, String) {
    let suite = Suite::default();
    let mut log = Log::new(circle);
    log.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    for p in prior {
        log.ingest(&suite.crypto(), &AllowAll, NOW, (*p).clone())
            .unwrap();
    }
    let got = log.ingest_bytes(&suite.crypto(), &AllowAll, NOW, &encode_entry(bad));
    assert_eq!(got, Ok(Ingested::Pending));
    vector(
        id,
        purpose,
        J::O(vec![
            ("entry_hex", hx(&encode_entry(bad))),
            ("context", context(&circle, prior)),
        ]),
        J::O(vec![
            ("accepted", J::S("true".into())),
            ("opened", J::S("false".into())),
            ("check", J::N(7)),
        ]),
    )
}

/// V029: the ADR-0039 forms. A key check, the three payloads that name it, and
/// where a key left for a member goes.
fn key_drop_vector() -> (String, String) {
    use kibiina_core::membership::Control;
    use kibiina_core::role::Role;
    use kibiina_core::seal::key_check;
    let suite = Suite::default();
    let circle = CircleId([0xC1; 32]);
    let key = [0x22u8; 32];
    let agreement = {
        let mut a = vec![2u8];
        a.extend([6u8; 1216]);
        a
    };
    let device = DeviceId([5; 32]);
    let check = key_check(&suite.hasher, &circle, Epoch(1), &key);
    let add = Control::Add {
        device,
        agreement: agreement.clone(),
        role: Role::Writer,
        label: "phone".into(),
        allowed_kinds: Vec::new(),
        sealed_keys: vec![(Epoch(1), vec![7; 8])],
        checks: vec![check],
    };
    let rotate = Control::Rotate {
        new_epoch: Epoch(1),
        sealed_keys: vec![(device, vec![7; 8])],
        check: Some(check),
    };
    let carry = Control::Carry {
        device,
        sealed_keys: vec![(Epoch(1), vec![7; 8])],
        checks: vec![check],
    };
    let tag = kibiina_sync::drop_tag(&suite.hasher, &circle, &agreement);
    let name = kibiina_sync::drop_name(&suite.hasher, &tag, &[check]);
    vector(
        "V029",
        "Key checks, the member.add, epoch.rotate and epoch.carry payloads that name them, and the name of a key left for a member (ADR-0039)",
        J::O(vec![
            ("circle_id_hex", hx(&circle.0)),
            ("epoch", J::N(1)),
            ("key_hex", hx(&key)),
            ("device_hex", hx(&device.0)),
            ("agreement_hex", hx(&agreement)),
            ("sealed_hex", hx(&[7; 8])),
        ]),
        J::O(vec![
            ("key_check_hex", hx(&check)),
            ("member_add_hex", hx(&add.encode())),
            ("epoch_rotate_hex", hx(&rotate.encode())),
            ("epoch_carry_hex", hx(&carry.encode())),
            ("drop_name", s(&name)),
        ]),
    )
}

fn resign(w: &Writer, e: &mut Entry) {
    let suite = Suite::default();
    e.id = entry_id(&suite.hasher, &encode_header(&e.header), &e.ciphertext);
    e.signature = w.signer.sign(&signing_message(&e.id));
}

fn all_vectors() -> Vec<(String, String)> {
    let suite = Suite::default();
    let mut v = Vec::new();

    // V001 and V002: headers.
    let min = Header {
        seq: 1,
        prev: None,
        epoch: Epoch(0),
        control_head: None,
        hlc: Hlc {
            wall_ms: 0,
            counter: 0,
        },
        kind: "k".into(),
        schema: 0,
        ..sample_header(1, None)
    };
    v.push(vector(
        "V001",
        "Canonical CBOR of a minimal header",
        J::O(vec![("header", header_json(&min))]),
        J::O(vec![("header_hex", hx(&encode_header(&min)))]),
    ));
    let full = sample_header(2, Some(EntryId([0xCD; 32])));
    v.push(vector(
        "V002",
        "Header with every field set, including non-null prev and control_head",
        J::O(vec![("header", header_json(&full))]),
        J::O(vec![("header_hex", hx(&encode_header(&full)))]),
    ));

    // V003: entry id.
    let header_bytes = encode_header(&full);
    let ciphertext: Vec<u8> = (0u8..60).collect();
    let ct_hash = suite.hasher.hash(LABEL_ENTRY_ID, &[&ciphertext]);
    let id = entry_id(&suite.hasher, &header_bytes, &ciphertext);
    v.push(vector(
        "V003",
        "Entry id from header and ciphertext hash",
        J::O(vec![
            ("header_hex", hx(&header_bytes)),
            ("ciphertext_hex", hx(&ciphertext)),
        ]),
        J::O(vec![("ct_hash_hex", hx(&ct_hash)), ("id_hex", hx(&id.0))]),
    ));

    // V004: signature.
    let signer = Ed25519Signer::from_seed([1; 32]);
    let msg = signing_message(&id);
    v.push(vector(
        "V004",
        "Signature over an entry id with a throwaway key",
        J::O(vec![("seed_hex", hx(&[1; 32])), ("id_hex", hx(&id.0))]),
        J::O(vec![
            ("device_id_hex", hx(&signer.device_id().0)),
            ("message_hex", hx(&msg)),
            ("signature_hex", hx(&signer.sign(&msg))),
        ]),
    ));

    // V005: seal and open.
    let nonce = [0x24u8; 24];
    let payload = b"milk 12 litres".to_vec();
    let sealed =
        kibiina_core::crypto::Aead::seal(&suite.aead, &EPOCH_KEY, &nonce, &header_bytes, &payload);
    v.push(vector(
        "V005",
        "Seal and open a payload under a throwaway epoch key",
        J::O(vec![
            ("epoch_key_hex", hx(&EPOCH_KEY)),
            ("nonce_hex", hx(&nonce)),
            ("aad_header_hex", hx(&header_bytes)),
            ("payload_hex", hx(&payload)),
        ]),
        J::O(vec![("sealed_hex", hx(&sealed))]),
    ));

    // V006: two chained entries.
    let mut w = Writer::new(1);
    let e1 = w.write(1_700_000_000_000, "farm.milk_sale", b"first");
    let e2 = w.write(1_700_000_000_500, "farm.milk_sale", b"second");
    v.push(vector(
        "V006",
        "Two entries chained: prev of the second equals the id of the first",
        J::O(vec![
            ("seed_hex", hx(&[1; 32])),
            ("epoch_key_hex", hx(&EPOCH_KEY)),
            ("payloads", J::A(vec![hx(b"first"), hx(b"second")])),
        ]),
        J::O(vec![
            (
                "entries_hex",
                J::A(vec![hx(&encode_entry(&e1)), hx(&encode_entry(&e2))]),
            ),
            ("ids_hex", J::A(vec![hx(&e1.id.0), hx(&e2.id.0)])),
        ]),
    ));

    // V007: hybrid clock.
    v.push(clock_vector());

    // V008 and V009: replay of ten entries from three authors.
    let mut entries = Vec::new();
    for (n, walls) in [
        (1u8, vec![100u64, 100, 140, 190]),
        (2, vec![100, 150, 150]),
        (3, vec![90, 190, 300]),
    ] {
        let mut w = Writer::new(n);
        for (i, wall) in walls.iter().enumerate() {
            entries.push(w.write(*wall, "test.event", format!("a{n}-{i}").as_bytes()));
        }
    }
    let mut log = Log::new(CIRCLE);
    log.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    for e in entries.iter().rev() {
        let _ = log.ingest(&suite.crypto(), &AllowAll, NOW, e.clone());
    }
    for e in &entries {
        let _ = log.ingest(&suite.crypto(), &AllowAll, NOW, e.clone());
    }
    assert_eq!(log.len(), 10);
    let order: Vec<J> = log.replay().iter().map(|e| hx(&e.id.0)).collect();
    let entries_json = J::A(entries.iter().map(|e| hx(&encode_entry(e))).collect());
    v.push(vector(
        "V008",
        "Replay order of ten entries from three authors: by hlc, then author, then seq",
        J::O(vec![("entries_hex", entries_json)]),
        J::O(vec![("order_ids_hex", J::A(order))]),
    ));
    v.push(vector(
        "V009",
        "State hash over the ids of V008 in replay order",
        J::O(vec![
            ("vector", s("V008")),
            ("label", s("circle/v0/state-hash")),
        ]),
        J::O(vec![("state_hash_hex", hx(&log.state_hash(&suite.hasher)))]),
    ));

    // V011 to V013: strict decoding of headers.
    let mut b = encode_header(&min);
    b.splice(0..1, [0x98, 0x0b]);
    v.push(header_negative(
        "V011",
        "Non-canonical encoding of V001: the array length 11 written in two bytes",
        &b,
        "BadEncoding",
    ));
    let mut b = encode_header(&min);
    b[1] = 2;
    v.push(header_negative(
        "V012",
        "Unknown format version (2). Format 0 had no suite ids and is not read either",
        &b,
        "UnknownVersion",
    ));
    let long = Header {
        kind: "k".repeat(65),
        ..min.clone()
    };
    v.push(header_negative(
        "V013",
        "Oversize kind (65 bytes, limit 64)",
        &encode_header(&long),
        "BadEncoding",
    ));

    // V014 to V020: ingest checks.
    let mut a = Writer::new(1);
    let a1 = a.write(1_700_000_000_000, "test.event", b"one");
    let a2 = a.write(1_700_000_000_001, "test.event", b"two");
    let a3 = a.write(1_700_000_000_002, "test.event", b"three");
    v.push(negative_entry(
        "V014",
        "Wrong circle id: valid entry offered to another circle",
        CircleId([0xEE; 32]),
        &[],
        &a1,
    ));

    let mut stale = a2.clone();
    stale.header.seq = 3;
    v.push(negative_entry(
        "V015",
        "Changed seq after signing: the derived id changes, so the signature no longer fits",
        CIRCLE,
        &[&a1],
        &stale,
    ));

    let mut other = a2.clone();
    other.signature = Ed25519Signer::from_seed([9; 32]).sign(&signing_message(&other.id));
    v.push(negative_entry(
        "V016",
        "Signature made by another key",
        CIRCLE,
        &[&a1],
        &other,
    ));

    v.push(negative_entry(
        "V017",
        "Gap in seq: seq 3 arrives after seq 1",
        CIRCLE,
        &[&a1],
        &a3,
    ));

    let mut twin = Writer::new(1);
    let t1 = twin.write(1_700_000_000_000, "test.event", b"other contents");
    v.push(negative_entry(
        "V018",
        "Two entries at the same seq with different ids: fork, both kept",
        CIRCLE,
        &[&a1],
        &t1,
    ));

    let mut flipped = a1.clone();
    let last = flipped.ciphertext.len() - 1;
    flipped.ciphertext[last] ^= 1;
    let aw = Writer::new(1);
    resign(&aw, &mut flipped);
    v.push(unopened_entry(
        "V019",
        "Flipped bit in the ciphertext, id and signature recomputed: kept, never opened",
        CIRCLE,
        &[],
        &flipped,
    ));

    let mut moved = a1.clone();
    moved.header.kind = "test.other".into();
    resign(&aw, &mut moved);
    v.push(unopened_entry(
        "V020",
        "Header changed but ciphertext kept: the header is the associated data, so it is kept and never opened",
        CIRCLE,
        &[],
        &moved,
    ));

    v.extend(membership_vectors());
    v.extend(suite_vectors());
    v.push(pq_checkpoint_vector());
    v.push(recovery_vector());
    v.push(key_drop_vector());
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn header_json(h: &Header) -> J {
    J::O(vec![
        ("v", J::N(1)),
        ("circle_hex", hx(&h.circle.0)),
        ("author_hex", hx(&h.author.0)),
        ("seq", J::N(h.seq)),
        ("prev_hex", h.prev.map_or(J::Null, |p| hx(&p.0))),
        ("epoch", J::N(u64::from(h.epoch.0))),
        (
            "class",
            s(if h.class == EntryClass::Control {
                "control"
            } else {
                "data"
            }),
        ),
        ("hlc_wall_ms", J::N(h.hlc.wall_ms)),
        ("hlc_counter", J::N(u64::from(h.hlc.counter))),
        (
            "control_head_hex",
            h.control_head.map_or(J::Null, |p| hx(&p.0)),
        ),
        ("kind", s(&h.kind)),
        ("schema", J::N(u64::from(h.schema))),
    ])
}

fn header_negative(id: &str, purpose: &str, bytes: &[u8], want: &str) -> (String, String) {
    let e = kibiina_core::codec::decode_header(bytes).unwrap_err();
    assert_eq!(err_name(&e), want);
    vector(
        id,
        purpose,
        J::O(vec![("header_hex", hx(bytes))]),
        J::O(vec![
            ("accepted", s("false")),
            ("error", s(want)),
            ("check", J::N(1)),
        ]),
    )
}

fn clock_vector() -> (String, String) {
    // (op, wall, remote wall, remote counter)
    let steps: [(&str, u64, u64, u32); 7] = [
        ("tick", 100, 0, 0),
        ("tick", 100, 0, 0),
        ("tick", 40, 0, 0),
        ("tick", 101, 0, 0),
        ("observe", 101, 150, 7),
        ("observe", 101, 101 + 24 * 3600 * 1000 + 1, 0),
        ("tick", 102, 0, 0),
    ];
    let mut c = HlcClock::new();
    let mut inputs = Vec::new();
    let mut outs = Vec::new();
    for (op, wall, rw, rc) in steps {
        let mut step = vec![("op", s(op)), ("wall_ms", J::N(wall))];
        let mut out = Vec::new();
        if op == "tick" {
            let h = c.tick(wall);
            out.push(("wall_ms", J::N(h.wall_ms)));
            out.push(("counter", J::N(u64::from(h.counter))));
        } else {
            step.push(("remote_wall_ms", J::N(rw)));
            step.push(("remote_counter", J::N(u64::from(rc))));
            let suspect = c.observe(
                wall,
                Hlc {
                    wall_ms: rw,
                    counter: rc,
                },
            );
            out.push(("suspect", s(if suspect { "true" } else { "false" })));
            out.push(("last_wall_ms", J::N(c.last().wall_ms)));
            out.push(("last_counter", J::N(u64::from(c.last().counter))));
        }
        inputs.push(J::O(step));
        outs.push(J::O(out));
    }
    vector(
        "V007",
        "Hybrid clock steps: normal, equal wall time, backward wall time, a near stamp, a stamp over 24 hours ahead",
        J::O(vec![("steps", J::A(inputs))]),
        J::O(vec![("results", J::A(outs))]),
    )
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/vectors")
}

#[test]
fn committed_vectors_match_the_implementation() {
    let write = std::env::var_os("KIBIINA_WRITE_VECTORS").is_some();
    for (id, text) in all_vectors() {
        let path = dir().join(format!("{id}.json"));
        if write {
            std::fs::write(&path, &text).unwrap();
        } else {
            let on_disk = std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("{id}: missing. Run with KIBIINA_WRITE_VECTORS=1"));
            assert_eq!(on_disk, text, "{id} differs from the implementation");
        }
    }
}

#[test]
fn device_ids_in_vectors_are_the_keys_they_claim() {
    // Guards the fixtures: seed 1 is the author used throughout.
    assert_eq!(
        Ed25519Signer::from_seed([1; 32]).device_id(),
        sample_header(1, None).author
    );
    let _ = DeviceId([0; 32]);
}

fn membership_vectors() -> Vec<(String, String)> {
    use kibiina_core::circle::Circle;
    use kibiina_core::membership::{Control, Status};
    use kibiina_core::role::Role;
    use kibiina_core::seal::{circle_id_of, seal_entry};

    let suite = Suite::default();
    let d = |n: u8| DeviceId([n; 32]);
    let mut out = Vec::new();

    // V021: every control payload, byte for byte.
    let payloads = [
        Control::Create {
            tag: "farm".into(),
            creator_agreement: key(1),
            recovery: d(2),
            recovery_agreement: key(3),
            sealed_keys: vec![(d(4), vec![9; 8])],
        },
        Control::Add {
            device: d(5),
            agreement: key2(6),
            role: Role::Contributor,
            label: "phone".into(),
            allowed_kinds: vec!["farm.old_record".into()],
            sealed_keys: vec![(Epoch(0), vec![7; 8])],
            checks: Vec::new(),
        },
        Control::Remove {
            device: d(5),
            pin: 7,
            new_epoch: Epoch(1),
        },
        Control::Pin {
            device: d(5),
            pin: 9,
            reason: "checked".into(),
        },
        Control::RoleChange {
            device: d(5),
            role: Role::Reader,
            allowed_kinds: vec![],
            pin: 3,
        },
        Control::Rotate {
            new_epoch: Epoch(1),
            sealed_keys: vec![(d(4), vec![1; 8])],
            check: None,
        },
        Control::StoreConfig {
            sealed: vec![1, 2, 3],
        },
        Control::RecoveryReplace {
            device: d(8),
            agreement: key(9),
            pin: 4,
        },
        Control::Carry {
            device: d(5),
            sealed_keys: vec![(Epoch(1), vec![2; 8]), (Epoch(2), vec![3; 8])],
            checks: Vec::new(),
        },
    ];
    let sealed_by_dev = |v: &Vec<(DeviceId, Vec<u8>)>| {
        J::A(
            v.iter()
                .map(|(d, b)| J::O(vec![("device_hex", hx(&d.0)), ("sealed_hex", hx(b))]))
                .collect(),
        )
    };
    let kinds_json = |v: &Vec<String>| J::A(v.iter().map(|k| s(k)).collect());
    let inputs = J::A(
        payloads
            .iter()
            .map(|c| match c {
                Control::Create {
                    tag,
                    creator_agreement,
                    recovery,
                    recovery_agreement,
                    sealed_keys,
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("tag", s(tag)),
                    ("creator_agreement_hex", hx(creator_agreement)),
                    ("recovery_hex", hx(&recovery.0)),
                    ("recovery_agreement_hex", hx(recovery_agreement)),
                    ("sealed_keys", sealed_by_dev(sealed_keys)),
                ]),
                Control::Add {
                    device,
                    agreement,
                    role,
                    label,
                    allowed_kinds,
                    sealed_keys,
                    ..
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    ("agreement_hex", hx(agreement)),
                    ("role", s(role.as_str())),
                    ("label", s(label)),
                    ("allowed_kinds", kinds_json(allowed_kinds)),
                    (
                        "sealed_keys",
                        J::A(
                            sealed_keys
                                .iter()
                                .map(|(e, b)| {
                                    J::O(vec![
                                        ("epoch", J::N(u64::from(e.0))),
                                        ("sealed_hex", hx(b)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
                Control::Remove {
                    device,
                    pin,
                    new_epoch,
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    ("pin", J::N(*pin)),
                    ("new_epoch", J::N(u64::from(new_epoch.0))),
                ]),
                Control::Pin {
                    device,
                    pin,
                    reason,
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    ("pin", J::N(*pin)),
                    ("reason", s(reason)),
                ]),
                Control::RoleChange {
                    device,
                    role,
                    allowed_kinds,
                    pin,
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    ("role", s(role.as_str())),
                    ("allowed_kinds", kinds_json(allowed_kinds)),
                    ("pin", J::N(*pin)),
                ]),
                Control::Rotate {
                    new_epoch,
                    sealed_keys,
                    ..
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("new_epoch", J::N(u64::from(new_epoch.0))),
                    ("sealed_keys", sealed_by_dev(sealed_keys)),
                ]),
                Control::StoreConfig { sealed } => {
                    J::O(vec![("kind", s(c.kind())), ("sealed_hex", hx(sealed))])
                }
                Control::RecoveryReplace {
                    device,
                    agreement,
                    pin,
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    ("agreement_hex", hx(agreement)),
                    ("pin", J::N(*pin)),
                ]),
                Control::Carry {
                    device,
                    sealed_keys,
                    ..
                } => J::O(vec![
                    ("kind", s(c.kind())),
                    ("device_hex", hx(&device.0)),
                    (
                        "sealed_keys",
                        J::A(
                            sealed_keys
                                .iter()
                                .map(|(e, b)| {
                                    J::O(vec![
                                        ("epoch", J::N(u64::from(e.0))),
                                        ("sealed_hex", hx(b)),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                ]),
            })
            .collect(),
    );
    out.push(vector("V021", "Control payloads for every control kind, canonical CBOR arrays in the field order of the spec",
        J::O(vec![("payloads", inputs)]),
        J::O(vec![("payload_hex", J::A(payloads.iter().map(|c| hx(&c.encode())).collect()))])));

    // V022: the circle id is the hash of the genesis entry id.
    let gid = EntryId([0x77; 32]);
    out.push(vector(
        "V022",
        "Circle id from the genesis entry id under circle/v0/circle-id",
        J::O(vec![("genesis_id_hex", hx(&gid.0))]),
        J::O(vec![(
            "circle_id_hex",
            hx(&circle_id_of(&suite.hasher, &gid).0),
        )]),
    ));

    // V023: a small membership story and the verdict on each entry.
    let ent = TestEntropy::new(23);
    let mut owner = Ed25519Signer::from_seed([1; 32]);
    let recovery = Ed25519Signer::from_seed([2; 32]);
    let writer = Ed25519Signer::from_seed([3; 32]);
    let mut seqs = [0u64; 3];
    let mut prevs: [Option<EntryId>; 3] = [None; 3];
    let mut wall = 1_700_000_000_000u64;
    let mut mk = |who: usize,
                  signer: &Ed25519Signer,
                  circle: CircleId,
                  class: EntryClass,
                  kind: &str,
                  payload: &[u8],
                  head: Option<EntryId>|
     -> Entry {
        seqs[who] += 1;
        wall += 10;
        let header = Header {
            circle,
            author: signer.device_id(),
            seq: seqs[who],
            prev: prevs[who],
            epoch: Epoch(0),
            class,
            hlc: Hlc {
                wall_ms: wall,
                counter: 0,
            },
            control_head: head,
            kind: kind.into(),
            schema: 1,
        };
        let e = seal_entry(
            &suite.hasher,
            signer,
            &suite.aead,
            &ent,
            &EPOCH_KEY,
            header,
            payload,
        )
        .unwrap();
        prevs[who] = Some(e.id);
        e
    };
    let create = Control::Create {
        tag: "farm".into(),
        creator_agreement: key(0xA1),
        recovery: recovery.device_id(),
        recovery_agreement: key(0xA2),
        sealed_keys: vec![],
    };
    let genesis = mk(
        0,
        &owner,
        CircleId([0; 32]),
        EntryClass::Control,
        create.kind(),
        &create.encode(),
        None,
    );
    let circle = circle_id_of(&suite.hasher, &genesis.id);
    let add = Control::Add {
        device: writer.device_id(),
        agreement: key(0xA3),
        role: Role::Writer,
        label: "farm iPad".into(),
        allowed_kinds: vec![],
        sealed_keys: vec![],
        checks: Vec::new(),
    };
    let add_e = mk(
        0,
        &owner,
        circle,
        EntryClass::Control,
        add.kind(),
        &add.encode(),
        Some(genesis.id),
    );
    let sale1 = mk(
        2,
        &writer,
        circle,
        EntryClass::Data,
        "farm.milk_sale",
        b"1",
        Some(add_e.id),
    );
    let remove = Control::Remove {
        device: writer.device_id(),
        pin: 1,
        new_epoch: Epoch(1),
    };
    let rm_e = mk(
        0,
        &owner,
        circle,
        EntryClass::Control,
        remove.kind(),
        &remove.encode(),
        Some(add_e.id),
    );
    let sale2 = mk(
        2,
        &writer,
        circle,
        EntryClass::Data,
        "farm.milk_sale",
        b"2",
        Some(genesis.id),
    );
    let story = [&genesis, &add_e, &sale1, &rm_e, &sale2];
    owner = Ed25519Signer::from_seed([1; 32]);
    let _ = &owner;
    let mut c = Circle::new(circle);
    c.add_epoch_key(&suite.aead, Epoch(0), EPOCH_KEY);
    for e in story {
        c.ingest(&suite.crypto(), NOW, e.clone()).unwrap();
    }
    let verdicts: Vec<J> = story
        .iter()
        .map(|e| match c.status(&e.id).unwrap() {
            Status::Valid => s("valid"),
            Status::Invalid(_) => s("invalid"),
            Status::Pending(_) => s("pending"),
        })
        .collect();
    out.push(vector("V023", "Membership verdicts: genesis, add, a write within the pin, a removal with pin 1, a backdated write above the pin. Checked by the Rust code only so far",
        J::O(vec![
            ("circle_id_hex", hx(&circle.0)),
            ("epoch_key_hex", hx(&EPOCH_KEY)),
            ("entries_hex", J::A(story.iter().map(|e| hx(&encode_entry(e))).collect())),
        ]),
        J::O(vec![("verdicts", J::A(verdicts)), ("state_hash_hex", hx(&c.state_hash(&suite.hasher)))])));
    out
}

/// V024: the recovery phrase and the keys it gives. At the production settings,
/// so the vector also pins the Argon2id cost.
/// V025 and V026: suite ids on keys and on sealed boxes (ADR-0019).
fn suite_vectors() -> Vec<(String, String)> {
    use kibiina_core::cbor::Enc;
    use kibiina_core::crypto::KeyAgreement;
    use kibiina_core::membership::Control;

    let suite = Suite::default();
    let mut out = Vec::new();

    // V025: a control payload whose agreement key names an unknown suite, has
    // the wrong length for its suite, or has no suite byte, is rejected.
    let device = [8u8; 32];
    let payload = |agreement: &[u8]| {
        let mut e = Enc::new();
        e.array(3).bytes(&device).bytes(agreement).uint(4);
        e.finish()
    };
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("suite 1, 33 bytes", payload(&key(9)), "accepted"),
        ("suite 2, 1217 bytes", payload(&key2(9)), "accepted"),
        (
            "unknown suite 9",
            payload(&[&[9u8][..], &[9u8; 32]].concat()),
            "UnknownSuite",
        ),
        (
            "suite 0",
            payload(&[&[0u8][..], &[9u8; 32]].concat()),
            "UnknownSuite",
        ),
        (
            "no suite byte, a bare 32 byte key that starts with 1",
            payload(&[1u8; 32]),
            "BadEncoding",
        ),
        (
            "suite 2 but only 33 bytes",
            payload(&[&[2u8][..], &[9u8; 32]].concat()),
            "BadEncoding",
        ),
        (
            "suite 1 but 1217 bytes",
            payload(&[&[1u8][..], &[9u8; 1216]].concat()),
            "BadEncoding",
        ),
        ("empty", payload(&[]), "BadEncoding"),
    ];
    let mut inputs = Vec::new();
    let mut verdicts = Vec::new();
    for (why, bytes, want) in &cases {
        let got = Control::decode("recovery.replace", bytes);
        match &got {
            Ok(_) => assert_eq!(*want, "accepted", "{why}"),
            Err(e) => assert_eq!(err_name(e), *want, "{why}"),
        }
        verdicts.push(s(want));
        inputs.push(J::O(vec![("why", s(why)), ("payload_hex", hx(bytes))]));
    }
    out.push(vector(
        "V025",
        "A recovery.replace payload: the agreement key starts with a suite byte and must have that suite's length (suite 1: 33 bytes, suite 2: 1217). Unknown suites, wrong lengths and the old suite-less form are rejected. The key itself is not checked at decode",
        J::O(vec![("kind", s("recovery.replace")), ("cases", J::A(inputs))]),
        J::O(vec![("verdicts", J::A(verdicts))]),
    ));

    // V026: a sealed box starts with the suite byte. Throwaway secret.
    let secret = [0x26u8; 32];
    let mut boxes = Vec::new();
    let mut expect = Vec::new();
    for (suite_no, seed) in [(1u8, 26u64), (2u8, 27u64)] {
        let public = suite.boxes.agreement_public_in(&secret, suite_no).unwrap();
        let sealed = suite
            .boxes
            .seal_to(&public, b"epoch key", &TestEntropy::new(seed))
            .unwrap();
        assert_eq!(sealed[0], suite_no);
        assert_eq!(
            suite.boxes.open_sealed(&secret, &sealed).as_deref(),
            Some(&b"epoch key"[..])
        );
        let mut bad = sealed.clone();
        bad[0] = 9;
        assert!(suite.boxes.open_sealed(&secret, &bad).is_none());
        boxes.push(J::O(vec![
            ("suite", J::N(u64::from(suite_no))),
            ("agreement_public_hex", hx(&public)),
            ("sealed_hex", hx(&sealed)),
            ("sealed_unknown_suite_hex", hx(&bad)),
        ]));
        expect.push(J::O(vec![
            ("suite", J::N(u64::from(suite_no))),
            ("sealed_len", J::N(sealed.len() as u64)),
        ]));
    }
    out.push(vector(
        "V026",
        "A sealed box starts with a suite byte (1 = X25519 sealed box, 2 = X-Wing hybrid with XChaCha20-Poly1305). A box with another first byte never opens. The same throwaway secret serves both suites. Suite 2 is 1 + 1088 + 32 + 24 + plaintext + 16 bytes",
        J::O(vec![
            ("agreement_secret_hex", hx(&secret)),
            ("boxes", J::A(boxes)),
        ]),
        J::O(vec![
            ("plaintext_hex", hx(b"epoch key")),
            ("unknown_suite_opens", s("false")),
            ("boxes", J::A(expect)),
        ]),
    ));
    out
}

/// V028: the second, post-quantum signature of a checkpoint (spec 08, ADR-0019).
fn pq_checkpoint_vector() -> (String, String) {
    use kibiina_core::crypto::Hasher;
    use kibiina_crypto::pq_sign;

    const LABEL: &str = "circle/v0/checkpoint";
    let suite = Suite::default();
    let signing_seed = [0x28u8; 32];
    let signer = Ed25519Signer::from_seed(signing_seed).device_id();
    let (circle, moment_ms, count, root) =
        ([0xC1u8; 32], 1_700_000_000_000u64, 42u64, [0x52u8; 32]);
    let statement = suite.hasher.hash(
        LABEL,
        &[
            b"statement",
            &circle,
            &moment_ms.to_be_bytes(),
            &count.to_be_bytes(),
            &root,
        ],
    );
    let pq_suite = 1u64;
    let message = suite.hasher.hash(
        LABEL,
        &[
            b"pq-statement",
            &statement,
            &signer.0,
            &pq_suite.to_be_bytes(),
        ],
    );
    let public = pq_sign::public_from_signing_seed(&signing_seed);
    let signature = pq_sign::sign(&signing_seed, &message, &TestEntropy::new(28)).unwrap();
    assert!(pq_sign::verify(&public, &message, &signature));
    let mut other = message;
    other[0] ^= 1;
    assert!(!pq_sign::verify(&public, &other, &signature));
    vector(
        "V028",
        "The post-quantum signature of a checkpoint: ML-DSA-65 (FIPS 204) over H(checkpoint, pq-statement, statement, signer, suite), context string kibiina/v0/checkpoint. The key is made from H(circle/v0/checkpoint-pq-seed, signing seed). The signature uses a fixed hedge here, so the file is stable. A reader must accept it, and reject it for any changed message",
        J::O(vec![
            ("signing_seed_hex", hx(&signing_seed)),
            ("circle_hex", hx(&circle)),
            ("moment_ms", J::N(moment_ms)),
            ("count", J::N(count)),
            ("root_hex", hx(&root)),
            ("pq_suite", J::N(pq_suite)),
            ("context", s("kibiina/v0/checkpoint")),
        ]),
        J::O(vec![
            ("signer_hex", hx(&signer.0)),
            ("statement_hex", hx(&statement)),
            ("pq_message_hex", hx(&message)),
            (
                "pq_seed_hex",
                hx(&suite.hasher.hash(pq_sign::LABEL_SEED, &[&signing_seed])),
            ),
            ("pq_public_hex", hx(&public)),
            (
                "pq_fingerprint_hex",
                hx(&suite.hasher.hash(LABEL, &[b"pq-key", &public])),
            ),
            ("pq_signature_hex", hx(&signature)),
            ("verifies", s("true")),
            ("verifies_changed_message", s("false")),
        ]),
    )
}

fn recovery_vector() -> (String, String) {
    use kibiina_core::crypto::KeyAgreement;
    use kibiina_crypto::recovery::{PRODUCTION, derive};
    let entropy = [
        0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x10, 0x32, 0x54,
    ];
    let phrase = kibiina_backup::words::canonical(&entropy);
    let k = derive(&entropy, PRODUCTION);
    let suite = Suite::default();
    let public = suite.boxes.agreement_public(&k.agreement_secret);
    vector(
        "V024",
        "Recovery phrase to recovery keys: eight words, Argon2id (64 MiB, 3 passes, 1 lane, salt is the label), HKDF-SHA256 with two info labels. Throwaway phrase",
        J::O(vec![
            ("entropy_hex", hx(&entropy)),
            ("phrase", s(&phrase)),
            ("argon2_m_kib", J::N(u64::from(PRODUCTION.m_kib))),
            ("argon2_t", J::N(u64::from(PRODUCTION.t))),
            ("argon2_p", J::N(u64::from(PRODUCTION.p))),
        ]),
        J::O(vec![
            ("signing_seed_hex", hx(&k.signing_seed)),
            ("agreement_secret_hex", hx(&k.agreement_secret)),
            (
                "device_id_hex",
                hx(&Ed25519Signer::from_seed(k.signing_seed).device_id().0),
            ),
            ("agreement_public_hex", hx(&public)),
            (
                "recovery_tag",
                s(&hex::encode(
                    &suite.hasher.hash("circle/v0/recovery-locate", &[&public])[..16],
                )),
            ),
        ]),
    )
}
