# Lab run 2: a laptop and a phone, from one link

The smallest honest proof of the whole flow: one laptop and one cheap Android
phone share a circle, with **no cable to the phone and nothing installed on it
but Chrome**. No Termux, no `adb`, no release file. The phone gets the app from a
link, joins by a code sent in a chat, and syncs through a shared place that the
laptop hosts behind a tunnel.

Run 1 (`LAB-RUN-1.md`) proved the engine on real hardware. This run proves the
road a stranger would actually use. Everything here is a throwaway circle with
throwaway words (`SECURITY.md`).

**The problem.** Run 1 reached the phone only by a cable (`adb reverse`) and a
binary pushed with `adb shell`. A farm relative has neither. If joining needs a
cable or a terminal, it is a lab trick and not a product.

**The value.** If this passes, the answer to "can a person with a cheap phone
join from a link and keep working with no signal" is a measured yes on one
phone, and every later step (the iPad, a bucket store, the pilot) starts from
a known good road. If it fails, the failure is the most useful thing we learn
this month, and it costs nothing at a farm.

## What blocked it (the diagnosis)

Read against `main` at 17782fe and the notes of run 1 (a laptop and an A32, 8 December 2026).

| # | What blocked a link-only run | Evidence | Closed by |
|---|------------------------------|----------|-----------|
| 1 | **No origin for the app.** The built app is served only by `tools/static-server.mjs` on `127.0.0.1`. A phone cannot reach that, so run 1 used `adb reverse` to make the phone's `localhost` the laptop. A plain `http://<wifi-number>` is not a secure context: no worker, no offline, no install, and no Web Locks, so two windows could write at once (G-120). | `ANDROID.md` section 2.1, run 1 notes | `web-host.sh` plus a tunnel: an https address (G-273) |
| 2 | **The browser could reach the store only on another origin.** The app and `blind-server.mjs` were two servers. An https page cannot call an http store (mixed content), so the store needed its own https name, its own CORS and a token that every page origin could use. Two tunnels, two names, one more thing to get wrong. | `HOSTING.md`, G-260 | `blind-server.mjs --site`: the app at `/`, the store at `/store/`, one origin, no CORS, a stranger's page refused even with the token (G-273) |
| 3 | **The store address and token travelled in the query string** (`?store=...&token=...`). A query goes to server logs, browser history and link previews, and `HOSTING.md` says never to put credentials there. | `app.ts` before this change | The `#` part of the address, which a browser never sends, wiped from the address bar once read (G-274) |
| 4 | **No screen for the long codes or the file road.** A join code is about 2,400 characters (G-072). On a phone you cannot select that by hand in a chat. The testbed also had no screen to carry the records as a file, though the library could (G-264). | `app.ts` before this change | Copy and Send buttons, a file save and open screen, a name for the device (G-264) |
| 5 | **Termux and the hub are not needed here, and cannot be used by a browser.** The hub speaks Noise on a raw connection and refuses browsers (G-083, G-146). Run 1's phone-as-hub also hit hard links being forbidden on Android (run 1 notes). | `HUB.md`, `ANDROID.md` | Not touched. The browser road uses the reference store on the laptop. The hub stays the road for devices that run the command |
| 6 | **Nobody had chosen a hosting road.** `ROAD-TO-APPS.md` says own origin (G-262) and leaves the choice open. | `ROAD-TO-APPS.md` step 1 | A default for the lab, marked below. Decision Q39 |

What is **not** a blocker: the engine, the post-quantum suite, recovery, the
sealed store. They ran on the A32 in run 1. This change touches none of them, and
it does not weaken a check to make the demo work. The store token is a
second lock in front of a store that only ever holds sealed bytes.

## The way in (decision Q39, for the maintainer)

The phone needs an https address that reaches the laptop. Three roads, read on 8
December 2026 (sources at the end):

| Road | Address | Cost | What the middleman can see | Fit |
|------|---------|------|----------------------------|-----|
| **Tailscale Funnel** | A stable name under the tailnet's own domain, the same every run | Free plan, needs a Tailscale account and Funnel switched on, on the laptop only. The phone installs nothing | Tailscale's doc says its relay servers do not decrypt the traffic: the laptop ends the TLS | **Recommended default.** A stable origin means the phone's circle stays put between runs |
| Cloudflare quick tunnel | A random `*.trycloudflare.com`, new every run | Free, no account. "For testing and development only", no uptime promise | Cloudflare ends the TLS, so it could in principle serve altered app code (G-276) | Fine for the first filmed run with a throwaway circle. Do not restart mid-demo |
| Own domain, static host plus a bucket store | Our own name | Rent a host and a bucket, write the bucket adapter (Q3) | The host sees what the host sees | The pilot answer (`ROAD-TO-APPS.md` option A). Not needed to prove this flow |

`web-host.sh --tunnel auto` tries Tailscale, then Cloudflare. Pass `--tunnel
tailscale` or `--tunnel cloudflared` to choose. The tunnel only moves sealed
records and the app's own files.

## What you need

- A laptop with `node`, and the built app (`./scripts/build-web.sh` once; it needs the wasm tools, see `INSTALL.md`). Chrome or any Chromium on the laptop.
- One tunnel tool on the laptop: `cloudflared` (`brew install cloudflared`) or Tailscale with Funnel enabled.
- The A32 with Chrome. Any network: Wi-Fi or mobile data. Charged, but **not** on a cable if you want a battery and heat reading too.
- A chat both devices can open (WhatsApp, Telegram, Messages) to carry two codes.
- A second pair of hands or a tripod, if you are filming.

## The demo script (about 15 minutes)

Words in quotes are what is on the screen.

**Before the camera (3 minutes)**

1. On the laptop: `sh scripts/lab/web-host.sh`. Wait for two links. The one for the phone is copied to the clipboard on a Mac.
2. The phone link holds the store token after the `#`. **Do not show it on camera.** It is new every run, so after the run it is dead. Paste it into a chat to yourself and open the chat on the phone.
3. Make sure the phone has no earlier copy: Chrome, site settings for that address, clear data. (Run 1's circle lived under a different address, so there is normally nothing to clear.)

**On camera**

| Step | Where | What you do | What the viewer should see |
|------|-------|-------------|----------------------------|
| 1 | Laptop | Open the "On this machine" link in Chrome. Set the name (for example "laptop") and Save. Tap "Start". | The eight words, shown once. Tick the box, Continue. An empty ledger |
| 2 | Laptop | Add a record: Sale, "20 litres to the dairy", 60000. Tap "Sync now" | "Done: 0 new, N sent." |
| 3 | Phone | Tap the chat link. If the chat opens its own viewer, use "Open in Chrome" (a viewer cannot install the app). Look at the address bar | A clean address, no token. The start screen. "Join a circle" |
| 4 | Phone | Set the name ("phone") and Save. Under "Give this code to the person who looks after the circle" tap **Copy**, then paste it in the chat to the laptop (or tap "Send in a message") | "Copied. Paste it into a message." |
| 5 | Laptop | Open "People and safety". Paste the code under "Their code". Role "Add and read records". "Make an invite". Tap **Copy** under it and paste it in the chat | A code starting `kib1-inv-` |
| 6 | Phone | Paste the invite in the box. Tap "Join" | The ledger, with the laptop's record. "People and safety" lists both names |
| 7 | Phone | Write "bought feed", 40000. Tap "Sync now". On the laptop tap "Sync now" (or wait 30 seconds) | The laptop shows the phone's record with the name "phone" |
| 8 | Phone | Airplane mode on. Write "sold eggs offline". The "Offline" pill shows. Airplane mode off. "Sync now" | The record goes. The laptop shows it after its next sync |
| 9 | Phone | Chrome menu, "Install app". Open it from the icon. Airplane mode on and open it again | It opens with no signal and shows the records |
| 10 | Laptop | Press Ctrl-C in the terminal. The host stops | The phone still opens and still shows every record. It says in plain words that it cannot reach the shared place |
| 11 | Laptop | Show what the host kept: `find ~/.kibiina-lab-web/store -type f \| head`, then `head -c 300` of one file | Hex names and noise, no word of the records. This is the proof that the middleman and the laptop's disk hold nothing readable |
| 12 | Both | The no-signal road: on the laptop open "Carry the records in a file", "Save the records to a file", send the file in the chat. On the phone "Open a file from another device", then "Add the records from the file" | "Read the file: N new, M already here." Opening it twice says "0 new" |

Optional closer (2 minutes): the restore. In a fresh Chrome profile on the laptop open the keeper link, "Join a circle", "I need to get it back after losing a device", type the eight words. The records come back, because the host kept the sealed circle (if you stopped the host, start `web-host.sh` again with `--keep-token`).

## What to write down (the exit test)

Copy this table into `lab-results/` or a Device report issue.

| Check | Result |
|-------|--------|
| Phone, Android and Chrome version | |
| Data used by the first load (the phone's own data counter, before and after) | |
| Seconds from tapping the link to the start screen | |
| Seconds from "Join" to the records showing | |
| Was a cable or Termux used at any point (must be no) | |
| Did Copy and Send work on the phone (G-278) | |
| `navigator.storage.persisted()` after install (the page asks for it) | |
| Opens in airplane mode after install | |
| Record written offline arrives later | |
| Laptop stopped: the phone still opens and shows everything | |
| File road: save, send in a chat, open, "0 new" the second time | |
| Every place a person had to stop and ask | |

**Pass:** steps 1 to 10 with no cable and no Termux, and the file road in step 12.
Anything that fails goes into `docs/GAPS.md` the same day.

## Security notes, plainly

- **The link is a key to the shared place, not to the records.** A record is sealed for the circle's devices before it leaves a device. A person who gets the link can fill the place (to the quota) or hide records, but cannot read one, forge one, or join the circle (that needs an invite from an admin). Do not post it where strangers read. It is one shared token for every device (G-277).
- **The token is never in a request line.** It is in the `#` part, which a browser does not send. The page wipes it from the address bar after reading it. A link may not quietly move a device that already has a shared place: it asks first (G-274).
- **One origin.** The store refuses any page that is not the app itself, even with the token, so a page from another site cannot use it.
- **The address is the root of trust** (G-268, G-262). The browser holds its keys where the page's own code can use them (locked against a look at the storage, ADR-0046), so whoever serves the app's code can take them. With a quick tunnel that is, in principle, Cloudflare as well as you (G-276). That is acceptable only for a throwaway circle. A real circle waits for its own origin and the signed-bundle check that can say no.
- **Post-quantum.** Nothing changes. The browser build runs the suite 2 wrap (ML-KEM-768 inside X-Wing). ML-DSA is not in the browser build (G-263), so checkpoints and releases in a browser are checked with Ed25519 alone.

## What this run does not prove

- It does not make the laptop a good keeper. If it sleeps, the phone keeps writing and sends later. It is a lab road, not the farm's store (G-260, Q3).
- It does not test Safari or the iPad (G-043), Samsung Internet (G-125), or a phone below the A32 (G-267).
- Chromium on Linux with an emulated phone screen passed the same scenarios in CI (`linkonly.test.mjs`). That is a reason to try the phone, not a result from it.

## Sources

Read 8 December 2026. Check before relying on them.

- Cloudflare, "Quick Tunnels (TryCloudflare)": the command `cloudflared tunnel --url http://localhost:8080`, "for testing and development only", 200 in-flight requests, no uptime promise, a random subdomain.
- Tailscale, "Tailscale Funnel": `tailscale funnel <port>`, names only under the tailnet's own domain, "Funnel relay servers do not decrypt the traffic", ports 443, 8443 and 10000, bandwidth limits, beta.
