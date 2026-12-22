#!/bin/sh
# The cross-device half of the lab run: one circle, three devices, carried by
# hand. Each step is one short command, copies what you must send to the
# clipboard where it can, and notes ok or FAIL with the time in a results file.
# Read docs/LAB-RUN-1.md first. Plain sh: macOS, Linux, Termux.
#
#   sh scripts/lab/lab-pair.sh <step> [argument]
#
# On the device that starts the circle (the "keeper", the M4 Mac):
#   start               make a throwaway circle, write 20 records
#   invite [code] [role]    let a device in (role: writer, the default, or reader)
# On each device that joins:
#   request             make the code that asks to join
#   join [invite]       join with the invite you were sent
# On any of them:
#   export [name]       write a .circle file to carry (also copied to Downloads)
#   import <file>       read a .circle file someone carried to you
#   write               add one record from this device
#   check               count the records and print a fingerprint to compare
#   report              print the results file (and copy it)
#
# The circle lives in $KIBIINA_LAB_HOME (default ~/.kibiina-lab). It is a
# throwaway: delete the folder when you are done. Where a code is wanted and you
# give none, the clipboard is read; failing that, you are asked to paste it. A code is
# about 2,400 characters (G-072): where a chat or a paste breaks one, send the .txt
# file that the step also saves, and give its path in place of the code.
# Set KIBIINA_LAB_LABEL to name the device in the results (default: from the hardware).
set -u

lab="${KIBIINA_LAB_HOME:-$HOME/.kibiina-lab}"
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
[ -f "$root/Cargo.toml" ] && outdir="$root/lab-results" || outdir="$(pwd)/lab-results"

bin="${KIBIINA_BIN:-}"
if [ -z "$bin" ]; then
  if command -v kibiina >/dev/null 2>&1; then bin="$(command -v kibiina)"
  elif [ -x "$root/target/release/kibiina" ]; then bin="$root/target/release/kibiina"
  elif [ -x "$here/../kibiina" ]; then bin="$here/../kibiina" # unpacked from a release tarball
  else echo "lab-pair: no kibiina command found. Install it first (docs/LAB-RUN-1.md, step 2)." >&2; exit 2; fi
fi
k() { "$bin" "$@" --home "$lab/home"; }

now_ms() {
  t="$(date +%s%3N 2>/dev/null)"
  case "$t" in '' | *[!0-9]*) t="" ;; esac
  if [ -z "$t" ] && command -v python3 >/dev/null 2>&1; then t="$(python3 -c 'import time; print(int(time.time()*1000))' 2>/dev/null)"; fi
  if [ -z "$t" ] && command -v perl >/dev/null 2>&1; then t="$(perl -MTime::HiRes=time -e 'printf "%d", time()*1000' 2>/dev/null)"; fi
  [ -n "$t" ] || t="$(($(date +%s) * 1000))"
  echo "$t"
}
clip_set() {
  if command -v pbcopy >/dev/null 2>&1; then pbcopy
  elif command -v termux-clipboard-set >/dev/null 2>&1; then termux-clipboard-set
  elif command -v wl-copy >/dev/null 2>&1; then wl-copy
  elif command -v xclip >/dev/null 2>&1; then xclip -selection clipboard
  else return 1; fi
}
clip_get() {
  if command -v pbpaste >/dev/null 2>&1; then pbpaste
  elif command -v termux-clipboard-get >/dev/null 2>&1; then termux-clipboard-get
  elif command -v wl-paste >/dev/null 2>&1; then wl-paste
  elif command -v xclip >/dev/null 2>&1; then xclip -selection clipboard -o
  else return 1; fi
}
sha_short() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -c 1-12
  else shasum -a 256 | cut -c 1-12; fi
}
scrub() {
  u="$(id -un 2>/dev/null)"; h="$(hostname 2>/dev/null)"; hs="${h%%.*}"
  sed -e "s|${HOME:-/nonexistent-home}|~|g" ${u:+-e "s|/${u}/|/<user>/|g"} ${h:+-e "s|${h}|<host>|g"} ${hs:+-e "s|${hs}|<host>|g"}
}

# What to call this device. The label was fixed on the first step and kept.
mkdir -p "$lab" "$lab/out"
if [ -f "$lab/label" ]; then label="$(cat "$lab/label")"
else
  label="${KIBIINA_LAB_LABEL:-}"
  if [ -z "$label" ]; then
    if command -v getprop >/dev/null 2>&1; then label="Android $(getprop ro.product.model 2>/dev/null)"
    elif [ "$(uname -s)" = "Darwin" ]; then label="Mac $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
    else label="$(uname -s) $(uname -m)"; fi
  fi
  printf '%s\n' "$label" > "$lab/label"
fi
slug="$(printf '%s' "$label" | tr 'A-Z' 'a-z' | sed 's/[^a-z0-9]\{1,\}/-/g; s/^-//; s/-$//')"
mkdir -p "$outdir"
if [ -f "$lab/results" ]; then results="$(cat "$lab/results")"
else
  results="$outdir/$(date +%Y-%m-%d)-$slug-crossdevice.md"
  printf '%s\n' "$results" > "$lab/results"
  {
    echo "# Cross-device steps: $label"
    echo
    echo "- started: $(date -u +%Y-%m-%dT%H:%M:%SZ) (UTC)"
    echo "- command: $("$bin" --version 2>&1 | head -n 1)"
    echo
    echo "| Step | Result | Time | Detail |"
    echo "|------|--------|------|--------|"
  } | scrub > "$results"
fi

# note STEP ok|FAIL MS DETAIL
note() {
  printf '| %s | %s | %s ms | %s |\n' "$1" "$2" "$3" "$4" | scrub >> "$results"
  echo "$2: $1 ($3 ms)${4:+, $4}"
}

# savecode CODE NAME: a code is about 2,400 characters (G-072), so also keep it as a
# file to send as a document when a chat or a paste mangles it.
savecode() {
  f="$lab/out/$slug-$2.txt"
  printf '%s\n' "$1" > "$f"
  for d in "$HOME/storage/downloads" "$HOME/Downloads"; do [ -d "$d" ] && { cp "$f" "$d/" && echo "also saved as $d/$(basename "$f")"; break; }; done
  return 0 # a device with no downloads folder has still made its code
}

# getcode ARG WHAT: the argument, else the clipboard, else a pasted line.
getcode() {
  v="${1:-}"
  if [ -n "$v" ] && [ -f "$v" ]; then printf '@%s' "$v"; return; fi
  if [ -z "$v" ]; then v="$(clip_get 2>/dev/null | tr -d '\r' | tail -n 1)"; case "$v" in kib1-*) echo "(read it from the clipboard)" >&2 ;; *) v="" ;; esac; fi
  if [ -z "$v" ]; then printf 'Paste the %s, then press Enter: ' "$2" >&2; read -r v; fi
  printf '%s' "$v" | tr -d ' \r\n'
}

step="${1:-}"; [ $# -gt 0 ] && shift
case "$step" in
  start)
    if [ -d "$lab/home" ]; then echo "lab-pair: $lab/home already holds a circle. Delete $lab to begin again." >&2; exit 1; fi
    s="$(now_ms)"
    k init lab-run-1 --label "$label" > "$lab/init.out" 2>&1; rc=$?
    e="$(now_ms)"
    [ "$rc" -eq 0 ] || { cat "$lab/init.out" >&2; note "start a circle" FAIL "$((e - s))" "init failed"; exit 1; }
    note "start a circle" ok "$((e - s))" "this device is the keeper"
    s="$(now_ms)"; i=0
    while [ "$i" -lt 20 ]; do i=$((i + 1)); k add lab.note "keeper record $i" >/dev/null 2>&1 || break; done
    e="$(now_ms)"
    [ "$i" -eq 20 ] && note "write 20 records" ok "$((e - s))" "" || note "write 20 records" FAIL "$((e - s))" "stopped at $i"
    echo "Next: on each other device run 'sh $0 request' (with the path it has there), send the code here, then 'invite'."
    ;;
  request)
    s="$(now_ms)"
    k request --label "$label" > "$lab/request.out" 2>&1; rc=$?
    e="$(now_ms)"
    code="$(tail -n 1 "$lab/request.out")"
    case "$code" in kib1-*) ;; *) note "request to join" FAIL "$((e - s))" "no code made"; cat "$lab/request.out" >&2; exit 1 ;; esac
    note "request to join" ok "$((e - s))" "code is ${#code} characters"
    sed -n '1p' "$lab/request.out"
    printf '%s\n' "$code"
    if printf '%s' "$code" | clip_set 2>/dev/null; then echo "(copied. Send it to the keeper.)"; else echo "(copy the line above and send it to the keeper.)"; fi
    savecode "$code" request
    ;;
  invite)
    code="$(getcode "${1:-}" "request code")"
    role="${2:-writer}"
    s="$(now_ms)"
    # The question and the check number go to the screen, the invite to the file.
    k invite "$code" --role "$role" > "$lab/invite.out"; rc=$?
    e="$(now_ms)"
    inv="$(tail -n 1 "$lab/invite.out")"
    case "$inv" in kib1-*) ;; *) note "invite as $role" FAIL "$((e - s))" "no invite made"; cat "$lab/invite.out" >&2; exit 1 ;; esac
    note "invite as $role" ok "$((e - s))" "invite is ${#inv} characters"
    printf '%s\n' "$inv"
    if printf '%s' "$inv" | clip_set 2>/dev/null; then echo "(copied. Send it to that device.)"; else echo "(copy the line above and send it to that device.)"; fi
    savecode "$inv" "invite-$(date +%H%M%S)"
    ;;
  join)
    inv="$(getcode "${1:-}" "invite")"
    s="$(now_ms)"
    k join "$inv" > "$lab/join.out" 2>&1; rc=$?
    e="$(now_ms)"
    if [ "$rc" -eq 0 ]; then note "join with the invite" ok "$((e - s))" "$(head -n 1 "$lab/join.out")"
    else note "join with the invite" FAIL "$((e - s))" "$(tail -n 1 "$lab/join.out")"; exit 1; fi
    echo "Next: the keeper runs 'export', you run 'import <that file>'."
    ;;
  export)
    name="${1:-$slug}"
    f="$lab/out/$slug-$name.circle"
    case "$name" in *.circle) f="$lab/out/$name" ;; esac
    s="$(now_ms)"
    k export "$f" > "$lab/export.out" 2>&1; rc=$?
    e="$(now_ms)"
    if [ "$rc" -ne 0 ]; then note "export a .circle file" FAIL "$((e - s))" "$(tail -n 1 "$lab/export.out")"; exit 1; fi
    size="$(wc -c < "$f" | tr -d ' ')"
    note "export a .circle file" ok "$((e - s))" "$size bytes"
    dl=""
    for d in "$HOME/storage/downloads" "$HOME/Downloads"; do [ -d "$d" ] && { dl="$d"; break; }; done
    if [ -n "$dl" ]; then cp "$f" "$dl/" && echo "copied to $dl/$(basename "$f") (send that file as a document, not a photo)"; fi
    echo "file: $f"
    ;;
  import)
    f="${1:-}"
    [ -f "$f" ] || { echo "lab-pair: import needs the path of a .circle file" >&2; exit 64; }
    s="$(now_ms)"
    k import "$f" > "$lab/import.out" 2>&1; rc=$?
    e="$(now_ms)"
    if [ "$rc" -eq 0 ]; then note "import a .circle file" ok "$((e - s))" "$(tail -n 1 "$lab/import.out")"
    else note "import a .circle file" FAIL "$((e - s))" "$(tail -n 1 "$lab/import.out")"; exit 1; fi
    ;;
  write)
    s="$(now_ms)"
    k add lab.note "record from $label at $(date -u +%H:%M:%S)" > "$lab/write.out" 2>&1; rc=$?
    e="$(now_ms)"
    [ "$rc" -eq 0 ] && note "write a record" ok "$((e - s))" "" || { note "write a record" FAIL "$((e - s))" "$(tail -n 1 "$lab/write.out")"; exit 1; }
    ;;
  check)
    s="$(now_ms)"
    k list > "$lab/list.out" 2>&1; rc=$?
    e="$(now_ms)"
    count="$(grep -c . "$lab/list.out")"
    fp="$(sort "$lab/list.out" | sha_short)"
    members="$(k members 2>/dev/null | grep -c .)"
    if [ "$rc" -eq 0 ]; then note "list the records" ok "$((e - s))" "$count records, $members members, fingerprint $fp"
    else note "list the records" FAIL "$((e - s))" "$(tail -n 1 "$lab/list.out")"; exit 1; fi
    echo "Compare the fingerprint on every device. Equal fingerprints mean the same records."
    ;;
  report)
    cat "$results"
    if clip_set < "$results" 2>/dev/null; then echo; echo "(copied)"; fi
    echo; echo "file: $results"
    ;;
  "" | -h | --help) sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//' ;;
  *) echo "lab-pair: unknown step '$step' (try --help)" >&2; exit 64 ;;
esac
