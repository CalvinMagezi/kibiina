# Conformance

Fixed test vectors that any implementation of the protocol must reproduce
byte for byte. They are what lets the Rust core, the WebAssembly build, a
Kotlin binding and a hundred-line checking script agree.

Status: empty. The first vectors arrive with M1 and freeze the entry format.
`vectors/README.md` lists what to produce.

## Rules

1. Vectors are plain files: JSON with hex strings. No binary blobs, so they diff and review.
2. Each vector has an id (`V001`), a one-line purpose, inputs, and expected outputs.
3. Keys and secrets in vectors are throwaway test values, and say so in the file. Never a real key.
4. Negative vectors (things that must be rejected) are as important as positive ones. Name the check that rejects them.
5. A vector is never edited once released. A fix is a new vector and a note on the old one.
6. Any implementation that passes all vectors for a format version is conformant for that version.
