# Installing Kibiina on a device

This page gets the `kibiina` command onto a laptop, a Mac or an Android phone,
checks that the device can do the work, and says how to run the tests on it.
It is written for the lab (`docs/LAB.md`): a few devices we already own, some of
them old, some on a poor connection.

Kibiina is experimental. Use the throwaway circles that the check makes. Do not
put records you cannot afford to lose into it yet (`SECURITY.md`).

## What you can install today

| What | How you get it | State |
|------|----------------|-------|
| The `kibiina` command (Linux, macOS, Android through Termux) | a release file, or build from source | built and tested on Linux x86_64 in a cloud machine. The other builds are made by the release workflow and have not yet been run on a real device. The first device to run one fixes that |
| The browser testbed (a ledger page that works offline) | `./scripts/build-web.sh`, or a host (`docs/HOSTING.md`) | passes eighteen scenarios in desktop Chromium. Not yet run on Safari or an iPad |
| The hosting probe (what a device and a host can do) | open `apps/hosting-probe` from any static host | works. This is the first thing to run on an iPad or a phone |

There is no app in a store, and no installer for Windows. On Windows, build
from source (below), or use WSL2 and follow the Linux steps.

## Which route for which device

| Device | Route | Notes |
|--------|-------|-------|
| Linux laptop, 64-bit Intel or AMD (`uname -m` says `x86_64`) | release file | static build, no libraries needed |
| Linux or a Raspberry Pi, 64-bit ARM (`aarch64`) | release file | same |
| Mac, Apple chip or Intel | release file | a file saved by a browser carries a quarantine mark. The installer removes it |
| Android phone, 64-bit | release file inside Termux | install Termux from F-Droid (the Play Store build is out of date). The static Linux build should run there. Not yet tried. If it does not run, use "Build from source". Step by step, with the browser app too: `ANDROID.md` |
| Android phone, 32-bit (`armv7l` or `armv8l`) | build from source inside Termux | no prebuilt file. Many cheap phones are 32-bit, so this matters. Slow. Say how long it took |
| iPad and iPhone | no command | use the browser: the hosting probe, then the ledger page |
| Windows | build from source, or WSL2 | every change is tested on Windows in CI. Not yet run on a real Windows computer (see below) |

To see which one you are: run `uname -sm`.

## Windows

Install Rust from <https://rustup.rs>, and when it asks, the Visual Studio
build tools with "Desktop development with C++" (the database is built from C).
Then, in the folder of the source:

```powershell
cargo install --path crates/kibiina-cli --locked
kibiina setup
```

* Your data is in `%LOCALAPPDATA%\kibiina`. Only your account and Windows itself
  can read it. A FAT or exFAT drive cannot keep other people out, so Kibiina
  refuses to keep its keys there.
* The first time a hub listens (`kibiina hub --lan`), Windows may ask whether to
  let it receive connections. Allow it on private networks, or your other
  devices cannot reach it.
* A file that another program holds open is skipped and named. Close it and run
  the command again.
* Not yet seen on a real Windows computer: that firewall question, a virus
  scanner, a USB stick, Windows 10, and a long-running `sync --every` through
  sleep (G-521).

## Route 0: the bootstrap (needs a connection once)

```sh
curl -fsSL https://raw.githubusercontent.com/CalvinMagezi/kibiina/main/scripts/bootstrap.sh | KIBIINA_REPO=CalvinMagezi/kibiina sh
```

It picks the road for you: a published release if there is one (Route 1),
otherwise a build from source (Route 3) with the prerequisites checked first.
Add `--dry-run` to see what it would do, `--ref <commit>` to build exactly a
commit you have read, `--prefix <folder>` to install somewhere else. It never
uses root, installs Rust only if you say yes, and prints the line to put
`kibiina` on your PATH. Then run `kibiina setup`, and `kibiina doctor` whenever
something seems wrong. Bringing a second device in: `docs/ADD_A_DEVICE.md`.

## Route 1: from a release (needs a connection once)

Releases live on the repository's Releases page. The `install.sh` attached to a
release already knows its repository and version. In a terminal (in Termux on a
phone):

```sh
curl -fsSL https://github.com/<owner>/<repo>/releases/latest/download/install.sh | sh
```

Replace `<owner>/<repo>` with this repository. It puts `kibiina` and
`kibiina-device-check` in `~/.local/bin` (in Termux, in `$PREFIX/bin`). No root.

It downloads `SHA256SUMS` and `SHA256SUMS.sig` (on a Mac `SHA256SUMS-macos` and
`SHA256SUMS-macos.sig`), checks the maintainer's signature
with `ssh-keygen` (on a Mac and most Linux it is already there; in Termux run
`pkg install openssh` first), then checks the download against the signed
checksum, and stops if anything differs. A release with no signature is refused.

**Do this once, it is the part that matters.** The installer prints the release key's
fingerprint (`Release key: SHA256:...`). Compare it with the one the maintainer gave
you in a message or in person, not with anything on the release page. To make the
installer do the comparing for you:

```sh
curl -fsSL https://github.com/<owner>/<repo>/releases/latest/download/install.sh \
  | sh -s -- --key-fingerprint SHA256:<the fingerprint the maintainer gave you>
```

Why: the key inside `install.sh` came with `install.sh`. Someone who could swap the
files on the release page could swap the key too, and only your comparison would
catch it (ADR-0025). If you hold a checksum the maintainer sent you instead, that
works as well and needs no `ssh-keygen`:

```sh
sh install.sh --sha256 <the checksum the maintainer sent you>
```

## Route 2: from a file carried by hand (no connection needed on the device)

For a phone or an old laptop with a poor link. On any device with a good link,
download the file for the target device from the release (`kibiina-<version>-<target>.tar.gz`,
and `install.sh`). Carry both to the device by USB disk, Bluetooth or a chat
document (check first that the road keeps the bytes: `docs/LAB.md`, L0-6). Then:

```sh
sh install.sh --file kibiina-<version>-<target>.tar.gz \
  --sums SHA256SUMS --sig SHA256SUMS.sig --key-fingerprint SHA256:<fingerprint>
```

`SHA256SUMS` and `SHA256SUMS.sig` are two tiny files (about 1 KB together): carry
them with the tarball. For a Mac tarball carry `SHA256SUMS-macos` and
`SHA256SUMS-macos.sig` and name those instead. Or, with only the tarball, pass `--sha256 <checksum>` that
the maintainer sent you.

The `<target>` is `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`,
`aarch64-apple-darwin` or `x86_64-apple-darwin`. A checksum from the
`.sha256` file beside the tarball is only as trustworthy as the page it came from.

You can also make the file yourself on a machine with the build tools, and
carry it to the others:

```sh
./scripts/package.sh --target aarch64-unknown-linux-musl --out /tmp/dist
```

## Route 3: build from source

Needs Rust 1.85 or newer (`rustup`), a C compiler (the SQLite store is
compiled in) and git. On Termux: `pkg install rust clang git`. On Debian or
Ubuntu: `apt install build-essential git`, then rustup from rustup.rs.

```sh
git clone https://github.com/<owner>/<repo> kibiina && cd kibiina
cargo install --locked --path crates/kibiina-cli     # puts kibiina in ~/.cargo/bin
```

Without a clone:

```sh
cargo install --locked --git https://github.com/<owner>/<repo> kibiina-cli
```

A debug and a release build together left about 0.4 GB in `target/` on the
first machine we tried. A phone will take much longer than a laptop. Write the
time down in the lab log: nobody has measured it yet.

## Check the device (one minute)

```sh
kibiina-device-check
# from a clone, before installing:  sh scripts/device-smoke.sh
```

It makes a throwaway circle in a temporary folder, writes records, lets a second
and a third home join, checks they agree, then proves the eight words rebuild
the circle on a blank home. When it finishes it prints a block starting with
`paste into the lab results log`. Paste that block into the results log, or into
a "Device report" issue on the repository. Name the device with a plain label:

```sh
KIBIINA_DEVICE_LABEL="spare phone (oldest)" kibiina-device-check
```

The numbers it prints are the ones the open gaps wait for: how long
`restore-test` takes on the oldest phone (G-036), and how long the list takes
to open (G-027, G-037). For a longer history, ask for more records, for
example `KIBIINA_SMOKE_RECORDS=5000`. It writes nothing outside its temporary
folder, and removes that on exit.

If a step fails, the report says which and exits with status 1. Send the
whole block, and the output of `uname -a`.

## Two real devices, by hand

The check above puts both "devices" on one machine. The real test is two
machines. Pick a folder both can reach (a synced Drive folder, a shared drive, a
USB disk), then:

```sh
# Device A
kibiina init notes --folder <the shared folder>      # prints the recovery card: keep it away from A
kibiina add notes.note "first note"
# Device B
kibiina request --label "device B"                   # prints a code
# Device A
kibiina invite <the code> --role writer              # prints an invite
# Device B
kibiina join <the invite> --folder <the shared folder>
# Both
kibiina sync
kibiina list
kibiina status
```

No shared folder? `kibiina export week1.circle` on one, send the file by chat,
`kibiina import week1.circle` on the other (`docs/LAB.md`, Lab 1).

## Run the tests on a device

There are three levels. Do the first on every device, the second on the
machines that build, the third once per browser.

| Level | What it proves | Command | Needs |
|-------|----------------|---------|-------|
| 1. Device check | the installed command works on this hardware, and how fast | `kibiina-device-check` | just the command |
| 2. Full gates | the code on this commit is sound: format, lint, every test, docs lint, the second reader of the test vectors | `./scripts/check.sh` | a clone, Rust, Python 3, Node 22 (optional) |
| 3. Browser scenarios | the WebAssembly build and the ledger page work in a real browser | `./scripts/web-test.sh` | the wasm tools and Chromium, see below |

Set up a build machine in one go:

```sh
./scripts/setup-dev.sh          # checks what is there and says what is missing
./scripts/setup-dev.sh --web    # also the wasm target and wasm-bindgen
```

Then `./scripts/disk-check.sh` (it stops under 20 GB free, which is the rule for
the maintainer's laptop. On a lab device set `KIBIINA_MIN_FREE_GB=5`).

Level 3 by hand: build with `./scripts/build-web.sh`, serve with
`node tools/static-server.mjs examples/ledger-pwa/dist 8080` and
`node tools/blind-server.mjs --dir /tmp/store --port 8787`, then open
`http://127.0.0.1:8080/?store=http://127.0.0.1:8787` on the device. A page on a
plain local address is not a secure context on other devices, so a phone cannot
install it from the laptop's address (`docs/LAB.md`, L0-3). For a phone or an
iPad, put the page on a real host over HTTPS (`docs/HOSTING.md`) and run the
hosting probe first.

## Update and remove

Update: run the install again with the newer release. It replaces the old
command and leaves your data alone. Your data lives in `~/.kibiina` (or the
folder you gave with `--home` or `KIBIINA_HOME`), not beside the command.

Remove the command: delete `kibiina` and `kibiina-device-check` from the folder
it was installed in. Remove the data only if you are sure: it is the device's key
and its copy of the circle. A circle that has other devices and a recovery card
survives the loss of one device. A circle with one device and no card does not.

## When something goes wrong

| What you see | Try |
|--------------|-----|
| `no prebuilt file for a 'armv7l' processor` | build from source (Route 3) |
| `does not match its checksum` | download again. If it fails twice, report it: do not install that file |
| `installed ... but it does not run on this device` | send `uname -a` and the device model. If it is Android, try Route 3 |
| `kibiina: command not found` | add the install folder to your PATH, or run it by full path |
| the check stops at `restore-test` | the words were not read: send the output |
| the build says `linker cc not found` or a C error | install a C compiler (see Route 3) |

## What is checked where

| Check | Where it runs |
|-------|---------------|
| Packing, installing, refusing a damaged file, the device check from the installed copy | `scripts/packaging-test.sh`, in CI on every pull request (Linux x86_64) |
| Building and device check on 64-bit ARM Linux and on macOS | the release workflow, on each tagged release (a dry run can be started by hand) |
| Anything on a real phone, iPad or old laptop | nowhere yet. That is the lab, and it needs a person |
