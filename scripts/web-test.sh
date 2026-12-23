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
[ "${KIBIINA_SKIP_BUILD:-}" = "1" ] || ./scripts/build-web.sh
node --test --test-concurrency=1 --test-timeout=300000 examples/ledger-pwa/test/browser.test.mjs examples/ledger-pwa/test/photos.test.mjs examples/ledger-pwa/test/linkonly.test.mjs examples/ledger-pwa/test/safety.test.mjs
