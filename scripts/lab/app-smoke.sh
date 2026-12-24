#!/bin/sh
# The app road in miniature (docs/APP_DELIVERY.md): a publisher key signs a
# release, a circle carries it to a second device, the second device checks it
# against the pinned publisher, serves it on loopback, takes a small update,
# refuses an older copy and goes back one version. Then the publisher changes
# keys with the 24 words and the phone follows. Under a minute, touches
# only a temporary folder, needs no network.
#
#   sh scripts/lab/app-smoke.sh [path to the kibiina command]
set -eu

K="${1:-}"
if [ -z "$K" ]; then
  if command -v kibiina >/dev/null 2>&1; then K=kibiina
  elif [ -x target/debug/kibiina ]; then K=target/debug/kibiina
  else echo "no kibiina command found: build it first, or pass its path" >&2; exit 2; fi
fi
case "$K" in /*|kibiina) ;; *) K="$(pwd)/$K" ;; esac

T="$(mktemp -d)"
trap 'kill "${SERVER:-0}" 2>/dev/null || true; rm -rf "$T"' EXIT
mkdir -p "$T/shared" "$T/site"
# A throwaway passphrase for this run. It goes in on the first line.
PASS="$T/pass"
echo "six throwaway words for a test" > "$PASS"
a() { c="$1"; shift; "$K" "$c" "$@" --home "$T/a"; }
b() { c="$1"; shift; "$K" "$c" "$@" --home "$T/b"; }
say() { printf '\n== %s\n' "$*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }

say "the publisher makes a key (offline, in a file) and its spare on 24 words"
# The words are shown once. A person writes them on paper; here they go to a
# throwaway file in the temporary folder.
"$K" app key new "$T/publisher.key" < "$PASS" | tee "$T/made.txt"
words() { grep -E '^ *[0-9]+\. ' "$1" | grep -oE '[0-9]+\. +[a-z]+' | awk '{print $2}' | tr '\n' ' '; }
words "$T/made.txt" > "$T/paper"
cat "$PASS" "$T/paper" | "$K" app key check "$T/publisher.key"
FP="$("$K" app key show "$T/publisher.key" < "$PASS")"

say "A and B are in one circle"
a init farm --folder "$T/shared" --label "laptop" >/dev/null
a sync >/dev/null
REQ="$(b request --label "phone")"
INV="$(a invite "$(printf '%s' "$REQ" | tail -1)" --role writer --yes | tail -1)"
b join "$(printf '%s' "$INV" | tail -1)" --folder "$T/shared" >/dev/null

say "version 1 of a small app"
printf '<!doctype html><title>dairy</title><script src=app.js></script>\n' > "$T/site/index.html"
dd if=/dev/urandom of="$T/site/app.js" bs=1024 count=150 2>/dev/null
printf 'body{font:18px sans-serif}\n' > "$T/site/style.css"
"$K" app pack "$T/site" --app dairy --version 1 --key "$T/publisher.key" --out "$T/v1.kibapp" < "$PASS"
a app put "$T/v1.kibapp"
a sync >/dev/null
b sync >/dev/null

say "B installs it, trusting only the publisher's fingerprint"
if b app update --app dairy 2>&1; then fail "an update with no pin must be refused"; fi
b app update --app dairy --pin "$FP"
b app status

say "B serves it on loopback"
PORT=18787
"$K" app serve --app dairy --port "$PORT" --home "$T/b" >/dev/null 2>&1 &
SERVER=$!
sleep 1
if command -v curl >/dev/null 2>&1; then
  curl -fsS "http://127.0.0.1:$PORT/" | grep -q dairy || fail "the first page was not served"
  [ "$(curl -s -o /dev/null -w '%{http_code}' -H 'Host: evil.example' "http://127.0.0.1:$PORT/")" = 421 ] || fail "a wrong Host must be refused"
  [ "$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/pin")" = 404 ] || fail "a file outside the list must be 404"
fi

say "version 2 changes one file: only that file travels"
printf 'body{font:20px sans-serif}\n' > "$T/site/style.css"
"$K" app pack "$T/site" --app dairy --version 2 --key "$T/publisher.key" --out "$T/v2.kibapp" < "$PASS"
a app put "$T/v2.kibapp"
a sync >/dev/null
b sync >/dev/null
b app update --app dairy
if command -v curl >/dev/null 2>&1; then
  curl -fsS "http://127.0.0.1:$PORT/style.css" | grep -q 20px || fail "the update was not served"
fi

say "an older signed copy is refused"
if b app install "$T/v1.kibapp" 2>&1; then fail "an older release must be refused"; fi

say "someone else's key cannot publish, even with a higher number"
"$K" app key new "$T/stranger.key" < "$PASS" >/dev/null
"$K" app pack "$T/site" --app dairy --version 9 --key "$T/stranger.key" --out "$T/evil.kibapp" < "$PASS" >/dev/null
if b app install "$T/evil.kibapp" 2>&1; then fail "a stranger's release must be refused"; fi

say "B goes back one version, with no signal"
b app rollback --app dairy
if command -v curl >/dev/null 2>&1; then
  curl -fsS "http://127.0.0.1:$PORT/style.css" | grep -q 18px || fail "the step back was not served"
fi
b app status

say "the working key is stolen: the thief publishes a number nobody can pass"
"$K" app pack "$T/site" --app dairy --version 1000000 --key "$T/publisher.key" --out "$T/thief.kibapp" < "$PASS" >/dev/null
b app install "$T/thief.kibapp"

say "the publisher changes keys with the paper, and the phone follows by itself"
# The old passphrase, the new one, then the words.
cat "$PASS" "$PASS" "$T/paper" | "$K" app key change "$T/publisher.key" --last-good dairy=2 --out "$T/next.key" >/dev/null
printf 'body{font:22px sans-serif}\n' > "$T/site/style.css"
"$K" app pack "$T/site" --app dairy --version 3 --key "$T/next.key" --out "$T/v3.kibapp" < "$PASS" >/dev/null
a app put "$T/v3.kibapp"
a sync >/dev/null
b sync >/dev/null
b app update --app dairy
b app status
if command -v curl >/dev/null 2>&1; then
  curl -fsS "http://127.0.0.1:$PORT/style.css" | grep -q 22px || fail "the release of the new key was not served"
fi
if b app install "$T/thief.kibapp" 2>&1; then fail "the old key must be refused now"; fi

say "all good"
