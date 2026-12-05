#!/usr/bin/env bash
# Build the engine for Node and throw noise and damaged codes at every exported
# function (examples/ledger-pwa/test/boundary.test.mjs). No browser needed.
# Opt in: needs the wasm32 target and wasm-bindgen-cli 0.2.130 (see scripts/build-web.sh).
#   ./scripts/wasm-boundary-test.sh
#   KIBIINA_FUZZ_ROUNDS=5000 ./scripts/wasm-boundary-test.sh     a longer run
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
cargo build -p kibiina-wasm --target wasm32-unknown-unknown --profile wasm
wasm-bindgen --target nodejs --out-dir "$out" target/wasm32-unknown-unknown/wasm/kibiina_wasm.wasm
KIBIINA_WASM_NODE_DIR="$out" node --test examples/ledger-pwa/test/boundary.test.mjs
