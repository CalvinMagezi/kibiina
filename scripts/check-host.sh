#!/usr/bin/env bash
# Is the host still serving the guard we built (ADR-0061)? A browser cannot stop
# a host that replaces the guard, so watch for it from outside: run this against
# the app's address after each publish, and now and then after that.
#   ./scripts/check-host.sh https://app.example.com/ [dist folder]
# Exit 0: every guard file matches. 1: one differs or is missing. 2: usage.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
base="${1:-}"
dist="${2:-$root/examples/ledger-pwa/dist}"
if [ -z "$base" ] || [ ! -f "$dist/sw.js" ]; then
  echo "usage: check-host.sh <the app's address> [dist folder of the build that is published]" >&2
  exit 2
fi
base="${base%/}/"
got="$(mktemp)"
trap 'rm -f "$got"' EXIT
bad=0
for f in sw.js guard/guard.js guard/guard_bg.wasm kibiina-start.js; do
  if ! curl -fsS --max-time 60 -H 'Cache-Control: no-cache' -o "$got" "$base$f"; then
    echo "MISSING  $f"
    bad=1
  elif cmp -s "$got" "$dist/$f"; then
    echo "same     $f"
  else
    echo "CHANGED  $f"
    bad=1
  fi
done
if [ "$bad" = 1 ]; then
  echo "The host is not serving the guard that was built. Do not open the app until you know why." >&2
  exit 1
fi
