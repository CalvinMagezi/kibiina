# ADR-0061: A guard worker in the browser that only runs whole, signed releases

Status: proposed (2026-12-23). Replaces the warn-only update check of ADR-0015
point 6. Amends ADR-0034 point 7. Nothing has run on Safari or a real phone.

## The problem

A device with only a browser (the farm's iPad) gets its app from a web host.
Until now a new version was checked by the page, which could warn but not
refuse: the browser swaps in the new worker when every window closes (G-038).
A half-finished deploy, a stale cache that mixes two versions, an old version
served again, a broken version, or files signed by someone else would all end
up running. The worst of these takes away the only screen onto the records
(G-232). The person affected cannot debug it and may have no signal.

## Value at scale

Every browser user of every Kibiina app, for every release. An update now
fetches only the files that changed (a one-line change to the testbed costs the
feed and one page, not the 600 KB app). The price is one extra download when the
app is first installed (the guard's WebAssembly, about 100 KB gzipped) and a
feed of about 6 KB when the app looks for an update, at most twice a day.

## Decision

1. **The worker stops changing with each release.** `sw.js` is a guard: it is
   the same bytes from one release to the next. A release is data it judges.
2. **One release format for both roads.** A web release is a `kibiina app`
   release (ADR-0033): a signed list of files with Ed25519 and ML-DSA-65
   signatures, and the publisher's key changes (ADR-0044). The host serves the
   list as `release.kib` and each file by its own path. The rules (pin, version
   never down, key changes, going back, did it start) are one Rust crate,
   `kibiina-release`, used by the native installer and by the guard
   (`kibiina-guard`, compiled to WebAssembly). They cannot drift.
3. **Veto by not switching.** The guard serves only the files of the running
   release, from its own store, each checked against the signed list. A newer
   release is fetched in the background and offered only when every file is
   here and correct. The person taps "update". Anything else (another
   publisher, an older number, a bad signature, a missing or wrong file) leaves
   the old version running. A file the release does not name is not served,
   even if the host has it.
4. **It goes back by itself.** A first page with `data-confirms-start` is held to
   ADR-0048: two openings without `kibiinaStarted()` and the version before
   runs, with no signal. A person can also go back one version by hand.
5. **The pin is built into the guard** at first install and kept in the guard's
   own store. A changed guard does not move it; only the publisher's spare can
   (ADR-0044).
6. **The app's contract is the same as for `app serve`**: include
   `kibiina-start.js` with `data-confirms-start`, call `kibiinaStarted()` when
   the first screen works. `window.kibiinaGuard` gives the page `status`,
   `check`, `apply` and `rollback`.

## What this does not stop

* **A host that replaces `sw.js` itself.** The browser installs a new worker
  whenever the bytes at that address change, and no page and no old worker can
  refuse it. This is a limit of the web platform, not of our code (G-820). The
  guard makes it visible: it never changes between releases, so any change is
  suspicious, the page says so while the old guard still runs, and
  `scripts/check-host.sh` compares a host with the build from outside. The
  defence is a host we control, with two-factor and no shared logins (Q39).
* **The very first visit.** It trusts whoever sent the link (G-268).
* **A cleared browser.** If the browser drops the guard's store but keeps the
  worker, the next install takes the newest release the pin allows, which may
  be older than one seen before (G-821).
* **A native shell** (a signed package we install) would close the first and
  third. It is not decided here.

## Not chosen

* A check in the page before offering the worker's update (ADR-0015): it cannot
  refuse.
* Subresource integrity or a hashed worker address: the browser offers neither
  for service workers.
* Ed25519 only, with WebCrypto: missing on older phones and Safari before 17,
  and not post-quantum. The guard carries its own checks instead.

## Consequences

* A browser release is made with `kibiina app key new` once and
  `scripts/build-web.sh` with `KIBIINA_APP_KEY` and `KIBIINA_APP_VERSION`. The
  old release key, `sign-release.mjs` and `release.json` are gone. The same
  offline key signs for phones and browsers, which answers most of G-069.
* The guard must stay small and boring. A change to it needs its own review and
  a note to the people who run the app.
* A phone that installed a build made before this ADR keeps its old worker until
  every window closes, then installs the guard and takes the pinned release.

## Revisit

If browsers ship a way to pin a worker (integrity for `register`, or isolated
web apps on phones), or when a native shell is decided. When the A32 and an iPad
have run it: time the first install and check Safari keeps the guard's store.
