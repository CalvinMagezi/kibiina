#!/bin/sh
# A one-minute check that a device can do the work, and a report of how fast.
# Run it on every device in the lab (docs/LAB.md) after installing the command.
# It uses a temporary folder, writes nothing else, and removes the folder after.
#
#   sh scripts/device-smoke.sh                  # uses `kibiina` on the PATH
#   KIBIINA_BIN=./target/release/kibiina sh scripts/device-smoke.sh
#   KIBIINA_SMOKE_RECORDS=2000 sh scripts/device-smoke.sh     # a longer history
#   KIBIINA_DEVICE_LABEL="spare phone (oldest)" sh scripts/device-smoke.sh
#
# What it does, on this one device standing in for several: starts a circle,
# writes records, lets a second home join through a shared folder, writes from
# both and checks both see everything, hands a third home a .circle file, then
# proves the eight words rebuild the circle on a blank home (restore-test and a
# real restore). The recovery words it makes are throwaway and die with the folder.
#
# At the end it prints a block to paste into the lab results log. The times for
# `restore-test` and `list` are the numbers G-027, G-036 and G-037 are waiting for.
# Exit status: 0 when every step passed, 1 when any failed.
set -u

records="${KIBIINA_SMOKE_RECORDS:-200}"
label="${KIBIINA_DEVICE_LABEL:-unlabelled}"

here="$(cd "$(dirname "$0")" && pwd)"
bin="${KIBIINA_BIN:-}"
if [ -z "$bin" ]; then
  if command -v kibiina >/dev/null 2>&1; then
    bin="$(command -v kibiina)"
  elif [ -x "$here/kibiina" ]; then
    bin="$here/kibiina"
  elif [ -x "$here/../target/release/kibiina" ]; then
    bin="$here/../target/release/kibiina"
  elif [ -x "$here/../target/debug/kibiina" ]; then
    bin="$here/../target/debug/kibiina"
  else
    echo "device-smoke: no kibiina command found. Install it (docs/INSTALL.md) or set KIBIINA_BIN." >&2
    exit 2
  fi
fi
case "$records" in '' | *[!0-9]*) echo "device-smoke: KIBIINA_SMOKE_RECORDS must be a number" >&2; exit 64 ;; esac

work="$(mktemp -d "${TMPDIR:-/tmp}/kibiina-smoke.XXXXXX")"
trap 'rm -rf "$work"' EXIT INT TERM
a="$work/a"; b="$work/b"; c="$work/c"; d="$work/d"; shared="$work/shared"
log="$work/log"

# Milliseconds, as exactly as this device's tools allow.
now_ms() {
  t="$(date +%s%3N 2>/dev/null)"
  case "$t" in '' | *[!0-9]*) t="" ;; esac
  if [ -z "$t" ] && command -v python3 >/dev/null 2>&1; then
    t="$(python3 -c 'import time; print(int(time.time()*1000))' 2>/dev/null)"
  fi
  if [ -z "$t" ] && command -v perl >/dev/null 2>&1; then
    t="$(perl -MTime::HiRes=time -e 'printf "%d", time()*1000' 2>/dev/null)"
  fi
  if [ -z "$t" ]; then t="$(($(date +%s) * 1000))"; fi
  echo "$t"
}

pass=0
fail=0
results=""
ok() { pass=$((pass + 1)); results="$results
  ok    $1"; echo "ok    $1"; }
bad() { fail=$((fail + 1)); results="$results
  FAIL  $1"; echo "FAIL  $1"; if [ -s "$log" ]; then sed 's/^/        /' "$log" | tail -n 6; fi; }

# run NAME VARIABLE-FOR-MS COMMAND...: runs, times, keeps output in $log.
run() {
  name="$1"; var="$2"; shift 2
  s="$(now_ms)"
  "$@" >"$log" 2>&1
  rc=$?
  e="$(now_ms)"
  eval "$var=$((e - s))"
  if [ "$rc" -eq 0 ]; then ok "$name"; else bad "$name (exit $rc)"; fi
  return "$rc"
}

k() { "$bin" "$@"; }

# ---------------------------------------------------------------- device facts
os_line="$(uname -s) $(uname -r) $(uname -m)"
if [ "$(uname -o 2>/dev/null)" = "Android" ]; then os_line="$os_line (Android)"; fi
cpu_model=""
cores=""
mem_mb=""
if [ -r /proc/cpuinfo ]; then
  cpu_model="$(sed -n 's/^\(model name\|Hardware\)[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)"
  cores="$(grep -c '^processor' /proc/cpuinfo 2>/dev/null)"
fi
if [ -r /proc/meminfo ]; then
  mem_mb="$(awk '/^MemTotal:/ {print int($2/1024)}' /proc/meminfo)"
fi
if [ "$(uname -s)" = "Darwin" ]; then
  cpu_model="$(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
  cores="$(sysctl -n hw.ncpu 2>/dev/null)"
  mem_mb="$(($(sysctl -n hw.memsize 2>/dev/null || echo 0) / 1048576))"
fi
free_mb="$(df -Pk "$work" 2>/dev/null | awk 'NR==2 {print int($4/1024)}')"
version="$(k --version 2>&1 | head -n 1)"

echo "kibiina device check: $label"
echo "command: $bin ($version)"
echo "records: $records"
echo

# ---------------------------------------------------------------------- steps
t_init=0; t_add=0; t_sync_a=0; t_join=0; t_sync_b=0; t_list=0; t_back=0
t_rtest=0; t_restore=0

if ! run "starts a circle and prints the recovery card" t_init \
  k init smoke --home "$a" --folder "$shared"; then
  echo "cannot go on without a circle"
  # fall through to the report so the failure is recorded
else
  cp "$log" "$work/card"
  words="$(sed -n 's/^ *[0-9]\{1,2\}\. \([a-z]\{1,\}\)$/\1/p' "$work/card")"
  nwords="$(printf '%s\n' "$words" | grep -c .)"
  if grep -q "RECOVERY CARD" "$work/card" && [ "$nwords" -eq 8 ]; then
    ok "the card shows eight words"
  else
    bad "the card shows eight words (found $nwords)"
  fi

  s="$(now_ms)"; i=0; addfail=0
  while [ "$i" -lt "$records" ]; do
    i=$((i + 1))
    k add farm.note "smoke record $i" --home "$a" >"$log" 2>&1 || { addfail=1; break; }
  done
  e="$(now_ms)"; t_add=$((e - s))
  if [ "$addfail" -eq 0 ]; then ok "writes $records records"; else bad "writes records (stopped at $i)"; fi

  run "sends them to the shared folder" t_sync_a k sync --home "$a"

  k request --home "$b" --label "smoke second device" >"$log" 2>&1
  request="$(tail -n 1 "$log")"
  k invite "$request" --role writer --yes --home "$a" >"$log" 2>&1
  invite="$(tail -n 1 "$log")"
  run "a second device joins by code" t_join k join "$invite" --home "$b" --folder "$shared"

  run "the second device receives everything" t_sync_b k sync --home "$b"
  s="$(now_ms)"; k list --home "$b" >"$log" 2>&1; e="$(now_ms)"; t_list=$((e - s))
  seen="$(grep -c 'smoke record' "$log")"
  if [ "$seen" -eq "$records" ]; then ok "the second device lists all $records (list took ${t_list} ms)"; else bad "the second device lists $seen of $records"; fi

  k add farm.milk_sale "12 litres from b" --home "$b" >"$log" 2>&1
  s="$(now_ms)"
  k sync --home "$b" >"$log" 2>&1 && k sync --home "$a" >"$log" 2>&1
  e="$(now_ms)"; t_back=$((e - s))
  if k list --home "$a" 2>/dev/null | grep -q "12 litres from b"; then ok "a record written on the second device reaches the first"; else bad "a record written on the second device reaches the first"; fi

  # The hand-carried road: a .circle file, no shared folder.
  k request --home "$c" >"$log" 2>&1
  request="$(tail -n 1 "$log")"
  k invite "$request" --role reader --yes --home "$a" >"$log" 2>&1
  invite="$(tail -n 1 "$log")"
  k join "$invite" --home "$c" >"$log" 2>&1
  run "writes a .circle file to carry by hand" t_export k export "$work/smoke.circle" --home "$a"
  run "a third device reads that file" t_import k import "$work/smoke.circle" --home "$c"
  total=$((records + 1))
  seen="$(k list --home "$c" 2>/dev/null | grep -c 'smoke record\|litres')"
  if [ "$seen" -eq "$total" ]; then ok "the third device has all $total records"; else bad "the third device has $seen of $total records"; fi

  run "status answers" t_status k status --home "$a"

  # The eight words go in on standard input, as a person would type them.
  printf '%s\n' "$words" | k restore-test --folder "$shared" --home "$a" >"$log" 2>&1
  rc=$?
  t_rtest="$(sed -n 's/.* in \([0-9.]*\) seconds.*/\1/p' "$log" | head -n 1)"
  if [ "$rc" -eq 0 ] && grep -q "PASSED" "$log"; then ok "restore-test passes (the eight words rebuild the circle in ${t_rtest:-?} s)"; else bad "restore-test passes"; fi

  s="$(now_ms)"
  printf '%s\n' "$words" | k restore --folder "$shared" --home "$d" >"$log" 2>&1
  rc=$?
  e="$(now_ms)"; t_restore=$((e - s))
  seen="$(k list --home "$d" 2>/dev/null | grep -c 'smoke record\|litres')"
  if [ "$rc" -eq 0 ] && [ "$seen" -eq "$total" ]; then ok "a blank device gets $total records back from the words"; else bad "a blank device gets everything back from the words (got $seen)"; fi
fi

# ---------------------------------------------------------------------- report
echo
echo "---- paste into the lab results log (docs/LAB.md) ----"
echo "kibiina device check"
echo "device label: $label"
echo "command: $version"
echo "os: $os_line"
echo "cpu: ${cpu_model:-unknown}, ${cores:-?} cores"
echo "memory: ${mem_mb:-?} MB"
echo "free disk: ${free_mb:-?} MB"
echo "records: $records"
echo "time, start a circle: ${t_init} ms"
echo "time, write $records records: ${t_add} ms"
echo "time, first sync: ${t_sync_a} ms"
echo "time, join by code: ${t_join} ms"
echo "time, second device receives: ${t_sync_b} ms"
echo "time, list (replay): ${t_list} ms"
echo "time, round trip: ${t_back} ms"
echo "time, restore-test: ${t_rtest:-?} s"
echo "time, restore on a blank home: ${t_restore} ms"
echo "steps:$results"
echo "result: $pass passed, $fail failed"
echo "---- end ----"

[ "$fail" -eq 0 ]
