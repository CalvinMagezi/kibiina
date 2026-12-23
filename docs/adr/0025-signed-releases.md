# ADR-0025: Releases are signed with an offline key, and the installer checks it

Status: proposed 2026-12-05. Answers Q32 and closes the signing half of G-067. Needs the maintainer's yes and a key ceremony before the next release tag (`docs/RELEASING.md`).

## Context

A release held four tarballs and checksums that lived on the same page as the files. Whoever could change a file could change its checksum, so the checksums only caught a broken download. Anyone who installs Kibiina on a farm phone is trusting the release page completely, and the maintainer cannot spend money on build servers, a hardware security module or a certificate authority.

Four facts shaped the choice:

1. The check has to run on a Mac, a Linux laptop and a cheap Android phone in Termux with nothing new installed. OpenSSH is already there on the first two and is one `pkg install openssh` on the third.
2. The root of trust must be something a person holds, offline, not a token inside a CI job that a stolen workflow could use.
3. GitHub can also say which workflow and commit made a file (artifact attestations, signed through Sigstore). That is useful, but it trusts GitHub's identity system, not a key we hold.
4. No post-quantum signature check exists on stock devices. OpenSSH has none. OpenSSL has them from version 3.5 (April 2025), which is not on a stock Mac and not reliably on a phone.

## Decision

1. **One offline Ed25519 key signs `SHA256SUMS`.** The file lists every tarball and `install.sh`. The signature is an OpenSSH signature (`ssh-keygen -Y sign`) in the namespace `kibiina-release`. The key sits on the maintainer's machine behind a passphrase, with a backup copy kept somewhere else. It is never in CI and never in a repository secret. The release workflow builds and uploads a **draft**. The maintainer runs `scripts/sign-sums.sh`, which downloads the draft, checks every file against `SHA256SUMS`, checks the build record where `gh attestation` exists, shows the list, signs, checks its own signature against the key the repository publishes, and uploads `SHA256SUMS.sig`. Then the maintainer publishes.
2. **`install.sh` refuses an unsigned release.** It fetches `SHA256SUMS` and `SHA256SUMS.sig`, verifies the signature with `ssh-keygen -Y verify`, takes the tarball's checksum only from the signed file, and compares. A missing signature, a wrong key, a wrong namespace, a tarball not in the list and a changed tarball each stop the install, and a test proves each one (`scripts/install-signature-test.sh`). Without `ssh-keygen` it stops and says how to get it. Two other ways in stay: `--sha256` with a checksum the maintainer sent by another road, and `--unsigned-ok`, which prints a warning.
3. **The public key lives in the repository** at `release/allowed_signers` (one line). The release workflow refuses to tag a release without it and copies it into the `install.sh` it attaches. The installer prints the key's fingerprint, and `--key-fingerprint` pins it. The maintainer gives the fingerprint to the people who install, by a road that is not the release page (a message, a call, a printed card in the lab).
4. **Provenance is a second, independent line**, added in its own change: GitHub's attestation action, pinned to a full commit hash. We checked that hash with `git ls-remote` against the action's own repository, so no third party and no API lookup is involved. `sign-sums.sh` checks it before signing. `install.sh` does not, because it would need the `gh` tool on the device.
5. **Reproducible as far as practical.** Packing is already byte for byte repeatable. A second job builds one target twice, in different folders, and compares. Two different machines building one tag and agreeing stays a goal, not a promise.
6. **No post-quantum signature in the installer yet.** A forged release needs a quantum computer **at the time of install**. Signatures are not at risk from recorded traffic, which is why ADR-0019 puts the key wrap first. The plan: the `kibiina` command itself will check updates with Ed25519 and ML-DSA-65 together, using the library that ADR-0019 already brings in for checkpoints, so one implementation is audited and no outside tool is needed. SLH-DSA (hash based, FIPS 205) stays the swap if lattice cryptanalysis moves, as `docs/RELEASING.md` already says. Until then the key is rotated rather than kept for years.

Rejected: GPG (heavy, absent on a Mac, hard to explain), minisign (a new tool on every phone), Sigstore keyless as the only root (needs the network at install time and trusts GitHub's account system, with no offline key anyone holds), and `openssl` for Ed25519 (a stock Mac ships LibreSSL, which differs).

## What this does not stop

- **A swapped `install.sh`.** If someone who controls the release page replaces `install.sh` with one that holds their own key, the installer will verify their signature. The fingerprint check is what catches it, and it works only if the person compared it with a fingerprint they got another way. We say so in `docs/INSTALL.md`. A first install is trust on first use until they do.
- **A malicious build that CI itself makes.** The maintainer signs what CI built. The build record shows which workflow and commit made it, and the repeat build lets anyone else check the bytes, but a reviewer must still read what changed in the workflow and the code.
- **A stolen key.** Rotation is a pull request that changes `release/allowed_signers`, a new tag, and a notice with the new fingerprint. Old releases keep the old key inside their own `install.sh`.
- **Rollback to an older, signed, vulnerable release.** The installer takes the version from itself, not from the network, so it installs what the script was built for. A newer-version notice is future work.

## Consequences

- The next release tag waits for a key ceremony. It takes a few minutes and a USB stick. Until then the workflow refuses to make a release.
- Added 2026-12-23 (G-488): the Mac tarballs are listed in `SHA256SUMS-macos`, signed the same way, so that a release never waits for a Mac runner. `SHA256SUMS` lists the Linux tarballs and `install.sh`.
- `SHA256SUMS` now includes `install.sh`. The per-file `.sha256` files stay for the build jobs and for a person with only one tarball.
- The installer's own filled-in copy had a bug: the release workflow's `sed` rewrote the placeholder inside the "not filled in" test too, so a release installer refused itself (G-165). It is fixed here and the test builds a filled-in copy.

## Revisit

When the `kibiina` command can verify its own updates (the post-quantum step), when a second maintainer joins and can co-sign, or if a phone in the lab turns out not to have `ssh-keygen` and no way to get it.
