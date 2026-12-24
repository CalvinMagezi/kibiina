#!/usr/bin/env bash
# The one Gradle the Android app is built with, fetched once and checked against
# its checksum (G-489: no wrapper jar in the repository). Takes Gradle's own
# arguments:  ./scripts/gradle.sh -p apps/android :app:assembleLab
set -euo pipefail

version=9.9.4
sha256=b2e9488498a2495d12f499d55c9a16fc48b1961ef051d384e13276e333de9f9b

dir="${RUNNER_TEMP:-${XDG_CACHE_HOME:-$HOME/.cache}/kibiina}"
gradle="$dir/gradle-$version/bin/gradle"
if [ ! -x "$gradle" ]; then
  mkdir -p "$dir"
  zip="$dir/gradle-$version.zip"
  curl -fsSL --retry 5 --retry-all-errors --connect-timeout 20 -o "$zip" \
    "https://services.gradle.org/distributions/gradle-$version-bin.zip"
  if command -v sha256sum >/dev/null; then sum=(sha256sum); else sum=(shasum -a 256); fi
  echo "$sha256  $zip" | "${sum[@]}" -c - >&2
  unzip -q -o "$zip" -d "$dir"
  rm -f "$zip"
fi
# Maven Central answers 429 (too many requests) to busy shared runners. That one
# failure is worth waiting out. Any other is returned at once.
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
for attempt in 1 2 3; do
  if "$gradle" "$@" 2>&1 | tee "$log"; then exit 0; fi
  if ((attempt == 3)) || ! grep -q 'status code 429' "$log"; then exit 1; fi
  echo "gradle.sh: the package server is busy, trying again in $((attempt * 60)) s" >&2
  sleep $((attempt * 60))
done
