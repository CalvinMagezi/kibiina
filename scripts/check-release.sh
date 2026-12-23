#!/bin/sh
# Is this set of release files signed, complete and unchanged? Exit 0 only if so.
# .github/workflows/release-guard.yml runs it on what was just published (G-169),
# and a person can run it on a folder of downloaded files.
#
#   sh scripts/check-release.sh <folder with the release files> [allowed_signers]
set -eu

[ $# -ge 1 ] || { echo "usage: check-release.sh <folder> [allowed_signers]" >&2; exit 64; }
root="$(cd "$(dirname "$0")/.." && pwd)"
signers="${2:-$root/release/allowed_signers}"
die() { echo "check-release: $*" >&2; exit 1; }

[ -s "$signers" ] || die "no release key at $signers"
signers="$(cd "$(dirname "$signers")" && pwd)/$(basename "$signers")"
cd "$1" || die "no such folder: $1"

# signed LIST: the list is there and carries the release key's signature.
signed() {
  [ -f "$1" ] || die "no $1"
  [ -f "$1.sig" ] || die "no $1.sig: the release is not signed"
  ssh-keygen -Y verify -f "$signers" -I kibiina-release -n kibiina-release -s "$1.sig" < "$1" > /dev/null 2>&1 ||
    die "the signature on $1 is not the release key's"
}

# matches LIST: every file the list names is there, unchanged.
matches() {
  if command -v sha256sum > /dev/null 2>&1; then
    sha256sum -c "$1" > /dev/null 2>&1 || die "a file is missing or does not match $1"
  else
    shasum -a 256 -c "$1" > /dev/null 2>&1 || die "a file is missing or does not match $1"
  fi
}

# listed FILE LIST: every file a person installs from must be one the maintainer signed.
listed() {
  [ -f "$1" ] || die "missing: $1"
  [ "$(awk -v n="$1" '$2 == n' "$2" | wc -l | tr -d ' ')" = 1 ] || die "$1 is not listed exactly once in $2"
}

# The Mac files have their own list (G-488). A release may have none, but never an unsigned one.
signed SHA256SUMS
listed install.sh SHA256SUMS
macos=0
[ -f SHA256SUMS-macos ] && macos=1
tarballs=0
for f in *.tar.gz; do
  [ -f "$f" ] || die "no tarball"
  case "$f" in
    *-apple-darwin.tar.gz) macos=1 ;;
    *) listed "$f" SHA256SUMS ;;
  esac
  tarballs=$((tarballs + 1))
done
[ "$tarballs" -gt 0 ] || die "no tarball"
if [ "$macos" = 1 ]; then
  signed SHA256SUMS-macos
  for f in *-apple-darwin.tar.gz; do listed "$f" SHA256SUMS-macos; done
  matches SHA256SUMS-macos
fi
matches SHA256SUMS
echo "check-release: signed by the release key, and every listed file matches"
