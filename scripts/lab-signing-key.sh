#!/usr/bin/env bash
# Make the Android lab signing key once and give it to CI (G-491), so that a
# newer lab build installs over an older one and the circle on the phone stays.
#
#   ./scripts/lab-signing-key.sh <folder to keep a copy in>
#
# Needs openssl and a signed in `gh` with admin rights on the repository. No Java.
# It creates the `lab-signing` environment, which only `main` may use, and puts
# two secrets in it. This key is for lab builds only. It is NOT the publisher key
# of ADR-0033 or the release key.
#
# Keep the copy somewhere safe, offline: without it, testers must remove the app
# (and its records) before installing a build signed with a new key.
set -euo pipefail

keep="${1:?where to keep a copy of the key, a folder outside the repository}"
mkdir -p "$keep"
keep="$(cd "$keep" && pwd)"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
case "$keep/" in "$root"/*) echo "keep the key outside the repository" >&2; exit 1 ;; esac
[ -e "$keep/kibiina-lab.p12" ] && { echo "there is a key at $keep already; not making another" >&2; exit 1; }
command -v gh >/dev/null || { echo "needs gh (https://cli.github.com)" >&2; exit 1; }
repo="$(cd "$root" && gh repo view --json nameWithOwner --jq .nameWithOwner)"

umask 077
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
password="$(openssl rand -hex 24)"
export password
openssl req -x509 -newkey rsa:4096 -sha256 -days 10000 -nodes \
  -subj "/CN=Kibiina lab builds" -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
openssl pkcs12 -export -name lab -inkey "$work/key.pem" -in "$work/cert.pem" \
  -passout env:password -out "$keep/kibiina-lab.p12"
printf '%s\n' "$password" >"$keep/kibiina-lab.password"

echo "Creating the lab-signing environment in $repo, for main only"
gh api -X PUT "repos/$repo/environments/lab-signing" --input - >/dev/null <<'JSON'
{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}
JSON
gh api -X POST "repos/$repo/environments/lab-signing/deployment-branch-policies" -f name=main >/dev/null 2>&1 ||
  echo "(main is allowed already)"
base64 <"$keep/kibiina-lab.p12" | tr -d '\n' | gh secret set LAB_KEYSTORE --env lab-signing --repo "$repo"
printf '%s' "$password" | gh secret set LAB_KEYSTORE_PASSWORD --env lab-signing --repo "$repo"

echo "Done. The copy is in $keep (move it offline). The next build on main is signed with it."
echo "Remove the older lab app from test phones once; after that, updates install over it."
