#!/usr/bin/env bash
# The gates. Run before any pull request.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

echo "== disk"
./scripts/disk-check.sh

echo "== personal data"
bash scripts/personal-data-scan-test.sh
bash scripts/personal-data-scan.sh

echo "== format"
cargo fmt --all -- --check

echo "== clippy"
cargo clippy --workspace --all-targets -- -D warnings

# A module that needs a desktop-only one passes every other gate and fails only
# in CI's browser job (G-447). Needs the target: rustup target add wasm32-unknown-unknown
echo "== browser target"
if rustup target list --installed 2>/dev/null | grep -qx wasm32-unknown-unknown; then
  cargo check -p kibiina-wasm -p kibiina-guard --target wasm32-unknown-unknown
else
  echo "skipped: the wasm32-unknown-unknown target is not installed"
fi

echo "== tests"
cargo test --workspace

echo "== hub soak scripts (a hub killed once, about a minute)"
# Ask cargo where it builds: CARGO_TARGET_DIR or a config file can move it (G-485).
target_dir="$(cargo metadata --format-version 1 --no-deps |
  python3 -I -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
sh scripts/lab/hub-soak-test.sh "$target_dir/debug/kibiina"

echo "== doc tests"
cargo test --workspace --doc

echo "== docs lint"
python3 -I scripts/lint-docs.py

echo "== ids (gap, question and ADR numbers are unique)"
python3 -I scripts/lint-ids-test.py
python3 -I scripts/lint-ids.py

echo "== app rules (dependency list, the apps never hold up the command)"
python3 -I scripts/lint-app-test.py
python3 -I scripts/lint-app.py

echo "== app words and screen specs"
python3 -I apps/strings/check.py

echo "== installer checks the release signature"
bash scripts/install-signature-test.sh

echo "== conformance vectors, second reader"
python3 -I conformance/check_vectors.py
# Again with no third-party packages (-S), as on a laptop that lacks `cryptography`.
python3 -I -S conformance/check_vectors.py >/dev/null

if command -v node >/dev/null 2>&1; then
  echo "== probe script syntax"
  node --check apps/hosting-probe/probe.js
  node --check apps/hosting-probe/sw.js
  echo "== explainer page"
  node site/check.mjs
  node --check site/sw.js
  echo "== reference blind store"
  node --test tools/blind-server.test.mjs
fi

echo "all gates green"
