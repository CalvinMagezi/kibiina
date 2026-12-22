# ADR-0041: An update that fails safely

Status: proposed (2026-12-22). Changes what a device keeps and serves, not the
signed release or any wire format. Adds to ADR-0033 point 6 and ADR-0034
points 4 and 5.

## Context

The worst case for the person we build for (ADR-0035) is an update that takes
away the only place their records live. ADR-0034 left three ways for that to
happen or to look like it: a new version that opens a white page needs someone
who knows to type `app rollback` (G-233); a page open during a switch could mix
two versions (G-235); and an app's own service worker could serve the old
version for ever (G-243). Nobody on a farm will debug any of these.

## Decision

1. **`app serve` makes two files for the installed release.** `kibiina-start.js` defines `kibiinaStarted()` and registers `kibiina-sw.js`, a worker that keeps every file of one release and answers only from that set. A newer release is a new worker, which waits until the old pages are closed. Both are made from the installed release, so a publisher writes no caching rules. A release cannot hold a file of either name.
2. **A first page may promise to say it has started**, with `data-confirms-start` on the start script tag. It then calls `kibiinaStarted()` when its first screen works. The promise is inside a signed file, so the carrier cannot add or remove it.
3. **Two openings, then back.** After an update the server counts openings of the first page (from the browser, or told by the worker when it answers from its cache), at least 20 seconds apart. If two pass with no word, the next opening puts that version aside and the one before runs. No signal is needed. A word that arrives late brings the version back, because it did start.
4. **A release is held to the promise if it makes it, or if the one before it did.** A page too broken to carry the promise must not escape. So once an app promises, every later release must.
5. **The version kept to go back to is the last one that showed it starts.** Updates that nobody opened do not push it out.
6. **Nothing changes in the `state` file.** The count lives in a new `trial` file that only the server writes, and a failed version is applied on top of `state` at every read. An older command ignores it.
7. **Old versions are removed by the update itself** (G-247), keeping the running one and the one to go back to.
8. **Each app keeps its own port** (G-375), because a browser takes a port for a site and two apps on one port would share caches and records.

## What we did not do

- **A new field in the signed release** for the promise. It would be a new format that no installed command can read, for one bit that a file already carries.
- **A prefix per release (`/v/<id>/`)**, G-235's first plan. A worker registered there covers only that prefix, so the installed home screen page would stop opening without the server.
- **A cap on junk releases in the circle's history** (G-238). The history is the protocol's, and limiting it is a storage budget decision (G-045). The installer now checks the publisher before the signatures, stops after four bad signatures from one member, and reports each reason once. The control that stops junk is the circle's roles: a contributor whose allowed kinds leave out `app.release` cannot carry one.

## Consequences

- A broken release on a phone is undone by opening the app a few times. With the worker in charge the old version shows on the fourth opening.
- **An app's stored data must still open in the version before** (G-376). A release that changes how records are stored in a way the old one cannot read turns a safe step back into an app that cannot show its records. Change storage in two releases: first one that reads both, then one that writes the new form.
- Counting needs `app serve` running. With it stopped the cached app still opens, and nothing is counted until it runs again (G-377).
- The worker is a second copy of the app on the phone, in the browser's storage (G-378). `data-no-worker` turns it off.
- A false alarm is possible: a person who closes a slow first screen twice before it is up, 20 seconds apart. The late word undoes it if the page gets that far. Otherwise the publisher sends the same files under a higher number.
- Checked in Chromium (`scripts/lab/app-browser-check.mjs`). Not run on a phone, not run in Safari.

## Revisit

When the farm app's first screen is timed on a cheap phone (is 20 seconds and
two tries right?), and if an app needs its own service worker.
