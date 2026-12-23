# Vectors

The files here are format version 1. Format 0 (no suite ids) is no longer read. Its vectors are in git history at commit `477768a` (ADR-0019). The table below is the list for the current set.

| Id | Purpose | Kind |
|----|---------|------|
| V001 | Canonical CBOR of a minimal header | positive |
| V002 | Header with every field set, including null `prev` and `control_head` | positive |
| V003 | Entry id from header and ciphertext hash | positive |
| V004 | Signature over an entry id with a throwaway key | positive |
| V005 | Seal and open a payload under a throwaway epoch key | positive |
| V006 | Two entries chained: `prev` equals the first id | positive |
| V007 | Hybrid clock steps: normal, equal wall time, backward wall time | positive |
| V008 | Replay order of ten entries from three authors | positive |
| V009 | State hash of that replay | positive |
| V010 | Segment envelope for three entries | positive. Moved to M3 with spec 05, not yet produced |
| V011 | Non-canonical encoding of V001 | negative: strict decode |
| V012 | Unknown format version | negative: strict decode |
| V013 | Oversize `kind` | negative: strict decode |
| V014 | Wrong circle id | negative: circle check |
| V015 | Changed `seq` after signing | negative: id check |
| V016 | Signature from another key | negative: signature check |
| V017 | Gap in seq | negative: chain check |
| V018 | Two entries at the same seq with different ids | negative: fork |
| V019 | Flipped bit in ciphertext | kept, never opened (ADR-0039) |
| V020 | Header changed but ciphertext kept | kept, never opened: associated data |

V012 now uses format version 2 as the unknown one. V025 to V027 came with the suite id and the hybrid wrap (ADR-0019): an unknown suite or a wrong key length is rejected (V025), a sealed box of each suite starts with its suite byte (V026), and V027 holds the X-Wing draft's own test vectors, copied unchanged. V028 is the post-quantum signature of a checkpoint (ML-DSA-65).

V029 holds the forms of ADR-0039: a key check, the three payloads that name it, and the name of a key left for a member.

M2 added V021 (control payloads), V022 (circle id) and V023 (one membership story with verdicts; the second reader does not implement the rules yet). Later milestones add vectors for segment names and bundles
(M3), recovery key derivation and the recovery pointer (M4), and checkpoints
(M4).
