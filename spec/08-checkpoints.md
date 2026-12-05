# 08. Checkpoints

Status: proposed. A checkpoint lets a person outside the circle (an investor, a
funder, a bank, an auditor) check that history was not rewritten, without
giving them the data.

## What it is

A signed statement made by a member at one moment:

```
circle id, moment (hlc), entry count,
root = H("circle/v0/checkpoint", sorted list of (author, head seq, head id))
signature by the member's device key
```

Printed as a code (`kib1-chk-`, base32 with a check, of: circle id, moment in
milliseconds, entry count, root, signer, signature, and the second signature below). It reveals the number of
entries and nothing about content. The signature is Ed25519 over
`H("circle/v0/checkpoint", "statement", circle, moment, count, root)`, and the root is
`H("circle/v0/checkpoint", "heads", (author, head seq, head id)...)` with the
authors sorted by id.

## The second signature (ADR-0019 point 3)

Ed25519 can be forged once a large quantum computer exists. Someone who holds a
store could then rewrite history and sign a fresh checkpoint for it. So a
checkpoint can carry a second signature that a quantum computer cannot forge:

- **ML-DSA-65** (FIPS 204), suite 1 of the checkpoint's own suite list. Public key 1,952 bytes, signature 3,309 bytes. Hash-based SLH-DSA was the other option. ML-DSA was chosen because its signatures are a quarter of the size, it runs on the same vendor's code as the key wrap (one review, G-070), and a checkpoint is made rarely.
- **The message** is `H("circle/v0/checkpoint", "pq-statement", statement, signer, suite)`, where `statement` is the one the Ed25519 signature covers, `signer` is the Ed25519 device id and `suite` is 1 as eight bytes, big endian. The ML-DSA context string is `kibiina/v0/checkpoint`.
- **The key** is made from `H("circle/v0/checkpoint-pq-seed", device signing seed)`. A device stores nothing new, and restoring its signing seed restores the key.
- **The code** is the six items above, then the suite, the public key and the signature. About 10,500 characters, so it travels as a file (`kibiina checkpoint --out FILE`). A checkpoint with only six items is still valid, and a verifier says plainly that it stands only as long as Ed25519 does. A checkpoint that names another suite is refused.
- **Both signatures must verify.** A forger who can redo Ed25519 still cannot make the second one.
- **The pin is what makes it count.** A forger could also bring a whole new checkpoint under a key of their own. So the partner keeps the **fingerprint** (all 256 bits of `H("circle/v0/checkpoint", "pq-key", public key)`) of the first checkpoint they get, and checks later ones with `kibiina verify ... --pin KEY`. Without a pin, the second signature shows the checkpoint is well formed, not that it is the owner's. Where the pin comes from is the trust anchor: say it aloud, print it, or keep it. If the signing device changes (a restored device is a new device), the partner needs a new introduction. Vector V028 pins the formulas.
- **The browser build leaves the check out** to stay small (about 100 KB). It reports a post-quantum signature as `unchecked`, never as good. The native tools check it.

**The proof** is a file the owner makes later with the device that made the
checkpoint (it kept the list of heads). For each author in the checkpoint it
lists, for every entry after the checkpoint's head, the header bytes and the hash
of the ciphertext. The partner recomputes each id, checks that each header's
`prev` is the id before it, and checks the root and the count. The proof grows
with the entries added since the checkpoint, and carries no record text.

## What it proves

Later, anyone holding the circle (or a view of it) can show that the heads in
the checkpoint are ancestors of today's heads: for each author, the entry at
the checkpoint's seq still has the checkpoint's id, because ids chain through
`prev`. If history had been rewritten, an id would differ.

It does not prove the data was true when written, only that it has not been
changed since the checkpoint.

## Using it

1. `kibiina checkpoint` prints the code and block.
2. The owner sends it to the partner by any means (email, letter, a message). The partner keeps it.
3. At review time the owner produces a proof for the partner's checkpoint: for each author, the chain of ids from the checkpoint seq to now, which is small.
4. The partner checks the chain hashes and the signature. No account, no app, no trust in a server.

An owner MAY publish the root somewhere public (a post, a commit, a printed
notice) to fix its time. This is optional and not a blockchain.

## Limits

- A checkpoint signed by a device that is later removed still stands. It proves what that member saw.
- Without a pin the second signature does not say whose it is (above).
- It protects the claim "nothing was rewritten". It does not protect secrecy, which is the key wrap's job (spec 01).
- It says nothing about entries the signer never saw.
