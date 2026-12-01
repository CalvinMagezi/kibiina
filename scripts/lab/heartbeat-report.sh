#!/bin/sh
# Reads a heartbeat file and lists every gap longer than twice the interval.
#
#   sh heartbeat-report.sh file [seconds]
#
# Prints the span, uptime percent, each gap, and total downtime.

FILE="${1:?usage: heartbeat-report.sh file [seconds]}"
EVERY="${2:-60}"

[ -s "$FILE" ] || { echo "no data in $FILE"; exit 1; }

sort -n "$FILE" | awk -v every="$EVERY" '
function hms(s,   h, m) { h = int(s/3600); m = int((s%3600)/60); return sprintf("%dh%02dm", h, m) }
NR == 1 { first = $1; firstiso = $2; prev = $1; prevline = $2; next }
{
  d = $1 - prev
  if (d > 2 * every) {
    gaps++
    down += d - every
    printf "gap %s: %s to %s\n", hms(d), prevline, $2
  }
  prev = $1; prevline = $2; last = $1; lastiso = $2
}
END {
  if (NR < 2) { print "only one line, nothing to compare"; exit 0 }
  span = last - first
  up = span - down
  printf "from %s to %s (%s)\n", firstiso, lastiso, hms(span)
  printf "gaps: %d, downtime: %s\n", gaps + 0, hms(down)
  if (span > 0) printf "uptime: %.2f percent\n", 100 * up / span
}'
