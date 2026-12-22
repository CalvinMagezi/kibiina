#!/bin/sh
# Does the lab kit itself run on this system? Plays both ends of lab-pair.sh in a
# temporary folder, then lab-run.sh. It is here so that a macOS or BusyBox
# difference shows up on a CI runner, not in front of a device (G-193).
#
#   sh scripts/lab/lab-kit-test.sh <path to kibiina> [folder holding the lab scripts]
#
# It may overwrite the clipboard, as lab-pair.sh copies the codes it makes.
set -eu

[ $# -ge 1 ] || { echo "usage: lab-kit-test.sh <path to kibiina> [lab folder]" >&2; exit 64; }
bin="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
src="$(cd "${2:-$(dirname "$0")}" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"

T="$(mktemp -d "${TMPDIR:-/tmp}/kibiina-labkit.XXXXXX")"
trap 'rm -rf "$T"' EXIT INT TERM
# The kit is copied out, so its results land in the temporary folder and not in a clone.
mkdir -p "$T/kit/lab" "$T/home"
cp "$src/lab-run.sh" "$src/lab-pair.sh" "$src/dogfood-smoke.sh" "$T/kit/lab/"
check=""
for c in "$src/../kibiina-device-check" "$here/../device-smoke.sh"; do
  if [ -f "$c" ]; then check="$c"; break; fi
done
[ -n "$check" ] || { echo "lab-kit-test: no device check found" >&2; exit 1; }
cp "$check" "$T/kit/kibiina-device-check"
cp "$bin" "$T/kit/kibiina"
chmod 755 "$T/kit/kibiina"
cd "$T"

answer="" # typed at a question, if the step asks one. A step never waits for a keyboard.
pair() { # pair DEVICE STEP [ARG]
  dev="$1"; shift
  printf '%s\n' "$answer" | HOME="$T/home" KIBIINA_BIN="$bin" KIBIINA_LAB_HOME="$T/$dev" KIBIINA_LAB_LABEL="$dev" \
    sh "$T/kit/lab/lab-pair.sh" "$@" > "$T/step.out" 2>&1 ||
    { echo "lab-kit-test: FAIL at $dev $1" >&2; cat "$T/step.out" >&2; exit 1; }
}
fingerprint() { sed -n 's/.*fingerprint \([0-9a-f]*\).*/\1/p' "$T/step.out" | head -n 1; }

echo "== lab-pair: start, request, invite, join, export, import, write, check"
pair keeper start
pair joiner request
# Letting a device in asks whether the check numbers match (G-325): here they do.
answer=y
pair keeper invite "$T/joiner/out/joiner-request.txt"
answer=""
invite="$(ls "$T"/keeper/out/keeper-invite-*.txt)"
pair joiner join "$invite"
pair keeper export
pair joiner import "$T/keeper/out/keeper-keeper.circle"
pair joiner write
pair joiner export
pair keeper import "$T/joiner/out/joiner-joiner.circle"
pair keeper check; a="$(fingerprint)"
pair joiner check; b="$(fingerprint)"
if [ -z "$a" ] || [ "$a" != "$b" ]; then
  echo "lab-kit-test: FAIL, the two devices do not hold the same records ($a, $b)" >&2
  exit 1
fi
pair keeper report
if grep -q FAIL "$T/step.out"; then echo "lab-kit-test: FAIL in the keeper's results" >&2; cat "$T/step.out" >&2; exit 1; fi

echo "== lab-run, short pass, found beside the script with nothing installed"
if ! HOME="$T/home" PATH="/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" sh "$T/kit/lab/lab-run.sh" --label "lab kit test" --records 30 --quick --out "$T/results" > "$T/run.out" 2>&1; then
  echo "lab-kit-test: FAIL, lab-run.sh" >&2
  cat "$T/run.out" "$T"/results/*.md >&2 || true
  exit 1
fi
grep -q 'PASS' "$T"/results/*.md
echo "lab-kit-test: ok"
