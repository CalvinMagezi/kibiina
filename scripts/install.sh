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
#   --sums FILE     with --file: the signed SHA256SUMS that came with it
#   --sig FILE      with --file: SHA256SUMS.sig, the maintainer's signature on it
#   --sha256 HEX    instead of a signature: the checksum the maintainer sent you
#   --key-fingerprint SHA256:...   refuse unless the release key has this fingerprint
#   --allowed-signers FILE   use this key file instead of the one inside this script
#   --unsigned-ok   install without checking a signature (not recommended)
#   --dir DIR       where to put it (default: ~/.local/bin, or $PREFIX/bin in Termux)
#   --version V     install this version instead of the one this script belongs to
#   -h, --help      this text
#
# Environment: KIBIINA_REPO (<owner>/<repo>), KIBIINA_VERSION, KIBIINA_INSTALL_DIR,
# KIBIINA_KEY_FINGERPRINT, KIBIINA_BASE_URL (where the release files are, for tests
# and mirrors).
#
# What is checked: the release's SHA256SUMS (SHA256SUMS-macos on a Mac) must carry the maintainer's signature
# (an Ed25519 key kept offline, checked with ssh-keygen, which Macs, Linux and
# Termux's openssh package already have), and the tarball must match its line in
# SHA256SUMS. A person who only controls the release page cannot forge that.
# Honest limit: the key inside this script came with this script. If you got the
# script from the same page as the files, compare the fingerprint it prints with
# the one the maintainer gave you another way (docs/RELEASING.md), or pass it with
# --key-fingerprint. docs/adr/0025-signed-releases.md has the reasoning.
set -eu

# These words are filled in by the release workflow (sed replaces every copy of each marker, so
# the checks below spell the marker in two pieces, or the filled-in script would refuse itself).
# In a clone they stay as they are.
REPO="${KIBIINA_REPO:-__KIBIINA_REPO__}"
VERSION="${KIBIINA_VERSION:-__KIBIINA_VERSION__}"
# The release key, one line in the allowed_signers format ("kibiina-release namespaces=... ssh-ed25519 AAAA...").
# The release workflow copies it from release/allowed_signers at the tagged commit.
RELEASE_KEY='__KIBIINA_RELEASE_KEY__'
SIG_NAMESPACE="kibiina-release"
SIG_IDENTITY="kibiina-release"

file=""
sums_file=""
sig_file=""
signers_file=""
unsigned_ok=0
want_sha=""
want_fp="${KIBIINA_KEY_FINGERPRINT:-}"
dir="${KIBIINA_INSTALL_DIR:-}"

say() { printf '%s\n' "$*"; }
die() { printf 'install: %s\n' "$*" >&2; exit 1; }

usage() { sed -n '2,37p' "$0" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
  case "$1" in
    --file) [ $# -ge 2 ] || die "--file needs a file"; file="$2"; shift 2 ;;
    --sums) [ $# -ge 2 ] || die "--sums needs a file"; sums_file="$2"; shift 2 ;;
    --sig) [ $# -ge 2 ] || die "--sig needs a file"; sig_file="$2"; shift 2 ;;
    --allowed-signers) [ $# -ge 2 ] || die "--allowed-signers needs a file"; signers_file="$2"; shift 2 ;;
    --key-fingerprint) [ $# -ge 2 ] || die "--key-fingerprint needs a value"; want_fp="$2"; shift 2 ;;
    --unsigned-ok) unsigned_ok=1; shift ;;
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
# The Mac files have their own signed list, so that a release never waits for a Mac runner (G-488).
case "$os" in
  Linux) target="$cpu-unknown-linux-musl"; sums="SHA256SUMS" ;; # static, so it runs on Termux and old distros too
  Darwin) target="$cpu-apple-darwin"; sums="SHA256SUMS-macos" ;;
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
    # An https download stays https through every redirect. A mirror on a local network may be
    # plain http: the signature, not the road, is what protects the files.
    case "$1" in
      https://*) curl --proto '=https' --tlsv1.2 -fsSL --retry 3 --connect-timeout 20 -o "$2" "$1" ;;
      *) curl -fsSL --retry 3 --connect-timeout 20 -o "$2" "$1" ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    wget -q -O "$2" "$1"
  else
    if [ "$(uname -o 2>/dev/null)" = "Android" ]; then
      die "need curl to download. In Termux: pkg install curl. Or fetch the file another way and use --file."
    fi
    die "need curl or wget to download. Or fetch the file another way and use --file."
  fi
}

# ---- the signature --------------------------------------------------------------------------
# Sets $signers (a file in the allowed_signers format) and prints the key's fingerprint.
prepare_signers() {
  command -v ssh-keygen >/dev/null 2>&1 || die "need ssh-keygen to check the signature (Termux: pkg install openssh; Debian: apt install openssh-client). Or use --sha256 with a checksum the maintainer sent you, or --unsigned-ok."
  if [ -n "$signers_file" ]; then
    [ -f "$signers_file" ] || die "no such file: $signers_file"
    signers="$signers_file"
  else
    case "$RELEASE_KEY" in
      "__KIBIINA""_RELEASE_KEY__" | "") die "this copy of install.sh has no release key inside it (it is a clone, not a release). Use the install.sh attached to a release, or --allowed-signers FILE, or --sha256, or --unsigned-ok." ;;
    esac
    printf '%s\n' "$RELEASE_KEY" > "$work/allowed_signers"
    signers="$work/allowed_signers"
  fi
  # The key is the two words that start with ssh- (type and base64), whatever options come before.
  awk '{ for (i = 1; i < NF; i++) if ($i ~ /^(sk-)?ssh-/) { print $i, $(i + 1); exit } }' "$signers" > "$work/key.pub"
  [ -s "$work/key.pub" ] || die "the key file holds no ssh public key"
  fp="$(ssh-keygen -l -f "$work/key.pub" 2>/dev/null | awk '{ print $2 }')"
  [ -n "$fp" ] || die "could not read the release key"
  say "Release key: $fp"
  if [ -n "$want_fp" ] && [ "$fp" != "$want_fp" ]; then
    die "the release key is $fp but you asked for $want_fp. Do not use this file."
  fi
  if [ -z "$want_fp" ]; then
    say "  Compare that with the fingerprint the maintainer gave you (docs/RELEASING.md), or pass --key-fingerprint."
  fi
}

# verify_sums SUMS SIG: stops unless the signature on SUMS is the release key's.
verify_sums() {
  prepare_signers
  if ! ssh-keygen -Y verify -f "$signers" -I "$SIG_IDENTITY" -n "$SIG_NAMESPACE" -s "$2" < "$1" > "$work/sig.out" 2> "$work/sig.err"; then
    die "the signature on $(basename "$1") is not valid, so nothing in it can be trusted. Do not use these files. ($(head -n 1 "$work/sig.err"))"
  fi
  say "Signature on $(basename "$1") is good."
}

# sum_for SUMS NAME: the checksum SUMS lists for NAME, and only if it lists it exactly once.
sum_for() {
  found="$(awk -v n="$2" '$2 == n { print $1 }' "$1")"
  [ -n "$found" ] || die "$2 is not in the signed $(basename "$1"). Do not use it."
  [ "$(printf '%s\n' "$found" | wc -l | tr -d ' ')" = 1 ] || die "$2 is listed more than once in $(basename "$1")"
  printf '%s\n' "$found"
}

if [ -n "$file" ]; then
  [ -f "$file" ] || die "no such file: $file"
  tarball="$file"
  if [ -n "$sums_file" ] || [ -n "$sig_file" ]; then
    if ! [ -f "$sums_file" ] || ! [ -f "$sig_file" ]; then die "--sums and --sig must both name a file"; fi
    verify_sums "$sums_file" "$sig_file"
    want_sha="$(sum_for "$sums_file" "$(basename "$file")")"
  elif [ -z "$want_sha" ] && [ "$unsigned_ok" != 1 ]; then
    die "nothing to check $file against. Give --sums and --sig (from the release), or --sha256 with a checksum the maintainer sent you, or --unsigned-ok to install it unchecked."
  fi
else
  case "$REPO" in
    "__KIBIINA""_REPO__" | "") die "this copy does not know where releases live. Set KIBIINA_REPO=<owner>/<repo>, or use the install.sh attached to a release, or use --file." ;;
  esac
  case "$VERSION" in
    "__KIBIINA""_VERSION__" | "") die "this copy does not know which version to fetch. Set KIBIINA_VERSION=<number>, or use the install.sh attached to a release." ;;
  esac
  name="kibiina-$VERSION-$target.tar.gz"
  base="${KIBIINA_BASE_URL:-https://github.com/$REPO/releases/download/v$VERSION}"
  if [ -z "$want_sha" ] && [ "$unsigned_ok" != 1 ]; then
    # Signed road: the sums and their signature first, so a bad release stops before the big download.
    say "Fetching the signed checksums"
    fetch "$base/$sums" "$work/$sums" || die "could not download $base/$sums"
    fetch "$base/$sums.sig" "$work/$sums.sig" || die "this release has no $sums.sig, so it is not signed. Do not use it. (If you got a checksum from the maintainer, use --sha256.)"
    verify_sums "$work/$sums" "$work/$sums.sig"
    want_sha="$(sum_for "$work/$sums" "$name")"
  fi
  say "Downloading $name"
  fetch "$base/$name" "$work/$name" || die "could not download $base/$name"
  tarball="$work/$name"
  if [ -z "$want_sha" ]; then
    # Only with --unsigned-ok: the checksum from the same page catches a broken download, nothing more.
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
  say "WARNING: this file was not checked against any signature or checksum (--unsigned-ok)."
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
