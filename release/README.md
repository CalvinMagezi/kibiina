# Release key

`allowed_signers` (one line) holds the public half of the key that signs
`SHA256SUMS` for each release. The private half never enters this repository or
CI. It does not exist yet: the maintainer makes it (`docs/RELEASING.md`, "The
release key"), and the release workflow refuses to tag until this file is here.
Reasoning: `docs/adr/0025-signed-releases.md`.
