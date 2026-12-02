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

Printed as a short code (`kib1-chk-`, base32 with a check, of: circle id, moment in
milliseconds, entry count, root, signer, signature). It reveals the number of
entries and nothing about content. The signature is Ed25519 over
`H("circle/v0/checkpoint", "statement", circle, moment, count, root)`, and the root is
`H("circle/v0/checkpoint", "heads", (author, head seq, head id)...)` with the
authors sorted by id.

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
- It says nothing about entries the signer never saw.
