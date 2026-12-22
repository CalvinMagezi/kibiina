//! S56: parser fuzz. Every parser that reads bytes or text from outside gets
//! random input and damaged copies of valid input. None may panic or hang.
//!
//! The default is 100,000 inputs per parser so the gates stay quick. The plan
//! asks for one million: `KIBIINA_FUZZ_ITERS=1000000 cargo test -p kibiina-node
//! --test fuzz --release`. Inputs are deterministic from a seed, so a failure
//! replays exactly.

use kibiina_core::cbor::Dec;
use kibiina_core::codec::{decode_entry, decode_header, encode_entry, encode_header};
use kibiina_core::crypto::Aead;
use kibiina_core::entry::EntryClass;
use kibiina_core::membership::{
    Control, KIND_ADD, KIND_CREATE, KIND_PIN, KIND_REMOVE, KIND_ROLE, KIND_ROTATE, KIND_STORE,
};
use kibiina_core::role::Role;
use kibiina_crypto::Suite;
use kibiina_node::bundle::{decode_bundle, encode_bundle};
use kibiina_node::checkpoint::{Checkpoint, verify};
use kibiina_node::code::{Invite, JoinRequest, base32_decode};
use kibiina_sync::{
    BlindStore, MemBlindStore, SegmentName, decode_segment, parse_segment, push, validate_name,
};
use kibiina_testkit::{TestEntropy, epoch_key, fixture};

/// A well-formed suite 1 key made of one repeated byte. Not a real key.
fn key(b: u8) -> Vec<u8> {
    [&[1u8][..], &[b; 32]].concat()
}

fn iters() -> u64 {
    std::env::var("KIBIINA_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000)
}

/// A random input: pure noise, or a damaged copy of a valid sample.
fn input(rng: &TestEntropy, seeds: &[Vec<u8>]) -> Vec<u8> {
    let r = rng.next_u64();
    if seeds.is_empty() || r % 3 == 0 {
        let len = (rng.next_u64() % 300) as usize;
        return (0..len).map(|_| rng.next_u64() as u8).collect();
    }
    let mut b = seeds[(rng.next_u64() % seeds.len() as u64) as usize].clone();
    for _ in 0..=(rng.next_u64() % 4) {
        if b.is_empty() {
            break;
        }
        let at = (rng.next_u64() % b.len() as u64) as usize;
        match rng.next_u64() % 5 {
            0 => b[at] ^= 1 << (rng.next_u64() % 8),
            1 => b.truncate(at),
            2 => b.insert(at, rng.next_u64() as u8),
            3 => {
                b.remove(at);
            }
            _ => b[at] = rng.next_u64() as u8,
        }
    }
    b
}

fn as_text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn no_parser_panics_on_random_or_damaged_input() {
    let suite = Suite::default();
    let n = iters();

    // Valid samples to damage.
    let mut f = fixture();
    let head = f.head;
    let mut entries = vec![f.genesis.clone()];
    for i in 0..3 {
        entries.push(f.owner.entry(
            f.circle,
            EntryClass::Data,
            "farm.note",
            format!("hello {i}").as_bytes(),
            0,
            Some(head),
        ));
    }
    let entry_bytes: Vec<Vec<u8>> = entries.iter().map(encode_entry).collect();
    let header_bytes: Vec<Vec<u8>> = entries.iter().map(|e| encode_header(&e.header)).collect();
    let d = |n: u8| kibiina_core::ids::DeviceId([n; 32]);
    let controls = [
        Control::Create {
            tag: "farm".into(),
            creator_agreement: key(1),
            recovery: d(2),
            recovery_agreement: key(3),
            sealed_keys: vec![(d(4), vec![9; 8])],
        },
        Control::Add {
            device: d(5),
            agreement: key(6),
            role: Role::Contributor,
            label: "phone".into(),
            allowed_kinds: vec!["farm.old".into()],
            sealed_keys: vec![(kibiina_core::ids::Epoch(0), vec![7; 8])],
            checks: Vec::new(),
        },
        Control::Remove {
            device: d(5),
            pin: 7,
            new_epoch: kibiina_core::ids::Epoch(1),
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
            new_epoch: kibiina_core::ids::Epoch(1),
            sealed_keys: vec![(d(4), vec![1; 8])],
            check: None,
        },
        Control::StoreConfig {
            sealed: vec![1, 2, 3],
        },
    ];
    let control_bytes: Vec<Vec<u8>> = controls.iter().map(Control::encode).collect();
    let kinds = [
        KIND_CREATE,
        KIND_ADD,
        KIND_REMOVE,
        KIND_PIN,
        KIND_ROLE,
        KIND_ROTATE,
        KIND_STORE,
    ];

    // A real segment, opened, so its inside can be fuzzed without the key.
    let mut c = f.replica();
    for e in &entries {
        c.ingest(&suite.crypto(), 1, e.clone()).unwrap();
    }
    let mem = MemBlindStore::new();
    let keys = [(kibiina_core::ids::Epoch(0), epoch_key(0))]
        .into_iter()
        .collect();
    push(
        &c,
        &f.owner.id(),
        &mem,
        &keys,
        &suite.crypto(),
        &TestEntropy::new(1),
    )
    .unwrap();
    let seg_name_text = mem.names()[0].clone();
    let seg_name = SegmentName::parse(&seg_name_text).unwrap();
    let sealed = mem.get(&seg_name_text).unwrap().unwrap();
    let nonce: [u8; 24] = sealed[..24].try_into().unwrap();
    let plain = suite
        .aead
        .open(
            &epoch_key(0),
            &nonce,
            seg_name_text.as_bytes(),
            &sealed[24..],
        )
        .unwrap();
    assert!(
        parse_segment(&plain, &seg_name, &suite.hasher).is_ok(),
        "the seed is valid"
    );
    let bundle = encode_bundle(&vec![(seg_name_text.clone(), sealed.clone())]);
    let req = JoinRequest {
        device: d(1),
        agreement: key(2),
        label: "farm iPad".into(),
    }
    .to_code(&suite.hasher);
    let inv = Invite {
        circle: kibiina_core::ids::CircleId([3; 32]),
        tag: "farm".into(),
        sealed_keys: vec![(kibiina_core::ids::Epoch(0), vec![9; 80])],
    }
    .to_code(&suite.hasher);

    // A real checkpoint and proof to damage.
    let cp = Checkpoint {
        circle: f.circle,
        moment_ms: 1,
        count: 4,
        root: [3; 32],
        signer: f.owner.id(),
        signature: vec![5; 64],
        pq: None,
    };
    let cp_code = cp.to_code();
    let proof_seed = vec![0x82, 0x80, 0x80];

    let rng = TestEntropy::new(0xF022);
    for _ in 0..n {
        let b = input(&rng, &entry_bytes);
        let _ = decode_entry(&b, &suite.hasher);
        let b = input(&rng, &header_bytes);
        let _ = decode_header(&b);
        let b = input(&rng, &control_bytes);
        for k in kinds {
            let _ = Control::decode(k, &b);
        }
        let b = input(&rng, std::slice::from_ref(&plain));
        let _ = parse_segment(&b, &seg_name, &suite.hasher);
        let b = input(&rng, std::slice::from_ref(&sealed));
        let _ = decode_segment(&b, &seg_name, &epoch_key(0), &suite.aead, &suite.hasher);
        let b = input(&rng, std::slice::from_ref(&bundle));
        let _ = decode_bundle(&b);
        let t = as_text(&input(
            &rng,
            &[
                req.clone().into_bytes(),
                inv.clone().into_bytes(),
                cp_code.clone().into_bytes(),
            ],
        ));
        let _ = JoinRequest::from_code(&suite.hasher, &t);
        let _ = Invite::from_code(&suite.hasher, &t);
        let _ = base32_decode(&t);
        let _ = Checkpoint::from_code(&t);
        let _ = kibiina_backup::words::decode(&t);
        let t = as_text(&input(&rng, &[seg_name_text.clone().into_bytes()]));
        let _ = SegmentName::parse(&t);
        let _ = validate_name(&t);
        // The CBOR reader itself, every primitive, on whatever came.
        let b = input(&rng, std::slice::from_ref(&proof_seed));
        let _ = verify(&cp, &b);
        let b = input(&rng, &entry_bytes);
        let mut dec = Dec::new(&b);
        let _ = dec.array();
        let _ = dec.uint();
        let _ = dec.bytes(64);
        let _ = dec.text(64);
        let _ = dec.map();
        let _ = dec.null();
        let _ = dec.end();
    }
}

/// A hostile length must be refused before anything is allocated for it.
#[test]
fn huge_claimed_lengths_are_refused_without_allocating() {
    let suite = Suite::default();
    // A byte string that claims 4 GiB, and arrays that claim billions of items.
    let big_bytes = [0x5b, 0, 0, 0, 1, 0, 0, 0, 0, 1, 2, 3];
    let big_array = [0x9b, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    assert!(decode_entry(&big_bytes, &suite.hasher).is_err());
    assert!(decode_entry(&big_array, &suite.hasher).is_err());
    assert!(decode_header(&big_array).is_err());
    for k in [KIND_CREATE, KIND_ADD, KIND_ROTATE, KIND_ROLE] {
        assert!(Control::decode(k, &big_array).is_err());
    }
    let mut bundle = b"KIBIINA-BUNDLE\x00\x01".to_vec();
    bundle.extend_from_slice(&big_array);
    assert!(decode_bundle(&bundle).is_err());
    let name = SegmentName::parse(
        "0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000001.seg",
    )
    .unwrap();
    assert!(parse_segment(&big_array, &name, &suite.hasher).is_err());
}
