#!/usr/bin/env bash
# Build the browser testbed: WebAssembly, the TypeScript library, the ledger
# app, and a signed release manifest. Output: examples/ledger-pwa/dist.
#
# Needs: the wasm32 target (rustup target add wasm32-unknown-unknown),
# wasm-bindgen-cli at the same version as the wasm-bindgen crate (0.2.130),
# tsc and node. A release key can be given as KIBIINA_RELEASE_KEY (a PEM file
# kept offline). Without one a throwaway key is made for this build only.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

echo "== wasm"
cargo build -p kibiina-wasm --target wasm32-unknown-unknown --profile wasm
rm -rf packages/kibiina-web/pkg
wasm-bindgen --target web --out-dir packages/kibiina-web/pkg \
  target/wasm32-unknown-unknown/wasm/kibiina_wasm.wasm
wasm_bytes=$(wc -c < packages/kibiina-web/pkg/kibiina_wasm_bg.wasm)
echo "wasm size: ${wasm_bytes} bytes"

echo "== release key"
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
key="${KIBIINA_RELEASE_KEY:-}"
if [ -z "$key" ]; then
  key="$work/throwaway.pem"
  node -e 'const c=require("crypto");const k=c.generateKeyPairSync("ed25519");require("fs").writeFileSync(process.argv[1],k.privateKey.export({type:"pkcs8",format:"pem"}))' "$key"
  echo "using a throwaway release key (this build only)"
fi
pub=$(node -e 'const c=require("crypto"),fs=require("fs");const k=c.createPublicKey(c.createPrivateKey(fs.readFileSync(process.argv[1])));console.log(k.export({type:"spki",format:"der"}).subarray(-32).toString("hex"))' "$key")
printf '// Written by scripts/build-web.sh. The key any update must be signed with.\nexport const RELEASE_PUBLIC_KEY_HEX = "%s";\n' "$pub" > examples/ledger-pwa/src/config.ts

echo "== typescript"
rm -rf build/web
tsc -p tsconfig.web.json

echo "== assemble"
dist=examples/ledger-pwa/dist
rm -rf "$dist"; mkdir -p "$dist/kibiina/pkg"
cp build/web/packages/kibiina-web/src/*.js "$dist/kibiina/"
cp packages/kibiina-web/pkg/kibiina_wasm.js packages/kibiina-web/pkg/kibiina_wasm_bg.wasm "$dist/kibiina/pkg/"
for f in app config; do
  sed -e 's#../../../packages/kibiina-web/pkg/kibiina_wasm.js#./kibiina/pkg/kibiina_wasm.js#' \
      -e 's#../../../packages/kibiina-web/src/index.js#./kibiina/index.js#' \
      "build/web/examples/ledger-pwa/src/$f.js" > "$dist/$f.js"
done
cp examples/ledger-pwa/index.html examples/ledger-pwa/app.css examples/ledger-pwa/manifest.webmanifest "$dist/"
cp brand/png/icon-180.png brand/png/icon-192.png brand/png/icon-512.png brand/png/icon-512-maskable.png "$dist/"

echo "== sign"
node scripts/sign-release.mjs "$dist" "$key" examples/ledger-pwa/sw.js
echo "built $dist"
