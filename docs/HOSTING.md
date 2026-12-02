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

A compromised host could serve different code. Planned mitigations (M5):

1. The release is a list of files with their hashes, signed with a release key. The public key is shown in the README and printed on the recovery card's instructions.
2. The service worker refuses to install a bundle whose signature or hashes fail.
3. The same signed release is mirrored on a second host. The app can compare hashes across hosts on request.
4. Updates apply only when the user taps "update", never silently.

The very first install trusts whoever sent the link. Say so in plain words.

## Do not do

- Do not put keys, store credentials or invite secrets in the bundle, the URL or a query string.
- Do not add third-party scripts, fonts or analytics. The probe's CSP blocks them on purpose.
- Do not host the circle's blind store on the same account as the app if one stolen login would expose both. Separate accounts.
