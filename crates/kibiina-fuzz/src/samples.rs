//! Valid inputs for every target, made the same way every time. They seed the
//! fuzzers and the property tests, which then damage them. `dump_seeds` writes
//! them as small hex files (`seeds/<target>/<name>.hex`) so a fresh clone has a
//! starting corpus without any binary file in the repository.

use std::path::Path;

use kibiina_core::cbor::Enc;
use kibiina_core::codec::{encode_entry, encode_header};
use kibiina_core::crypto::{Aead, Hasher};
use kibiina_core::entry::EntryClass;
use kibiina_core::ids::{CircleId, DeviceId, EntryId, Epoch};
use kibiina_core::membership::Control;
use kibiina_core::role::Role;
use kibiina_core::seal::LABEL_ENTRY_ID;
use kibiina_crypto::Suite;
use kibiina_net::pair::Msg;
use kibiina_node::app::Choice;
use kibiina_node::app::{KeyChange, PackInput, ReleaseKey, SpareKey, pack};
use kibiina_node::blob::seal_blob;
use kibiina_node::bundle::encode_bundle;
use kibiina_node::checkpoint::Checkpoint;
use kibiina_node::code::{Invite, JoinRequest};
use kibiina_sync::{BlindStore, MemBlindStore, SegmentName, push};
use kibiina_testkit::{TestEntropy, epoch_key, fixture};

use crate::targets::wrapped;

/// One starting input for one target.
#[derive(Debug, Clone)]
pub struct Sample {
    pub target: &'static str,
    pub name: String,
    pub bytes: Vec<u8>,
}

fn s(target: &'static str, name: &str, bytes: Vec<u8>) -> Sample {
    Sample {
        target,
        name: name.into(),
        bytes,
    }
}

/// A device's public agreement key in the newest suite, as the format carries it.
fn agreement(n: u8) -> Vec<u8> {
    kibiina_testkit::Dev::new(n).agreement
}

fn did(n: u8) -> DeviceId {
    DeviceId([n; 32])
}

/// Every control payload, with its kind byte in front (the `control` layout).
fn controls() -> Vec<(&'static str, Vec<u8>)> {
    let list = [
        (
            0u8,
            Control::Create {
                tag: "farm".into(),
                creator_agreement: agreement(1),
                recovery: did(2),
                recovery_agreement: agreement(3),
                sealed_keys: vec![(did(4), vec![9; 8])],
            },
        ),
        (
            1,
            Control::Add {
                device: did(5),
                agreement: agreement(6),
                role: Role::Contributor,
                label: "phone".into(),
                allowed_kinds: vec!["farm.old".into()],
                sealed_keys: vec![(Epoch(0), vec![7; 8])],
                checks: Vec::new(),
            },
        ),
        (
            2,
            Control::Remove {
                device: did(5),
                pin: 7,
                new_epoch: Epoch(1),
            },
        ),
        (
            3,
            Control::Pin {
                device: did(5),
                pin: 9,
                reason: "checked".into(),
            },
        ),
        (
            4,
            Control::RoleChange {
                device: did(5),
                role: Role::Reader,
                allowed_kinds: vec![],
                pin: 3,
            },
        ),
        (
            5,
            Control::Rotate {
                new_epoch: Epoch(1),
                sealed_keys: vec![(did(4), vec![1; 8])],
                check: None,
            },
        ),
        (
            6,
            Control::StoreConfig {
                sealed: vec![1, 2, 3],
            },
        ),
        (
            7,
            Control::RecoveryReplace {
                device: did(8),
                agreement: agreement(9),
                pin: 4,
            },
        ),
        (
            8,
            Control::Carry {
                device: did(5),
                sealed_keys: vec![(Epoch(1), vec![2; 8]), (Epoch(2), vec![3; 8])],
                checks: Vec::new(),
            },
        ),
    ];
    list.into_iter()
        .map(|(k, c)| {
            let mut b = vec![k];
            b.extend(c.encode());
            (c.kind(), b)
        })
        .collect()
}

/// A proof for a checkpoint of one author at seq 1, with two newer entries.
fn proof_bytes() -> Vec<u8> {
    let suite = Suite::default();
    let mut f = fixture();
    let genesis = f.genesis.clone();
    let head = f.head;
    let more: Vec<_> = (0..2)
        .map(|i| {
            f.owner.entry(
                CircleId([9; 32]), // the circle the `proof` target signs for
                EntryClass::Data,
                "farm.note",
                format!("note {i}").as_bytes(),
                0,
                Some(head),
            )
        })
        .collect();
    let mut e = Enc::new();
    e.array(2);
    e.array(1)
        .array(3)
        .bytes(&f.owner.id().0)
        .uint(1)
        .bytes(&genesis.id.0);
    e.array(1)
        .array(2)
        .bytes(&f.owner.id().0)
        .array(more.len() as u64);
    for m in &more {
        let ct = suite.hasher.hash(LABEL_ENTRY_ID, &[&m.ciphertext]);
        e.array(2).bytes(&encode_header(&m.header)).bytes(&ct);
    }
    e.finish()
}

/// The starting inputs, every target at least once.
pub fn samples() -> Vec<Sample> {
    let suite = Suite::default();
    let mut out = Vec::new();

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
    for (i, e) in entries.iter().enumerate() {
        out.push(s("entry", &format!("entry-{i}"), encode_entry(e)));
        out.push(s(
            "header",
            &format!("header-{i}"),
            encode_header(&e.header),
        ));
        out.push(s("cbor", &format!("entry-{i}"), encode_entry(e)));
    }
    for (k, b) in controls() {
        out.push(s("control", k, b.clone()));
        out.push(s("cbor", &format!("control-{k}"), b[1..].to_vec()));
    }

    // A real segment, opened.
    let mut c = f.replica();
    for e in &entries {
        c.ingest(&suite.crypto(), 1, e.clone()).unwrap();
    }
    let mem = MemBlindStore::new();
    let keys = [(Epoch(0), epoch_key(0))].into_iter().collect();
    push(
        &c,
        &f.owner.id(),
        &mem,
        &keys,
        &suite.crypto(),
        &TestEntropy::new(1),
    )
    .unwrap();
    let name_text = mem.names()[0].clone();
    let name = SegmentName::parse(&name_text).unwrap();
    let sealed = mem.get(&name_text).unwrap().unwrap();
    let nonce: [u8; 24] = sealed[..24].try_into().unwrap();
    let plain = suite
        .aead
        .open(&epoch_key(0), &nonce, name_text.as_bytes(), &sealed[24..])
        .unwrap();
    // Selector 1 is the name for seq 1 to 3, which is what four entries are not:
    // the segment holds the owner's four, so it is the name 1 to 4 below.
    assert_eq!((name.first_seq, name.last_seq), (1, 4));
    let mut seg = vec![0xff];
    seg.extend(&plain);
    out.push(s("segment", "owner-four", seg));
    let mut sealed_in = vec![1];
    sealed_in.extend(&sealed);
    out.push(s("segment_sealed", "owner-four", sealed_in));
    out.push(s(
        "segment_name",
        "owner-four",
        name_text.clone().into_bytes(),
    ));
    out.push(s(
        "segment_name",
        "plain",
        b"0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000001.seg".to_vec(),
    ));
    out.push(s(
        "bundle",
        "one-segment",
        encode_bundle(&vec![(name_text, sealed)]),
    ));
    out.push(s("bundle", "empty", encode_bundle(&vec![])));
    app_samples(&mut out);

    let req = JoinRequest {
        device: did(1),
        agreement: agreement(2),
        label: "farm iPad".into(),
    };
    let inv = Invite {
        circle: CircleId([3; 32]),
        tag: "farm".into(),
        sealed_keys: vec![(Epoch(0), vec![9; 80])],
    };
    let cp = Checkpoint {
        circle: f.circle,
        moment_ms: 1,
        count: 4,
        root: [3; 32],
        signer: f.owner.id(),
        signature: vec![5; 64],
        pq: None,
    };
    // The same with a second signature of the right sizes and nothing true in it.
    let cp_pq = Checkpoint {
        pq: Some(kibiina_node::checkpoint::PqSignature {
            suite: 1,
            public: vec![0x11; 1952],
            signature: vec![0x22; 3309],
        }),
        ..cp.clone()
    };
    let h = &suite.hasher;
    out.push(s(
        "hub_url",
        "token",
        b"http://abc123@192.168.1.5:8787/".to_vec(),
    ));
    out.push(s("hub_url", "v6", b"http://[fd00::1]:8787".to_vec()));
    out.push(s("hub_url", "name", b"http://hub.example".to_vec()));
    // The public key before the @ is not a token (G-317).
    out.push(s(
        "hub_url",
        "secure",
        b"khub://abc12eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee4@8:7/".to_vec(),
    ));
    out.push(s(
        "hub_head",
        "put",
        b"PUT /segments/abc HTTP/1.1\r\nHost: hub.example\r\nContent-Length: 5\r\nX-Kibiina-Sha256: 00\r\n\r\nhello"
            .to_vec(),
    ));
    out.push(s(
        "hub_head",
        "get",
        b"GET /list?after=0 HTTP/1.1\r\nHost: hub.example\r\n\r\n".to_vec(),
    ));
    let ticket = kibiina_node::code::Ticket {
        secret: [0x5a; 32],
        inviter: [0xa5; 32],
        addresses: vec![
            std::net::SocketAddr::from(([192, 0, 2, 7], 40123)),
            std::net::SocketAddr::from(([0xfd00u16, 0, 0, 0, 0, 0, 0, 7], 40123)),
        ],
    }
    .to_code(h);
    out.push(s("ticket_text", "code", ticket.clone().into_bytes()));
    let ticket_body = {
        let t = ticket.strip_prefix("kib1-pair-").unwrap();
        let all = kibiina_node::code::base32_decode(t).unwrap();
        all[..all.len() - 4].to_vec()
    };
    out.push(s("ticket_body", "ticket", ticket_body));
    for (name, m) in [
        ("request", Msg::Request(req.to_code(h))),
        ("yes", Msg::Confirm(true)),
        ("head", Msg::Head(12)),
        ("part", Msg::Part(vec![7; 12])),
    ] {
        out.push(s("pair_msg", name, m.encode()));
    }
    out.push(s("qr", "ticket", ticket.to_uppercase().into_bytes()));
    out.push(s("qr", "line", b"khub://00ff@192.0.2.7:8787".to_vec()));
    out.push(s(
        "engine_line",
        "request",
        br#"{"v":1,"id":1,"cmd":"records.add","params":{"text":"Maize, 3 bags"}}"#.to_vec(),
    ));
    out.push(s(
        "engine_line",
        "reply",
        br#"{"v":1,"re":2,"ok":false,"error":{"code":"words.unknown","params":{"position":3}}}"#
            .to_vec(),
    ));
    // Bytes are read as choices: a command, then its values.
    out.push(s(
        "engine_session",
        "status-and-list",
        vec![5, 0, 0, 12, 0, 0, 0, 0, 0, 0],
    ));
    out.push(s(
        "engine_session",
        "a-mix",
        (0..96u8).map(|i| i.wrapping_mul(7)).collect(),
    ));
    out.push(s(
        "find_packet",
        "a-right-question",
        vec![9, 1, 7, 7, 7, 7, 7, 7, 7, 7],
    ));
    out.push(s("find_packet", "from-far", vec![9, 0, 1, 2, 3]));
    out.push(s("request_text", "code", req.to_code(h).into_bytes()));
    out.push(s("invite_text", "code", inv.to_code(h).into_bytes()));
    out.push(s("checkpoint_text", "code", cp.to_code().into_bytes()));
    out.push(s(
        "checkpoint_text",
        "code-pq",
        cp_pq.to_code().into_bytes(),
    ));
    out.push(s("base32", "code", req.to_code(h).into_bytes()));
    // The bodies, without the wrapping the fuzzer cannot get right by chance.
    let body = |kind: &str, code: &str| {
        // Undo `wrapped`: the body is whatever sits between the prefix and the check.
        let t = code.strip_prefix(&format!("kib1-{kind}-")).unwrap();
        let all = kibiina_node::code::base32_decode(t).unwrap();
        all[..all.len() - 4].to_vec()
    };
    let rb = body("req", &req.to_code(h));
    let ib = body("inv", &inv.to_code(h));
    let cb = body("chk", &cp.to_code());
    let cb_pq = body("chk", &cp_pq.to_code());
    assert_eq!(wrapped("req", &rb), req.to_code(h));
    out.push(s("request_body", "request", rb));
    out.push(s("invite_body", "invite", ib));
    out.push(s("checkpoint_body", "checkpoint", cb));
    out.push(s("checkpoint_body", "checkpoint-pq", cb_pq));

    out.push(s("proof", "one-author-two-newer", proof_bytes()));
    out.push(s("proof", "no-authors", vec![0x82, 0x80, 0x80]));

    // A pointer's plaintext: circle id and one key.
    let mut e = Enc::new();
    e.array(2).bytes(&[3; 32]).array(1);
    e.array(2).uint(0).bytes(&[7; 32]);
    out.push(s("pointer", "one-key", e.finish()));
    let mut e = Enc::new();
    e.array(2).bytes(&[3; 32]).array(0);
    out.push(s("pointer", "replaced", e.finish()));

    // A picture reference: size, epoch, content hash, then pieces with one length byte each.
    let pic = vec![0x5a; 100];
    let (r, pieces) = seal_blob(&suite.hasher, &suite.aead, &epoch_key(0), Epoch(0), &pic).unwrap();
    let mut b = r.size.to_be_bytes().to_vec();
    b.extend(0u32.to_be_bytes());
    b.extend(r.content);
    for (_, ct) in &pieces {
        b.push(ct.len().min(255) as u8);
        b.extend(ct);
    }
    out.push(s("blob", "one-piece", b));
    out.push(s("blob_round_trip", "hundred-bytes", pic));

    let hex = "ab".repeat(32);
    out.push(s(
        "keep_record",
        "file",
        format!("\0keep/1\npath fields/north.txt\nsize 3\nepoch 0\ncontent {hex}\nchunk {hex}\n")
            .into_bytes(),
    ));
    out.push(s(
        "keep_record",
        "gone",
        b"\x01keep/1\npath fields/north.txt\n".to_vec(),
    ));
    out.push(s(
        "keep_record",
        "empty-file",
        format!("\0keep/1\npath a\nsize 0\nepoch 0\ncontent {hex}\n").into_bytes(),
    ));
    out.push(s(
        "keep_record",
        "linked",
        format!("\0keep/2\npath a\nfrom {hex}\nover {hex}\nsize 0\nepoch 0\ncontent {hex}\n")
            .into_bytes(),
    ));
    out.push(s(
        "keep_big",
        "linked-entry",
        format!(
            "\0keep/2\npath backup/vault.enc\nover {hex}\ntotal 33554437\nsize 100\nepoch 0\ncontent {hex}\nidentity {hex}\nchunk {hex}\n"
        )
        .into_bytes(),
    ));
    // A big file: its entry, and a two-part manifest for a file of 32 MiB and 5 bytes.
    out.push(s(
        "keep_big",
        "entry",
        format!(
            "\0keep/1\npath backup/vault.enc\ntotal 33554437\nsize 100\nepoch 0\ncontent {hex}\nidentity {hex}\nchunk {hex}\n"
        )
        .into_bytes(),
    ));
    let mut manifest = vec![1u8];
    manifest.extend(5u32.to_be_bytes()); // total = 32 MiB + 1 + 5 = 32 MiB and 6 bytes
    manifest.extend(
        format!(
            "keepbig/1\npart 33554432 0 {hex}\n{}part 6 0 {hex}\nchunk {hex}\n",
            format!("chunk {hex}\n").repeat(512)
        )
        .into_bytes(),
    );
    out.push(s("keep_big", "manifest", manifest));
    for (n, p) in [
        "fields/north.txt",
        "a/b/c d.txt",
        "../up",
        "/abs",
        "a\\b",
        "C:evil",
        ".hidden",
        "trail.",
    ]
    .iter()
    .enumerate()
    {
        out.push(s("keep_path", &format!("path-{n}"), p.as_bytes().to_vec()));
    }
    out.push(s(
        "store_name",
        "segment",
        b"0123456789abcdef/fedcba9876543210/0000000000000001-0000000000000001.seg".to_vec(),
    ));
    out.push(s(
        "store_name",
        "blob",
        b"blobs/00ff00ff00ff00ff/abcdef".to_vec(),
    ));
    out.push(s(
        "words",
        "phrase",
        b"abuse boss fly battle rubber wasp dolphin enhance".to_vec(),
    ));
    out.push(s(
        "words",
        "prefixes",
        b"abus boss fly batt rubb wasp dolp enha".to_vec(),
    ));
    // Operation streams for `ingest`: four bytes each (op, who, a, b) plus any payload.
    out.push(s(
        "ingest",
        "data-from-owner",
        vec![2, 0, 8, 0, 1, 2, 3, 4, 5, 6, 7, 8],
    ));
    out.push(s(
        "ingest",
        "add-then-remove",
        vec![3, 0, 0, 1, 3, 0, 4, 1, 2, 3, 6, 1, 3, 4, 5, 6],
    ));
    out.push(s(
        "ingest",
        "raw-garbage",
        vec![0, 0, 9, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
    ));
    // The hub's secure road and the note a device keeps (see `hubroad.rs`,
    // `readers.rs`). Most of these are programs for a scenario, not formats.
    let dev = kibiina_crypto::channel::public_of(&[22u8; 32]);
    let key_hex = kibiina_core::hex::encode(&dev);
    out.push(s(
        "hub_roster",
        "body",
        format!("{key_hex} admin\n{} member\n", "02".repeat(32)).into_bytes(),
    ));
    out.push(s(
        "hub_roster",
        "file",
        format!("kibiina-roster 1\nversion 3\n{key_hex} admin\n").into_bytes(),
    ));
    out.push(s(
        "hub_roster",
        "claim-then-replace",
        vec![0, 3, 1, 1, 0, 3, 2, 1, 1, 2, 5, 0, 1, 2, 4, 4],
    ));
    out.push(s(
        "hub_channel",
        "honest",
        vec![
            1, 1, 1, 0, 0, 2, 9, 1, 2, 3, 4, 5, 6, 7, 8, 9, 3, 1, 2, 3, 0, 1, 0, 0, 2, 0, 1, 1, 9,
            2,
        ],
    ));
    out.push(s(
        "hub_channel",
        "damaged-hello",
        vec![1, 1, 1, 2, 0, 0, 1, 7, 0, 0, 4, 0, 0, 0, 0, 0, 0],
    ));
    for (name, bytes) in [
        (
            "plain-raw",
            b"\0GET /?status HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n".to_vec(),
        ),
        (
            "plain-proved-put",
            vec![1, 1, 0, 8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 0, 0],
        ),
        (
            "channel-admin-roster",
            vec![2, 1, 5, 0, 0, 7, 0, 0, 0, 0, 0, 0],
        ),
        (
            "channel-member-put",
            vec![3, 1, 0, 8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 0, 0],
        ),
        ("hello-garbage", vec![4, 1, 2, 3, 4, 5, 6, 7, 8]),
    ] {
        out.push(s("hub_serve", name, bytes));
    }
    let note_marks = vec![(did(1), 3u64, EntryId([4; 32]), [5u8; 32])];
    out.push(s(
        "snapshot_note",
        "plain-note",
        kibiina_node::fuzzing::note_plain(&CircleId([9; 32]), &note_marks),
    ));
    out.push(s(
        "snapshot_note",
        "three-marks",
        vec![
            7, 3, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 9, 2, 2, 2, 3, 4, 4, 4, 5, 1, 2,
        ],
    ));
    out.push(s(
        "snapshot_plan",
        "two-authors",
        vec![
            2, 3, 1, 4, 5, 6, 7, 8, 1, 2, 3, 4, 5, 6, 0, 9, 9, 1, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    ));
    out.push(s(
        "snapshot_plan",
        "one-long-author",
        vec![0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
    ));
    out.push(s(
        "snapshot_audit",
        "start",
        vec![0, 20, 1, 2, 3, 4, 5, 6, 7, 8],
    ));
    out.push(s(
        "snapshot_audit",
        "big",
        vec![2, 0, 9, 8, 7, 6, 5, 4, 3, 2, 1],
    ));
    let c = kibiina_node::code::JoinRequest {
        device: did(1),
        agreement: agreement(2),
        label: "farm iPad".into(),
    }
    .to_code(h);
    for (name, program) in [
        ("request-plain", vec![0u8, 0, 0, 0, 0, 0, 0, 0]),
        (
            "request-capitals-and-marks",
            vec![0, 1, 7, 0, 3, 6, 5, 4, 3, 2, 1],
        ),
        (
            "invite-first-capital",
            vec![2, 2, 9, 9, 9, 9, 9, 9, 1, 1, 1],
        ),
    ] {
        out.push(s("code_noise", name, program));
    }
    out.push(s(
        "code_file",
        "request-file",
        format!("{c}\r\n").into_bytes(),
    ));
    out.push(s(
        "code_file",
        "quoted",
        format!("\"{}\"\n", c.to_uppercase()).into_bytes(),
    ));
    let choice = |publisher, stopped: &[u64]| {
        Choice {
            app: "milk-log".into(),
            publisher,
            stopped: stopped.iter().copied().collect(),
        }
        .encode()
    };
    out.push(s("app_choice", "vouched", choice(Some([7; 32]), &[])));
    out.push(s("app_choice", "stopped", choice(Some([7; 32]), &[2, 5])));
    out.push(s("app_choice", "withdrawn", choice(None, &[])));
    let _ = EntryId([0; 32]);
    out
}

/// Every hex string in a conformance vector file, as bytes. The vectors keep
/// real entries, headers and payloads under keys that end in `_hex`.
pub fn vector_values(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    let mut files: Vec<_> = read.filter_map(Result::ok).map(|e| e.path()).collect();
    files.sort();
    for path in files {
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("v");
        let mut n = 0;
        let mut rest = text.as_str();
        while let Some(at) = rest.find("_hex\": \"") {
            let tail = &rest[at + 8..];
            let end = tail.find('"').unwrap_or(0);
            let hex = &tail[..end];
            if hex.len() >= 8 && hex.len() % 2 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                let bytes: Vec<u8> = (0..hex.len() / 2)
                    .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
                    .collect();
                out.push((format!("{stem}-{n}"), bytes));
                n += 1;
            }
            rest = &tail[end..];
        }
    }
    out
}

/// One small release, a change of its publisher's key, and the entry that
/// carries it, all from fixed keys.
fn app_samples(out: &mut Vec<Sample>) {
    let entropy = TestEntropy::new(91);
    let spare = SpareKey::from_seed([11; 32]);
    let key = ReleaseKey::new([10; 32], spare.keys_hash(), Vec::new());
    let change = KeyChange::sign(
        &spare,
        key.identity().keys_hash(),
        [12; 32],
        &[("dairy".to_string(), 3)],
        &entropy,
    )
    .expect("a key change signs");
    let input = PackInput {
        app: "dairy",
        version: 4,
        created_ms: 1,
        prev: Some([13; 32]),
        entry: "index.html",
        allow_secrets: &[],
    };
    let after = ReleaseKey::from_spare(&spare, [12; 32], vec![change.clone()]);
    let carried = pack(
        &after,
        &input,
        vec![
            ("index.html".into(), b"<p>milk</p>".to_vec()),
            ("app.js".into(), Vec::new()),
        ],
        &entropy,
    )
    .expect("a release packs");
    let blob = kibiina_node::blob::BlobRef {
        epoch: Epoch(0),
        size: 11,
        content: [5; 32],
        chunks: vec![[6; 32]],
    };
    let empty = kibiina_node::blob::BlobRef {
        epoch: Epoch(0),
        size: 0,
        content: [7; 32],
        chunks: Vec::new(),
    };
    out.push(s(
        "app_manifest",
        "two-files",
        carried.release.manifest_bytes.clone(),
    ));
    out.push(s("app_release", "signed", carried.release.encode()));
    out.push(s("app_file", "after-a-key-change", carried.encode()));
    out.push(s("app_key_change", "one-app", change.encode()));
    out.push(s(
        "app_entry",
        "two-files",
        kibiina_node::fuzzing::app_entry_encode(&carried.release, &[empty, blob]),
    ));
    out.push(s(
        "app_pin",
        "one-app",
        kibiina_node::fuzzing::app_pin_encode("dairy", &[7; 32]),
    ));
}
