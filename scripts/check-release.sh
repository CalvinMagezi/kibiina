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
[ -f SHA256SUMS ] || die "no SHA256SUMS"
[ -f SHA256SUMS.sig ] || die "no SHA256SUMS.sig: the release is not signed"
ssh-keygen -Y verify -f "$signers" -I kibiina-release -n kibiina-release -s SHA256SUMS.sig < SHA256SUMS > /dev/null 2>&1 ||
  die "the signature on SHA256SUMS is not the release key's"

# Every file a person installs from must be one the maintainer signed.
tarballs=0
for f in *.tar.gz install.sh; do
  [ -f "$f" ] || die "missing: $f"
  [ "$(awk -v n="$f" '$2 == n' SHA256SUMS | wc -l | tr -d ' ')" = 1 ] || die "$f is not listed exactly once in SHA256SUMS"
  case "$f" in *.tar.gz) tarballs=$((tarballs + 1)) ;; esac
done
[ "$tarballs" -gt 0 ] || die "no tarball"
if command -v sha256sum > /dev/null 2>&1; then
  sha256sum -c SHA256SUMS > /dev/null 2>&1 || die "a file is missing or does not match SHA256SUMS"
else
  shasum -a 256 -c SHA256SUMS > /dev/null 2>&1 || die "a file is missing or does not match SHA256SUMS"
fi
echo "check-release: signed by the release key, and every listed file matches"
