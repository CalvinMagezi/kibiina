<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="brand/logo/kibiina-horizontal-color-on-dark.svg"><img src="brand/logo/kibiina-horizontal-color-on-light.svg" alt="kibiina" width="320"></picture></p>

<p align="center"><a href="https://calvinmagezi.github.io/kibiina/#video"><img src="site/media/video-poster.jpg" alt="Watch: Kibiina explained in three and a half minutes" width="640"></a><br><a href="https://calvinmagezi.github.io/kibiina/#video">Watch: Kibiina explained in three and a half minutes</a> (two AI voices, captions)</p>

# Kibiina

*Kibiina* is the Luganda word for a group. Encrypted, replicated logs for a small group of devices that belong to the same people. Open source, MIT or Apache-2.0.

> **Experimental. Not reviewed. Do not store anything you cannot afford to lose
> or leak.** See `docs/THREAT_MODEL.md` for what it does and does not protect.

A group of devices keeps one private history together. Every device can write
offline. Any device can be lost without losing the history. Whoever hosts the
app page or stores the backups cannot read any of it. A person who is not
technical can join and add records.

It is infrastructure for apps, not an app. It exists so small teams, starting
with a dairy farm and reaching to the systems on a rural estate
(`docs/ESTATE.md`), can keep their own records safely in a place where data is
expensive and the connection comes and goes, without renting a server. The
first consumers decide what gets built first (`docs/adr/0007-internal-first.md`,
`docs/adr/0011-open-source.md`). There is no hosted service and no support
promise. Contributions are welcome: see `CONTRIBUTING.md`.

## Quickstart: a new machine, then the next one

```sh
# 1. On every machine: get the command (a release if one exists, else it builds; asks before installing Rust)
curl -fsSL https://raw.githubusercontent.com/CalvinMagezi/kibiina/main/scripts/bootstrap.sh | KIBIINA_REPO=CalvinMagezi/kibiina sh

# 2. First machine: asks a few things, shows the eight words once. Write them down.
kibiina setup            # choose 1

# 3. Each next machine: makes a request file (~/kibiina-request-<name>.txt). Send it to a machine that is in.
kibiina setup            # choose 2
# 4. On that machine: compare the check number, make an invite file. Send it back.
kibiina setup            # choose 1 ("Let another device in")
# 5. On the new machine: finish.
kibiina setup            # choose 3

kibiina doctor           # any time: what is wrong, and what to type to fix it
```

Your machines meet in one shared folder (Dropbox, Google Drive, OneDrive, iCloud, a USB disk): `setup`
finds likely ones. Whoever runs it sees only scrambled files. Why files and not pasted codes, the same
steps by hand, and what to do when it goes wrong: `docs/ADD_A_DEVICE.md`.

## The idea in one picture

```
app page (static, holds no data)        free host, any host, a folder
        |
   your devices  <------ a blind store (a folder, a share, a bucket) ------>  your other devices
   each writes its own signed, encrypted log          sees only scrambled bytes
        |
   recovery words + a restore test that proves you can get it back
```

Each app's data lives in its own **circle**: only that circle's devices hold it.
A dairy farm's devices do not hold a coffee farm's records, and a laptop
can belong to both without mixing them. The log is the truth and the local
database is a view rebuilt from it (`docs/adr/0008-log-is-truth-projection-is-a-view.md`).

## Where it stands

| Part | State |
|------|-------|
| Spec | draft v0 in `spec/` |
| Types, folder store, segment names, health rules | built and tested |
| Log core: encoding, signing, sealing, ingest checks, forks, clock, replay, vectors | built and tested (M1) |
| Circle membership, roles, removal with pins, sealed epoch keys | built and tested (M2) |
| Persistence (SQLite), folder sync, `.circle` bundles, join by code, the `kibiina` command | built and tested (M3). The dogfood week is next |
| Recovery by eight words, a restore test that writes nothing, health, removal, checkpoints | built and tested (M4). The human cold-start run (S53) is next |
| Browser build: WebAssembly engine, TypeScript library, an installable ledger page that works offline | built and tested in desktop Chromium (M5). Not yet on an iPad |
| Photos of record pages: made small on the device, sealed, sent in the background, shown as a tiny picture at once | built and tested in Chromium (ADR-0016) |
| The farm's chosen store, iPad camera photos, the human scenarios | next |

Starting a session: `docs/HANDOVER.md`. The picture of the whole thing: `docs/map/implementation-map.html`. Plan: `docs/BUILD_PLAN.md`. Tests: `docs/TEST_PLAN.md`. Open decisions:
`docs/OPEN_QUESTIONS.md`. Known gaps: `docs/GAPS.md`.

## Install it on a device

The quickstart above is the road for a laptop, a Mac or Termux on Android. For a device with a poor connection,
install from a file carried by hand, or build from source. iPads and iPhones use the browser build. Every
route, the checks and the tests on a fresh device are in `docs/INSTALL.md`. How releases are made is in
`docs/RELEASING.md`. Until a maintainer publishes the first release, the bootstrap builds from source.

## See the idea first

Watch the video at the top of this page, or read the page online: <https://calvinmagezi.github.io/kibiina/>

`site/` is one page that explains Kibiina in plain words, with a small live demonstration of the log. Open `site/index.html` in a browser or run `node tools/static-server.mjs site 8080`. It states the limits as plainly as the benefits (ADR-0018).

## Try what exists

```sh
./scripts/setup-dev.sh       # what this machine is missing to build and test
./scripts/disk-check.sh      # how much room is left
./scripts/check.sh           # format, lint, tests, docs lint
cargo run -p kibiina-cli -- help
```

The command works for two or more devices that share a folder (a synced
Drive or cloud folder, a shared drive or a USB disk) or pass a `.circle` file by
hand. Try `kibiina help`. Recovery by eight words (`restore`, `restore-test`), `status` and `remove` work too. `check-copy` reads the shared folder or hub back and says whether it alone can rebuild what this device keeps.

## Try it in a browser

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/build-web.sh                      # builds examples/ledger-pwa/dist
node tools/blind-server.mjs --dir /tmp/store --port 8787 &
node tools/static-server.mjs examples/ledger-pwa/dist 8080 &
# open http://127.0.0.1:8080/?store=http://127.0.0.1:8787 in two browser profiles
./scripts/web-test.sh                       # the browser scenarios, headless
```

## Test where a page can live

`apps/hosting-probe` is a static page that reports what a device and a host can
do: install to the home screen, keep storage, work offline, run WebAssembly,
and whether stored data survives for days. Put it on a free host, open it on
the devices you care about, and read `docs/HOSTING.md`.

## What to do first

Read `CONTRIBUTING.md`, `CLAUDE.md` and `docs/PRODUCT.md`. The docs are indexed by
who you are in `docs/README.md`. The most useful thing right now is
Lab 0 in `docs/LAB.md`: it needs no protocol code and uses the phones and
laptops you already have. Install the command and run `kibiina-device-check` on each
device, run the hosting probe, leave the heartbeat script
running on the old laptop and a spare phone, and send a test file through each
road you use. Then read `spec/` and `docs/THREAT_MODEL.md` and say what is wrong.

## Licence

Dual licensed under MIT or Apache-2.0, at your option. See `LICENSE-MIT` and
`LICENSE-APACHE`.
