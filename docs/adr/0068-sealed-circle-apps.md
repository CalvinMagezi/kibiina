# ADR-0068: Sealed circle apps run where there is no window

Status: accepted 2026-12-24 (built). Adds to ADR-0058. No change to the protocol
or to the release format.

## Context

**What problem does this solve?** A circle app sees a farm's or a group's
records. ADR-0058 told the person "this app cannot use the internet". That was
not true: current Chrome does not know the `webrtc 'block'` page rule at all
(G-845), so a page app can open a WebRTC connection and send what it sees to any
address, hidden in a user name or in DNS lookups. On a computer it can also just
send the browser to another address. No page policy closes these on every
browser we meet (G-666).

**What is the value at scale?** If the promise holds by construction, a person
can run an app from a stranger: the app cannot take their records anywhere. That
is what lets apps spread from phone to phone with no store, review team or
account. It also means an app never spends a data bundle.

## Decision

1. **A release whose entry is a script is a sealed app.** `entry` ends in `.js`.
   Nothing else in the release format changes, so signing, carrying, updating
   and going back work as they did. An older Kibiina shows the script as text
   and runs none of it.
2. **The app's code runs in a web worker.** A worker has no `window`, no
   `document`, no `RTCPeerConnection`, no links, frames or navigation, on every
   engine. Its own page policy (`default-src 'none'; script-src 'self';
   connect-src 'self'`) shuts `fetch`, sockets, `importScripts` from elsewhere
   and workers from `blob:`.
3. **The window runs only our code.** The engine serves its own small page, two
   scripts and a style. It draws what the app asks for: a title, text, a form, a
   button, a list. Every word is set as text; no address, style or HTML from the
   app is used; counts and lengths are cut. It holds the key for the records;
   the app never sees it.
4. **The app's files are never pages.** HTML and SVG are served as plain text,
   so nothing of the app can run in a window.
5. **The shell says "started"** when the app first shows a screen, so the step
   back of ADR-0048 needs nothing from the publisher.
6. **Once sealed, always sealed.** A device that ran a sealed version refuses a
   page version (`app.unsealed`), and keeps no page version to go back to. A
   publisher cannot quietly turn a safe app into one that can send.
7. **The person is told which kind it is** before adding it. Web page apps
   (ADR-0058) still run, with the honest words: the maker could send out what
   the app sees.

## Checked

`scripts/lab/circle-app-check.mjs` runs the sample milk log and an app that
tries every way out, against a listening web server and UDP port: nothing
arrives. Run on Chromium 159, and by hand on Chromium 83 (Android 11) and 58
(Android 8 as shipped) with `OLD_CHROME`. Firefox and Safari were not run
(G-848). The Android emulator test adds and uses the sample inside the box on
Android 8.

## What this does not protect against

- A page app, which is why it is named as one.
- Words that mislead: a sealed app can still ask a person to type something and
  put it in a record the circle sees.
- A browser fault that breaks the worker's box.
- The system browser on a desktop and its extensions (ADR-0058).

## What we do not do

No pictures, styles or custom layouts from the app yet. An app that needs a
chart or a photo waits until the farm app says so (G-668). The view is small on
purpose: it can be drawn by a native shell later, with no web view at all.

## Revisit

When the farm app is written: whether the blocks are enough. If page apps are
never needed, drop them and keep one promise.
