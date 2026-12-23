# ADR-0033: A release is a signed object, and a pinned publisher decides who may publish

Status: accepted 2026-12-06 by the maintainer (direction only: the prototype has not run on a real phone). Answers the signing half of BRIEF-04 phase D and Q27's "how does a release reach a phone".

Amended 2026-12-23 by ADR-0044: the pin also names a spare key, a change signed
by that spare moves a pin, and only such a change lowers a device's highest
version.

## Context

BRIEF-04 phase D says a release is "an entry that carries a manifest of file
hashes and a signature". Three things in the current design make that too weak
to ship as written:

1. **A circle entry is signed by a device key, and every member device holds one.** If "a release" meant "an entry from a member", then a stolen phone, or one writer with a bad day, could put code on every other phone. Code is the most dangerous thing a circle can carry: it runs with the person's own access to the records. Data entries never run.
2. **The protocol never reads payloads (ADR-0004).** It can say who wrote an entry and in what role. It cannot say "this is a release, and it was made by the publisher". That judgement has to live above the protocol, in the app layer, as `keep` already does.
3. **A release must still be good in ten years and must not depend on one road.** Farms get updates by a hub, a shared folder, a memory card or a file in a chat. The check must be the same on all of them, and must not trust whoever carried the file.

Who we build for (ADR-0007): a farm manager and relatives on cheap Android phones, with data that runs out and weeks with no signal. Who publishes: us, first. One publisher, many farms, many apps. That shape rules out a design where the publisher has to be a member of every farm's circle.

## Decision

1. **A release is a manifest and two signatures, and nothing else is trusted.** The manifest is canonical CBOR: app name, a version number, a time, the id of the release before it, the first page, and a sorted list of `(path, size, hash)`. The hash is the blob content hash (spec 07), so the same bytes are named once everywhere. The release id is a hash of the manifest and the publisher's Ed25519 key. Format and sizes: `crates/kibiina-node/src/app/release.rs`.
2. **Two signatures, both required: Ed25519 and ML-DSA-65.** This is the construction of spec 08 and ADR-0019 point 3, with its own domain labels and its own ML-DSA context string (`kibiina/v0/app-release`), so a checkpoint signature can never pass for a release or the other way round (a test proves it). The ML-DSA signature covers the manifest, the Ed25519 key and the suite, so a forger who can redo Ed25519 still cannot make a release. Cost: 5,357 bytes of keys and signatures per release, 5,655 bytes with the list for a five-file app (about 3 percent of a 190 KB app, under 1 percent of a 600 KB one). Both are checked in about 0.13 ms on a laptop.
3. **The publisher key is its own key.** It is a 32-byte seed from which both keys are made under their own labels. It is not a device key and not an admin key. It lives in a file on the publisher's machine, offline, with a second copy elsewhere. No circle member can publish by being a member. A circle's roles still matter, but only for who may *carry* a release into a circle (decision 6), never for whether it is valid.
4. **A device pins the publisher by fingerprint.** The fingerprint is all 256 bits of a hash over both public keys, as spec 08 does for checkpoints. A device has one pin per app, kept in its own storage. The first install needs the fingerprint from the person (typed, read aloud, scanned or pasted), and that is the trust anchor, said plainly: it is as strong as the road the fingerprint came by. After that the pin decides. A release by any other key is refused even if the person is handed that key's fingerprint, because replacing a pin is a separate, deliberate act (not built, G-231).
5. **A version number never goes down on a device.** A device keeps the highest number it has run. An older release, even a correctly signed one, is refused (this is what a hostile store or an old memory card would bring). Two different releases with the same number are both refused (a mistake or two holders of one key). The order entries were written in does not matter: a writer cannot make an old release win by writing it later.
6. **Rollback is two different things, and neither lowers the number.**
   - *Going back on one device*: the device keeps the version before the current one and its files. `rollback` switches to it, works with no signal, and puts the version it left aside, so an update does not bring it straight back. A newer number is still taken.
   - *Going back for everyone*: the publisher ships a new release with a higher number and the old files. Nobody's number goes down, and the history says what happened.
7. **Anyone in a circle may carry a release into it, and carrying proves nothing.** `app.release` is an ordinary data kind. A device that puts a release in checks that it verifies and that its files match the list, so a broken file is not passed on, but it does not judge the publisher. A circle that wants fewer carriers lists the kind in each contributor's allowed kinds (spec 02), which the protocol already enforces.
8. **Same-number tie, wrong references and junk cannot block the real release.** A circle may hold releases from other keys, older numbers, bad file references and unreadable entries. The installer ignores each with a reason it can show, and takes the newest valid one. Only one case stops an update: two valid releases from the pinned key under one number.

## Consequences

- The thing that must be protected is one 32-byte file. Losing it means phones cannot be moved to a new key without a person visiting each one; having it stolen means anyone can publish to every phone that pinned it. Rotation and a lost-key plan are the biggest open item (G-231). Two keys signing together (a threshold) is not built and is not decided here (ADR-0035).
- A farm that only ever installs from a hub or a card never learns the circle's name. The release is the unit, not the circle.
- There is still no way to tell "no newer release exists" from "someone is hiding it" (G-234).
- The ML-DSA library is the one that ADR-0019 already brings in for checkpoints. Its audit status is the same open item as G-059 and Q31. The ML-DSA signature is there to outlast Ed25519; a flaw in it must not be able to let in a release, which is why both must verify.

## Who holds the key (decided 2026-12-06)

The maintainer holds the publisher key, offline, in a file with a passphrase on a drive that is not the
everyday machine, and keeps a second copy in a different place (a drive in another building, not a cloud
folder and not a chat). It never goes to a cloud session, a build job or a repository secret. A second
person is added as a second signer before more than one farm depends on it (G-239). The rotation plan is in G-231.

## Revisit

If a second person starts to publish (then a threshold or two-key rule), if the key is ever lost or leaked in practice, or if the post-quantum scheme for checkpoints changes (ADR-0019, SLH-DSA as the swap): move releases with it.
