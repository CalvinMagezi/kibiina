# ADR-0035: What app delivery is for, what it will not do, and when we stop

Status: accepted 2026-12-06 by the maintainer (direction only: the prototype has not run on a real phone). Does **not** approve BRIEF-04 phases C, E or F.
Since 2026-12-23 the Kibiina app (ADR-0050) plans a shell that shows signed
circle apps, so the shell of point 5's "no hosting product" is no longer ruled
out. Points 2 to 5 still hold.

## Context

BRIEF-04 grew from "keep a folder" to a code app, a release path, an automated
factory and hardware. Only the first piece (`keep`) and the hub are built. The
risk is the one ADR-0007 names: a second job for a small team. The product
questions come first.

**Who is the user?** Two people. The first is the staff and relatives on a farm
or estate who use an estate app on a cheap phone with little data. They want the
app to open, to keep working, and to get a fix without anyone coming with a cable.
The second is the maintainer, who has to ship that fix to many farms without a
store account, a server bill or a good connection. A broken update is the worst
case for the first person: it can take away the only place their records live.

**What is the problem?** Today a new version reaches a farm phone only through a
host the farm does not control (a store or a web host), with a connection the
farm may not have, on terms that can change. We found no way for a phone to know
that the code it is about to run came from us and not from whoever carried it.

**What is the value at scale?** One publisher, many farms and apps, for as long as
they run, with no per-farm hosting and no per-farm account. The cost per release
is a signature of 5.6 KB and the changed files. The honest limit: for the single
pilot farm this quarter a static host (ADR-0015, `docs/HOSTING.md`) works and
costs nothing, so this layer pays off when hosts' terms bite, when phones are
offline for weeks, or when there are several apps. It does not need to be
finished before the pilot.

## Decision

1. **We commit to the delivery half only:** the signed release (ADR-0033), the roads and the installer (ADR-0034), the docs and the prototype in this change. That is the part of phase D that no other piece depends on.
2. **We do not commit to phases C, E or F.** No code app, no history, no branches. No automated builders and verifiers, no two-member release rule. No hardware. A release here is files in a folder that a person packs by hand. Phase C's growth numbers and its storage rules (BRIEF-04, "What a code circle needs") are not touched.
3. **Static web bundles only.** HTML, script, style, WebAssembly, images, data. Never a native program: nothing here installs or runs an executable, and the Kibiina command's own update stays with ADR-0025. A release that is not a folder of web files is refused by the format (every path is checked as `keep` checks it, no hidden names, no links).
4. **An app's code and its data live apart.** Releases are public code and must never hold a secret (G-240). The app's data stays in its own circle. By default a release rides in the farm's circle because every phone already holds it, but a publisher who serves many farms is **not** a member of any of them: the farm's admin carries the release in (`app put`), which is a human step that is also a chance to look before it goes to every phone.
5. **No hosting product.** We do not run a catalogue, a registry, accounts, analytics or a store. A publisher gives the fingerprint to a farm by a road of their choice. A public feed that many farms pull from with no admin step is a later question and is recorded (G-249), not built.
6. **A second signer is the first thing to add if this is used for real.** One key on one machine is the weak point (G-231, G-239). The design allows more than one signature on a release in a later version; it is not built, and it is not phase E.
7. **The kill rule of ADR-0007 holds.** If keeping this alive takes more than a day a week, cut it. At most two efforts are active: the farm pilot and this.

## Consequences

- BRIEF-04 stays "proposed". Its phases C, E and F still wait for a yes. This change adds a design and a prototype to phase D and says so in the brief.
- Before anyone relies on this for a real farm: the device checks in `docs/APP_DELIVERY.md` (a real phone, a real update by hub, a cut link) must be run, G-231 (key loss) needs a plan the maintainer accepts, and the audit of the post-quantum library (G-059) must be read by a person.
- If the farm app turns out to be one small page, the whole layer may be more than it needs, and that is a fine thing to learn early.

## Revisit

After the pilot farm's first real update by this road, or if the farm app's bundle is larger than the limits in G-236, or if another team wants to publish through it.
