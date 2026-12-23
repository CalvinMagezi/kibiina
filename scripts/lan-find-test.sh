#!/bin/sh
# A hub whose address changes is found again with no typing (ADR-0052). Two
# network namespaces joined by a virtual cable stand in for a keeper's laptop
# and a phone on one Wi-Fi, so the broadcast, the IPv6 group and the address
# changes are real ones. It proves nothing about a real router or a real phone.
#
# Needs Linux, root and iproute2 (`ip`). The IPv6 step is skipped where the
# kernel has none, unless KIBIINA_NEED_IPV6=1.
#
#   sh scripts/lan-find-test.sh [path to the kibiina command]
set -eu

K="${1:-target/debug/kibiina}"
case "$K" in /*) ;; *) K="$(pwd)/$K" ;; esac
[ -x "$K" ] || { echo "no kibiina command at $K: cargo build -p kibiina-cli" >&2; exit 2; }
command -v ip >/dev/null 2>&1 || { echo "needs iproute2 (ip)" >&2; exit 2; }
[ "$(id -u)" = 0 ] || { echo "needs root, to make network namespaces" >&2; exit 2; }

T="$(mktemp -d)"
H="kib-hub-$$"
D="kib-dev-$$"
HUB=
cleanup() {
  [ -n "$HUB" ] && kill "$HUB" 2>/dev/null || true
  ip netns del "$H" 2>/dev/null || true
  ip netns del "$D" 2>/dev/null || true
  rm -rf "$T"
}
trap cleanup EXIT
say() { printf '\n== %s\n' "$*"; }
fail() { echo "FAIL: $*" >&2; cat "$T/hub.out" >&2 || true; exit 1; }
on_hub() { ip netns exec "$H" "$@"; }
on_dev() { ip netns exec "$D" "$@"; }
kib() { on_dev "$K" "$@" 2>&1; }

# A new set of addresses for both ends, as after a router restart or a move to
# a phone's hotspot. With none given, IPv4 is gone and only link-local IPv6 is
# left.
move() {
  on_hub ip -4 addr flush dev wlan0
  on_dev ip -4 addr flush dev wlan0
  [ $# = 2 ] || return 0
  on_hub ip addr add "$1/24" broadcast + dev wlan0
  on_dev ip addr add "$2/24" broadcast + dev wlan0
}

stored() { find "$T/hub/hub-store" -type f | wc -l; }

# One more record on device a must reach the hub, wherever it is now.
reaches() {
  before="$(stored)"
  kib add farm.note "$1" --home "$T/a" > /dev/null
  out="$(kib sync --home "$T/a")" || fail "$1: sync failed: $out"
  [ "$(stored)" -gt "$before" ] || fail "$1: nothing new reached the hub: $out"
  printf '%s\n' "$out"
}

ip netns add "$H"
ip netns add "$D"
ip link add wlan0 netns "$H" type veth peer name wlan0 netns "$D"
for n in "$H" "$D"; do
  ip -n "$n" link set lo up
  ip -n "$n" link set wlan0 up
done
move 192.168.77.1 192.168.77.2
sleep 2 # IPv6 addresses settle.

say "a hub on the network, and a device linked to it"
ip netns exec "$H" "$K" hub --lan --home "$T/hub" > "$T/hub.out" 2>&1 &
HUB=$!
n=0
while ! grep -q 'kibiina link khub://' "$T/hub.out" && [ $n -lt 20 ]; do sleep 1; n=$((n + 1)); done
LINE="$(sed -n 's/^ *kibiina link \(khub:[^ ]*\)$/\1/p' "$T/hub.out" | head -n 1)"
case "$LINE" in *@192.168.77.1:8787) ;; *) fail "the line does not have the hub's address: $LINE" ;; esac
kib init farm --home "$T/a" --hub "$LINE" > /dev/null
kib sync --home "$T/a" > /dev/null
reaches "first" > /dev/null

say "the router gives the hub a new address"
move 192.168.77.50 192.168.77.2
out="$(reaches "moved")"
echo "$out" | grep -q 'found the hub at a new address, 192.168.77.50:8787' || fail "it was not found: $out"

say "the next sync goes straight there"
out="$(reaches "again")"
echo "$out" | grep -q 'new address' && fail "it had to look twice: $out"

say "both move to another network, a phone's hotspot"
move 10.55.0.7 10.55.0.23
out="$(reaches "hotspot")"
echo "$out" | grep -q 'found the hub at a new address, 10.55.0.7:8787' || fail "it was not found: $out"

say "a new device is given the old line, and joins"
req="$(on_dev "$K" request --home "$T/b" --label phone | tail -n 1)"
inv="$(on_dev "$K" invite "$req" --yes --home "$T/a" | tail -n 1)"
kib sync --home "$T/a" > /dev/null
kib link "$LINE" --home "$T/b" > /dev/null
on_dev "$K" join "$inv" --home "$T/b" > /dev/null 2>&1
out="$(kib sync --home "$T/b")" || fail "the new device could not sync: $out"
kib list --home "$T/b" | grep -q hotspot || fail "the new device did not get the records"

say "no IPv4 at all: the hub is found over link-local IPv6"
if [ -e /proc/net/if_inet6 ]; then
  move
  out="$(reaches "v6")"
  echo "$out" | grep -q 'found the hub at a new address, \[fe80:' || fail "it was not found over IPv6: $out"
elif [ "${KIBIINA_NEED_IPV6:-}" = 1 ]; then
  fail "this kernel has no IPv6"
else
  echo "skipped: this kernel has no IPv6"
fi

say "a stranger's device on the same network gets no answer"
move 192.168.77.1 192.168.77.2
forged="khub://$(printf '%s' "$LINE" | sed 's/^khub:\/\///; s/:.*//'):$(printf '%064d' 7)@192.168.77.9:8787"
kib link "$forged" --home "$T/c" > /dev/null
kib init other --home "$T/c" > /dev/null
# One try (`doctor --hub`), so this does not sit out every retry.
out="$(kib doctor --hub --home "$T/c" || true)"
echo "$out" | grep -q 'did not answer' || fail "the hub answered a device without its secret: $out"

echo
echo "lan find: all passed"
