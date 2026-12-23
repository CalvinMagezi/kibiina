#!/usr/bin/env bash
# The maintainer's signing step. Run it on the machine that holds the release key
# (offline, with a passphrase: docs/RELEASING.md, "The release key"). The release
# workflow never sees the key. This script:
#
#   1. downloads the files of a DRAFT release,
#   2. checks every file against SHA256SUMS and SHA256SUMS-macos, and, when
#      `gh attestation` is there, against the build record,
#   3. shows you the lists and waits until you type the tag,
#   4. signs each list (Ed25519, OpenSSH signature, namespace kibiina-release),
#   5. checks its own signatures against release/allowed_signers, then uploads them.
#
# SHA256SUMS-macos arrives later than SHA256SUMS when GitHub is short of Mac
# runners (G-488). Without it you can sign and publish the Linux files alone.
# A published release takes no more files.
#
#   ./scripts/sign-sums.sh --tag v0.1.0 --repo owner/repo --key ~/path/to/release_key
#   ./scripts/sign-sums.sh --sums SHA256SUMS --key KEY --out SHA256SUMS.sig   (sign a local file, no upload)
#
# Needs ssh-keygen (OpenSSH 8 or newer) and, for --tag, the gh command signed in.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tag="" key="" repo="" sums="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --tag) tag="${2:?--tag needs a value}"; shift 2 ;;
    --key) key="${2:?--key needs a file}"; shift 2 ;;
    --repo) repo="${2:?--repo needs owner/repo}"; shift 2 ;;
    --sums) sums="${2:?--sums needs a file}"; shift 2 ;;
    --out) out="${2:?--out needs a file}"; shift 2 ;;
    --allowed-signers) signers="${2:?}"; shift 2 ;;
    -h | --help) sed -n '2,21p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "sign-sums: unknown option $1" >&2; exit 64 ;;
  esac
done
signers="${signers:-$root/release/allowed_signers}"
die() { echo "sign-sums: $*" >&2; exit 1; }
command -v ssh-keygen >/dev/null || die "ssh-keygen is not installed"
[ -f "$key" ] || die "give the release key with --key"
[ -f "$signers" ] || die "no $signers: the release key is not recorded in the repository yet"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

sign_and_check() { # sign_and_check SUMS SIG
  ssh-keygen -Y sign -f "$key" -n kibiina-release "$1" >/dev/null 2>&1 || die "ssh-keygen could not sign (wrong passphrase?)"
  # ssh-keygen writes <list>.sig. mv refuses to move a file onto itself (G-490).
  [ "$2" = "$1.sig" ] || mv "$1.sig" "$2"
  # The signature must verify against the key the repository publishes, not just the one in hand.
  ssh-keygen -Y verify -f "$signers" -I kibiina-release -n kibiina-release -s "$2" < "$1" >/dev/null \
    || die "the signature does not verify against $signers: this is not the published release key"
}

if [ -n "$sums" ]; then
  [ -f "$sums" ] || die "no such file: $sums"
  cp "$sums" "$work/SHA256SUMS"
  sign_and_check "$work/SHA256SUMS" "${out:-$sums.sig}"
  echo "signed: ${out:-$sums.sig}"
  exit 0
fi

[ -n "$tag" ] || die "give --tag (or --sums for a local file)"
command -v gh >/dev/null || die "the gh command is needed to read the draft release"
[ -n "$repo" ] || die "give --repo owner/repo with --tag"

gh release download "$tag" --dir "$work" --pattern '*.tar.gz' --pattern SHA256SUMS --pattern SHA256SUMS-macos --pattern install.sh --repo "$repo"
[ -f "$work/SHA256SUMS" ] || die "the draft has no SHA256SUMS yet"
lists="SHA256SUMS"
if [ -f "$work/SHA256SUMS-macos" ]; then
  lists="$lists SHA256SUMS-macos"
elif compgen -G "$work/*-apple-darwin.tar.gz" >/dev/null; then
  die "the draft has Mac files but no SHA256SUMS-macos: wait for the 'macOS checksums' job, or delete the Mac files from the draft"
else
  echo "No Mac files on this draft yet. If you publish it now, it never gets any."
fi
for list in $lists; do
  (cd "$work" && sha256sum -c "$list") || die "a downloaded file does not match $list. Do not sign."
  echo "$list lists $(grep -c . "$work/$list") files, and every one matches what was downloaded:"
  cat "$work/$list"
done
for f in "$work"/*.tar.gz; do
  # A file that no list names would be published unsigned.
  grep -qF "  $(basename "$f")" "$work"/SHA256SUMS* || die "$(basename "$f") is in no list. Do not sign."
done

if gh attestation --help >/dev/null 2>&1; then
  echo "== build record (who built each file)"
  for f in "$work"/*.tar.gz; do
    if gh attestation verify "$f" --repo "$repo" --signer-workflow "$repo/.github/workflows/release.yml" >/dev/null 2>&1; then
      echo "build record ok: $(basename "$f")"
    else
      die "no valid build record for $(basename "$f"). Do not sign."
    fi
  done
else
  echo "(gh attestation is not available here: the build record was not checked)"
fi

printf 'Type the tag (%s) to sign these lists: ' "$tag"
read -r answer
[ "$answer" = "$tag" ] || die "not signed"
for list in $lists; do
  sign_and_check "$work/$list" "$work/$list.sig"
  gh release upload "$tag" "$work/$list.sig" --clobber --repo "$repo"
  echo "signed and uploaded $list.sig for $tag"
done
echo "Read the draft once more, then publish it."
