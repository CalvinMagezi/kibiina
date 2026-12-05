#!/bin/sh
# Install the `kibiina` command from a GitHub release. One file, no root, no
# package manager. Works on Linux (including Termux on Android and a Raspberry
# Pi), and on macOS.
#
#   curl -fsSL https://github.com/<owner>/kibiina/releases/latest/download/install.sh | sh
#
# The copy attached to each release knows its own repository. A copy from a
# clone needs KIBIINA_REPO=<owner>/kibiina.
#
# Settings (all optional):
#   KIBIINA_VERSION      a tag such as v0.1.0 (default: the latest release)
#   KIBIINA_INSTALL_DIR  where to put it (default: $PREFIX/bin in Termux, else ~/.local/bin)
#   KIBIINA_BASE_URL     where the files are (default: the release). A folder on a
#                        USB disk or a laptop on your Wi-Fi works: file:///path or
#                        http://192.168.1.20:8000, so a whole farm downloads once.
#
# What it checks: the download must match SHA256SUMS from the same place. That
# catches a cut-off or damaged download, not a hostile host. For that, verify the
# build's attestation (docs/INSTALL.md).
set -eu

REPO="${KIBIINA_REPO:-@REPO@}"
VERSION="${KIBIINA_VERSION:-latest}"

say() { printf '%s\n' "$*"; }
fail() { printf 'kibiina install: %s\n' "$*" >&2; exit 1; }

if [ -z "${KIBIINA_BASE_URL:-}" ]; then
  case "$REPO" in
    @REPO@|"") fail "this copy does not know its repository. Set KIBIINA_REPO=<owner>/kibiina, or use the install.sh attached to a release." ;;
  esac
  if [ "$VERSION" = "latest" ]; then
    BASE="https://github.com/$REPO/releases/latest/download"
  else
    BASE="https://github.com/$REPO/releases/download/$VERSION"
  fi
else
  BASE="${KIBIINA_BASE_URL%/}"
fi

# Which build is this device?
os=$(uname -s)
arch=$(uname -m)
case "$os" in
  Linux)
    # One static build per CPU. It has no dependencies, so it also runs in Termux on Android.
    case "$arch" in
      x86_64|amd64) target=x86_64-unknown-linux-musl ;;
      aarch64|arm64) target=aarch64-unknown-linux-musl ;;
      armv7*|armv8l|arm*) fail "this is a 32-bit ARM device ($arch). There is no build for it. A 64-bit phone or a Raspberry Pi 3 or newer with a 64-bit system works." ;;
      *) fail "no build for the CPU '$arch'." ;;
    esac ;;
  Darwin)
    case "$arch" in
      arm64) target=aarch64-apple-darwin ;;
      x86_64) target=x86_64-apple-darwin ;;
      *) fail "no build for the CPU '$arch'." ;;
    esac ;;
  *) fail "no build for '$os'. Linux and macOS only for now. On an iPad or any phone with a browser, open the app page instead: nothing to install." ;;
esac

asset="kibiina-$target.tar.gz"

# Where to put it.
if [ -n "${KIBIINA_INSTALL_DIR:-}" ]; then
  dest="$KIBIINA_INSTALL_DIR"
elif [ -n "${PREFIX:-}" ] && [ -d "${PREFIX}/bin" ] && [ "$(uname -o 2>/dev/null || true)" = "Android" ]; then
  dest="$PREFIX/bin"
else
  dest="${HOME:?no HOME set; give KIBIINA_INSTALL_DIR}/.local/bin"
fi

# Download tools.
fetch() { # fetch <url> <file>
  case "$1" in
    file://*) cp "${1#file://}" "$2" ;;
    https://*)
      if command -v curl >/dev/null 2>&1; then curl --proto '=https' --tlsv1.2 -fsSL --retry 3 --retry-delay 2 -o "$2" "$1"
      elif command -v wget >/dev/null 2>&1; then wget -q --https-only -O "$2" "$1"
      else fail "need curl or wget."; fi ;;
    http://*)
      # Plain http is allowed only for a mirror you run yourself (KIBIINA_BASE_URL), never for GitHub.
      [ -n "${KIBIINA_BASE_URL:-}" ] || fail "refusing plain http."
      if command -v curl >/dev/null 2>&1; then curl -fsSL --retry 3 -o "$2" "$1"
      elif command -v wget >/dev/null 2>&1; then wget -q -O "$2" "$1"
      else fail "need curl or wget."; fi ;;
    *) fail "unsupported address: $1" ;;
  esac
}
sha256() { # sha256 <file>
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d' ' -f1
  elif command -v openssl >/dev/null 2>&1; then openssl dgst -sha256 "$1" | sed 's/^.*= //'
  else fail "need sha256sum, shasum or openssl to check the download."; fi
}

work=$(mktemp -d "${TMPDIR:-/tmp}/kibiina-install.XXXXXX")
trap 'rm -rf "$work"' EXIT INT TERM

say "Downloading $asset ($VERSION) ..."
fetch "$BASE/$asset" "$work/$asset" || fail "could not download $BASE/$asset"
fetch "$BASE/SHA256SUMS" "$work/SHA256SUMS" || fail "could not download $BASE/SHA256SUMS"

want=$(awk -v f="$asset" '$2 == f || $2 == "*" f { print $1; exit }' "$work/SHA256SUMS")
[ -n "$want" ] || fail "$asset is not listed in SHA256SUMS."
got=$(sha256 "$work/$asset")
[ "$want" = "$got" ] || fail "the download does not match SHA256SUMS (wanted $want, got $got). Nothing was installed. Try again, and if it repeats, do not use it."
say "Checksum matches."

mkdir "$work/x"
tar -xzf "$work/$asset" -C "$work/x" || fail "could not unpack $asset."
bin=$(find "$work/x" -type f -name kibiina | head -n 1)
[ -n "$bin" ] || fail "no kibiina inside $asset."

mkdir -p "$dest"
chmod 755 "$bin"
# Copy beside, then move into place, so a running copy is never half replaced.
cp "$bin" "$dest/.kibiina.new.$$"
mv -f "$dest/.kibiina.new.$$" "$dest/kibiina"

say "Installed: $dest/kibiina"
"$dest/kibiina" --version || fail "installed, but it will not start on this device."
case ":$PATH:" in
  *":$dest:"*) ;;
  *) say "Add it to your PATH to type just 'kibiina':  export PATH=\"$dest:\$PATH\"" ;;
esac
say "Next: kibiina help"
