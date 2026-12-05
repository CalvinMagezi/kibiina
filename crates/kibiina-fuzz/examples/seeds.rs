//! Writes and reads the seed corpus.
//!
//!   cargo run -p kibiina-fuzz --example seeds -- write            rewrite seeds/ (hex text)
//!   cargo run -p kibiina-fuzz --example seeds -- binary <dir>     seeds/ and the conformance vectors as raw files for libFuzzer
//!
//! The hex files are small text, so no binary file enters the repository.

use std::fs;
use std::path::{Path, PathBuf};

use kibiina_fuzz::samples::{samples, vector_values};
use kibiina_fuzz::{TARGETS, from_hex, to_hex};

/// Targets that take raw bytes where a conformance vector's bytes make sense.
const VECTOR_TARGETS: &[&str] = &["cbor", "header", "entry", "bundle"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("write") => write(&root().join("seeds")),
        Some("binary") => binary(Path::new(args.get(1).expect("a directory"))),
        _ => eprintln!("usage: seeds write | seeds binary <dir>"),
    }
}

fn write(dir: &Path) {
    let _ = fs::remove_dir_all(dir);
    for s in samples() {
        let d = dir.join(s.target);
        fs::create_dir_all(&d).unwrap();
        let body = format!("# {} / {}\n{}\n", s.target, s.name, to_hex(&s.bytes));
        fs::write(d.join(format!("{}.hex", s.name)), body).unwrap();
    }
    println!("wrote {}", dir.display());
}

fn binary(out: &Path) {
    let seeds = root().join("seeds");
    let vectors = root().join("../../conformance/vectors");
    for (name, _) in TARGETS {
        let d = out.join(name);
        fs::create_dir_all(&d).unwrap();
        for f in fs::read_dir(seeds.join(name))
            .into_iter()
            .flatten()
            .flatten()
        {
            let text = fs::read_to_string(f.path()).unwrap();
            let bytes = from_hex(&text).expect("a hex seed");
            fs::write(
                d.join(f.file_name().to_string_lossy().replace(".hex", "")),
                bytes,
            )
            .unwrap();
        }
        if VECTOR_TARGETS.contains(name) {
            for (n, bytes) in vector_values(&vectors) {
                fs::write(d.join(format!("vector-{n}")), bytes).unwrap();
            }
        }
    }
    println!("wrote the corpus to {}", out.display());
}
