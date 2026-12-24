# ADR-0058: Circle apps inside the Kibiina app

Status: proposed 2026-12-23. Adds to ADR-0033 to ADR-0035 and ADR-0048, which
are unchanged. No change to the protocol or to the release format. Sealed apps
(ADR-0068) were added on 2026-12-24.

## Context

**What problem does this solve?** An estate app can reach a circle as a signed
release (ADR-0033), but running it takes the command line, and a web page in a
browser holds its own keys and cannot say no to a bad update. A record keeper
needs: tap the app, use it, records are in the circle with everything else.

**What is the value at scale?** Every estate or farm app we or anyone writes is
a folder of web files. One install of Kibiina gives a household all of them,
with no store, host, account or data bundle: an update costs the changed files,
and an app uses no mobile data at all. The records are the circle's records, so
a lost phone loses nothing and the eight words bring them back.

**What it costs.** A page that runs on the person's device and can read and
write records is the most dangerous thing the app will show. Most of this ADR
is about keeping it in a small box.

## Decision

1. **The engine serves the app, to this device only.** The same server as
   `kibiina app serve` (ADR-0034 point 5) with a stricter mode, started by the
   engine command `apps.open`, on `127.0.0.1`. Every file is hashed against the
   signed list before it is sent. Android shows it in a WebView; the desktop
   app opens it in the system browser (no embedded browser, so no new
   dependency). One server and one bridge for both.
2. **A circle app can only touch its own records.** It reads and writes records
   of kind `web.<app name>.<thing>` and nothing else: not notes, not files, not
   another app's records, not the circle's controls, not the eight words. The
   engine adds the prefix check on every call. The device's role still applies,
   and these records show in the Records screen like any other.
3. **A circle app cannot use the network.** (True only for sealed apps,
   ADR-0068: a web page app can, G-845.) Its pages may talk only to the
   server that sent them (`connect-src 'self'`, no frames, `webrtc 'block'`,
   no referrer, no DNS prefetch). The engine does all syncing. So the sentence
   shown to a person is short and true: this app keeps its records in your
   circle, cannot see your other records and cannot use the internet. It also
   means an app costs no data to use. (Limits below.)
4. **The page proves the app opened it.** `apps.open` returns an address that
   carries a one-time ticket, good for two minutes. The page swaps it for a
   key held by that one tab. Every call that reads, writes or says "started"
   needs the key in a header that a page from elsewhere cannot send. Another
   program on the phone can reach the port but gets only the public app files.
5. **Records travel as words, with data beside them.** A record from an app is
   one line a person can read, then, when the app gives it, a separator
   (U+001E) and the app's own data. Screens show the words. The app gets both
   back. The protocol still never reads the payload (ADR-0004).
6. **Writing is rationed.** An app can write 60 records at once and then one a
   second, each at most 16 KB and half a megabyte at once (refilled over two
   hours), so that a broken loop cannot fill a phone or spend a data bundle
   before someone notices (G-673).
7. **Who decides what runs:**
   - *The publisher* signs (ADR-0033). Nothing unsigned ever runs.
   - *The circle's admin* may vouch for a publisher for everyone (an
     `app.choice` entry), so that only one person compares a fingerprint. A
     member's device takes it only when it has no pin of its own. It never
     replaces a pin (ADR-0033 point 4).
   - *The person* starts every first install and every update. Nothing
     installs by itself (the veto a browser cannot give), and they can go back.
   - *The admin* can stop a version or withdraw an app for the circle. Devices
     that run a stopped version go back to the one before at their next sync,
     with no publisher and no store involved. A stop is never undone; a fixed
     app is a higher version number.
8. **A version that does not open is put aside** (ADR-0048) as before. The
   shell serves no service worker and refuses the app's own: the engine has
   every file and works with no signal, and a worker would sit between the page
   and the engine and could go on showing a version the admin stopped.

## The box on Android

The page runs in a WebView in a process of its own, `:apps`, that has no engine
and no records: a crashing page takes nothing with it, and the WebView's memory
is not part of the process that keeps records in step. It refuses every request
and navigation that is not for its own server, has no file or content access,
cookies, place, camera, pop-ups or downloads, blocks screenshots, keeps the
page's console out of the phone's log, and closes when the app lock is on and
the person leaves. Plain HTTP is allowed by the network security file for
`127.0.0.1` only, and the WebView's usage reports and address checks are off.
The old web views this must run in are G-665.

## The app.choice entry

```
app.choice  [ "kibiina-app-choice/1", app name,
              publisher fingerprint | null (withdrawn),
              [ stopped version ... ] ]
```

It counts only when its author was an admin when they wrote it. The newest one
in replay order names the publisher. Stopped versions are the union of all of
them, so two admins who stop different versions both win.

When what runs changes on a device (a stop, a step back), a page left open
loses its key and cannot read or write until it is opened again.

An admin's say covers circle apps only. It does not reach Kibiina's own builds
(ADR-0057): they are not offered as apps, and their updates ignore it.

## What this does not protect against

- **A publisher who means harm**, pinned by the person or the admin. The box
  limits what such an app can reach (its own records), and on Android the
  WebView also refuses every address but its own. A page can still try to leak
  through channels browsers do not let a page policy close (DNS lookups,
  WebRTC: G-666). On a desktop it can also send the browser to
  another address with data in it. Do not vouch for a publisher you do not
  trust.
- **The system browser on a desktop** is not ours: its extensions can read the
  page. The Android WebView has none.
- **Another user of a shared computer** can reach the port and read the app's
  public files, not records.
- **A phone someone else has unlocked.** The app lock applies to circle apps
  too.

## What we do not do

- No file picker, camera, notifications or background work for circle apps yet.
  An app that needs them waits until the farm app says which.
- No permissions to choose. One box for every app is something a person can
  understand. A second level (read other records) needs a real app asking.
- No catalogue or store (ADR-0035 point 5).

## Revisit

When the farm app runs in the shell on a real phone: whether it needs photos,
whether 16 KB and one write a second fit, and how the old Android WebViews on
the farm's phones behave.
