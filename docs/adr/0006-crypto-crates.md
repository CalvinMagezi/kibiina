# ADR-0006: Crypto crates

Status: accepted 2026-12-01.

## Context

Hard rule 1: no invented cryptography. Every primitive must come from an
audited implementation of a standard construction. The core does no crypto of
its own and takes it through the traits in `kibiina-core::crypto`. One crate,
`kibiina-crypto`, is allowed to depend on cryptographic crates. Everything else
stays free of them, so the core still compiles to WebAssembly and runs under
the simulator.

## Decision

| Need | Construction | Crate (pinned) | Why this one |
|------|--------------|----------------|--------------|
| Hash | SHA-256 | `sha2` 0.10.9 | RustCrypto, pure Rust, widely reviewed, same hash in every other language |
| Signature | Ed25519, strict verification | `ed25519-dalek` 2.2.0 (on `curve25519-dalek` 4.1.3) | The most used Rust Ed25519. `verify_strict` rejects malleable signatures and small-order keys |
| Sealing | XChaCha20-Poly1305, 24-byte nonce | `chacha20poly1305` 0.10.1 | RustCrypto AEAD, audited by NCC Group in 2020. A 24-byte nonce is safe to draw at random, which matters on devices that may restore from a backup |
| Sealed box (epoch keys to members) | X25519 and XSalsa20-Poly1305, libsodium `crypto_box_seal` | `crypto_box` 0.9.1 (`seal`), `rand_core` 0.6.4 | RustCrypto, same construction as libsodium so another language can open it. We only call it, and feed it our injected entropy |
| Hybrid sealed box, suite 2 (ADR-0019) | X-Wing: X25519 and ML-KEM-768 joined by SHA3-256, then XChaCha20-Poly1305 | `libcrux-ml-kem` 0.0.12, `libcrux-sha3` 0.0.12, X25519 from `curve25519-dalek` 4.1.3 (already here) | X-Wing is draft-connolly-cfrg-xwing-kem. We follow its byte layouts and pass its test vectors (V027). `libcrux-ml-kem` is formally verified by its authors. **Its audit reports need a human read before a release that uses it (G-070).** The only invented part is framing: the wrap key is `H("circle/v0/wrap-key", ss)` |
| Second signature on checkpoints (ADR-0019) | ML-DSA-65, FIPS 204 | `libcrux-ml-dsa` 0.0.12, optional (feature `mldsa`). Test-only cross-check: RustCrypto `ml-dsa` 0.1.2 | Same vendor as the key wrap, so one review covers both. **Its audit reports need a human read before release (G-070).** Context string `kibiina/v0/checkpoint`. Off in the browser build for size |
| Key derivation from the recovery words | Argon2id, then HKDF-SHA256 | `argon2` 0.5.3, `hkdf` 0.12.4 | RustCrypto, the pair that matches `sha2` 0.10. The 0.6 and 0.13 releases use a newer `digest` and would pull in two copies of the hash. Settings in ADR-0014, vector V024, reproduced by Python's `cryptography` package |
| Random | operating system source | `getrandom` 0.2.17 | Works on native and in browsers (with the `js` feature, to be turned on in M5) |

Framing that is ours, not a primitive, and is specified in spec 01: a one-byte
label length, the label, then each part with a four-byte big-endian length. It
makes every hash domain separated and every split of parts distinct.

Versions are pinned with `=` so a dependency update is a visible change that
must reproduce the conformance vectors.

Not yet chosen, and needed later, with the milestone that needs them:

| Need | Candidate | Milestone |
|------|-----------|-----------|
| Deterministic CBOR | none. A 200-line strict subset lives in `kibiina-core::cbor`, with the second reader in `conformance/check_vectors.py` to catch our own quirks | done |

## Consequences

- `kibiina-core` has no dependencies. Hard rule 3 holds.
- Swapping a crate means changing `kibiina-crypto` only. The vectors say whether it still agrees.
- In a debug build these crates are slow. The workspace optimises dependencies only (`profile.dev.package."*"`).
- The second reader cannot open XChaCha20-Poly1305 (it is in neither Python's standard library nor `cryptography`), and we will not write a cipher to fix that. The open check stays covered by Rust tests and the known-answer tests of the crate.

## Revisit

If a pinned crate has a security advisory, loses maintenance, or the WebAssembly
build is too large (M5 measures it).
