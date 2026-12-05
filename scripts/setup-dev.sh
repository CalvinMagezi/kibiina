#!/usr/bin/env bash
# Check that a machine can build and test Kibiina, and say what is missing.
# It installs nothing by itself except, with --install, the small Rust pieces
# (the wasm target and wasm-bindgen-cli). It never asks for root.
#
#   ./scripts/setup-dev.sh              the gates (./scripts/check.sh)
#   ./scripts/setup-dev.sh --web        also the browser build and its scenarios
#   ./scripts/setup-dev.sh --web --install   install the Rust pieces that are missing
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root" || exit 1

web=0
install=0
for a in "$@"; do
  case "$a" in
    --web) web=1 ;;
    --install) install=1 ;;
    -h | --help) sed -n '2,9p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "setup-dev: unknown option $a" >&2; exit 64 ;;
  esac
done

missing=0
have() { command -v "$1" >/dev/null 2>&1; }
ok() { printf '  ok       %s\n' "$1"; }
need() { printf '  MISSING  %s\n           %s\n' "$1" "$2"; missing=$((missing + 1)); }
optional() { printf '  optional %s\n           %s\n' "$1" "$2"; }
# want CMD OK-TEXT MISSING-TEXT HINT: required tool.
want() { if have "$1"; then ok "$2"; else need "$3" "$4"; fi; }

# Read the versions we need from the repository itself, so this file cannot drift.
rust_min="$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
wasm_bindgen_ver="$(grep -o 'wasm-bindgen-cli --version [0-9.]*' README.md scripts/build-web.sh .github/workflows/check.yml 2>/dev/null | head -n 1 | awk '{print $NF}')"
wasm_bindgen_ver="${wasm_bindgen_ver:-0.2.130}"

echo "== for the gates (./scripts/check.sh)"
if have cargo && have rustc; then
  have_ver="$(rustc --version | awk '{print $2}')"
  if [ "$(printf '%s\n%s\n' "$rust_min" "$have_ver" | sort -V | head -n 1)" = "$rust_min" ]; then
    ok "rust $have_ver (needs $rust_min or newer)"
  else
    need "rust $have_ver is older than $rust_min" "rustup update stable"
  fi
else
  need "rust" "install rustup from https://rustup.rs (on Termux: pkg install rust)"
fi
if have rustfmt && have cargo-clippy; then ok "rustfmt and clippy"; else need "rustfmt or clippy" "rustup component add rustfmt clippy"; fi
if have cc || have gcc || have clang; then ok "a C compiler (the SQLite store is compiled in)"; else need "a C compiler" "Debian or Ubuntu: apt install build-essential. macOS: xcode-select --install. Termux: pkg install clang"; fi
want git "git" "git" "install git"
want python3 "python3 (docs lint, test vectors)" "python3" "install python 3"
if have node; then
  ok "node $(node --version) (checks the hosting probe; the browser tests want 22)"
else
  optional "node" "needed only for the probe syntax check and the browser tests"
fi
if have shellcheck; then ok "shellcheck (lints the install scripts)"; else optional "shellcheck" "only for the install scripts; apt install shellcheck, or brew install shellcheck"; fi

if [ "$web" -eq 1 ]; then
  echo "== for the browser build (./scripts/build-web.sh, ./scripts/web-test.sh)"
  if have rustup && rustup target list --installed 2>/dev/null | grep -q '^wasm32-unknown-unknown$'; then
    ok "wasm32-unknown-unknown target"
  elif [ "$install" -eq 1 ] && have rustup; then
    rustup target add wasm32-unknown-unknown && ok "wasm32-unknown-unknown target (just installed)"
  else
    need "wasm32-unknown-unknown target" "rustup target add wasm32-unknown-unknown   (or rerun with --install)"
  fi
  if have wasm-bindgen && wasm-bindgen --version 2>/dev/null | grep -q " $wasm_bindgen_ver\$"; then
    ok "wasm-bindgen $wasm_bindgen_ver"
  elif [ "$install" -eq 1 ] && have cargo; then
    cargo install wasm-bindgen-cli --version "$wasm_bindgen_ver" --locked && ok "wasm-bindgen $wasm_bindgen_ver (just installed)"
  else
    need "wasm-bindgen $wasm_bindgen_ver (exactly this version)" "cargo install wasm-bindgen-cli --version $wasm_bindgen_ver --locked   (or rerun with --install)"
  fi
  want tsc "tsc" "tsc (TypeScript)" "npm install -g typescript@6.0.3"
  node_major=0
  if have node; then node_major="$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)"; fi
  if [ "$node_major" -ge 22 ]; then ok "node 22 or newer"; else need "node 22 or newer" "https://nodejs.org, or your package manager"; fi
  if node -e 'require("playwright")' >/dev/null 2>&1; then
    ok "playwright"
  else
    need "playwright with Chromium" "npm install -g playwright@1.65.2 && playwright install chromium   (then NODE_PATH=\$(npm root -g))"
  fi
fi

echo "== room on disk"
./scripts/disk-check.sh || echo "  (lab devices can lower the limit: KIBIINA_MIN_FREE_GB=5)"

echo
if [ "$missing" -eq 0 ]; then
  echo "This machine is ready. Next: ./scripts/check.sh"
else
  echo "$missing thing(s) missing. Fix them, then run this again."
  exit 1
fi
