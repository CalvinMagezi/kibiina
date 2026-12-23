# Releasing the command

How a version of `kibiina` gets from a commit to a file a lab device can
install. Read `docs/INSTALL.md` for the other side: how a device uses it.

Releases are for the lab and the pilot, not for the public. There is no
registry package, no store listing and no support promise (ADR-0007, ADR-0011).

## What a release holds

| File | What |
|------|------|
| `kibiina-<version>-x86_64-unknown-linux-musl.tar.gz` | static build, any 64-bit Intel or AMD Linux |
| `kibiina-<version>-aarch64-unknown-linux-musl.tar.gz` | static build, 64-bit ARM Linux (also what Termux on a 64-bit phone should run) |
| `kibiina-<version>-aarch64-apple-darwin.tar.gz` | Mac with an Apple chip |
| `kibiina-<version>-x86_64-apple-darwin.tar.gz` | Mac with an Intel chip. Cross-built, so the release run does not execute it |
| `<each tarball>.sha256` | one checksum each, for a person with a single tarball |
| `SHA256SUMS` | the checksum of each Linux tarball and of `install.sh` |
| `SHA256SUMS-macos` | the checksum of each Mac tarball. Arrives later when Mac runners are busy (below) |
| `SHA256SUMS.sig`, `SHA256SUMS-macos.sig` | the maintainer's signature on each list (ADR-0025). Added by hand, after the draft is checked |
| `install.sh` | the installer from this repository, with the repository, version and release key filled in |

Each tarball holds the command, `kibiina-device-check` (the device check), the lab
scripts in `lab/`, both licences and `docs/INSTALL.md`.

## Cutting one

0. **Once:** make the release key and commit its public half (see "The release key"). The workflow refuses a tag until `release/allowed_signers` exists.
1. Pick the commit. It must be on `main` (the workflow refuses a tag on any other commit). Its `check` run must be green: the personal-data
   scan, secret scan, supply chain, workflow lint, gates and the install road
   (`packaging`). A release is a publication, and nothing here replaces those.
2. Set the version in the root `Cargo.toml` (`[workspace.package]`). It is
   0.0.0 until someone decides otherwise. Land that change first.
3. Tag and push the tag. The tag is `v` plus the code version, with an optional
   suffix for a trial: `v0.0.0` or `v0.0.0-lab.1`. A tag that does not match
   `Cargo.toml` stops the run. A suffix makes the release a "pre-release".

   ```sh
   git tag v0.0.0-lab.1 && git push origin v0.0.0-lab.1
   ```

**Linux never waits for the Macs** (G-488). Linux and macOS are two separate
roads in the workflow. When the Linux files and `SHA256SUMS` are on the draft you
may sign and publish them, even if the Mac jobs are still queued. A published
release takes no more files (the Mac jobs stop with a message), so choose: wait
and publish all four, or publish Linux now and give Mac users the next tag.
Until a release holds Mac files, the install command says it has no signed list
for a Mac.

4. The `release` workflow builds each target with `scripts/package.sh`,
   installs the result through `scripts/install.sh`, runs the device check on it
   (except the cross-built Intel Mac file), and uploads to a **draft** release.
   Nobody outside the maintainers can see a draft.
5. Open the draft. Download the files for the machine you hold. Install one
   (`install.sh --unsigned-ok --file ...`, since it is not signed yet) and run
   `kibiina-device-check`.
6. **Sign it**, on the machine that holds the key:

   ```sh
   ./scripts/sign-sums.sh --tag v0.0.0-lab.1 --repo <owner>/<repo> --key ~/path/to/release_key
   ```

   It checks every downloaded file against the lists, shows them to you, asks you
   to type the tag, signs each list, checks its signatures against
   `release/allowed_signers`, and uploads the `.sig` files to the draft. If Mac
   files are there but `SHA256SUMS-macos` is not yet, it stops and says so.
7. Publish the draft. Only then do the install commands in `docs/INSTALL.md`
   work for anyone else. A draft published without a good `SHA256SUMS.sig` is put
   back to draft by the `release guard` workflow (G-169; `sh scripts/check-release.sh
   <folder>` runs the same check by hand). `releases/latest` skips pre-releases, so for a trial
   with a suffix give people the exact release URL.

A dry run, without a tag: Actions, then release, then Run workflow. It builds
and tests every target and publishes nothing.

## Why static builds

Linux files are built for the `musl` library and link nothing at run time. One
file then runs on an old laptop, a new one and, we expect, Termux on a phone,
with no library to install. The bundled SQLite is compiled into the file. The
price is a larger file: the first static build measured about 3.3 MB on disk and 1.7 MB
packed.

## What we can and cannot promise today

- **Signed checksums** (ADR-0025). `install.sh` verifies an Ed25519 signature on
  `SHA256SUMS` and takes each file's checksum only from there, so someone who
  only controls the release page cannot swap a file. It cannot save a person who
  runs a swapped `install.sh` and never compares the key fingerprint (below), and
  it does not make a malicious build safe if the maintainer signs it.
- **No post-quantum signature yet** (G-167). Forging a release needs a quantum
  computer at install time, not a recording today. The plan is in ADR-0025.
- **The first install trusts the key it is given.** Tell people the fingerprint by
  a road that is not the release page, and have them pass `--key-fingerprint`
  (G-168).
- **A build record for each tarball** (G-180). The release workflow asks GitHub
  to sign a record of which workflow and commit made it (a SLSA provenance
  attestation). `sign-sums.sh` checks it before signing. Check one yourself with
  `gh attestation verify <file> --repo <owner>/<repo>`. This trusts GitHub's
  identity system, which is why it sits beside the offline key, not in place of it.
- **Same bytes from two folders and two machines** (G-181), for the static Linux
  x86_64 file only. The `repro` job builds it twice in differently named folders
  and compares both with the file the build job made on another runner. No signed
  checksums are made if any differ. The compiler is named in
  `release/rust-version`. Both runners are the same Ubuntu image, so check once on
  a machine of your own before telling anyone builds are reproducible: check out
  the tag on Ubuntu 24.04 with `musl-tools` and run
  `./scripts/repro-check.sh --target x86_64-unknown-linux-musl --version <tag version> --expect SHA256SUMS`.
  The Mac and ARM files have not been compared.
- **Not run on a phone yet.** G-068. The release run executes the device check
  on Linux x86_64, Linux ARM64 and an Apple-chip Mac, never on a phone.
- **No browser bundle in a release.** G-069. `scripts/build-web.sh` signs the
  bundle with a key. Without one it makes a throwaway key for that build only,
  so a bundle published from CI would carry a key nobody holds. The farm page
  is hosted from a build the maintainers make with the offline key
  (`docs/HOSTING.md`).

## The release key

Make it once, on a machine you trust, ideally with no network. A file key with a
long passphrase is enough: a hardware key costs money we do not need to spend.

```sh
ssh-keygen -t ed25519 -C "kibiina release key" -f release_key      # choose a long passphrase
mkdir -p release
printf 'kibiina-release namespaces="kibiina-release" %s\n' "$(cut -d ' ' -f 1,2 release_key.pub)" > release/allowed_signers
ssh-keygen -l -f release_key.pub                                    # the fingerprint to hand out
```

- Commit `release/allowed_signers` (the public half only) in a pull request.
  Never commit `release_key` (the scan refuses `*.key` and `*.pem`, but a file
  with no extension is your job).
- Keep `release_key` on two USB sticks in two places, with the passphrase written
  down somewhere else. Losing every copy means a new key and a notice to everyone.
- Give the fingerprint to the people who install, by message or in person, and
  print it on the lab card. Do not rely on the release page for it.
- To rotate or replace a lost or stolen key: new key, a pull request that changes
  `release/allowed_signers`, a new tag, and a notice with the new fingerprint.

## Moving the denylist secret (G-139)

While `PERSONAL_DENYLIST` is a repository secret, anyone who can push a branch can
change the workflow in that branch and print it. Moving it takes five minutes in
the repository settings, in this order:

1. **Settings, Environments, New environment** `denylist`. Under "Deployment
   branches and tags" pick "Selected branches and tags" and add `main`. Add the
   secret `PERSONAL_DENYLIST` to this environment.
2. **Settings, Secrets and variables, Actions, Variables**: add
   `DENYLIST_FROM_MAIN` with the value `true`.
3. Open any pull request and wait for the commit status
   **Personal-data scan (denylist, from main)** to turn green.
4. **Settings, Rules, main protection**: add that status to the required checks.
5. Delete the repository secret `PERSONAL_DENYLIST`.

From then on `.github/workflows/denylist.yml` does the scan, with `main`'s own
workflow and scanner, and the old job in `check.yml` stays skipped. If the status
never appears, set the variable back to `false` before anything else.

## What to build next, in order

1. **The command checks its own updates** with Ed25519 and ML-DSA-65 together
   (ADR-0025 point 6), so no outside tool and a post-quantum signature.
2. **Android 32-bit and Windows**, only when a device in the lab needs them.
3. **A signed browser bundle**, once the release key's home is decided. The key
   above is for the command. The web bundle has its own key (`docs/HOSTING.md`).
