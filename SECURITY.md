# Security

**Kibiina is experimental and has not been reviewed. Do not store anything you
cannot afford to lose or leak.** Everything cryptographic is still being built
(see `docs/BUILD_PLAN.md`). What it will and will not protect is in
`docs/THREAT_MODEL.md`.

## Reporting a problem

Please report privately, not in a public issue:

- Use GitHub's "Report a vulnerability" button on the repository's Security
  tab (private vulnerability reporting).
- If that is unavailable, open a public issue that says only "security contact
  wanted" and a maintainer will start a private channel. Put no details in it.

We will acknowledge within a week and tell you what we decide. This is a small
volunteer project: there is no bug bounty and no support contract.

## What counts

Anything that lets someone without a device's key read a circle's contents,
forge or alter an entry, keep access after removal, or learn from a blind
store more than names, sizes and times. Also: a way to lose data silently, and
any secret or personal detail committed to this repository.

## What we promise

- Standard, audited cryptographic crates only; we do not write ciphers (ADR-0006).
- No secrets in the repository; a scan enforces it (`scripts/personal-data-scan.sh`).
- A named review before any resident or personal records go in (M8).
