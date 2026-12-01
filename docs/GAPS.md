# Gaps log

Everything surprising we find while building and testing goes here, the same
session it is found, before it is fixed. A gap found and fixed silently is
knowledge lost.

## How to write one

Copy the template to the bottom. Number gaps G-001, G-002 in order. Never
renumber. Close a gap by setting its status, not by deleting it.

Severity: **blocker** (cannot ship the milestone), **high** (data loss, leak or
wrong result is possible), **medium** (works but costs users real trouble),
**low** (rough edge).

Status: open, decided (a choice is made and recorded), fixed, accepted (we know
and live with it, with a reason), duplicate.

## Seed gaps known before any code

These come from reading the design, not from running it. They are listed so the
first session does not rediscover them.

| ID | Gap | Severity | Status | Where decided |
|----|-----|----------|--------|---------------|
| G-001 | Browser key storage: no portable non-extractable Ed25519 key, so a stolen unlocked iPad exposes the device key | high | open | spec 01, ADR to write at M5 |
| G-002 | Recovery phrase length: six words is 66 bits, weak against an offline guesser who can read the store | high | open | Q2 |
| G-003 | Contributors can write allowed kinds but the protocol cannot make their entries drafts. Apps must | medium | open | CONSUMERS |
| G-004 | Read-only access for outsiders (investors) is not a role. Needs a view circle or a signed export | medium | open | Q9 |
| G-005 | iOS storage eviction behaviour for installed and uninstalled web apps is assumed, not measured | high | open | S41, hosting probe |
| G-006 | Browsers cannot dial peers directly. The iPad depends on a blind store or relay | medium | accepted | ADR-0005 |
| G-007 | Blob chunk hashes may let a store guess known files | low | open | spec 07 |
| G-008 | More than three admins is not specified | low | accepted | spec 02 |
| G-009 | Erasure versus append-only history, and Uganda's data protection rules | medium | open | Q8 |
| G-010 | Hard links are needed by the folder store. Some file systems lack them | low | open | spec 05 |
| G-011 | Google Drive allows two files with the same name, so `put_if_absent` is not atomic there. Same-name writers could race | medium | open | spec 05, PRIOR_ART |
| G-012 | OpenDAL supports `if_not_exists` only on services that advertise it and refuses otherwise. Each store driver needs a capability check at startup | medium | open | ADR-0010 |
| G-013 | n0's public iroh relays are rate limited and can change at any time. A relay we depend on must be one we run, or we use direct-only | medium | open | PRIOR_ART |
| G-014 | Garage documents no support for conditional writes or versioning. Test before using it as a store | low | open | ADR-0010 |

## Template

```
### G-NNN Short title
- Found: date, session, scenario id (or "reading")
- Expected:
- Actual:
- Severity:
- Status:
- Decision or fix: link to ADR, spec change or commit
```

## Log

(nothing found by running code yet)
