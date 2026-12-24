#!/usr/bin/env bash
# Build the `kibiina` command and pack it as a tarball with a checksum.
# The release workflow and a person with a spare laptop use the same script, so
# what we test is what we ship. The tarball can be carried to a phone on a USB
# disk or sent as a document, then installed with `scripts/install.sh --file`.
#
#   ./scripts/package.sh                          this machine's own target
#   ./scripts/package.sh --target aarch64-unknown-linux-musl
#   ./scripts/package.sh --target universal-apple-darwin     on a Mac: both chips in one file
#   ./scripts/package.sh --out /tmp/dist --version 0.0.0-lab.1
#
# Writes <out>/kibiina-<version>-<target>.tar.gz and a matching .sha256 file.
# Default out is ./dist (git ignores it). Needs cargo and a C compiler (the
# SQLite store is compiled in). For the static Linux builds also needs musl-gcc
# (the musl-tools package) and `rustup target add <target>`.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

target=""
out="$root/dist"
version=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) target="${2:?--target needs a value}"; shift 2 ;;
    --out) out="${2:?--out needs a folder}"; shift 2 ;;
    --version) version="${2:?--version needs a value}"; shift 2 ;;
    -h | --help) sed -n '2,15p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "package.sh: unknown option $1" >&2; exit 64 ;;
  esac
done

if [ -z "$target" ]; then
  target="$(rustc -vV | sed -n 's/^host: //p')"
fi
if [ -z "$version" ]; then
  version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
fi
case "$version" in
  [0-9]*) ;;
  *) echo "package.sh: version '$version' does not start with a digit" >&2; exit 64 ;;
esac

# A build should not depend on where it was made: strip symbols and replace the
# paths of the checkout and the cargo cache. SOURCE_DATE_EPOCH fixes file times.
export CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_LTO=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || echo 0)}"
# The bundled SQLite is C. A static musl build uses musl-gcc on a native host.
case "$target" in
  *-linux-musl)
    if command -v musl-gcc >/dev/null 2>&1; then
      underscored="$(printf '%s' "$target" | tr '-' '_')"
      export "CC_${underscored}=musl-gcc"
    fi
    ;;
esac

# The oldest macOS we support (ADR-0050), the same for both chips.
case "$target" in
  *-apple-darwin) export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}" ;;
esac

echo "== build kibiina $version for $target"
bin="target/$target/release/kibiina"
if [ "$target" = universal-apple-darwin ]; then
  # One file for either chip: build each, then join them.
  for half in aarch64-apple-darwin x86_64-apple-darwin; do
    cargo build --release --locked -p kibiina-cli --target "$half"
  done
  mkdir -p "$(dirname "$bin")"
  lipo -create -output "$bin" target/aarch64-apple-darwin/release/kibiina target/x86_64-apple-darwin/release/kibiina
else
  cargo build --release --locked -p kibiina-cli --target "$target"
fi
[ -x "$bin" ] || { echo "package.sh: $bin was not built" >&2; exit 1; }

name="kibiina-$version-$target"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$name" "$out"
cp "$bin" LICENSE-MIT LICENSE-APACHE docs/INSTALL.md "$stage/$name/"
# What others' licences ask to travel with the program (G-613).
chips=("$target")
[ "$target" = universal-apple-darwin ] && chips=(aarch64-apple-darwin x86_64-apple-darwin)
targets=()
for t in "${chips[@]}"; do targets+=(--target "$t"); done
"$(command -v python3 || command -v python)" -I scripts/notices.py --package kibiina-cli \
  "${targets[@]}" --out "$stage/$name/THIRD-PARTY-NOTICES.txt"
cp scripts/device-smoke.sh "$stage/$name/kibiina-device-check"
cp scripts/hub-service.sh "$stage/$name/kibiina-hub-service"
# The lab kit travels with the command, so a lab needs no clone and no second download.
mkdir "$stage/$name/lab"
cp scripts/lab/lab-run.sh scripts/lab/lab-pair.sh scripts/lab/dogfood-smoke.sh "$stage/$name/lab/"
# Modes are set here, not taken from the checkout: another machine's umask would change them
# and with them the bytes of the tarball (G-181).
find "$stage/$name" -type d -exec chmod 755 {} +
find "$stage/$name" -type f -exec chmod 644 {} +
chmod 755 "$stage/$name/kibiina" "$stage/$name/kibiina-device-check" "$stage/$name/kibiina-hub-service"

# Same file times in every build. GNU date takes -d @N, BSD date takes -r N.
stamp="$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y%m%d%H%M.%S 2>/dev/null || date -u -r "$SOURCE_DATE_EPOCH" +%Y%m%d%H%M.%S)"
find "$stage/$name" -exec touch -t "$stamp" {} +

tarball="$out/$name.tar.gz"
(
  cd "$stage"
  if tar --version 2>/dev/null | grep -q 'GNU tar'; then
    tar --sort=name --owner=0 --group=0 --numeric-owner -cf - "$name"
  else
    tar --uid 0 --gid 0 --numeric-owner -cf - "$name"
  fi
) | gzip -9 -n > "$tarball"

# The checksum file names the tarball without a folder, so `sha256sum -c` works
# from wherever the two files are kept.
(
  cd "$out"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
  else
    shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256"
  fi
)

echo "== packed"
ls -l "$tarball"
cat "$tarball.sha256"
