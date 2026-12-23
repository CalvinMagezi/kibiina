#!/usr/bin/env bash
# Build the browser testbed: WebAssembly, the TypeScript library, the ledger
# app, the guard (ADR-0061) and a signed release. Output:
# examples/ledger-pwa/dist.
#
# Needs: the wasm32 target (rustup target add wasm32-unknown-unknown),
# wasm-bindgen-cli at the same version as the wasm-bindgen crate (0.2.130),
# tsc and node.
#
# A release is signed by a publisher key made with `kibiina app key new`, kept
# offline. Give it as KIBIINA_APP_KEY with KIBIINA_APP_VERSION (higher each
# time), and type the key's passphrase when asked (ADR-0060). Without one a
# throwaway key is made once per clone (in build/) and the version is the time,
# so a lab phone takes each new build. A real farm must never pin a throwaway
# key. KIBIINA_THROWAWAY_PASSPHRASE is for tests that pass their own throwaway
# key in: never put a real key's passphrase in it.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
app="${KIBIINA_APP_NAME:-ledger}"

echo "== wasm"
cargo build -p kibiina-wasm --target wasm32-unknown-unknown --profile wasm
rm -rf packages/kibiina-web/pkg
wasm-bindgen --target web --out-dir packages/kibiina-web/pkg \
  target/wasm32-unknown-unknown/wasm/kibiina_wasm.wasm
wasm_bytes=$(wc -c < packages/kibiina-web/pkg/kibiina_wasm_bg.wasm)
echo "wasm size: ${wasm_bytes} bytes"

echo "== typescript"
rm -rf build/web
tsc -p tsconfig.web.json

echo "== assemble"
dist=examples/ledger-pwa/dist
rm -rf "$dist"; mkdir -p "$dist/kibiina/pkg"
cp build/web/packages/kibiina-web/src/*.js "$dist/kibiina/"
cp packages/kibiina-web/pkg/kibiina_wasm.js packages/kibiina-web/pkg/kibiina_wasm_bg.wasm "$dist/kibiina/pkg/"
sed -e 's#../../../packages/kibiina-web/pkg/kibiina_wasm.js#./kibiina/pkg/kibiina_wasm.js#' \
    -e 's#../../../packages/kibiina-web/src/index.js#./kibiina/index.js#' \
    build/web/examples/ledger-pwa/src/app.js > "$dist/app.js"
cp examples/ledger-pwa/index.html examples/ledger-pwa/app.css examples/ledger-pwa/manifest.webmanifest "$dist/"
cp brand/png/icon-180.png brand/png/icon-192.png brand/png/icon-512.png brand/png/icon-512-maskable.png "$dist/"

echo "== release"
# Everything in dist so far is the app. The guard's own files are added after, so
# they are never part of a release: they change only when the guard does.
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
cp -R "$dist" "$work/app"
cargo build -p kibiina-cli
kibiina="target/debug/kibiina"
key="${KIBIINA_APP_KEY:-}"
# A throwaway key's passphrase guards nothing and comes in on standard input. A
# real key's passphrase is asked for by the command itself.
passphrase="${KIBIINA_THROWAWAY_PASSPHRASE:-}"
publisher() {
  if [ -n "$passphrase" ]; then echo "$passphrase" | "$kibiina" "$@"; else "$kibiina" "$@"; fi
}
if [ -z "$key" ]; then
  key="build/web-throwaway.key"
  passphrase="throwaway lab key, not a secret"
  if [ -f "$key" ] && [ "$(head -n 1 "$key")" = "kibiina-app-key/2" ]; then
    # Made before the lock. Locking it keeps the fingerprint lab phones pinned.
    publisher app key lock "$key" --out "$key.locked" > /dev/null
    mv "$key.locked" "$key"
  fi
  if [ ! -f "$key" ]; then
    mkdir -p build
    publisher app key new "$key" > /dev/null
  fi
  version="${KIBIINA_APP_VERSION:-$(date +%s)}"
  echo "using this clone's throwaway publisher key, $key (lab only)"
else
  version="${KIBIINA_APP_VERSION:?KIBIINA_APP_VERSION is needed with KIBIINA_APP_KEY: a number higher than the last}"
fi
pin="$(publisher app key show "$key" | tr -d ' \n')"
publisher app pack "$work/app" --app "$app" --version "$version" --key "$key" --out "$work/app.kibapp"
node scripts/web-release.mjs "$work/app.kibapp" "$dist/release.kib"

echo "== guard"
cargo build -p kibiina-guard --target wasm32-unknown-unknown --profile guard
wasm-bindgen --target no-modules --no-typescript --out-name guard --out-dir "$work/guard" \
  target/wasm32-unknown-unknown/guard/kibiina_guard.wasm
mkdir -p "$dist/guard"
cp "$work/guard/guard.js" "$work/guard/guard_bg.wasm" "$dist/guard/"
cp packages/kibiina-web/guard/start.js "$dist/kibiina-start.js"
sha() { node -e 'process.stdout.write(require("crypto").createHash("sha256").update(require("fs").readFileSync(process.argv[1])).digest("hex"))' "$1"; }
sed -e "s/__APP__/$app/" -e "s/__PIN__/$pin/" \
    -e "s/__WASM_SHA256__/$(sha "$dist/guard/guard_bg.wasm")/" \
    -e "s/__START_SHA256__/$(sha "$dist/kibiina-start.js")/" \
    packages/kibiina-web/guard/sw.js > "$dist/sw.js"
echo "guard size: $(wc -c < "$dist/guard/guard_bg.wasm") bytes of WebAssembly"
echo "built $dist: app '$app' version $version, publisher $pin"
