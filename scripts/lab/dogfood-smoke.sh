#!/bin/sh
# Lab 1 in miniature: two devices, one shared folder, a folder of files kept in
# a circle and written out again on the other device. Takes under a minute and
# touches only a temporary folder. Run it on a new device before trusting it.
#
#   sh scripts/lab/dogfood-smoke.sh [path to the kibiina command]
#
# Needs the command built (`cargo build -p kibiina-cli`) or installed.
set -eu

K="${1:-}"
if [ -z "$K" ]; then
  if command -v kibiina >/dev/null 2>&1; then K=kibiina
  elif [ -x target/debug/kibiina ]; then K=target/debug/kibiina
  else echo "no kibiina command found: build it first, or pass its path" >&2; exit 2; fi
fi
# Make the path absolute so it still works after we change folder.
case "$K" in /*|kibiina) ;; *) K="$(pwd)/$K" ;; esac

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
mkdir -p "$T/shared" "$T/notes-a"
# The command comes first, then its words, then --home.
a() { c="$1"; shift; "$K" "$c" "$@" --home "$T/a"; }
b() { c="$1"; shift; "$K" "$c" "$@" --home "$T/b"; }
say() { printf '\n== %s\n' "$*"; }

say "device A starts the circle"
a init notes --folder "$T/shared" --label "main laptop" >/dev/null
a sync --folder "$T/shared" >/dev/null

say "device B joins"
REQ="$(b request --label "old laptop")"
INV="$(a invite "$(printf '%s' "$REQ" | tail -1)" --role writer --yes | tail -1)"
b join "$(printf '%s' "$INV" | tail -1)" --folder "$T/shared" >/dev/null

say "A keeps a folder, including a file bigger than one piece"
printf 'first note\n' > "$T/notes-a/one.txt"
mkdir -p "$T/notes-a/docs"
dd if=/dev/urandom of="$T/notes-a/docs/big.bin" bs=1024 count=300 2>/dev/null
a keep "$T/notes-a"
a sync

say "B reads, then writes its folder"
b sync
b fetch "$T/notes-b"

say "the two folders match"
diff -r "$T/notes-a" "$T/notes-b"

say "the shared folder holds no readable names"
if grep -rl "one.txt" "$T/shared" >/dev/null 2>&1; then
  echo "FAIL: a file name is readable in the shared folder" >&2; exit 1
fi

say "a hub round: sync --every keeps going until it is stopped"
"$K" sync --every 5 --home "$T/b" > "$T/hub.log" 2>&1 &
HUB=$!
sleep 8
kill "$HUB" 2>/dev/null || true
wait "$HUB" 2>/dev/null || true
ROUNDS="$(grep -c '^Done\.' "$T/hub.log" || true)"
if [ "$ROUNDS" -lt 2 ]; then
  echo "FAIL: the hub loop made $ROUNDS rounds in 8 seconds, expected 2 or more" >&2
  cat "$T/hub.log" >&2; exit 1
fi

printf '\nPASS: keep, sync, fetch and the hub loop work on this device.\n'
