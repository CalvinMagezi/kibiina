# Specification

Draft v0. Everything here is a proposal until the spike (ADR-0003) and the
conformance vectors confirm it. Where the text says **proposed**, a build
session may change it, but only by editing the spec and recording why in an
ADR. Code that disagrees with the spec is a bug in one of them.

Read in order:

| File | Covers |
|------|--------|
| `00-overview.md` | Words used, goals, non-goals, the seven invariants |
| `01-keys-and-identity.md` | Device keys, circle keys, domain labels, where secrets live |
| `02-circle-and-membership.md` | Creating a circle, roles, adding and removing members, rotation |
| `03-entry-format.md` | Header, sealing, ids, signatures, ordering, clocks, size budget |
| `04-sync.md` | Heads, wants, the conversation, files as transport, rollback |
| `05-segments-and-blind-stores.md` | Segment names, immutability, the blind store contract |
| `06-recovery.md` | Words, recovery card, restore test, health |
| `07-blobs.md` | Photos and other large attachments |
| `08-checkpoints.md` | Signed summaries a partner can verify |

Keywords MUST, SHOULD and MAY are used in the usual way.
