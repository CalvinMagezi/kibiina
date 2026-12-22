#!/bin/sh
# The soak scripts, run for about a minute on one machine against a real hub on
# loopback, with the hub killed once. Checks that the keeper starts it again,
# that the probe notes the outage, and that the report reads both. It proves the
# tooling, not the hub's two weeks: that run needs real devices (LAB L0-5, L1-1).
#
#   sh scripts/lab/hub-soak-test.sh [path to the kibiina command]
set -eu

K="${1:-}"
if [ -z "$K" ]; then
  if command -v kibiina >/dev/null 2>&1; then K=kibiina
  elif [ -x target/debug/kibiina ]; then K=target/debug/kibiina
  else echo "no kibiina command found: build it first, or pass its path" >&2; exit 2; fi
fi
case "$K" in /*|kibiina) ;; *) K="$(pwd)/$K" ;; esac
export KIBIINA="$K"
SOAK="$(cd "$(dirname "$0")" && pwd)/hub-soak.sh"

T="$(mktemp -d)"
KEEPER=
PROBE=
cleanup() {
  [ -n "$PROBE" ] && kill "$PROBE" 2>/dev/null || true
  [ -n "$KEEPER" ] && kill "$KEEPER" 2>/dev/null || true
  [ -s "$T/s/hub.pid" ] && kill "$(cat "$T/s/hub.pid")" 2>/dev/null || true
  # The keeper may still be writing as it stops: wait for it, then try again.
  [ -n "$KEEPER" ] && wait "$KEEPER" 2>/dev/null || true
  for _ in 1 2 3 4 5; do
    rm -rf "$T" 2>/dev/null && break
    sleep 1
  done
  return 0
}
trap cleanup EXIT
say() { printf '\n== %s\n' "$*"; }
fail() { echo "FAIL: $*" >&2; exit 1; }

PORT=$((20000 + $$ % 20000))
say "the keeper starts a hub and says how to link to it"
sh "$SOAK" keeper --dir "$T/s" --listen "127.0.0.1:$PORT" --wait 36 > "$T/keeper.out" 2>&1 &
KEEPER=$!
n=0
while [ ! -s "$T/s/link.txt" ] && [ $n -lt 20 ]; do sleep 1; n=$((n + 1)); done
[ -s "$T/s/link.txt" ] || { cat "$T/keeper.out" "$T/s/hub.out" >&2; fail "no link line"; }
LINK="$(cat "$T/s/link.txt")"
case "$LINK" in khub://*) ;; *) fail "the link line is not a hub line: $LINK" ;; esac

say "two devices, one circle, through the hub"
"$K" init notes --home "$T/a" --hub "$LINK" > /dev/null
REQ="$("$K" request --home "$T/b" --label phone | tail -n 1)"
INV="$("$K" invite "$REQ" --yes --home "$T/a" | tail -n 1)"
"$K" link "$LINK" --home "$T/b" > /dev/null
"$K" join "$INV" --home "$T/b" > /dev/null
"$K" sync --home "$T/a" > /dev/null
"$K" add notes.note "soak" --home "$T/a" > /dev/null 2>&1 || "$K" add farm.note "soak" --home "$T/a" > /dev/null
"$K" sync --home "$T/a" > /dev/null

say "the probe syncs every 3 seconds"
sh "$SOAK" probe --dir "$T/s" --home "$T/b" --every 3 > /dev/null 2>&1 &
PROBE=$!
sleep 8
good="$(grep -c ' ok ' "$T/s/probe.log" || true)"
[ "$good" -ge 2 ] || { cat "$T/s/probe.log" >&2; fail "expected 2 good probes, saw $good"; }

say "the hub is killed, and the keeper starts it again after 36 seconds"
# A sync tries six times over about 30 seconds, so a restart quicker than that
# is invisible to the person, and to the probe. That is on purpose: it is the
# outage a person would feel that the stop number counts.
kill "$(cat "$T/s/hub.pid")"
n=0
while [ "$(grep -c ' start ' "$T/s/keeper.log")" -lt 2 ] && [ $n -lt 60 ]; do sleep 1; n=$((n + 1)); done
[ "$(grep -c ' start ' "$T/s/keeper.log")" -ge 2 ] || { cat "$T/s/keeper.log" >&2; fail "the keeper did not start the hub again"; }
grep -q ' exit ' "$T/s/keeper.log" || fail "the stop was not noted"

say "the probe sees the hub again"
# A probe that began while the hub was down takes about 30 seconds to give up.
n=0
while [ $n -lt 90 ]; do
  last="$(tail -n 1 "$T/s/probe.log" | awk '{print $3}')"
  fails="$(grep -c ' fail ' "$T/s/probe.log" || true)"
  [ "$last" = ok ] && [ "$fails" -ge 1 ] && break
  sleep 1; n=$((n + 1))
done
fails="$(grep -c ' fail ' "$T/s/probe.log" || true)"
[ "$fails" -ge 1 ] || fail "the probe never noticed the hub was down (the restart was too quick?)"
[ "$(tail -n 1 "$T/s/probe.log" | awk '{print $3}')" = ok ] || { cat "$T/s/probe.log" >&2; fail "the hub did not come back for the probe"; }

say "the report reads both"
kill "$PROBE" 2>/dev/null || true; PROBE=
sh "$SOAK" report --dir "$T/s" | tee "$T/report.txt"
grep -q '^outage ' "$T/report.txt" || fail "the report found no outage"
grep -q 'NOT A FULL SOAK' "$T/report.txt" || fail "a one minute run must not read as a full soak"
grep -q 'unexpected stops: 1' "$T/report.txt" || fail "the report did not count the stop"

printf '\nPASS: the hub soak scripts keep, notice and report an outage.\n'
