#!/bin/sh
# Lab run: everything that can be checked on one device without a second one,
# written to one results file you can paste or commit. No typing needed.
# Read docs/LAB-RUN-1.md first. Works on macOS, Linux and Termux (plain sh).
#
#   sh scripts/lab/lab-run.sh                       # label picked from the hardware
#   sh scripts/lab/lab-run.sh --label "Intel Mac"   # or say it yourself
#   sh scripts/lab/lab-run.sh --quick               # skip the longer history pass
#
# Options:
#   --label TEXT     a plain name for the device (no people, no places)
#   --records N      records for the first pass (default 200)
#   --big N          records for the longer pass (default 500, 0 or --quick skips it)
#   --build TEXT     the commit or tag this command was built from (or set KIBIINA_BUILD).
#                    Only needed for a build whose --version names no commit
#   --out DIR        where the results file goes (default lab-results/ in the clone)
#
# What it does, in order, with the time each part takes:
#   1. facts: hardware, OS, free disk, battery
#   2. the command: its version, its checksum, how fast it starts, what it can do
#   3. the device check (kibiina-device-check) at N records, then at --big records
#   4. the dogfood smoke test (keep, sync, fetch, the hub loop)
#   5. facts again: battery used by all of the above
# It touches only temporary folders and the results file. The throwaway circles
# it makes die with their folders. Exit status: 0 when every part passed.
#
# Privacy: the file holds the hardware, the OS and the numbers. Your home folder,
# user name and computer name are replaced before anything is written. Look at the
# file before you share it anyway.
set -u

records=200
big=500
label=""
out=""
build="${KIBIINA_BUILD:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --label) [ $# -ge 2 ] || { echo "lab-run: --label needs a name" >&2; exit 64; }; label="$2"; shift 2 ;;
    --records) [ $# -ge 2 ] || { echo "lab-run: --records needs a number" >&2; exit 64; }; records="$2"; shift 2 ;;
    --big) [ $# -ge 2 ] || { echo "lab-run: --big needs a number" >&2; exit 64; }; big="$2"; shift 2 ;;
    --quick) big=0; shift ;;
    --build) [ $# -ge 2 ] || { echo "lab-run: --build needs the commit or tag" >&2; exit 64; }; build="$2"; shift 2 ;;
    --out) [ $# -ge 2 ] || { echo "lab-run: --out needs a folder" >&2; exit 64; }; out="$2"; shift 2 ;;
    -h | --help) sed -n '2,31p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "lab-run: unknown option $1 (try --help)" >&2; exit 64 ;;
  esac
done
for n in "$records" "$big"; do
  case "$n" in '' | *[!0-9]*) echo "lab-run: record counts must be numbers" >&2; exit 64 ;; esac
done

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
[ -n "$out" ] || { if [ -f "$root/Cargo.toml" ]; then out="$root/lab-results"; else out="$(pwd)/lab-results"; fi; }

# ------------------------------------------------------------------ helpers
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

sha_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d ' ' -f 1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1" | cut -d ' ' -f 1
  elif command -v openssl >/dev/null 2>&1; then openssl dgst -sha256 "$1" | sed 's/^.*= //'
  else echo "no-sha-tool"; fi
}

# Take out the things that name a person or a machine.
scrub() {
  u="$(id -un 2>/dev/null)"
  h="$(hostname 2>/dev/null)"
  hs="${h%%.*}"
  sed -e "s|${HOME:-/nonexistent-home}|~|g" \
    ${u:+-e "s|/${u}/|/<user>/|g"} \
    ${h:+-e "s|${h}|<host>|g"} \
    ${hs:+-e "s|${hs}|<host>|g"}
}

clip_set() {
  if command -v pbcopy >/dev/null 2>&1; then pbcopy
  elif command -v termux-clipboard-set >/dev/null 2>&1; then termux-clipboard-set
  elif command -v wl-copy >/dev/null 2>&1; then wl-copy
  elif command -v xclip >/dev/null 2>&1; then xclip -selection clipboard
  else return 1; fi
}

# Battery as "percent, state" where this device lets a script ask.
battery() {
  if command -v termux-battery-status >/dev/null 2>&1; then
    j="$(termux-battery-status 2>/dev/null)"
    p="$(printf '%s' "$j" | sed -n 's/.*"percentage": *\([0-9]*\).*/\1/p' | head -n 1)"
    s="$(printf '%s' "$j" | sed -n 's/.*"status": *"\([A-Z_]*\)".*/\1/p' | head -n 1)"
    [ -n "$p" ] && { echo "${p}%, ${s:-?}"; return; }
  fi
  if command -v pmset >/dev/null 2>&1; then
    j="$(pmset -g batt 2>/dev/null)"
    p="$(printf '%s' "$j" | sed -n 's/.*[[:space:]]\([0-9]\{1,3\}\)%.*/\1/p' | head -n 1)"
    s="$(printf '%s' "$j" | sed -n "s/.*drawing from '\([A-Za-z ]*\)'.*/\1/p" | head -n 1)"
    [ -n "$p" ] && { echo "${p}%, ${s:-?}"; return; }
    echo "no battery (mains only)"; return
  fi
  if [ -r /sys/class/power_supply/BAT0/capacity ]; then
    echo "$(cat /sys/class/power_supply/BAT0/capacity)%, $(cat /sys/class/power_supply/BAT0/status 2>/dev/null)"; return
  fi
  echo "unknown (read it from the screen)"
}

# ---------------------------------------------------------------- find kibiina
bin="${KIBIINA_BIN:-}"
if [ -z "$bin" ]; then
  if command -v kibiina >/dev/null 2>&1; then bin="$(command -v kibiina)"
  elif [ -x "$root/target/release/kibiina" ]; then bin="$root/target/release/kibiina"
  elif [ -x "$root/target/debug/kibiina" ]; then bin="$root/target/debug/kibiina"
  elif [ -x "$here/../kibiina" ]; then bin="$here/../kibiina" # unpacked from a release tarball
  else echo "lab-run: no kibiina command found. Install it (docs/LAB-RUN-1.md, step 2) or set KIBIINA_BIN." >&2; exit 2; fi
fi
check=""
if [ -n "${KIBIINA_BIN:-}" ] && [ -f "$root/scripts/device-smoke.sh" ]; then check="$root/scripts/device-smoke.sh"
elif command -v kibiina-device-check >/dev/null 2>&1; then check="$(command -v kibiina-device-check)"
elif [ -f "$root/scripts/device-smoke.sh" ]; then check="$root/scripts/device-smoke.sh"
elif [ -f "$here/../kibiina-device-check" ]; then check="$here/../kibiina-device-check"; fi
dogfood="$here/dogfood-smoke.sh"

# ------------------------------------------------------------------ the label
os_name="$(uname -s)"
android=""
if [ "$(uname -o 2>/dev/null)" = "Android" ] || command -v getprop >/dev/null 2>&1; then android=1; fi
cpu_model=""; cores=""; mem_mb=""; model=""; os_version=""
case "$os_name" in
  Darwin)
    cpu_model="$(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
    cores="$(sysctl -n hw.ncpu 2>/dev/null)"
    mem_mb="$(($(sysctl -n hw.memsize 2>/dev/null || echo 0) / 1048576))"
    model="$(sysctl -n hw.model 2>/dev/null)"
    os_version="macOS $(sw_vers -productVersion 2>/dev/null)"
    ;;
  *)
    if [ -r /proc/cpuinfo ]; then
      cpu_model="$(sed -n 's/^\(model name\|Hardware\)[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)"
      cores="$(grep -c '^processor' /proc/cpuinfo 2>/dev/null)"
    fi
    [ -r /proc/meminfo ] && mem_mb="$(awk '/^MemTotal:/ {print int($2/1024)}' /proc/meminfo)"
    os_version="$(uname -sr)"
    ;;
esac
if [ -n "$android" ] && command -v getprop >/dev/null 2>&1; then
  model="$(getprop ro.product.model 2>/dev/null)"
  os_version="Android $(getprop ro.build.version.release 2>/dev/null) (security patch $(getprop ro.build.version.security_patch 2>/dev/null))"
  [ -n "$(getprop ro.product.cpu.abilist32 2>/dev/null)" ] && abi32="has 32-bit libraries" || abi32=""
fi
if [ -z "$label" ]; then
  if [ -n "$android" ] && [ -n "$model" ]; then label="Android $model"
  elif [ "$os_name" = "Darwin" ]; then label="Mac $cpu_model"
  else label="$os_name $(uname -m)"; fi
fi
slug="$(printf '%s' "$label" | tr 'A-Z' 'a-z' | sed 's/[^a-z0-9]\{1,\}/-/g; s/^-//; s/-$//')"
[ -n "$slug" ] || slug="device"
day="$(date +%Y-%m-%d)"
mkdir -p "$out" || { echo "lab-run: cannot make $out" >&2; exit 1; }
file="$out/$day-$slug.md"
n=1; while [ -e "$file" ]; do n=$((n + 1)); file="$out/$day-$slug-$n.md"; done

work="$(mktemp -d "${TMPDIR:-/tmp}/kibiina-labrun.XXXXXX")"
trap 'rm -rf "$work"' EXIT INT TERM
body="$work/body"; : > "$body"
say() { printf '%s\n' "$*"; }
put() { printf '%s\n' "$*" >> "$body"; }

free_mb="$(df -Pk "$out" 2>/dev/null | awk 'NR==2 {print int($4/1024)}')"
bat0="$(battery)"
t0="$(now_ms)"
started="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

say "kibiina lab run: $label"
say "results file: $file"
say "battery now: $bat0"
say

# ----------------------------------------------------------------- the command
version="$("$bin" --version 2>&1 | head -n 1)"
bin_sha="$(sha_of "$bin")"
bin_size="$(wc -c < "$bin" | tr -d ' ')"
# Which code is this? The command says so itself: "kibiina 0.0.0 (<commit>)". An older build
# does not, so then a source copy beside it is asked.
if [ -z "$build" ]; then
  build="$(printf '%s' "$version" | sed -n 's/^kibiina [^ ]* (\(.*\))$/\1/p')"
fi
if [ -z "$build" ]; then
  for d in "${KIBIINA_SRC:-${XDG_DATA_HOME:-$HOME/.local/share}/kibiina/src}" "$root"; do
    if [ -d "$d/.git" ] && command -v git >/dev/null 2>&1; then
      build="$(git -C "$d" rev-parse --short=12 HEAD 2>/dev/null)"
      [ -n "$build" ] && { build="$build (git checkout; say so with --build if the command was built elsewhere)"; break; }
    fi
  done
fi
[ -n "$build" ] || build="not said: pass --build <commit or tag>"
doctor_out=""
case " $(printf '%s' "$("$bin" help 2>&1)") " in *" doctor "*) doctor_out="$("$bin" doctor --home "$work/doctor-home" 2>&1)" ;; esac
s="$(now_ms)"; i=0
while [ "$i" -lt 5 ]; do i=$((i + 1)); "$bin" --version >/dev/null 2>&1; done
e="$(now_ms)"; startup_ms=$(((e - s) / 5))
helptext="$("$bin" help 2>&1)"
cmds="$(printf '%s\n' "$helptext" | sed -n 's/^  \([a-z-]*\)  .*/\1/p' | tr '\n' ' ')"
has() { case " $cmds " in *" $1 "*) echo yes ;; *) echo no ;; esac; }

# --------------------------------------------------------------------- phases
phases_ok=0; phases_bad=0; summary=""
phase_result() { # name rc seconds
  if [ "$2" -eq 0 ]; then phases_ok=$((phases_ok + 1)); summary="$summary
  ok    $1 ($3 s)"; say "ok    $1 ($3 s)"
  else phases_bad=$((phases_bad + 1)); summary="$summary
  FAIL  $1 (exit $2, $3 s)"; say "FAIL  $1 (exit $2, $3 s)"; fi
}

run_check() { # name records
  nm="$1"; rec="$2"
  if [ -z "$check" ]; then
    phases_bad=$((phases_bad + 1)); summary="$summary
  FAIL  $nm (kibiina-device-check not found)"; say "FAIL  $nm (kibiina-device-check not found)"
    return
  fi
  say "running: $nm (this takes a while on a slow phone)"
  s="$(now_ms)"
  KIBIINA_BIN="$bin" KIBIINA_SMOKE_RECORDS="$rec" KIBIINA_DEVICE_LABEL="$label" sh "$check" > "$work/check.$rec" 2>&1
  rc=$?
  e="$(now_ms)"
  phase_result "$nm" "$rc" "$(((e - s) / 1000))"
  eval "dur_$rec=$(((e - s) / 1000))"
  return 0
}

run_check "device check, $records records" "$records"
[ "$big" -gt 0 ] && [ "$big" -ne "$records" ] && run_check "device check, $big records" "$big"

if [ -f "$dogfood" ]; then
  say "running: dogfood smoke test"
  s="$(now_ms)"
  sh "$dogfood" "$bin" > "$work/dogfood" 2>&1
  rc=$?
  e="$(now_ms)"
  phase_result "dogfood smoke test (keep, sync, fetch, hub loop)" "$rc" "$(((e - s) / 1000))"
  dogfood_s=$(((e - s) / 1000))
else
  phases_bad=$((phases_bad + 1)); summary="$summary
  FAIL  dogfood smoke test (scripts/lab/dogfood-smoke.sh not found beside this script)"
  say "FAIL  dogfood smoke test (not found)"
  dogfood_s="?"
fi

t1="$(now_ms)"
bat1="$(battery)"
total_s=$(((t1 - t0) / 1000))

# -------------------------------------------------------------- the results file
put "# Lab run: $label"
put ""
put "- started: $started (UTC)"
if [ "$phases_bad" -eq 0 ]; then put "- verdict: **PASS**, $phases_ok parts passed, $phases_bad failed, $total_s s in all"
else put "- verdict: **FAIL**, $phases_ok parts passed, $phases_bad failed, $total_s s in all"; fi
put "- kit: docs/LAB-RUN-1.md, scripts/lab/lab-run.sh"
put ""
put "## The device"
put ""
put "| What | Value |"
put "|------|-------|"
put "| label | $label |"
put "| model | ${model:-unknown} |"
put "| os | $os_version |"
put "| kernel and chip | $(uname -srm) |"
put "| cpu | ${cpu_model:-unknown}, ${cores:-?} cores |"
put "| memory | ${mem_mb:-?} MB |"
put "| free disk where results go | ${free_mb:-?} MB |"
[ -n "${abi32:-}" ] && put "| android abi | $abi32 |"
put "| battery before | $bat0 |"
put "| battery after | $bat1 |"
put ""
put "## The command"
put ""
put "| What | Value |"
put "|------|-------|"
put "| version | $version |"
put "| built from | $build |"
put "| sha256 of this file | $bin_sha |"
put "| size | $bin_size bytes |"
put "| start-up (mean of 5 runs of --version) | $startup_ms ms |"
put "| commands | $cmds |"
put "| has hub, link | $(has hub), $(has link) |"
put "| has check (trusted open), verify | $(has check), $(has verify) |"
put ""
put "Every build says 0.0.0 (G-191), so \"built from\" is how builds are told apart."
put "All three devices must show the same commit or tag, or the cross-device steps prove"
put "nothing. The sha256 differs between chips and is only for checking one file."
put ""
if [ -n "$doctor_out" ]; then
  put "## kibiina doctor (on an empty home, so the circle line is expected)"
  put ""
  put "~~~text"
  printf '%s\n' "$doctor_out" >> "$body"
  put "~~~"
  put ""
fi
put "## Parts"
put ""
put "~~~text"
put "result: $phases_ok passed, $phases_bad failed$summary"
put "~~~"
put ""
for rec in "$records" "$big"; do
  [ -f "$work/check.$rec" ] || continue
  put "## Device check, $rec records"
  put ""
  put "~~~text"
  sed -n '/^---- paste into the lab results log/,/^---- end/p' "$work/check.$rec" | sed '1d;$d' >> "$body"
  if ! grep -q '^---- end' "$work/check.$rec"; then
    put "(the check stopped early; its last lines:)"
    tail -n 15 "$work/check.$rec" >> "$body"
  fi
  put "~~~"
  put ""
  [ "$rec" = "$big" ] && break
done
if [ -f "$work/dogfood" ]; then
  put "## Dogfood smoke test"
  put ""
  put "~~~text"
  tail -n 12 "$work/dogfood" >> "$body"
  put "~~~"
  put ""
fi
put "## By hand (fill in, or leave blank)"
put ""
put "- Anything slow, odd or hard to follow:"
put "- Data used (phone only: Settings, Connections, Data usage, before and after):"
put "- Battery saver or low power mode on? (yes or no):"
put "- Device got hot? (no, warm, hot):"
put "- Install route used (release file, carried file, built from source) and how long it took:"
put ""
put "The cross-device steps are in the file made by scripts/lab/lab-pair.sh."

scrub < "$body" > "$file"

say
say "result: $phases_ok passed, $phases_bad failed, $total_s s in all, battery $bat0 -> $bat1"
say "wrote $file"
if scrub < "$body" | clip_set 2>/dev/null; then say "the whole file is on your clipboard: paste it into a message to yourself or a Device report issue"; fi
say "to commit it: git add lab-results && git commit -m \"lab: results for $slug\" (docs/LAB-RUN-1.md, step 6)"
[ "$phases_bad" -eq 0 ]
