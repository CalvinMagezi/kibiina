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
| `<each tarball>.sha256` and `SHA256SUMS` | the checksums |
| `install.sh` | the installer from this repository, with the repository and version filled in |

Each tarball holds the command, `kibiina-device-check` (the device check), both
licences and `docs/INSTALL.md`.

## Cutting one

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

4. The `release` workflow builds each target with `scripts/package.sh`,
   installs the result through `scripts/install.sh`, runs the device check on it
   (except the cross-built Intel Mac file), and uploads to a **draft** release.
   Nobody outside the maintainers can see a draft.
5. Open the draft. Download the files for the machine you hold. Install one
   and run `kibiina-device-check`. Read the checksums.
6. Publish the draft. Only then do the install commands in `docs/INSTALL.md`
   work for anyone else. `releases/latest` skips pre-releases, so for a trial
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

- **Checksums** catch a broken or half-finished download. They do not stop
  someone who controls the release page, because the checksum lives beside the
  file.
- **No signature, no provenance record yet.** G-054. Until that is closed, a
  person who needs more than a checksum should build from source at a tag and
  compare, or take the checksum from the maintainer by another road
  (`install.sh --sha256`).
- **No reproducible builds yet.** `package.sh` strips paths and pins file times,
  and packing is deterministic, but nobody has built the same tag on two
  machines and compared. Do that before claiming it.
- **Not run on a phone yet.** G-055. The release run executes the device check
  on Linux x86_64, Linux ARM64 and an Apple-chip Mac, never on a phone.
- **No browser bundle in a release.** G-056. `scripts/build-web.sh` signs the
  bundle with a key. Without one it makes a throwaway key for that build only,
  so a bundle published from CI would carry a key nobody holds. The farm page
  is hosted from a build the maintainers make with the offline key
  (`docs/HOSTING.md`).

## What to build next, in order

1. **Sign the checksum file with a key kept offline**, and have `install.sh`
   check the signature when it can. The choice of scheme is a cryptographic
   decision, so it needs an ADR beside ADR-0006 (Q31). A hash-based signature
   (SLH-DSA, FIPS 205) is the cautious choice for a rarely made signature that
   must hold up against a future quantum computer, because its size does not
   matter when we sign one small file. Do not write the scheme: use an audited
   implementation.
2. **A provenance record** from the build (GitHub's artifact attestation), which
   says which workflow and commit made a file. It needs one more action, pinned
   to a full commit hash like the others. Add it in a change that also pins it.
3. **Two machines, one tag, the same bytes.**
4. **Android 32-bit and Windows**, only when a device in the lab needs them.
5. **A signed browser bundle**, once the release key's home is decided.

## Rules

- Nothing is hand-deployed (`CLAUDE.md`, rule 10). The workflow makes the files
  and a person publishes them.
- No secret enters the workflow. The token it uses is the one GitHub gives each
  run, scoped to this repository and to the jobs that need `contents: write`.
- Actions are pinned to full commit hashes, as in `check.yml`. Dependabot keeps
  them current.
- The release build takes no cache from earlier runs.
