# Hosting the frontend

The app is static code with no data in it, so any static host will do, and the
host cannot read anything. That makes hosting a choice about terms, reach and
trust, not about architecture.

## What is known and what is not

| Fact | Status |
|------|--------|
| Vercel's free Hobby plan is for personal, non-commercial use only. A tool that supports a business, even a small one, is likely commercial. A family farm seeking an investor should assume it does not qualify | read from Vercel's published terms in December 2026; re-read before relying on it |
| Every other host's free tier terms | **not checked yet**. Read each before use. Do not assume |
| Whether any candidate is fast from Uganda | not measured. The probe measures it |
| Whether iOS keeps data for an installed web app across weeks | assumed, not measured. The probe's canary measures it (S41) |

## The shared place (the blind store) in the browser

The app talks to its store through three calls (spec 05): list, get and put-if-absent.
Until the farm chooses a store (Q3), `tools/blind-server.mjs` is the stand-in, and the
contract it speaks is in `packages/kibiina-web/src/http-store.ts`:

| Call | HTTP |
|------|------|
| list | `GET /?list=<prefix>` returns a JSON array of names |
| get | `GET /<name>` returns the bytes or 404 |
| put-if-absent | `PUT /<name>` with `If-None-Match: *`: 201 written, 412 taken |

### The hub speaks the same calls, from the command

For devices that run the command (laptops, Termux phones), `kibiina hub` serves
the same three calls, with proofs instead of a plain token, quotas, resumable
pieces and cheap listings (`docs/HUB.md`, ADR-0021). It is the store of choice
for the native road. A browser page cannot use it yet (G-083), so the Node
reference store below stays the browser's stand-in.

### The app and its store on one origin (G-273)

For a lab run, or any small group whose keeper has a laptop, one process can
serve both: `node tools/blind-server.mjs --dir <folder> --site <built app>` puts the
app at `/` and the store at `/store/`. A tunnel to that one port gives a phone an
https link and nothing else to set up. A token is required, any page but the app's
own is refused even with the token, and the link carries the token after the `#`
so it never reaches a log (G-274). `scripts/lab/web-host.sh` does all of it and
prints the links; the run is in `LAB-RUN-2.md`. The tunnel is a lab road: a random
tunnel address moves every run (G-275) and its provider can serve different code
(G-276). The farm's host is still a decision for the maintainer (Q39).

### Running the reference store safely (G-060)

`tools/blind-server.mjs` is a stand-in, but people will leave it running on a
laptop or a spare phone, so it is safe by default:

| Setting | Default | Why |
|---------|---------|-----|
| `--host` | `127.0.0.1` | Only this machine can reach it. To serve other devices pass `--host 0.0.0.0`, and then a token of 16 or more characters is required or it will not start |
| token | none on loopback | Give it as `KIBIINA_STORE_TOKEN`, not `--token`: a command line shows in the process list |
| `--max-bytes` | 1 GiB (0 for no limit) | One bad client cannot fill the disk. A full store answers 507 |
| Host header | must name this machine on loopback | Stops a web page reaching it through DNS rebinding. Add a tunnel's name with `--allow-host` |
| CORS | pages from this machine only, unless a token is set | A tokenless store cannot be written from a stranger's web page. `--origin <url>` (repeatable) lists the pages allowed |

```sh
KIBIINA_STORE_TOKEN="$(openssl rand -base64 24)" \
  node tools/blind-server.mjs --dir /srv/kibiina-store --host 0.0.0.0 --port 8787 --origin https://app.example
```

It holds ciphertext, so a leak shows names, sizes and times only (spec 05).
Put it behind HTTPS (a tunnel or a reverse proxy) before any phone outside the
building uses it: the token travels in a header. It is still not a product: no
rate limit per client, no deletion, one process. A hub that needs no Node is still to do (docs/NEXT.md, section 4).

A real store needs a small adapter that makes these three calls out of its own API, and
must answer the browser's cross-origin check (CORS) for the app's address. What to
check before choosing one, each with a date when read (nothing here is checked yet):

| Question | Why it matters |
|----------|----------------|
| Can it refuse to overwrite an existing name, atomically (`If-None-Match: *` or the like)? | put-if-absent. Google Drive allows two files of one name (G-011) |
| Does it answer CORS preflights for the app's origin, with the headers `authorization`, `if-none-match`? | the page calls it directly |
| Can write access be scoped to one folder or prefix, and revoked? | removing a member must be able to cut it off |
| Free tier terms for a farm or small business | same question as the host |
| Listing cost for a few hundred names | the page lists on every sync |

## Requirements for a host

| Requirement | Why |
|-------------|-----|
| Free tier whose terms allow a farm or a small business | no surprise bill, no violation |
| HTTPS with a stable address | service workers and installs need it |
| Control of response headers (CSP, caching) | the app ships a strict policy |
| Serves a service worker and a manifest | offline and install |
| No script injection, no ad or analytics injection | the host must not change our code |
| Lets us pin and roll back versions | recover from a bad release |
| Account we own, with a second owner possible | not lost with one person |
| A way to mirror the same bundle elsewhere | no single host to depend on |
| Reasonable latency from the farm | first load matters on a slow link |

## Candidates to evaluate

Fill the table with facts you checked, with the date and the source. Leave
"unknown" until then.

| Host | Free tier allows business use? | Custom headers | Custom domain | Nearest edge to Uganda | Checked on | Notes |
|------|-------------------------------|----------------|---------------|------------------------|------------|-------|
| Vercel Hobby | no, personal and non-commercial only | yes | yes | unknown | read Dec 2026 | probably not suitable for the farm |
| Cloudflare static assets or Pages | unknown | unknown | unknown | unknown | | |
| GitHub Pages | unknown | no custom headers expected | yes | unknown | | static only; check its terms on business use |
| Netlify | unknown | unknown | unknown | unknown | | |
| Codeberg Pages or similar | unknown | unknown | unknown | unknown | | |
| A home laptop behind a tunnel | n/a | yes | maybe | local | | single point of failure; good as a mirror |
| Object storage with static hosting | unknown | unknown | unknown | unknown | | |

## How to test a host (about 20 minutes each)

1. Put `apps/hosting-probe/` on the host. Use its `_headers` file where the host reads one, or set the same headers in its settings.
2. Open the address on a laptop and read the report. Note any red rows.
3. Open it on the farm iPad's model of device and on an Android phone. Add it to the home screen. Open it again from the icon.
4. Press "Ask for persistent storage" and note the answer.
5. Switch on airplane mode, close the app, open it again. It should load. Record whether it did.
6. Paste the page's "Copy report" output into the results log in `docs/LAB.md`.
7. Leave it for 14 days. Open it on days 1, 3, 7, 14. The canary shows whether the stored record survived and how many days it has been there.

Decision rule: prefer the host with the clearest free-tier terms for business
use, then the one that kept the canary alive on iOS, then the fastest from
Uganda. Always keep a second host serving the same bytes.

## Integrity of what the host serves

A compromised host could serve different code. What the app does about it
(ADR-0061):

1. The release is a `kibiina app` release: a list of files with their hashes,
   signed with the publisher's offline key (Ed25519 and ML-DSA-65). The host
   serves it as `release.kib`.
2. The guard (`sw.js`) takes only a newer release from that publisher, switches
   only when every file is here and correct, and goes back by itself if the new
   one does not start.
3. **The guard itself is the one thing the host can swap (G-820).** It does not
   change between releases, so watch it: run `./scripts/check-host.sh <address>`
   after each publish and now and then after. Use a host account we own with
   two-factor and no shared login.
4. Updates apply only when the user taps "update", never silently.

The very first install trusts whoever sent the link. Say so in plain words.

### Publishing a release

```sh
kibiina app key new publisher.key      # once, offline; write the 24 words on paper
# The next line asks for the key's passphrase twice (ADR-0060).
KIBIINA_APP_KEY=publisher.key KIBIINA_APP_VERSION=12 ./scripts/build-web.sh
# copy examples/ledger-pwa/dist to the host
./scripts/check-host.sh https://app.example.com/
```

Upload the files first and `release.kib` last. A guard that sees the new list
before its files arrive keeps the old version and tries again.

## Do not do

- Do not put keys, store credentials or invite secrets in the bundle, the URL or a query string.
- Do not add third-party scripts, fonts or analytics. The probe's CSP blocks them on purpose.
- Do not host the circle's blind store on the same account as the app if one stolen login would expose both. Separate accounts.
