//! The same targets the fuzzers run, under `cargo test`. Three ways in:
//! the valid samples, damaged copies of them, and plain noise. Set
//! `KIBIINA_FUZZ_CASES` for more (the gates use a few thousand per target).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kibiina_core::codec::decode_entry;
use kibiina_crypto::Suite;
use kibiina_fuzz::from_hex;
use kibiina_fuzz::samples::{samples, vector_values};
use kibiina_fuzz::targets::{self, TARGETS};
use proptest::prelude::*;

fn cases() -> u32 {
    std::env::var("KIBIINA_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
}

/// No single input may take long. A parser that is slow on a small input is a
/// way to stall a phone with one file.
const SLOW: Duration = Duration::from_secs(3);
/// A whole session of a dozen commands against a real engine.
const SESSION: &str = "engine_session";
const SLOW_SESSION: Duration = Duration::from_secs(60);

fn run(name: &str, f: fn(&[u8]), bytes: &[u8]) {
    let t = Instant::now();
    f(bytes);
    let slow = if name == SESSION { SLOW_SESSION } else { SLOW };
    assert!(
        t.elapsed() < slow,
        "{name} took {:?} on {} bytes: {}",
        t.elapsed(),
        bytes.len(),
        kibiina_core::hex::encode(&bytes[..bytes.len().min(64)])
    );
}

fn seeds_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("seeds")
}

fn vectors_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/vectors")
}

fn target(name: &str) -> fn(&[u8]) {
    TARGETS.iter().find(|(n, _)| *n == name).expect("target").1
}

#[test]
fn every_sample_runs_through_its_target() {
    let all = samples();
    for (name, _) in TARGETS {
        assert!(
            all.iter().any(|s| s.target == *name),
            "no sample for target {name}"
        );
    }
    for s in &all {
        run(s.target, target(s.target), &s.bytes);
    }
}

#[test]
fn the_samples_are_valid_where_they_should_be() {
    let suite = Suite::default();
    for s in samples() {
        match s.target {
            "entry" => {
                decode_entry(&s.bytes, &suite.hasher).expect("entry sample decodes");
            }
            "header" => {
                kibiina_core::codec::decode_header(&s.bytes).expect("header sample decodes");
            }
            "bundle" => {
                kibiina_node::bundle::decode_bundle(&s.bytes).expect("bundle sample decodes");
            }
            "app_release" => {
                let r = kibiina_node::app::SignedRelease::decode(&s.bytes).expect("reads");
                assert!(r.open().expect("list reads").is_some(), "signatures verify");
            }
            "app_file" => {
                let c = kibiina_node::app::Carried::decode(&s.bytes).expect("reads");
                let opened = c.release.open().expect("list reads").expect("verifies");
                c.check_files(&opened).expect("files match");
                assert!(c.changes.iter().all(kibiina_node::app::KeyChange::verify));
            }
            "app_key_change" => {
                let c = kibiina_node::app::KeyChange::decode(&s.bytes).expect("reads");
                assert!(c.verify());
            }
            "app_pin" => {
                kibiina_node::fuzzing::app_pin_decode(&s.bytes).expect("entry reads");
            }
            "app_entry" => {
                kibiina_node::fuzzing::app_entry_decode(&s.bytes).expect("entry reads");
            }
            "proof" if s.name == "one-author-two-newer" => {
                let v = targets::proof_verdict(&s.bytes).expect("proof sample verifies");
                assert_eq!((v.authors_checked, v.entries_since), (1, 2));
            }
            "request_text" => {
                kibiina_node::code::JoinRequest::from_code(
                    &suite.hasher,
                    std::str::from_utf8(&s.bytes).unwrap(),
                )
                .expect("request code reads");
            }
            "words" if s.name == "phrase" => {
                kibiina_backup::words::decode(std::str::from_utf8(&s.bytes).unwrap())
                    .expect("phrase reads");
            }
            _ => {}
        }
    }
}

/// The committed hex seeds and the conformance vectors go through every
/// target: bytes made for one reader are good hostile input for the others.
#[test]
fn seeds_and_vectors_through_every_target() {
    let mut inputs: Vec<(String, Vec<u8>)> = vector_values(&vectors_dir());
    assert!(!inputs.is_empty(), "the conformance vectors were not found");
    if let Ok(dirs) = std::fs::read_dir(seeds_dir()) {
        for d in dirs.flatten() {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                let text = std::fs::read_to_string(f.path()).unwrap_or_default();
                let bytes = from_hex(&text).expect("a seed file is hex");
                inputs.push((f.path().display().to_string(), bytes));
            }
        }
    }
    for (_, bytes) in &inputs {
        // A session reads bytes as a program: foreign bytes add nothing and
        // each run costs a real engine.
        for (name, f) in TARGETS.iter().filter(|(n, _)| *n != SESSION) {
            run(name, *f, bytes);
        }
    }
}

/// The committed seeds are what the code makes today. When a format changes
/// on purpose, `cargo run -p kibiina-fuzz --example seeds -- write` rewrites them.
#[test]
fn committed_seeds_are_current() {
    for s in samples() {
        let path = seeds_dir().join(s.target).join(format!("{}.hex", s.name));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("missing seed {}: run the seeds example", path.display()));
        assert_eq!(
            from_hex(&text).as_deref(),
            Some(s.bytes.as_slice()),
            "{} is out of date: run `cargo run -p kibiina-fuzz --example seeds -- write`",
            path.display()
        );
    }
}

/// Damage a valid input a few ways.
fn damage(mut b: Vec<u8>, ops: &[(u8, u16, u8)]) -> Vec<u8> {
    for &(op, at, v) in ops {
        if b.is_empty() {
            b.push(v);
            continue;
        }
        let at = usize::from(at) % b.len();
        match op % 7 {
            0 => b[at] ^= 1 << (v % 8),
            1 => b.truncate(at),
            2 => b.insert(at, v),
            3 => {
                b.remove(at);
            }
            4 => b[at] = v,
            5 => {
                let chunk: Vec<u8> = b[at..]
                    .iter()
                    .take(usize::from(v) % 17 + 1)
                    .copied()
                    .collect();
                b.splice(at..at, chunk);
            }
            _ => {
                // Make an integer head claim something huge.
                b[at] = 0x1b + (v % 2) * 0x40;
            }
        }
    }
    b
}

fn cfg() -> ProptestConfig {
    ProptestConfig {
        cases: cases(),
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

macro_rules! per_target {
    ($($test:ident => $name:literal,)*) => {$(
        proptest! {
            #![proptest_config(cfg())]

            #[test]
            fn $test(
                pick in any::<u16>(),
                ops in proptest::collection::vec((any::<u8>(), any::<u16>(), any::<u8>()), 0..6),
                noise in proptest::collection::vec(any::<u8>(), 0..300),
            ) {
                let f = target($name);
                let own: Vec<_> = samples().into_iter().filter(|s| s.target == $name).collect();
                let s = &own[usize::from(pick) % own.len()];
                run($name, f, &damage(s.bytes.clone(), &ops));
                run($name, f, &noise);
            }
        }
    )*};
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases() / 10, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn engine_sessions(program in proptest::collection::vec(any::<u8>(), 1..160)) {
        run(SESSION, target(SESSION), &program);
    }
}

per_target! {
    cbor_reader => "cbor",
    header_decoder => "header",
    entry_decoder => "entry",
    control_decoder => "control",
    segment_inside => "segment",
    segment_outside => "segment_sealed",
    segment_names => "segment_name",
    bundle_decoder => "bundle",
    request_code_text => "request_text",
    request_code_body => "request_body",
    invite_code_text => "invite_text",
    invite_code_body => "invite_body",
    checkpoint_code_text => "checkpoint_text",
    checkpoint_code_body => "checkpoint_body",
    proof_verifier => "proof",
    pointer_reader => "pointer",
    blob_reader => "blob",
    blob_sealing => "blob_round_trip",
    keep_records => "keep_record",
    keep_big_records => "keep_big",
    keep_paths => "keep_path",
    store_names => "store_name",
    base32_text => "base32",
    recovery_words => "words",
    hostile_ingest => "ingest",
    hub_rosters => "hub_roster",
    hub_channel_frames => "hub_channel",
    hub_hostile_requests => "hub_serve",
    snapshot_notes => "snapshot_note",
    snapshot_plans => "snapshot_plan",
    snapshot_audits => "snapshot_audit",
    pasted_codes => "code_noise",
    code_files => "code_file",
}
