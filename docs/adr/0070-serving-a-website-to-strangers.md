# ADR-0070: Serving a website to strangers

Status: proposed. Adds to ADR-0034.

## Context

`app serve` runs an app for the person holding the device. It trusts that: it
takes the page's word that a version started, it counts openings and goes back
when a version never confirms, and it keeps a whole release in the browser.

The owner wants a personal website, and later small public apps, served from
their own computers, with no hosting company. A forwarder that cannot read the
traffic already exists (HQ's `hq edge`, or any TLS proxy on the same machine).
Kibiina's part is to answer what the forwarder brings. Visitors there are
strangers, and many are on phones that pay for every megabyte.

**What problem, for whom, at what scale?** A person who wants a site online
without renting it from a company that holds the files and can switch it off.
One person and one site today, so this stays small: no new dependency, no
server code from the release, no accounts.

## Decision

1. **A separate road, asked for by name.** `app serve --public-host NAME` (once
   per name). Without it nothing changes.
2. **Still the loopback address only.** Kibiina never listens to the network.
   Publishing needs a forwarder on the same machine, set up on purpose.
3. **Every request is a stranger's.** The `Host` must be one of the names. GET
   and HEAD only. Nothing is written: no "started" word, no opening counted, no
   rollback caused by a visitor. No sealed app is served.
4. **No service worker.** It would copy the whole release into each visitor's
   browser. Any worker from before is removed.
5. **Clean addresses.** `/about` finds `about.html` or `about/index.html`. A
   miss gets the release's `404.html`.
6. **A policy that lets a static site run.** Each inline script in a served page
   is named by its SHA-256. The page is one the publisher signed and the server
   checked, so this names exactly the publisher's scripts. `'unsafe-inline'` is
   not used.
7. **Spare the visitor's data.** An `ETag` from the signed list and `304`. A
   `.br` or `.gz` copy is sent when the release carries one. Files under
   `_next/static/` are named by their content and kept for good.

## Consequences

- Everything in a public release is public. Put no secret in it.
- A visitor cannot say a version is broken. The publisher checks the site and
  uses `app rollback`.
- The site is up only while this machine is awake, online and running both
  `app serve` and the forwarder. Keeping them running is the machine's job and
  is not built.
- One request per connection (G-852). Sites near the release limit do not fit
  (G-853).
- TLS, certificates, rate limits and names belong to the forwarder.

## Not decided

Programs that run on the server, and databases. A release holds web files only.
