#!/bin/sh
# Install the `kibiina` command on this device. No root needed.
#
# From a release (the install.sh attached to a release already knows its own
# repository and version, so this is the whole command):
#
#   curl -fsSL https://github.com/<owner>/<repo>/releases/latest/download/install.sh | sh
#
# From a file carried by hand (USB disk, a chat document, a shared folder), for
# a device with no good connection:
#
#   sh install.sh --file kibiina-0.0.0-x86_64-unknown-linux-musl.tar.gz
#
# Options:
#   --file FILE     install from this tarball, with no network
#   --sha256 HEX    the checksum you were given by the person who made the file
#   --dir DIR       where to put it (default: ~/.local/bin, or $PREFIX/bin in Termux)
#   --version V     install this version instead of the one this script belongs to
#   -h, --help      this text
#
# Environment: KIBIINA_REPO (<owner>/<repo>), KIBIINA_VERSION, KIBIINA_INSTALL_DIR.
#
# Honest limits: the checksum fetched from the same release catches a broken or
# half-finished download. It does not stop someone who controls the release.
# For that, get the checksum from the maintainer by another road (--sha256), or
# build from source (docs/INSTALL.md).
set -eu

# These two words are filled in by the release workflow. In a clone they stay as they are.
REPO="${KIBIINA_REPO:-__KIBIINA_REPO__}"
VERSION="${KIBIINA_VERSION:-__KIBIINA_VERSION__}"

file=""
want_sha=""
dir="${KIBIINA_INSTALL_DIR:-}"

say() { printf '%s\n' "$*"; }
die() { printf 'install: %s\n' "$*" >&2; exit 1; }

usage() { sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
  case "$1" in
    --file) [ $# -ge 2 ] || die "--file needs a file"; file="$2"; shift 2 ;;
    --sha256) [ $# -ge 2 ] || die "--sha256 needs a checksum"; want_sha="$2"; shift 2 ;;
    --dir) [ $# -ge 2 ] || die "--dir needs a folder"; dir="$2"; shift 2 ;;
    --version) [ $# -ge 2 ] || die "--version needs a number"; VERSION="$2"; shift 2 ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

# Which build fits this device.
os="$(uname -s)"
arch="$(uname -m)"
case "$arch" in
  x86_64 | amd64) cpu="x86_64" ;;
  aarch64 | arm64) cpu="aarch64" ;;
  armv7l | armv8l | arm*)
    if [ "$(uname -o 2>/dev/null)" = "Android" ]; then
      die "this phone runs 32-bit programs ('$arch'), and there is no prebuilt file for it. In Termux: pkg install rust clang git, then build from source (docs/ANDROID.md, 'If the phone is 32-bit')."
    fi
    die "no prebuilt file for a '$arch' processor. Build from source instead: see docs/INSTALL.md, 'Build from source'."
    ;;
  *)
    die "no prebuilt file for a '$arch' processor. Build from source instead: see docs/INSTALL.md, 'Build from source'."
    ;;
esac
case "$os" in
  Linux) target="$cpu-unknown-linux-musl" ;; # static, so it runs on Termux and old distros too
  Darwin) target="$cpu-apple-darwin" ;;
  *) die "no prebuilt file for $os. Build from source: see docs/INSTALL.md." ;;
esac

# Where to put it.
if [ -z "$dir" ]; then
  case "${PREFIX:-}" in
    */com.termux/*) dir="$PREFIX/bin" ;;
    *) dir="${HOME:?HOME is not set}/.local/bin" ;;
  esac
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/kibiina-install.XXXXXX")"
trap 'rm -rf "$work"' EXIT INT TERM

sha_of() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d ' ' -f 1
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$1" | sed 's/^.*= //'
  else
    die "need sha256sum, shasum or openssl to check the file"
  fi
}

fetch() { # fetch URL DEST
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 --connect-timeout 20 -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    if [ "$(uname -o 2>/dev/null)" = "Android" ]; then
      die "need curl to download. In Termux: pkg install curl. Or fetch the file another way and use --file."
    fi
    die "need curl or wget to download. Or fetch the file another way and use --file."
  fi
}

if [ -n "$file" ]; then
  [ -f "$file" ] || die "no such file: $file"
  tarball="$file"
else
  case "$REPO" in
    __KIBIINA_REPO__ | "") die "this copy does not know where releases live. Set KIBIINA_REPO=<owner>/<repo>, or use the install.sh attached to a release, or use --file." ;;
  esac
  case "$VERSION" in
    __KIBIINA_VERSION__ | "") die "this copy does not know which version to fetch. Set KIBIINA_VERSION=<number>, or use the install.sh attached to a release." ;;
  esac
  name="kibiina-$VERSION-$target.tar.gz"
  base="https://github.com/$REPO/releases/download/v$VERSION"
  say "Downloading $name"
  fetch "$base/$name" "$work/$name" || die "could not download $base/$name"
  tarball="$work/$name"
  if [ -z "$want_sha" ]; then
    fetch "$base/$name.sha256" "$work/$name.sha256" || die "could not download the checksum file"
    want_sha="$(cut -d ' ' -f 1 "$work/$name.sha256")"
  fi
fi

if [ -n "$want_sha" ]; then
  got="$(sha_of "$tarball")"
  want="$(printf '%s' "$want_sha" | tr 'A-F' 'a-f')"
  [ "$got" = "$want" ] || die "the file does not match its checksum. Do not use it. Expected $want, got $got."
  say "Checksum matches."
else
  say "No checksum was given for this file, so it was not checked (use --sha256)."
fi

tar -xzf "$tarball" -C "$work"
bin="$(find "$work" -type f -name kibiina -perm -u+x | head -n 1)"
[ -n "$bin" ] || die "the tarball has no kibiina command in it"

mkdir -p "$dir"
check="$(dirname "$bin")/kibiina-device-check"
if [ -f "$check" ]; then
  cp "$check" "$dir/kibiina-device-check"
  chmod 755 "$dir/kibiina-device-check"
fi
cp "$bin" "$dir/kibiina.new"
chmod 755 "$dir/kibiina.new"
if [ "$os" = "Darwin" ]; then
  # A file that came through a browser or AirDrop carries a quarantine mark.
  xattr -d com.apple.quarantine "$dir/kibiina.new" 2>/dev/null || true
fi
mv "$dir/kibiina.new" "$dir/kibiina"

if "$dir/kibiina" --version >/dev/null 2>&1; then
  say "Installed: $("$dir/kibiina" --version) in $dir"
else
  die "installed to $dir/kibiina but it does not run on this device. Please report the device and the output of: uname -a"
fi

case ":${PATH:-}:" in
  *":$dir:"*) ;;
  *) say "Note: $dir is not on your PATH. Add it, or run $dir/kibiina directly." ;;
esac
say "Next: kibiina-device-check   (a one-minute check that this device can do the work)"
say "  or: kibiina help"
