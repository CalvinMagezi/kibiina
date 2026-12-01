# Hosting probe

A tiny static page that reports what a device and a host can do. Use it before
choosing where an app will live. It is also the start of a 14-day test of
whether a phone or tablet keeps stored data.

It makes no outside requests, has no tracking and stores only a small test
record on the device. Everything it knows stays on the screen.

## Put it on a host

Upload this folder as it is. Any static host works: drag and drop, a Git
connected build with no build step, or a plain file server over HTTPS.

Where the host reads a `_headers` file (some do, some do not), keep it. Where
it does not, set the same headers in the host's settings. The content policy is
strict on purpose: no inline script, no outside files. It allows
`wasm-unsafe-eval` so WebAssembly can run, which the real app will need. If a
host makes this impossible, that is a finding for `docs/HOSTING.md`.

## Read the table

| Row | What it tells you |
|-----|-------------------|
| Secure context | HTTPS is working. Without it nothing else matters |
| Opened from Home Screen | whether you are testing the installed app or a browser tab |
| Service worker | offline use is possible |
| Persistent storage granted | whether the browser promises to keep data. Press the button to ask |
| Canary rows | whether the record written on first open still exists, and how old it is |
| Private file system (OPFS) | whether larger storage is available |
| WebCrypto rows | which crypto the browser has; missing ones are fine, the app brings its own |
| WebAssembly rows | whether code can run under the strict policy |
| Web Locks | whether two tabs can be stopped from writing at once |
| Fetch time | how long this host takes from here. Compare hosts, compare places |
| Clock against the host | how far this device's clock is from the host's |

Red "No" rows are findings, not failures of the probe. Copy the report and put
it in the results log in `docs/LAB.md`.

## The 14-day canary

1. Open the page once from the Home Screen icon. The canary writes a record.
2. Open it again on days 1, 3, 7 and 14, from the icon.
3. If a canary row says the record is gone, the browser cleared the page's storage. Note how many days it had been, and whether the page was installed. That is the answer to scenario S41.

Test two cases on iOS: installed to the Home Screen, and only visited in the
browser. Safari treats them differently and the difference decides how the real
app must be built.

## Updating it

The offline copy is cache first. After you change a file, change `CACHE` in
`sw.js`, or devices will keep showing the old version.
