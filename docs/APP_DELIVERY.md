# App delivery: hosting an app in a circle, with signed releases

Status: a design and a thin prototype, written 2026-12-06. ADR-0033 to ADR-0035 are
accepted as direction by the maintainer; nothing has run on a real phone. It covers the delivery half of BRIEF-04 phase D only.
It does **not** start phase C (a code app), E (a factory) or F (hardware).

## The two questions

**What problem does this solve for a person with little money and a poor
connection?** A new version of an estate app has to reach a farm phone through a
host the farm does not control (a store or a web host), with a connection the
farm may not have, on terms that can change. The phone has no way to know that
the code it is about to run came from us and not from whoever carried it. A bad
update is the worst case: it can take away the only place the records live.

**How much value at the scale we are aiming at?** One publisher, many farms and
many apps, for as long as they run, with no per-farm hosting bill and no store
account. A release costs 5.6 KB of signature plus the files that changed. In the
smoke script a one-line style change moved 27 bytes instead of 153 KB.

**Where this pushes back on the project, honestly.**

- For the single pilot farm this quarter, a static host (`HOSTING.md`, ADR-0015) already works and costs nothing. This layer pays off when a host's terms bite, when phones are offline for weeks, or when there is more than one app. It should not delay the pilot or the gate book (`PILOT-UGANDA.md`), whose larger blocker is that nobody owns the app yet.
- The farmer at the bottom of the pyramid will mostly not hold a phone that can run this (`PILOT-UGANDA.md`, section 1). The value goes first to the record keeper and the group's leader: their app keeps working and gets fixed. That is a smaller claim than "everyone", and it is the true one.
- The publisher needs a computer and a command line. That is us, for now.

## The model in one page

```
publisher (offline key)            any road                 a phone
------------------------      ---------------------      --------------------------
folder of web files  ──pack──>  a carried file (.kibapp)   check: both signatures,
signed list of hashes           or an app.release entry      the pinned publisher,
two signatures                  in a circle (hub, folder,    the version never goes
(Ed25519 + ML-DSA-65)           bundle) with files as        down, every file's hash
                                blobs                      stage files, then switch
                                                            in one rename; keep one
                                                            version back; serve it
                                                            on 127.0.0.1 from its
                                                            own storage
```

The carrier is never trusted. The phone trusts one thing: a publisher key it was
given a fingerprint for (the pin).

## What a phone checks, and what each attack gets

Each row is a test in `crates/kibiina-node/tests/app_delivery.rs` or `app_safety.rs`.

| Someone tries to | What happens |
|------------------|--------------|
| Change one byte of the list, a key or a signature | Refused: the release does not verify |
| Re-sign with a forged Ed25519 key but keep the old ML-DSA half (what a quantum computer could do) | Refused: the second signature covers the first key |
| Publish with another key, with a higher number | Refused: not the pinned publisher |
| Use a stolen working key with their own spare key | Refused: the spare is part of the pin |
| Use a stolen working key of a publisher who has a witness | Refused: not approved, and the witness rule is part of the pin (ADR-0063) |
| Publish a huge version number with a stolen key | Taken, until the publisher changes keys. Then it stops running and the number is forgotten (ADR-0044) |
| Move phones to a key of their own | Refused: only the spare named in the pin can sign a key change |
| Hand over the real, signed, older release (a hostile store, an old card) | Refused: a version never goes down |
| Make two different releases with one number | Both refused, and said so |
| Write an `app.pin` entry as a writer, or name another publisher to a phone that already trusts one | Not counted, or the phone keeps its own and warns (ADR-0067) |
| Write an older release into the circle after the newer one | Ignored: order of writing does not matter |
| Write a release with wrong file bytes, or point it at wrong pieces | Refused at the door, or the right copy is used |
| Cut the update half way (power, link) | The old version keeps running. A retry finishes without fetching again |
| Change a file on the disk after install | It is not served (a 500) and the switch to it is refused |
| Publish a version that opens a white page | Put aside after two openings, the one before runs (ADR-0048), if the app promises to say it started |
| Switch versions while a page is open | The page keeps its whole version until closed (served worker) |
| Fill the circle with junk releases | None is installed; each reason is said once with a count |
| Swap the stored release for another publisher's | `current` fails, the pin is checked at every load |
| Reach the local server by a web page (DNS rebinding) or with a path outside the list | 421 or 404 |

What it does **not** stop: a stolen publisher key before the key change reaches
a phone, code from a thief that already ran (G-464), a single key where no
witness was named (G-239), a hidden newer release (G-234), a first pin taken from
a wrong place (G-230), an admin who points new phones at a publisher of their own
(G-843), a malicious app that was signed on purpose.

## Try it

One device, a few seconds, no network:

```sh
cargo build -p kibiina-cli
sh scripts/lab/app-smoke.sh            # two devices, one folder, the whole story
node scripts/lab/app-browser-check.mjs # opt in: needs Playwright and a browser
```

By hand:

```sh
# The publisher, once, on a machine that is offline. Keep the file and a copy.
# It asks for a passphrase, then prints the spare key on 24 words: write them on
# two papers, two buildings.
kibiina app key new publisher.key
kibiina app key check publisher.key              # passphrase, then the 24 words
kibiina app key show publisher.key               # the fingerprint to hand out

# Each release. The number goes up every time.
kibiina app pack ./site --app dairy --version 1 --key publisher.key --out v1.kibapp

# Road 1: a file, by any means. On the phone:
kibiina app install v1.kibapp --pin "<the fingerprint>"
kibiina app serve --app dairy                    # then open http://localhost:8787

# Road 2: the circle. A farm admin puts it in once, everyone gets it on sync:
kibiina app put v1.kibapp && kibiina sync
kibiina app update --app dairy --pin "<the fingerprint>"   # --pin is needed once

# So that phones which join need not type the fingerprint (admin, once):
kibiina app share-publisher --app dairy && kibiina sync
kibiina app update --app dairy                   # on a phone that joined

# Later
kibiina app status
kibiina app rollback --app dairy                 # one step back, no signal needed
kibiina app clean --app dairy
```

The pack step prints the release id. Give it to the next pack as `--prev`: a
phone that never got a release in between then says so (it still updates).

## The key file's passphrase (ADR-0060)

The key file is sealed under a passphrase. `key show`, `key check`, `key change`
and `pack` ask for it, and it is never shown as you type.

- Use six or more unrelated words (at least 15 characters, plain letters). Keep
  it apart from the key file and from the 24 words.
- A new passphrase: `kibiina app key lock publisher.key --out publisher-new.key`.
  Then delete the old file. Old copies still open with the old passphrase.
- Forgotten: change keys with the 24 words and any release you packed (below).
- A key file made before the lock signs nothing. `app key lock` locks a test
  one. Do not use it for real: make a new key.
- From a script the passphrase is the first line on standard input. `key change`
  from a key file reads the old passphrase, the new one, then the words.

## Changing keys (ADR-0044)

Do this when the key file is lost, stolen or may have been copied. You need the
24 words, and the old key file or any `.kibapp` you packed with it.

```sh
kibiina app key change publisher.key --last-good dairy=12 --out publisher2.key
kibiina app key check publisher2.key             # the new words, on new paper
kibiina app pack ./site --app dairy --version 13 --key publisher2.key --out v13.kibapp
```

- `--last-good` is the highest version you know you made. Give it once for every app the key publishes (G-465). Number the next release above it.
- The change goes out as `publisher2.key.kibkey` (`app put` or `app install` take it) and also inside every release packed with the new key. Phones follow it by themselves. No one has to visit them or type anything.
- A phone running a version above the last good one goes back to the one before, or serves nothing until the next release.
- Run it once. Two runs from the same old key make two different changes, and phones then follow neither.
- Then destroy the old key file and the old words.

If the key file **and** the words are both lost, each phone needs a person, as
before. If only the words are lost you can still publish, but you can no longer
change keys, so check the paper now and then with `app key check`.

A phone or a test machine that installed a release made before spare keys must
install again, with the new fingerprint.

## A second signer: witnesses (ADR-0063)

One stolen laptop should not be enough to put code on every farm. A publisher
can name up to eight **witnesses**, each a person with a key of their own, and
say how many of them must approve a release. Phones and the browser guard then
run nothing with fewer approvals. It is off until a witness is named.

```sh
# The witness, once, on their own machine:
kibiina app key new witness.key
kibiina app key witness-id witness.key           # send this to the publisher

# The publisher, when the key is made (or later with `key change`):
kibiina app key new publisher.key --witness <id>                        # one of one
kibiina app key new publisher.key --witness <id> --witness <id> --need 1 # one of two

# Each release:
kibiina app pack ./site --app dairy --version 1 --key publisher.key --out v1.kibapp
# send v1.kibapp to a witness, and tell them the release id by phone
kibiina app approve v1.kibapp --key witness.key --out v1.kibapp --same-as ./site
```

- Name the witness when you make the key. Adding, changing or dropping one later
  (`key change ... --witness <id>`, or `--witness none`) costs a key change and
  the 24 words. The working key alone cannot do it.
- A witness's 24 words are not needed. If they lose their key, the publisher
  uses their own words to name another.
- Name two and need one if a release must not wait for one person's phone or
  travel.
- A witness should read or build the app before they approve, and give that
  folder as `--same-as`: it refuses if one file differs. A release cannot be
  tried on a phone until it is approved. The release id only shows it is the
  publisher's release, not that the release is good.
- Each approval adds about 5.4 KB to what a phone downloads.

## The Kibiina app's own builds

The app for phones and computers updates through the same releases, one app name
for each kind of device, from a publisher compiled into it
([`app/UPDATES.md`](app/UPDATES.md), ADR-0057).

## The secure context (measured)

BRIEF-04 worried that a page served from the hub on the local network is not a
secure context, so it cannot have a service worker. A page from
`http://127.0.0.1` or `http://localhost` **is** one. `kibiina app serve` listens
there only. We checked in Chromium on 2026-12-06 with
`scripts/lab/app-browser-check.mjs`: the page is a secure context, a worker
registers and goes active, and **after the server was stopped the page still
opened from its worker**. The same script checks that an open page keeps its
version during an update and that a version which does not start is put aside. So the server is needed to update, not to run.

A device with only a browser does not run `app serve`. Its guard worker reads
the same release from a web host and applies the same rules (ADR-0061).

Not checked: Safari and iOS (G-822), Chrome on
a real Android phone after a restart (G-242), and install to the home screen.

## Numbers measured here

| What | Value | Where |
|------|-------|-------|
| Signed release for a five-file app | 5,655 bytes | `what_a_signed_release_costs_in_bytes` |
| Carried file for 192,089 bytes of files | 197,783 bytes | same |
| Both signatures checked | about 0.13 ms (laptop, debug build) | same |
| Update that changes one file of three | 27 bytes of 153,691 fetched | `scripts/lab/app-smoke.sh` |
| Update that changes one 180 KB file of five | 180,000 fetched, 12,089 reused | `a_release_reaches_a_second_device...` |

Nothing here was measured on a cheap phone (G-237).

## Writing an app for this

Two lines make updates safe. In the first page:

```html
<script src="/kibiina-start.js" data-confirms-start></script>
```

and in your script, once the first screen works:

```js
window.kibiinaStarted?.();
```

- `app serve` makes `kibiina-start.js` and a service worker for each release, so the app opens with the server stopped and one page never mixes two versions. Do not add a file of that name, and do not write your own worker (if you must, leave this out with `data-no-worker`, name your cache from the `X-Kibiina-Release` header and take over on the next start, never mid-session).
- The promise (`data-confirms-start`) lets a phone put a broken version aside by itself. **Once a release promises, every later one must**, or phones will put it aside. `app pack` says so when a release does not.
- **Your stored records must still open in the version before.** To change how they are stored, first ship a version that reads both forms, then one that writes the new one (G-376).
- Use script files, not inline script. The page policy forbids inline script and `eval` on purpose (it stops text from another device from running as code). Inline styles are fine.
- Put no secret in the bundle. It is public code and a carried file is plain. `app pack` refuses what looks like a key or a settings file (`.env`, `.pem`, `id_rsa`, a publisher key); `--allow-secret <path>` passes one file you have checked. It catches mistakes, not everything.
- Use relative paths, or paths from `/`. Every file is named in the signed list; a path not in it is a 404.
- Keep to the limits: 1,000 files, 64 MiB, 32 MiB a file (G-236). The worker keeps a second copy in the browser (G-378).
- Keep data in the app's own circle, not in the bundle (ADR-0035 point 4).

## A public website (ADR-0070)

`app serve` is for the person holding the device. To put a site in front of
strangers, name the host it answers to:

```sh
kibiina app pack ./out --app site --version 1 --key publisher.key --out site-1.kibapp
kibiina app install site-1.kibapp --pin <fingerprint>
kibiina app serve --app site --public-host example.com --public-host www.example.com --port 8790
```

It still listens on `127.0.0.1` only. Something on the same machine must end TLS
and pass requests to that port: `hq edge` with the port listed under
`edge_apps`, or any TLS proxy. Visitors can only read. No worker is put in
their browser.

To build the site:

- Export it as plain files. For Next.js set `output: "export"` and
  `images.unoptimized`, and mark `icon`, `apple-icon`, `opengraph-image`,
  `robots` and `sitemap` with `export const dynamic = "force-static"`.
  Redirects written in the server's config do not survive an export.
- To save visitors' data, put a `.br` or `.gz` copy beside each large text file
  before packing.
- Inline scripts in pages work. Inline `onclick` handlers do not.
- The pages may not load scripts, pictures, fonts or frames from other sites.
- The note from `app pack` about "when it has started" can be ignored for a
  website.

A new version installed while the server runs is served at once. Nobody's
browser confirms it, so look at the site and use `app rollback` if it is wrong.

### More than one device serving it

A site can stay up when one device is off, if several serve it. Put each device
in the circle, install the site on each once with the publisher's pin, and run
`app serve --public-host` on each. Whatever ends TLS in front of them has to
send a visitor to one that is awake (`hq edge` does this when a name lists
several devices).

So that a release reaches them all by itself, run this beside the server on
each device:

```sh
while true; do
  kibiina sync
  kibiina app update --app site
  sleep 300
done
```

A new release is then put into the circle once (`app put`, then `sync`) and each
device serves it within about five minutes. Add `--yes` to `app update` to fetch
over a road that costs data without being asked. Devices do not change at the
same moment, so for a few minutes a visitor can get a page from one version and
a file from another. Reload fixes it.

## When an update goes wrong

- **The new version does not start.** Open it a few times, about half a minute apart. The old one comes back by the fourth time, with no signal. `kibiina app status` says which version was put aside. `app serve` must be running.
- **It starts but is wrong.** `kibiina app rollback --app <name>` goes back to the last version that was known to start.
- **For everyone.** The publisher sends the old files again under a higher number.

## Each app has its own address

The first app gets `http://localhost:8787`, the next 8788, and each keeps its
number. A browser takes each port for a different site: two apps on one port
would share their cached pages and records, so `app serve` refuses it.

## Checks to run on real devices (nothing here has)

Add each result to `LAB-RUN-1.md` under the device.

0. On the A32, with a test app that promises: ship a broken version, open it until the old one returns, and time the first screen of a good one (ADR-0048).
1. `sh scripts/lab/app-smoke.sh` on the M4 Mac, the Intel Mac and the A32 (in Termux, `docs/ANDROID.md`). Record the time of each step.
2. On the A32: `app install` of a 2 MB app from a file moved by chat, then `app serve`, then open it in Chrome, add to the home screen, switch to airplane mode, close the server, open the app. This is the real test of the claim above.
3. A version change by hub or folder with the link cut half way (pull the cable or turn Wi-Fi off) and resumed: the old version must run in between.
4. `app rollback` on the phone with no signal.
5. Ask on the farm: how do apps reach these phones today? A chat file, a card, a sharing tool? (This is a guess in ADR-0034.)

## Decided, and still open

1. **Direction:** ADR-0033 to ADR-0035 accepted on 2026-12-06. Delivery half only.
2. **The key:** the maintainer holds it offline, with a second copy elsewhere (ADR-0033, "Who holds the key"), and the spare on paper in two buildings (ADR-0044). The key file is locked with a passphrase (ADR-0060).
3. **The pin in the circle:** an admin who trusts a publisher can share the
   fingerprint as an `app.pin` entry, `["kibiina-app-pin/1", app, fingerprint]`
   (ADR-0067). A device with no pin takes it on its first `app update`, and says
   where it came from. A pin given by hand or already kept is never replaced by
   it. If admins name different publishers, neither is taken.
4. **Still open:** naming a witness before more than one farm (G-239, built,
   ADR-0063), a QR for the fingerprint (G-230), and the device checks above.

## Where the code is

| Path | What |
|------|------|
| `crates/kibiina-release/src/keys.rs` | the working key, the spare on 24 words, the key change (ADR-0044) |
| `crates/kibiina-release/src/rule.rs` | witnesses and approvals (ADR-0063) |
| `crates/kibiina-node/src/app/keyfile.rs` | the publisher's locked key file (ADR-0060) |
| `crates/kibiina-release/src/release.rs` | the manifest, the two signatures, the carried file |
| `crates/kibiina-release/src/rules.rs`, `trial.rs` | who may publish, which version runs, did it start |
| `crates/kibiina-node/src/app/pack.rs` | `pack` |
| `crates/kibiina-node/src/app/install.rs` | the files: stage and switch, rollback, clean |
| `crates/kibiina-guard`, `packages/kibiina-web/guard` | the browser's guard worker (ADR-0061) |
| `crates/kibiina-node/src/app/circle.rs` | `app.release` entries, `app_put`, `app_update` |
| `crates/kibiina-node/src/app/serve.rs` | the loopback server and the port of each app |
| `crates/kibiina-node/src/app/trial.rs` | did the new version start |
| `crates/kibiina-node/src/app/page.rs` | the start script and the worker |
| `crates/kibiina-node/src/app/secrets.rs` | what `pack` refuses |
| `crates/kibiina-crypto/src/pq_sign.rs` | the release key's ML-DSA functions, with their own label and context |
| `crates/kibiina-cli/src/app.rs` | `kibiina app` |
| `crates/kibiina-node/tests/app_delivery.rs`, `app_safety.rs`, `app_keys.rs` | real files and sockets |
| `crates/kibiina-net/tests/app_hub.rs` | a release through a real hub on loopback |
| `crates/kibiina-cli/tests/app_keys.rs` | a key change typed as a publisher would |
| `scripts/lab/app-smoke.sh`, `app-browser-check.mjs` | the story end to end, and the browser check |
