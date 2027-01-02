#!/bin/sh
# A store-and-forward journey with no internet, on one machine standing in for
# several: a lab hub prepares a summary and a large file, a courier carries the
# sealed folder (it holds no key), a receiving device checks and imports it and
# sends a receipt back. Then the things that go wrong. Uses made-up data and a
# temporary folder, and removes the folder after.
#
#   sh scripts/lab/courier-smoke.sh [path to the kibiina command]
#   KIBIINA_REFUSE_LINKS=1 sh scripts/lab/courier-smoke.sh   # as on Android
#
# The second form needs strace (Linux). It refuses every hard link, which is
# what Android does (G-270). It is a stand-in, not a run on a phone.
# The hub part uses port 8787 on this machine only, so stop any hub first.
set -eu

K="${1:-}"
if [ -z "$K" ]; then
  if command -v kibiina >/dev/null 2>&1; then K=kibiina
  elif [ -x target/release/kibiina ]; then K=target/release/kibiina
  elif [ -x target/debug/kibiina ]; then K=target/debug/kibiina
  else echo "no kibiina command found: build it first, or pass its path" >&2; exit 2; fi
fi
case "$K" in /*|kibiina) ;; *) K="$(pwd)/$K" ;; esac

if [ "${KIBIINA_REFUSE_LINKS:-}" = 1 ]; then
  command -v strace >/dev/null 2>&1 || { echo "KIBIINA_REFUSE_LINKS needs strace" >&2; exit 2; }
  LOG="$(mktemp)"
  code=0
  KIBIINA_REFUSE_LINKS=done strace -f -qq -o "$LOG" -e trace=link,linkat \
    -e inject=link,linkat:error=EACCES sh "$0" "$K" || code=$?
  n="$(grep -c INJECTED "$LOG" || true)"
  rm -f "$LOG"
  echo "hard links refused during the run: $n"
  [ "$n" -gt 0 ] || { echo "FAILED: nothing was refused, so this proved nothing" >&2; exit 1; }
  exit "$code"
fi

export KIBIINA_HINTS=0
T="$(mktemp -d)"
HUB=""
trap 'if [ -n "$HUB" ]; then kill "$HUB" 2>/dev/null || true; fi; rm -rf "$T"' EXIT
cd "$T"

say() { printf '\n== %s\n' "$*"; }
ok() { printf '  ok    %s\n' "$*"; }
fail() { printf '  FAIL  %s\n' "$*" >&2; exit 1; }
k() { "$K" "$@"; }
# How many times the text appears among the records a device shows.
count() { k list --home "$1" | grep -c "$2" || true; }
# A courier copy: every file, replacing whatever was half written before.
carry() { mkdir -p "$2"; cp -r "$1"/. "$2"/; }

# Enrolment happens once, in the lab, before anyone travels.
say "the lab hub starts a circle and enrols a receiving device"
k init lab --folder "$T/hub-out" --home hub >card.txt
words="$(grep -E '^ +[1-8]\. [a-z]+$' card.txt | awk '{print $2}' | tr '\n' ' ')"
req="$(k request --home recv --label "receiver" | tail -1)"
inv="$(k invite "$req" --role writer --yes --home hub | tail -1)"
k sync --home hub >/dev/null
carry hub-out first-trip
k join "$inv" --folder "$T/first-trip" --home recv >/dev/null
k sync --home recv >/dev/null
carry first-trip hub-out
k sync --home hub >/dev/null
cp -a recv recv.enrolled
ok "enrolled"

say "the hub prepares a summary and a large file"
mkdir media
head -c 3000000 /dev/urandom >media/clip.bin
k add demo.summary "ten entries, total 12500" --home hub >/dev/null
k keep media --home hub >/dev/null
k export summary.circle --home hub >/dev/null
k sync --home hub >/dev/null
echo "  summary only (.circle file): $(wc -c <summary.circle | tr -d ' ') bytes"
echo "  whole folder with the large file: $(du -sk hub-out | awk '{print $1}') KiB"

say "the summary travels first, by itself"
k import summary.circle --home recv >/dev/null
[ "$(count recv 'total 12500')" = 1 ] || fail "the summary did not arrive once"
k fetch got --home recv >fetch.txt
grep -q "not here yet" fetch.txt || fail "the receiver did not say the large file is missing"
[ ! -e got/clip.bin ] || fail "a file appeared without its pieces"
ok "summary shown, large file reported missing, nothing half written"
echo "  note: fetch exits 0 here, so a program must read its words"

say "a courier is interrupted half way through copying"
mkdir half
(cd hub-out && find . -type f | sort -R) >files.txt
total="$(wc -l <files.txt | tr -d ' ')"
head -n $((total / 2)) files.txt | while read -r f; do
  mkdir -p "half/$(dirname "$f")"; cp "hub-out/$f" "half/$f"
done
cut="$(find half -path '*blobs*' -type f | head -1)"
[ -n "$cut" ] || fail "no piece landed in the half copy, run again"
# One piece is also cut short.
head -c 100 "$cut" >cut.tmp && mv cut.tmp "$cut"
k sync --folder "$T/half" --home recv >/dev/null
code=0; k fetch got --home recv >fetch.txt 2>&1 || code=$?
[ ! -e got/clip.bin ] || fail "a file appeared from a half copy"
grep -qE "not here yet|damaged" fetch.txt || fail "the receiver did not say what was wrong"
ok "a half copy gives no file and nothing half written (fetch exit $code)"

say "the courier finishes, pieces landing in any order"
carry hub-out half
k sync --home recv >/dev/null
k fetch got --home recv >/dev/null
cmp media/clip.bin got/clip.bin || fail "the file differs"
[ "$(count recv 'total 12500')" = 1 ] || fail "the summary is listed more than once"
ok "file matches byte for byte, summary listed once"

say "the receiver loses power part way, at many different moments"
if command -v strace >/dev/null 2>&1 && [ "${KIBIINA_REFUSE_LINKS:-}" != done ]; then
  # Kill the command at its Nth write or rename, for N growing until it
  # finishes unharmed. Then run it again and check the result.
  calls=write,pwrite64,rename,renameat,renameat2
  for step in sync fetch; do
    n=1; kills=0
    while :; do
      rm -rf crash crash-got
      cp -a recv.enrolled crash
      [ "$step" = sync ] || k sync --folder "$T/hub-out" --home crash >/dev/null
      if [ "$step" = sync ]; then set -- sync --folder "$T/hub-out"; else set -- fetch "$T/crash-got"; fi
      code=0
      strace -f -qq -o /dev/null -e trace=$calls -e "inject=$calls:signal=SIGKILL:when=$n" \
        "$K" "$@" --home crash >/dev/null 2>&1 || code=$?
      [ "$code" -eq 137 ] && kills=$((kills + 1))
      k sync --folder "$T/hub-out" --home crash >/dev/null || fail "$step killed at call $n: the next sync failed"
      k fetch crash-got --home crash >/dev/null || fail "$step killed at call $n: the next fetch failed"
      [ "$(count crash 'total 12500')" = 1 ] || fail "$step killed at call $n: the summary is not there exactly once"
      cmp -s media/clip.bin crash-got/clip.bin || fail "$step killed at call $n: the file differs"
      [ "$code" -eq 137 ] || break
      n=$((n + n / 2 + 1))
    done
    [ "$kills" -gt 0 ] || fail "$step was never interrupted, so this proved nothing"
    ok "$step killed at $kills different moments, every time it recovered"
  done
else
  echo "  skipped: needs strace, and cannot run while links are being refused"
fi

say "a second courier brings the same thing again"
carry hub-out again
k sync --folder "$T/again" --home recv >sync.txt
grep -q "0 new" sync.txt || fail "the duplicate was counted as new"
[ "$(count recv 'total 12500')" = 1 ] || fail "the duplicate was imported twice"
ok "nothing imported twice"

say "the folder reaches the wrong people"
k init other --folder "$T/other-out" --home stranger >/dev/null 2>&1
carry hub-out wrong
k sync --folder "$T/wrong" --home stranger >/dev/null 2>&1 || true
[ "$(count stranger 'total 12500')" = 0 ] || fail "a stranger read the summary"
k fetch stolen --home stranger >/dev/null 2>&1 || true
[ ! -e stolen/clip.bin ] || fail "a stranger got the file"
! grep -rqE "total 12500|clip\.bin" hub-out || fail "the folder holds readable text"
ok "a device outside the circle reads nothing, and the folder holds no readable text"

say "the receipt goes back"
sum="$(sha256sum got/clip.bin | awk '{print $1}')"
[ "$(count hub "$sum")" = 0 ] || fail "a receipt before one was sent"
[ -e media/clip.bin ] || fail "the origin copy is gone"
ok "no receipt yet, and the origin still holds its copy"
k add demo.receipt "got clip.bin sha256 $sum" --home recv >/dev/null
k sync --folder "$T/half" --home recv >/dev/null
carry half hub-out
k sync --home hub >/dev/null
[ "$(count hub "$sum")" = 1 ] || fail "the receipt did not arrive"
ok "the hub holds a receipt with the digest of what arrived"

say "a blank device gets the records and the files back"
echo "$words" | k restore --folder "$T/hub-out" --home blank >/dev/null 2>&1
[ "$(count blank 'total 12500')" = 1 ] || fail "records not restored"
k fetch restored --home blank >/dev/null
cmp media/clip.bin restored/clip.bin || fail "restored file differs"
ok "restore from the words and the folder: records and file bytes match"

say "the receiver is removed while it is away"
id="$(k members --home hub | awk '/receiver/ {print $1; exit}')"
[ -n "$id" ] || fail "no receiver in the member list"
k remove "$id" --home hub >/dev/null
# It writes once before it hears of the removal, and that copy gets back.
k add demo.note "written while away" --home recv >/dev/null
k sync --folder "$T/half" --home recv >/dev/null
k add demo.summary "after the removal" --home hub >/dev/null
k sync --home hub >/dev/null
[ "$(count recv 'total 12500')" = 1 ] || fail "the removed device lost what it had"
ok "until it hears of it, the removed device still reads what it already had"
carry hub-out late
k sync --folder "$T/late" --home recv >/dev/null 2>&1 || true
[ "$(count recv 'after the removal')" = 0 ] || fail "a removed device read a new record"
ok "it does not get records written after the removal"
carry half hub-out
k sync --home hub >/dev/null
away="$(count hub 'written while away')"
echo "  what it wrote while away, before hearing of it, shows on the hub $away time(s)"

say "the hub loop sends what another command wrote"
k init hublab --folder "$T/loop-out" --home loop >/dev/null
"$K" hub --every 5 --home loop >hub.log 2>&1 &
HUB=$!
i=0
while ! grep -q "kibiina link khub://" hub.log; do
  i=$((i + 1)); [ "$i" -lt 20 ] || { cat hub.log >&2; fail "the hub did not start"; }
  sleep 1
done
line="$(grep -o 'khub://[^ ]*' hub.log | head -1)"
req="$(k request --home near --label "near device" | tail -1)"
inv="$(k invite "$req" --role writer --yes --home loop | tail -1)"
k link "$line" --home near >/dev/null
sleep 6
k join "$inv" --home near >/dev/null
k add demo.summary "added by a second command" --home loop >/dev/null
i=0
until [ "$(count near 'added by a second command')" = 1 ]; do
  i=$((i + 1)); [ "$i" -lt 10 ] || { cat hub.log >&2; fail "the record never reached the other device"; }
  sleep 2
  k sync --home near >/dev/null 2>&1 || true
done
kill "$HUB" 2>/dev/null || true
wait "$HUB" 2>/dev/null || true
HUB=""
ok "it arrived over the hub without restarting the loop"

printf '\nPASS: the courier journey and its failure cases behaved on this machine.\n'
