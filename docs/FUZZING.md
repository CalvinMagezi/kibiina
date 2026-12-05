# Fuzzing

Everything that reads bytes or text from outside the device gets random,
damaged and hostile input, all the time. A phone that crashes, hangs or eats
all its memory on one bad file is a phone a farmer stops trusting, and the
people who can hand a device bad input are not only strangers: a removed
member, a synced folder and a pasted code all count.

This page says what is covered, how to run it, and what it has found. The
plan item is S56 in `docs/TEST_PLAN.md`.

## What is covered

One function per reader, in `crates/kibiina-fuzz/src/targets.rs`. Each takes
any bytes and must return. It panics only when a rule is broken: a reader that
accepted something it would not write back byte for byte, a path that could
leave its folder, or two replicas of the same entries that disagree.

| Target | What it reads |
|--------|---------------|
| `cbor` | the strict CBOR reader, every primitive |
| `header`, `entry` | the wire form of a header and an entry (spec 03) |
| `control` | the payloads of control entries: create, add, remove, pin, role, rotate, store, recovery |
| `segment`, `segment_sealed`, `segment_name` | the inside of a segment, the sealed file, and its name (spec 05) |
| `bundle` | a `.circle` file |
| `request_text`, `invite_text`, `checkpoint_text` | pasted codes: prefix, letters, check digits |
| `request_body`, `invite_body`, `checkpoint_body` | the same codes with a correct check, so the bytes behind it are reached (includes the post-quantum signature fields) |
| `proof` | a checkpoint proof, for a checkpoint signed to match whatever heads the proof claims |
| `pointer` | the recovery pointer, sealed under both suites, and raw bytes |
| `blob`, `blob_round_trip` | a picture reference with hostile claims, and seal then open |
| `keep_record`, `keep_path` | the record a kept file leaves in the log, and the paths a folder may be written to |
| `store_name` | names a blind store accepts |
| `base32`, `words` | the code alphabet and the eight recovery words |
| `hub_url`, `hub_head` | a pasted hub address, and the head and body a hub reads first from a stranger (PR 20) |
| `ingest` | signed but hostile entries applied to a replica in any order, then the same entries rebuilt in another order. Both must judge every entry alike |

Not covered yet, because the code is not on `main`: the secure road of the hub
(PR 38) and the snapshot note loader (PR 27). Each is a few lines to add:
write a function in `targets.rs`, add it to `TARGETS`, add a file in
`crates/kibiina-fuzz/fuzz/fuzz_targets/`, and a seed. The browser build's
boundary is covered separately (see the end).

## Two ways to run it

**On every machine, in the gates.** `cargo test -p kibiina-fuzz` runs every
target against the valid samples, damaged copies of them and noise, with
proptest. It takes about a minute and needs only stable Rust. A single input
that takes more than three seconds fails the test, so a slow input is a finding
too. Set `KIBIINA_FUZZ_CASES=20000` for a longer run. `crates/kibiina-node/tests/fuzz.rs`
(S56) stays as it was.

**Coverage guided, with libFuzzer.** This finds what random damage does not.
It needs nightly Rust and `cargo-fuzz`, both free:

```sh
rustup toolchain install nightly --profile minimal
cargo install cargo-fuzz
./scripts/fuzz.sh list                  # the targets
./scripts/fuzz.sh smoke 15              # every target, 15 s each (what CI runs)
./scripts/fuzz.sh run ingest 3600       # one target for an hour
./scripts/fuzz.sh all 600               # every target, ten minutes each
```

Work files (the growing corpus, crashes) go to `$KIBIINA_FUZZ_DIR`, by default
`/tmp/kibiina-fuzz`. They never enter the repository. Rust runs with overflow
checks and debug assertions on, so an arithmetic overflow is a crash here even
though a release build would wrap quietly.

The CI job `Fuzz smoke` runs the smoke command on every pull request. Fifteen
seconds per target only catches what is shallow. The long runs are for a
laptop that is plugged in overnight: `./scripts/fuzz.sh all 1800` is about
twelve hours.

## Seeds

A fresh clone has a starting corpus without any binary file. The seeds are
small hex text files in `crates/kibiina-fuzz/seeds/<target>/`, written by the
code itself from throwaway keys, about 22 KB in total. The conformance vectors
(`conformance/vectors/*.json`) are read too, and their entries, headers and
bundles go to the byte readers.

- `cargo run -p kibiina-fuzz --example seeds -- write` rewrites the seeds. A
  test fails when they are out of date, so a format change cannot leave them
  stale.
- To keep something a long run found, run `./scripts/fuzz.sh keep <target>`. It
  prints the small corpus entries as hex. Copy only the few that opened new
  ground into `seeds/<target>/`, as a `.hex` file with a `#` comment line. Keep
  each under 400 bytes. Never commit the corpus directory or a crash file.

## When something crashes

libFuzzer writes the input to `$KIBIINA_FUZZ_DIR/artifacts/<target>/`. Replay
it with `./scripts/fuzz.sh replay <target> <file>`, or paste the bytes into a
unit test next to the code. Before fixing it, add a row to `docs/GAPS.md`
(hard rule: every surprise goes in the same session). Fix it in its own small
change with a regression test that fails without the fix. Do not change a wire
format to fix a reader: tighten the reader.

## What it has found

Found in the first session of running it (gap numbers in `docs/GAPS.md`):

- G-170, replicas disagree: a control entry naming a data entry as its head was judged "waiting" or "invalid" depending on arrival order, until the next control entry.
- G-171, strictness: a segment name was read with capitals or a plus sign, so one segment had several names.
- G-172, panic and overflow: a checkpoint proof with numbers near 2^64 panicked a debug build and wrapped in a release build.
- G-173, slow input: every control entry rebuilt the whole membership state. 4,000 entries from throwaway keys cost 5.5 s, and 0.28 s as a batch.
- G-174, amplification: a refused entry from a throwaway key left an empty chain, so the list of known authors (and store listings per author) grew without bound.

Two crashes the fuzzer reported were mistakes in the harness (a name segment
`0..1` is legal), not in the product. Every other target ran without a crash
in the time it was given: see the thread report for the exact times.

## The browser boundary

The WebAssembly build is the one place a Rust panic does not unwind: it stops
the engine, and a stopped engine on a phone means the app has to be reloaded
and the farmer may lose what they were typing. `scripts/wasm-boundary-test.sh`
builds the engine for Node and throws noise and damaged codes at every exported
function. A refusal must come back as an ordinary error, never as a trap, and
the engine must still answer afterwards. It runs in the browser job in CI.
