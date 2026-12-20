#!/bin/sh
# The 14 day hub soak (G-081, L0-5, L1-1): does one always-on device keep a hub
# reachable for two weeks, and what does it cost in data? Two roles, two devices.
#
#   sh scripts/lab/hub-soak.sh keeper [--dir D] [--home H] [--listen ADDR] [--wait S]
#   sh scripts/lab/hub-soak.sh probe  [--dir D] [--home H] [--every S]
#   sh scripts/lab/hub-soak.sh report [--dir D] [--every S]
#
# keeper  Runs on the always-on device. Holds the device awake where it can,
#         writes a heartbeat every minute, and runs `kibiina hub` under a loop that
#         starts it again if it stops, noting each start and stop. Prints the link
#         line to paste on the other device and keeps it in D/link.txt.
# probe   Runs on another device, already linked and joined (docs/LAB-RUN-1.md,
#         step 5b). Every S seconds (default 60) it runs `kibiina sync` the way a
#         person's phone would, and notes whether it worked, how long it took and
#         how much data it used. A failed sync takes about 30 seconds: that is
#         the command trying six times.
# report  Reads what the two wrote and says whether the stop number held: the hub
#         down less than 2 percent of the time (BRIEF-04), over 14 days.
#
# Plain sh: macOS, Linux and Termux. Stop either role with Ctrl-C. Run it again
# later and it keeps appending to the same files. No network but the hub's own.

DIR=./hub-soak
HOME_DIR=
EVERY=60
LISTEN=
WAIT=5
SELF="$(cd "$(dirname "$0")" && pwd)"

sub="${1:-}"
[ -n "$sub" ] && shift
while [ $# -gt 0 ]; do
  case "$1" in
    --dir) DIR="$2"; shift 2 ;;
    --home) HOME_DIR="$2"; shift 2 ;;
    --every) EVERY="$2"; shift 2 ;;
    --listen) LISTEN="$2"; shift 2 ;;
    --wait) WAIT="$2"; shift 2 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

K="${KIBIINA:-}"
if [ -z "$K" ]; then
  if command -v kibiina >/dev/null 2>&1; then K=kibiina
  elif [ -x target/debug/kibiina ]; then K="$(pwd)/target/debug/kibiina"
  else K=kibiina; fi
fi

iso() { date -u +%Y-%m-%dT%H:%M:%SZ; }

battery() {
  if command -v termux-battery-status >/dev/null 2>&1; then
    termux-battery-status 2>/dev/null | sed -n 's/.*"percentage": *\([0-9]*\).*/\1/p' | head -n 1
  fi
}

case "$sub" in
keeper)
  mkdir -p "$DIR"
  [ -n "$HOME_DIR" ] || HOME_DIR="$DIR/hub-home"
  if [ -n "$LISTEN" ]; then set -- --listen "$LISTEN"; else set -- --lan; fi
  # Keep the device awake while this loop runs, where the system lets us.
  if command -v termux-wake-lock >/dev/null 2>&1; then
    termux-wake-lock && echo "wake lock held (release it with termux-wake-unlock)"
  elif command -v caffeinate >/dev/null 2>&1; then
    caffeinate -i -w $$ &
    echo "keeping this Mac awake while the keeper runs"
  else
    echo "nothing to hold this device awake: turn off sleep in its settings"
  fi
  sh "$SELF/heartbeat.sh" "$DIR/heartbeat.log" 60 &
  BEAT=$!
  HUB=
  stop() { [ -n "$HUB" ] && kill "$HUB" 2>/dev/null; kill "$BEAT" 2>/dev/null; echo "$(date +%s) $(iso) stop 0" >> "$DIR/keeper.log"; exit 0; }
  trap stop INT TERM
  echo $$ > "$DIR/keeper.pid"
  first=1
  while :; do
    "$K" hub "$@" --home "$HOME_DIR" >> "$DIR/hub.out" 2>&1 &
    HUB=$!
    echo "$HUB" > "$DIR/hub.pid"
    echo "$(date +%s) $(iso) start $HUB" >> "$DIR/keeper.log"
    if [ "$first" = 1 ]; then
      first=0
      n=0
      while [ $n -lt 20 ]; do
        link="$(sed -n 's/^ *\(kibiina link \)\{0,1\}\(khub:\/\/[^ ]*\).*/\2/p' "$DIR/hub.out" | tail -n 1)"
        [ -n "$link" ] && break
        sleep 1; n=$((n + 1))
      done
      if [ -n "$link" ]; then
        echo "$link" > "$DIR/link.txt"
        echo "On the other device: kibiina link $link"
      else
        echo "the hub printed no link line yet: look in $DIR/hub.out"
      fi
    fi
    wait "$HUB"
    code=$?
    echo "$(date +%s) $(iso) exit $code" >> "$DIR/keeper.log"
    HUB=
    sleep "$WAIT"
  done
  ;;

probe)
  mkdir -p "$DIR"
  [ -n "$HOME_DIR" ] || HOME_DIR="$HOME/.kibiina-lab/home"
  tmp="$DIR/probe.tmp"
  trap 'rm -f "$tmp"; exit 0' INT TERM
  while :; do
    t0=$(date +%s)
    at=$(iso)
    if "$K" sync --home "$HOME_DIR" > "$tmp" 2>&1; then ok=ok; else ok=fail; fi
    t1=$(date +%s)
    bytes=$(sed -n 's/^This used about \([0-9.]*\) \(bytes\|KB\|MB\) of data\./\1 \2/p' "$tmp" | awk '
      { m = ($2 == "MB") ? 1000000 : (($2 == "KB") ? 1000 : 1); printf "%d", $1 * m }')
    echo "$t0 $at $ok $((t1 - t0)) ${bytes:-0} $(battery)" >> "$DIR/probe.log"
    sleep "$EVERY"
  done
  ;;

report)
  P="$DIR/probe.log"
  [ -s "$P" ] || { echo "no probe data in $P: run the probe role on another device first"; exit 1; }
  sort -n "$P" | awk '
    function hms(s,   h, m) {
      if (s < 3600) return sprintf("%dm%02ds", int(s/60), s % 60)
      h = int(s/3600); m = int((s%3600)/60); return sprintf("%dh%02dm", h, m) }
    NR == 1 { first = $1; firstiso = $2 }
    {
      n++; last = $1; lastiso = $2
      if ($3 == "ok") {
        ok++; bytes += $5
        if (down_from) {
          outages++; len = $1 - down_from; down += len; if (len > longest) longest = len
          printf "outage %s: %s to %s\n", hms(len), down_iso, $2
          down_from = 0
        }
      } else {
        fail++
        if (!down_from) { down_from = $1; down_iso = $2 }
      }
    }
    END {
      if (down_from) {
        outages++; len = last - down_from; down += len; if (len > longest) longest = len
        printf "outage %s: %s to the end of the log (still down)\n", hms(len), down_iso
      }
      span = last - first
      printf "from %s to %s (%s), %d probes: %d ok, %d failed\n", firstiso, lastiso, hms(span), n, ok, fail
      if (span <= 0) { print "too little data to say"; exit 0 }
      pct = 100 * down / span
      printf "outages: %d, longest %s, down %s of %s: %.2f percent\n", outages, hms(longest), hms(down), hms(span), pct
      if (ok > 0) {
        days = span / 86400
        if (days >= 0.04) printf "data used by the probe: %.1f KB a day (%d bytes in all)\n", bytes / days / 1000, bytes
      }
      if (span < 14 * 86400) printf "NOT A FULL SOAK: %.1f of 14 days so far\n", span / 86400
      printf "%s: stop number is under 2 percent down; this run %.2f percent\n", (pct < 2 ? "WITHIN" : "OVER"), pct
    }'
  # The time a good sync took (awk here has no sort, so sort first).
  awk '$3 == "ok" { print $4 }' "$P" | sort -n | awk '
    { s[NR] = $1 }
    END { if (NR) printf "a good sync took %d s at the median, %d s at the slowest\n", s[int((NR + 1) / 2)], s[NR] }'
  K_LOG="$DIR/keeper.log"
  if [ -s "$K_LOG" ]; then
    echo "-- the keeper"
    starts=$(grep -c ' start ' "$K_LOG")
    exits=$(grep -c ' exit ' "$K_LOG")
    echo "hub starts: $starts, unexpected stops: $exits"
    grep ' exit ' "$K_LOG" | tail -n 5 | while read -r t i w c; do echo "  stopped $i (exit $c)"; done
  fi
  if [ -s "$DIR/heartbeat.log" ]; then
    echo "-- the keeper's heartbeat"
    sh "$SELF/heartbeat-report.sh" "$DIR/heartbeat.log" 60
  fi
  ;;

*)
  sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'
  [ -n "$sub" ] && exit 2
  exit 0
  ;;
esac
