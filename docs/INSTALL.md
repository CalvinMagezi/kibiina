# Install on the devices we test with

For the person running the device lab (`docs/LAB.md`). It says what to put on
each kind of device, how to check what you downloaded, and how to do it when the
connection is poor. Kibiina is experimental: use it only for records you could
lose or leak (`docs/THREAT_MODEL.md`).

## What goes where

| Device | What to install | How |
|--------|-----------------|-----|
| Laptop, Mac or Linux (the keeper, or a spare) | the `kibiina` command | one line, below |
| Old laptop that stays on at home (the hub) | the `kibiina` command, and the reference store if other devices will sync through it | one line, then `docs/HOSTING.md` |
| Android phone | either the command in Termux, or just the app page in the browser | below |
| Raspberry Pi or a small Linux box | the `kibiina` command (64-bit system) | one line |
| iPad and iPhone | nothing. Open the app page in Safari and add it to the home screen | `docs/HOSTING.md`, G-043 |
| Windows | not built yet. Use the browser page, or run the Linux command inside WSL | |

The command is one file with no other parts. The Linux builds are static, so they
need nothing from the device and run in Termux on Android and on old systems.

## Install the command

Once a maintainer has published a release (see "Making a release" below):

```sh
curl -fsSL https://github.com/<owner>/kibiina/releases/latest/download/install.sh | sh
kibiina --version
```

Replace `<owner>` with the repository's owner. The script:

1. works out the device (Linux or macOS, x86-64 or 64-bit ARM),
2. downloads the right file and `SHA256SUMS` from the same release,
3. refuses to install if the checksum does not match,
4. puts `kibiina` in `~/.local/bin` (or `$PREFIX/bin` in Termux). No root, no package manager.

Options, all in the environment: `KIBIINA_VERSION=v0.1.0` for one release instead
of the latest, `KIBIINA_INSTALL_DIR=<folder>`, and `KIBIINA_BASE_URL=<address>`
for a mirror (next section).

Read the script before you run it if you like: it is `scripts/install.sh`, about
a hundred lines. Or skip it: download `kibiina-<target>.tar.gz` for the device
from the release page, check it against `SHA256SUMS` with `sha256sum -c`, and
unpack it anywhere on your `PATH`.

### Termux on Android

Install Termux from F-Droid (the Play Store copy is old). Then, inside Termux,
run the line above. The 64-bit ARM build is used. A 32-bit phone (`uname -m`
says `armv7l` or `armv8l`) has no build: use the browser page on it.

## When data is costly: download once, share on the Wi-Fi

A release is under 2 MB per device type. Still, five phones on mobile data is
five downloads. Download once on a laptop, then serve the folder to the others:

```sh
# on a laptop that has the files (kibiina-*.tar.gz, SHA256SUMS, install.sh)
cd ~/kibiina-release && python3 -m http.server 8000

# on each other device on the same Wi-Fi
curl -fsSL http://<laptop address>:8000/install.sh | KIBIINA_BASE_URL=http://<laptop address>:8000 sh
```

A USB disk works the same way with `KIBIINA_BASE_URL=file:///path/to/folder`.
The checksum is still checked. Use plain `http` only on a network you trust: the
check catches a damaged file, not someone on the Wi-Fi who swaps both files.

## Check what you downloaded

The checksum in `SHA256SUMS` comes from the same place as the file, so it proves
the file arrived whole, not that a maintainer made it. The way to prove that is
a signature or an attestation, and releases do not carry one yet (G-056, below).
Until then:

- Take the link from a person you trust, not from a search.
- Compare the first 8 characters of `SHA256SUMS` for your device with a second source (the release page on another device, or a message from the maintainer).
- For anything that matters, build from source (next section) and compare with the release.

## Build from source

Needs Rust stable (`rustup`). On a laptop with a few GB free:

```sh
git clone https://github.com/<owner>/kibiina && cd kibiina
./scripts/disk-check.sh
cargo install --path crates/kibiina-cli --locked   # puts `kibiina` in ~/.cargo/bin
```

The static Linux build is `cargo build --release --locked -p kibiina-cli --target x86_64-unknown-linux-musl`
(needs `musl-tools`, and `rustup target add` for the target).

## Try it in two minutes

```sh
kibiina init farm --folder ~/shared-folder   # prints the recovery card: keep the eight words off this device
kibiina add note "first record"
kibiina list
kibiina status
```

A second device that can see the same folder runs `kibiina request`, the first
runs `kibiina invite <code>`, and the second runs `kibiina join <code>`. The
exact steps for the lab are in `docs/LAB.md` (Lab 1).

## Making a release (for maintainers)

Nothing is published by a push to `main`. A release is a decision (`docs/HOSTING.md`).

1. Bump `version` in the root `Cargo.toml` and merge it to `main`.
2. Push a tag that matches it, from `main`: `git tag v0.1.0 && git push origin v0.1.0`.
3. The `release` workflow checks the tag is on `main` and names the version, builds four files (Linux x86-64 and ARM64, static; macOS Apple silicon and Intel), smoke tests each by making a throwaway circle, and fills a **draft** release with the builds, `SHA256SUMS` and an `install.sh` that knows this repository.
4. Open the draft, check the files and the checksums, and press Publish.

To try the builds without a release, run the `release` workflow by hand from the
Actions tab. It builds and tests all four and publishes nothing.

The release does not include the browser app. That needs a release key, which
stays offline with a maintainer (`scripts/build-web.sh`), so the app is built and
hosted by the people who hold the key.

## What is not here yet

- **Signed or attested builds** (G-056). The workflow stops at checksums because a build attestation needs a third-party action that has to be pinned by commit, and that pin should be chosen by a maintainer. When it is added, `gh attestation verify <file> --repo <owner>/kibiina` proves a file came from this repository's workflow.
- **Windows** and 32-bit ARM builds. No device in the lab needs them yet.
- **A package for Homebrew, apt or Termux's `pkg`.** Not worth the upkeep before the farm pilot has run (ADR-0007).
- **The always-on hub as one command.** Today the hub is the reference store (`tools/blind-server.mjs`, needs Node) beside a shared folder. A `kibiina hub` that needs nothing else is proposed in G-055.
