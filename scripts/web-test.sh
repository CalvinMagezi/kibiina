#!/usr/bin/env bash
# Build the browser testbed and run its scenarios in headless Chromium: two
# browser profiles as two devices, a blind store over HTTP between them.
# Opt in: this needs the wasm tools (see scripts/build-web.sh) and Playwright
# with Chromium. It is not part of ./scripts/check.sh.
#   ./scripts/web-test.sh            build, then test
#   KIBIINA_SKIP_BUILD=1 ./scripts/web-test.sh
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# A throwaway publisher key kept for this run, so the update tests can sign new
# versions that the built guard will trust (guard.test.mjs). Never a real key.
keys="$root/build/web-test"
export KIBIINA_APP_KEY="$keys/throwaway.key" KIBIINA_APP_VERSION=100
# Every key file is locked (ADR-0060). This one guards nothing, so its
# passphrase is here for all to read.
export KIBIINA_THROWAWAY_PASSPHRASE="throwaway lab key, not a secret"
if [ "${KIBIINA_SKIP_BUILD:-}" != "1" ]; then
  rm -rf "$keys"; mkdir -p "$keys"
  cargo build -p kibiina-cli
  echo "$KIBIINA_THROWAWAY_PASSPHRASE" | target/debug/kibiina app key new "$KIBIINA_APP_KEY" > /dev/null
  ./scripts/build-web.sh
fi
node --test --test-concurrency=1 --test-timeout=300000 examples/ledger-pwa/test/browser.test.mjs examples/ledger-pwa/test/photos.test.mjs examples/ledger-pwa/test/linkonly.test.mjs examples/ledger-pwa/test/safety.test.mjs examples/ledger-pwa/test/guard.test.mjs
