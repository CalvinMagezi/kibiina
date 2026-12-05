# Conformance

Fixed test vectors that any implementation of the protocol must reproduce
byte for byte. They are what lets the Rust core, the WebAssembly build, a
Kotlin binding and a hundred-line checking script agree.

Status: V001 to V009, V011 to V026 are committed (format version 1). V010 waits
for the segment format in M3. `vectors/README.md` lists what each one is.

Check them two ways:

```sh
cargo test -p kibiina-crypto --test vectors   # the Rust code reproduces every file
python3 -I conformance/check_vectors.py       # a second, independent reader agrees
```

The Python script reads the spec, not our code. It uses the standard library
and, for Ed25519 only, the `cryptography` package if it is installed. It cannot
open XChaCha20-Poly1305, so V005, V019 and V020 are only partly checked there.

## Rules

1. Vectors are plain files: JSON with hex strings. No binary blobs, so they diff and review.
2. Each vector has an id (`V001`), a one-line purpose, inputs, and expected outputs.
3. Keys and secrets in vectors are throwaway test values, and say so in the file. Never a real key.
4. Negative vectors (things that must be rejected) are as important as positive ones. Name the check that rejects them.
5. A vector is never edited once released. A fix is a new vector and a note on the old one. When the format version changes, the old set moves whole to `vectors/v<old>/`, frozen, and the new set is made fresh. `vectors/v0/` is format 0, which had no suite ids (ADR-0019) and is no longer read.
6. Any implementation that passes all vectors for a format version is conformant for that version.
