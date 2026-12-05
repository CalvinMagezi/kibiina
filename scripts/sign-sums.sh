#!/usr/bin/env bash
# The maintainer's signing step. Run it on the machine that holds the release key
# (offline, with a passphrase: docs/RELEASING.md, "The release key"). The release
# workflow never sees the key. This script:
#
#   1. downloads the files of a DRAFT release,
#   2. checks every file against SHA256SUMS and, when `gh attestation` is there,
#      against the build record,
#   3. shows you the list and waits until you type the tag,
#   4. signs SHA256SUMS (Ed25519, OpenSSH signature, namespace kibiina-release),
#   5. checks its own signature against release/allowed_signers, then uploads it.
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
    -h | --help) sed -n '2,17p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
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
  mv "$1.sig" "$2"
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

gh release download "$tag" --dir "$work" --pattern '*.tar.gz' --pattern SHA256SUMS --pattern install.sh --repo "$repo"
(cd "$work" && sha256sum -c SHA256SUMS) || die "a downloaded file does not match SHA256SUMS. Do not sign."
count="$(grep -c . "$work/SHA256SUMS")"
echo "SHA256SUMS lists $count files, and every one matches what was downloaded:"
cat "$work/SHA256SUMS"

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

printf 'Type the tag (%s) to sign this list: ' "$tag"
read -r answer
[ "$answer" = "$tag" ] || die "not signed"
sign_and_check "$work/SHA256SUMS" "$work/SHA256SUMS.sig"
gh release upload "$tag" "$work/SHA256SUMS.sig" --clobber --repo "$repo"
echo "signed and uploaded SHA256SUMS.sig for $tag. Read the draft once more, then publish it."
