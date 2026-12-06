# ADR-0034: Delivery by any road, an installer that switches in one step, and the app runs from the device's own storage

Status: accepted 2026-12-06 by the maintainer (direction only: the prototype has not run on a real phone). Builds on ADR-0033 and answers the "page served from a hub is not a secure context" item in BRIEF-04.

## Context

A release (ADR-0033) has to get from the publisher to a phone that may have no
signal for weeks, and has to run there. The usual ways fail the people we build
for: a store needs an account, a fee, a review and a good connection; a web host
needs a connection every time the page is opened afresh and its terms can
change (`docs/HOSTING.md`); a plain local address (`http://192.168.x.x`) is not a
secure context, so a page from it cannot have a service worker or `crypto.subtle`
(BRIEF-04, item 2). And a road people may already use to pass apps around is a
file in a chat, on a memory card or by a phone-to-phone sharing tool (we have
not measured this on a farm, so it is a question to ask there, see docs/APP_DELIVERY.md). Whatever we build should make that road
safe, not compete with it.

## Decision

1. **Three roads, one check.** A release reaches a device by (a) the circle: the signed release rides in an `app.release` entry and its files are blobs (spec 07), so the hub, a shared folder and `.circle` bundles all carry it and a cut link resumes; (b) a **carried file**, `*.kibapp`: the signed release and every file's bytes in one file, which any chat, cable or card can move; (c) nothing, if the device is the publisher's. Every road ends in the same `check` (ADR-0033). The carrier is never trusted and never needs to be.
2. **The delta is the file.** Files are stored by hash (`objects/<hash>`), shared by all versions. An update asks the signed list which hashes the device lacks and fetches only those. In the end-to-end script a one-line style change moves 27 bytes, not 153 KB. A changed file travels whole; finer deltas and compression are later (G-245, G-246).
3. **Stage, check, switch.** Files are written to `objects/` first, each checked against its hash. Then every file is read back and hashed, the signed release is stored, and one small `state` file is replaced in a single rename. Until that rename the old version runs unchanged. A cut at any moment leaves the old version or the new one, never a mix, and a retry resumes with no refetch. A file damaged on the disk since it arrived stops the switch.
4. **Two versions are kept: the current one and the one before.** `clean` removes the rest. This is the disk cost of a safe rollback: one more copy of what changed, not of the app.
5. **The app runs from the device's own storage through `kibiina app serve`.** It listens on `127.0.0.1` only (the port is the only argument, so no other address can be asked for), answers GET and HEAD, checks `Host` (a web page cannot reach it through DNS rebinding), serves a path only if the signed list names it, hashes each file again before sending it, and refuses (500) a file changed on the disk. A page from `http://127.0.0.1` or `http://localhost` is a secure context in current browsers, so a service worker, `crypto.subtle` and install to the home screen work with no certificate and no outside host. We checked this in Chromium (`scripts/lab/app-browser-check.mjs`): secure context true, worker active, and after the server was stopped the page still opened from its worker. Consequence for design: after the first load the server is needed to **update**, not to **run**.
6. **A strict default policy for pages.** The server sends `script-src 'self' 'wasm-unsafe-eval'` (no inline script, no `eval`), so text that reaches a page from another device cannot run as code, and `object-src 'none'`, `frame-ancestors 'none'`, `nosniff`. Styles may be inline, pictures may be data or blob addresses, and the page may call a store or hub. A policy carried in the signed list is later (G-241). This is a real constraint on apps and it caught our own first test page, which used an inline script.
7. **Devices with only a browser (an iPad, a phone without Termux) cannot use decision 5.** They keep ADR-0015: the page, a worker and a signed manifest checked against a key pinned in the installed code. That check warns, it cannot veto a release (G-038). We say so on the screen that says "up to date". A native shell is the real answer for them and is not decided here (G-232).
8. **The installer is a library first.** `kibiina_node::app` holds the rules and `kibiina app` is a thin layer over it: `key`, `pack`, `put`, `install`, `update`, `status`, `rollback`, `serve`, `clean`. A phone runs the same command as a laptop (Termux, `docs/ANDROID.md`).

## Consequences

- The publisher needs a computer and a command line. That is us, for now (ADR-0007). No farm manager publishes.
- A farm's circle carries the app's bytes on every member for the two versions kept (decision 4), against the per-device budget (G-045). A 600 KB app is small against a photo.
- A hostile device in the circle can fill it with junk releases up to the per-author cap (G-238). It cannot get one installed.
- `app serve` is a long-running process. On Android it may be stopped by the system when the phone sleeps. Because the page and its worker are cached after the first load, that costs updates, not use (G-242, to be measured on a real phone).
- A page that is open while an update switches versions can fetch a file of the new version (G-235). A prefix per release fixes it and is not built.

## Revisit

When the farm app (a consumer) exists and says what bundle size, file count and update rhythm it really has; when the A32 run shows how verify and install behave on a cheap phone (G-237); when a second road (Bluetooth or a local network discovery) is wanted (Q23).
