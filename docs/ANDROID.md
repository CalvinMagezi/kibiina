# Kibiina on an Android phone

Written 2026-12-05 for the first run on a Samsung Galaxy A32. Nothing here has
been run on that phone yet. Every step is marked by how sure we are. The run
fixes that.

Why this page exists: the people this is for hold cheap Android phones, not
laptops (`docs/PRODUCT.md`). If the command and the browser app do not run on
an A32, the rest of the work does not reach them. One phone that works is
worth more than a perfect protocol that runs only on a Mac.

Two roads, and they are independent:

| Road | What it proves | Needs a cable? | Needs a release? |
|------|----------------|----------------|------------------|
| 1. The command in Termux | the prebuilt ARM64 file runs on Android, the one-minute device check, timings for G-036 and G-037 | no | yes, or a long source build |
| 2. The browser app on the home screen | it installs, it opens with no signal, storage is kept, records survive a closed browser | easiest with one | no, but a Mac must build the bundle |

Do road 1 first. It is shorter and it answers "does the core run here".

## The phone

The A32 comes in two models. Check yours in Settings, About phone.

| | A32 (4G) | A32 5G |
|--|----------|--------|
| Model code | SM-A325F | SM-A326B |
| Chip | MediaTek Helio G80 | MediaTek Dimensity 720 |
| Memory | 4, 6 or 8 GB | 4, 6 or 8 GB |

Both chips are 64-bit ARM. These facts are from memory of the spec sheets, so
write down what the phone itself says (`getprop ro.product.model`, below). The
memory size matters: a source build on 4 GB can be killed (G-122).

Before you start: charge to at least 60 percent, have 3 GB free (check
Settings, Device care, Storage), join Wi-Fi, and in Settings, Apps, set Termux
and Chrome to "Unrestricted" under Battery (Samsung otherwise puts apps to
sleep, G-124).

## Road 1: the command in Termux

### 1.1 Install Termux the right way

Install **Termux from F-Droid** (f-droid.org), not from the Play Store. The
Play Store build is old and cannot run programs from its own folder on Android
10 and later (G-122). Open Termux and run:

```sh
uname -m
getprop ro.product.model
getprop ro.build.version.release
```

Write all three down.

- `aarch64`: 64-bit. Use Route A or Route B below.
- `armv8l` or `armv7l`: the phone is running 32-bit programs. There is no
  prebuilt file. Go to "If the phone is 32-bit".

Then:

```sh
pkg update
pkg install curl git
termux-wake-lock
```

`termux-wake-lock` keeps the phone from sleeping Termux. You will see a
notification. Leave it on while you test.

### 1.2 Route A: a release file (fast, if a release exists)

No release exists until the maintainer pushes a tag (`docs/RELEASING.md`).
Since ADR-0025 a tag is refused until the release key exists, so this route
costs one extra step the first time: make the key and commit
`release/allowed_signers` (`docs/RELEASING.md`, "The release key"). Then, on
the Mac, from a clone of the repository:

```sh
git tag v0.0.0-lab.1
git push origin v0.0.0-lab.1
```

The tag must be on a commit that is on main. CI builds four files and makes a
draft prerelease. For a lab phone you do not need the signature step: the
`--sha256` form below checks the file against a checksum you read yourself. A
release for anyone else needs the signature (`docs/INSTALL.md`, Route 1).
The release is a maintainer's decision. This page does not make one.

You need two files: `install.sh` and
`kibiina-0.0.0-lab.1-aarch64-unknown-linux-musl.tar.gz`. Read the checksum for
the tarball out of `SHA256SUMS`. If this is too much before the test, use Route
B: it needs no key and no release.

**1.2a Carried by cable.** On the Mac, with the phone connected and USB
debugging on (see 2.1 for how to turn it on):

```sh
adb push install.sh /sdcard/Download/
adb push kibiina-0.0.0-lab.1-aarch64-unknown-linux-musl.tar.gz /sdcard/Download/
```

No cable? Send both files to yourself as documents (not as photos) in a chat
app, then save them to Downloads on the phone. Check the size matches
(`ls -l`), because some roads change files (`docs/LAB.md`, L0-6).

In Termux:

```sh
termux-setup-storage          # tap Allow when asked
cd ~/storage/downloads
sh install.sh --file kibiina-0.0.0-lab.1-aarch64-unknown-linux-musl.tar.gz --sha256 <the hash from SHA256SUMS>
```

**1.2b Downloaded by the phone** (only after the release is published):

```sh
curl -fsSL https://github.com/<owner>/<repo>/releases/download/v0.0.0-lab.1/install.sh | sh
```

To check a signature on the phone instead, run `pkg install openssh` and use
the `--sums`, `--sig` and `--key-fingerprint` form in `docs/INSTALL.md`.

Termux installs into `$PREFIX/bin`, which is already on the PATH. Expected
last lines: `Installed: kibiina 0.0.0 in /data/data/com.termux/files/usr/bin`.

### 1.3 Route B: build from source (no release needed, slow)

This is the default road of `docs/LAB-RUN-1.md`. `scripts/bootstrap.sh` checks
for git, a C compiler and Rust, says what is missing, then builds. In Termux:

```sh
pkg install rust clang git
export CARGO_BUILD_JOBS=2
time sh -c 'curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/scripts/bootstrap.sh \
  | KIBIINA_REPO=<owner>/<repo> sh -s -- --from-source --prefix "$PREFIX" --ref <the commit LAB-RUN-1 names>'
```

Or from a clone, which is the same thing without the download:

```sh
git clone https://github.com/<owner>/<repo> kibiina && cd kibiina
time CARGO_BUILD_JOBS=2 sh scripts/bootstrap.sh --from-source --prefix "$PREFIX"
```

Without the script, the plain command is
`cargo install --locked --path crates/kibiina-cli -j2`.

Two build jobs keep memory use down. Expect 20 to 60 minutes or more, and maybe a line
that says `Killed` on 4 GB (the system ran out of memory). If it is killed,
run it again, but `cargo install` builds in a temporary folder, so it may start over.
To keep progress, build in the clone with `cargo build --release -p kibiina-cli -j2` and copy
`target/release/kibiina` to `$PREFIX/bin`. Write down the
`time` result and the free memory (`grep MemTotal /proc/meminfo`). This is the
first measured source build on a phone (G-068, G-122). Keep the screen on and
the charger in.

### 1.4 If the phone is 32-bit

`install.sh` stops with "this phone runs 32-bit programs". Build from source
(Route B). It is slower still, and the build has never been tried on 32-bit
ARM. Record exactly what happens. Do not spend an afternoon on it: the answer
"a 32-bit A32 cannot build in a reasonable time" is a finding.

### 1.5 Run the check and take the result off the phone

```sh
KIBIINA_DEVICE_LABEL="Samsung A32" kibiina-device-check 2>&1 | tee ~/a32-report.txt
```

Route B has no `kibiina-device-check`; run `sh scripts/device-smoke.sh` from
the clone instead, with the same label and `tee`.

It takes about a minute on a laptop. On the phone it may take several. The last
block is the one to keep: it has the device facts and the times for
`restore-test` and `list`. Compare them with `docs/LAB.md` and G-036, G-037.

Getting the report to the Mac, any of these:

1. In Termux, press and hold the text, choose Select all and Copy, and paste it into a chat to yourself.
2. `termux-setup-storage` (once), then `cp ~/a32-report.txt ~/storage/downloads/` and on the Mac `adb pull /sdcard/Download/a32-report.txt`. `adb` cannot read Termux's own folder.
3. Over Wi-Fi: `pkg install openssh`, `passwd`, `sshd`, then on the Mac `scp -P 8022 <phone-ip>:a32-report.txt .` (`whoami` in Termux gives the user name; `ifconfig` or Settings, Wi-Fi gives the phone's number).

### 1.6 What to expect, and what to write down on a failure

| You see | Likely cause | Record |
|---------|--------------|--------|
| `Permission denied` or `cannot execute` | the Play Store Termux, or the file lost its execute bit | which Termux build, `ls -l $PREFIX/bin/kibiina` |
| `installed ... but it does not run on this device` | the file does not suit this phone | `uname -a`, the model, the exact message |
| `Exec format error` | a 32-bit userland got a 64-bit file | `uname -m` |
| `Bad system call` or the program is killed at once | the phone's seccomp filter blocks a call the static build makes | the message, Android version. This is the fallback case for a build made for Android's own library (G-123) |
| `Killed` in a source build | out of memory | `grep MemTotal /proc/meminfo`, the step it died on |
| the check passes but is very slow | normal for a cheap phone | every time in the report |
| host names do not resolve (hub branch only) | no `/etc/resolv.conf` on Android for a static program | use the numbered address, and record it (G-123) |

### 1.7 The hub (on main since PR 20)

A phone can be a client of a hub on the Mac with a numbered address, no cable.
This needs a build that has it, so use Route B from a clone of main, or a
release cut after PR 20 (`docs/HUB.md`):

```sh
# on the Mac
kibiina hub --lan          # prints a line: kibiina link http://<key>@192.168.1.5:8787
# in Termux
kibiina link http://<key>@192.168.1.5:8787
```

Use the number, not a name (G-123). With the `khub://` line a hub whose number
changed is found by itself (ADR-0052). A phone as the hub is a different
test: that is Lab 0, L0-5 and G-081, and Android's habit of stopping
background programs decides it (G-124).

## Road 2: the browser app

### 2.0 The one thing that decides everything: the address

A web page only gets a service worker (offline use and install), Web Locks (one
writing window) and WebCrypto digests when the browser calls its address
"secure". Two kinds of address count: `https://...` and `http://localhost`.
A laptop's Wi-Fi number, like `http://192.168.1.5:8080`, does not count (G-120).

| Address | Secure? | Offline and install |
|---------|---------|---------------------|
| `https://` on a real host | yes | yes. This is where the farm app will live (`docs/HOSTING.md`, a maintainer decision) |
| `http://localhost:PORT` | yes | yes |
| `http://192.168.x.x:PORT` | no | no. The ledger shows a red notice if you try it |

So the easiest honest test needs the phone to see `localhost`. Two ways.

> **No cable needed any more for the browser road.** `LAB-RUN-2.md` gives the
> phone an https link to the laptop through a tunnel (G-273), with no `adb` and
> no Termux. Use `adb reverse` below only when there is no tunnel to use.

### 2.1 With a cable: `adb reverse` (recommended)

`adb reverse` makes `localhost:PORT` on the phone reach `localhost:PORT` on the
Mac. The page and the store both stay on the Mac, so nothing is opened to the
Wi-Fi.

On the phone: Settings, About phone, Software information, tap Build number
seven times. Then Settings, Developer options, turn on USB debugging. Plug in,
tap Allow on the phone's question.

On the Mac you need `adb` (`brew install android-platform-tools`). Then:

```sh
adb devices                      # the phone must show as "device"
adb reverse tcp:8081 tcp:8081    # the hosting probe
adb reverse tcp:8080 tcp:8080    # the ledger
adb reverse tcp:8787 tcp:8787    # the blind store
```

**First the hosting probe (no build, five minutes).** It reports exactly what
this phone's browser can do:

```sh
node tools/static-server.mjs apps/hosting-probe 8081
```

On the phone, open Chrome and go to `http://localhost:8081`. Read the table
(`apps/hosting-probe/README.md`). Press "Ask for persistent storage". Open the
Chrome menu and choose Install app (or Add to Home screen). Open it from the
new icon. Copy the report text into your results (select it and paste it to a
chat). The probe's service worker must be installed and the "Secure context"
row must say yes.

**Then the ledger.** On the Mac, once (`./scripts/setup-dev.sh --web --install`
checks and installs the build tools):

```sh
./scripts/build-web.sh                              # makes examples/ledger-pwa/dist (signed with this clone's lab key)
node tools/static-server.mjs examples/ledger-pwa/dist 8080 &
node tools/blind-server.mjs --dir /tmp/a32-store --port 8787 &
```

On the phone, Chrome: `http://localhost:8080/?store=http://localhost:8787`.
The page remembers the store after the first visit. Then:

1. Make a circle. Write the eight words on paper. They are throwaway for this test.
2. Add three records.
3. Install the app from the Chrome menu. Open it from the home screen icon. The records must still be there.
4. Turn on airplane mode. Close the app (swipe it away from recent apps). Open it again from the icon. It must open and show the records. This is scenario S44.
5. Add a record in airplane mode. Turn airplane mode off. Within 30 seconds the app syncs by itself. Check on the Mac: `ls /tmp/a32-store` shows files.
6. Add a photo of a page of paper records (the camera button). Note how long it takes and whether the app stays alive (G-046).
7. Fill the phone's free storage as far as you safely can (a big download), then reopen the app. Records must stay (G-121). This is optional.
8. On the Mac, unplug and stop the servers. Open the installed app once more. It must still open.

Each step that does not work is a finding. Note the Android version and
Chrome version (Chrome menu, Settings, About Chrome).

For the console while the cable is in: on the Mac open Chrome at
`chrome://inspect#devices`. The phone's tabs are listed with an Inspect link
that shows the console and storage, as on a laptop.

### 2.2 Without a cable: serve it from Termux

The page is served from the phone itself, so it is `localhost` there. The
store runs on the Mac, reached by number.

On the Mac, pack what the phone needs and send it (adb push, or a document in a chat):

```sh
tar czf /tmp/ledger-phone.tgz tools/static-server.mjs examples/ledger-pwa/dist
```

In Termux:

```sh
pkg install nodejs-lts
cd ~/storage/downloads && tar xzf ledger-phone.tgz     # or wherever you put it
node tools/static-server.mjs examples/ledger-pwa/dist 8080
```

On the Mac, a store open to the Wi-Fi needs a token, which the server insists on:

```sh
export KIBIINA_STORE_TOKEN=$(openssl rand -hex 16)
echo "$KIBIINA_STORE_TOKEN"        # type this into the phone's address, below
node tools/blind-server.mjs --dir /tmp/a32-store --host 0.0.0.0
```

On the phone, Chrome: `http://localhost:8080/?store=http://<mac-ip>:8787&token=<token>`.
Both devices must be on the same Wi-Fi, and some routers keep devices apart
(note if so, G-087). Once the page is installed and cached it opens with no
server running at all.

### 2.3 Crutch: Chrome's flag for an unsafe address (test only)

If neither works: on the phone open `chrome://flags/#unsafely-treat-insecure-origin-as-secure`,
enable it, type the address (for example `http://192.168.1.5:8080`), relaunch.
Chrome then treats that address as secure. Do not leave it on: it turns off a
protection for that address. Not tried by us.

### 2.4 How the browser reaches a hub

Today it cannot. The hub (`docs/HUB.md`) refuses any request that carries an `Origin`,
sends no CORS headers and does not take the browser's plain token form (G-083).
What reaches what:

| Client | Reaches | Today |
|--------|---------|-------|
| `kibiina` command in Termux | a hub, by number | yes, untried on a phone (G-081) |
| the ledger in Chrome | `tools/blind-server.mjs` (the Node stand-in), on the Mac or in Termux | yes |
| the ledger in Chrome | the hub | no (G-083) |

The best next step for the browser is that a hub also serves the signed web
bundle and answers the page that came from it, on a secure address. That is
what G-083 says needs an ADR. We do not start it before the A32 shows that the
phone's browser works at all.

### 2.5 Samsung Internet

The phone's own browser is Samsung Internet. We test Chrome first because the
scenarios were written for it. If time allows, repeat the probe in Samsung
Internet and note any row that differs (G-125).

## What to bring back

Paste this into the results log (`docs/LAB.md`) for each road:

```text
Device: Samsung A32 (model code, memory, Android version):
Free storage before:
Road 1: Termux build (F-Droid version), route A or B:
  install result:                 uname -m:
  device check report (paste):
  source build time, if B:        killed? y/n
Road 2: Chrome version:
  probe report (paste):
  installed from Chrome menu? y/n  opens from icon? y/n
  opens in airplane mode? y/n      records kept after closing? y/n
  sync worked? y/n                  persistent storage answer:
  photo test (size, seconds):
Anything that stopped it:
```

## What we could not check from a cloud machine

- Whether the ARM64 static file runs under Android's rules (G-122). It is built and tested only on x86 Linux.
- Whether a host name resolves for a static program on Android (G-123). This follows how musl reads its resolver file, but it is untried.
- Whether Chrome on the A32 installs the ledger and keeps its storage (G-120, G-121).
- Whether `adb reverse` and Chrome's `localhost` behave as described on the phone's version of Android.
- Any figure for time, memory or battery on this phone.

## What the first run decides

| If this happens | Then |
|-----------------|------|
| Road 1 and Road 2 both pass | the A32 joins the lab as a device. Move to `LAB.md` L0-5 and a real two-device circle |
| Road 1 runs but a name will not resolve | build a fifth release file for Android's own library (G-123) |
| Road 1 is killed or "Bad system call" | the same fifth file, and the static file is for laptops only |
| Road 2 installs and works offline | the PWA path (Q14) is real on a cheap phone. Next: the https host decision (`HOSTING.md`) |
| Road 2 does not keep records after storage pressure | the app needs its own export or a nudge to sync soon (G-121) |
