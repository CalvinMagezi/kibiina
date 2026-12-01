#!/bin/sh
# Writes one line a minute so we can see when a device was awake.
# Works on macOS, Linux and Termux. No packages needed.
#
#   sh heartbeat.sh [file] [seconds]
#
# Each line: unix_seconds iso_time [battery_percent]
# Stop it with Ctrl-C. Run it again later and it keeps appending.

FILE="${1:-heartbeat.log}"
EVERY="${2:-60}"

battery() {
  if command -v termux-battery-status >/dev/null 2>&1; then
    termux-battery-status 2>/dev/null | sed -n 's/.*"percentage": *\([0-9]*\).*/\1/p' | head -n 1
  fi
}

while :; do
  now=$(date +%s)
  iso=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  b=$(battery)
  echo "$now $iso $b" >> "$FILE"
  sleep "$EVERY"
done
