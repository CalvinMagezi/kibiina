# ADR-0063: A second signer for app releases

Status: proposed 2026-12-23. Closes G-055. Adds to ADR-0033 and ADR-0044.

## Context

An app release is signed with one person's key (ADR-0033). Whoever holds that
file, or can make that person sign, can put code on every device that pinned
them. The app reads the circle's records and holds its keys. One stolen laptop
would be enough for every farm using the app.

Until the guard (ADR-0061) a browser could not refuse a release at all, so a
second signer could only have warned (G-038). Now the phone installer and the
browser guard apply the same rules, so both can insist.

## Decision

1. A publisher may name up to eight **witnesses** and how many of them must
   approve each release. A witness is a person with a release key of their own.
2. The rule is in the manifest (`kibiina-app/3`) and in the pin:
   `H("pin-ruled", keys, spare, H("rule", need, sorted witness keys))`. A device
   that pinned it refuses a release with fewer approvals, and a release that
   names another rule or none has another pin, so it is another publisher.
3. A witness approves with Ed25519 and ML-DSA-65 over the manifest, under
   labels of their own. Approvals travel inside the signed release. They do not
   change the release's name.
4. Only the spare sets, changes or drops a rule, through a key change
   (`kibiina-app-newkey/2`, which names the hash of the rule before and after).
   The working key alone cannot.
5. A publisher with no witnesses signs exactly the bytes they signed before.

## Consequences

- A stolen working key is no longer enough. A thief needs the witnesses' keys
  too, or the spare's 24 words on paper.
- A release waits for another person. A publisher who loses enough witnesses
  uses the spare to set a new rule, and devices follow that change.
- Each approval adds about 5.4 KB to a release.
- A witness signs what the manifest lists. They must look at the app, or build
  it themselves, before they approve: the signature does not prove they did.
- The rule should be set when the key is made. Adding one later costs a key
  change, which uses the spare.
- A host that replaces the browser guard still wins (G-820).

## Revisit

When more than one publisher ships to the same circle, or when builds are
reproducible enough for a witness to check the bytes against the source.
