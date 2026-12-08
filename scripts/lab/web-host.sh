#!/bin/sh
# Host the browser app and its shared place from this machine, on one origin, and
# open a way in from a phone with no cable and nothing installed on the phone.
# Read docs/LAB-RUN-2.md first (the diagnosis, the demo script and what to expect).
#
#   sh scripts/lab/web-host.sh [--port 8787] [--tunnel auto|tailscale|cloudflared|none]
#                              [--keep-token] [--dir <state folder>]
#
# What it does:
#   1. Makes sure the app is built (scripts/build-web.sh, needs the wasm tools).
#   2. Makes a random token and keeps it in a file only you can read.
#   3. Starts tools/blind-server.mjs with --site: the app at / and the sealed
#      shared place at /store/, on one origin (G-273). The token goes in the
#      environment, never on a command line.
#   4. Opens a tunnel so the phone gets an https address. https is what lets the
#      phone keep the app offline and install it (G-120). The tunnel only carries
#      sealed records and the app's own files.
#   5. Prints one link for this machine and one for the phone.
#
# The link holds the token after the #, which a browser never sends to a server.
# Treat it like a key to the shared place: it cannot read a record (they are sealed
# for the circle's devices), but it can fill the place or hide records. A new token
# is made on every run unless you pass --keep-token, so a link shown on camera is dead
# by the next run. Ctrl-C stops everything.
#
# The state (token, stored bytes) lives in $KIBIINA_LAB_WEB (default ~/.kibiina-lab-web).
# It is a throwaway circle's place: delete the folder when you are done.
set -u

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
port=8787
tunnel=auto
keep=0
state="${KIBIINA_LAB_WEB:-$HOME/.kibiina-lab-web}"

while [ $# -gt 0 ]; do
  case "$1" in
    --port) port="${2:?--port needs a number}"; shift 2 ;;
    --tunnel) tunnel="${2:?--tunnel needs auto, tailscale, cloudflared or none}"; shift 2 ;;
    --keep-token) keep=1; shift ;;
    --dir) state="${2:?--dir needs a folder}"; shift 2 ;;
    -h|--help) sed -n '2,29p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1 (try --help)" >&2; exit 64 ;;
  esac
done
case "$port" in ''|*[!0-9]*) echo "--port must be a number" >&2; exit 64 ;; esac
case "$tunnel" in auto|tailscale|cloudflared|none) ;; *) echo "--tunnel must be auto, tailscale, cloudflared or none" >&2; exit 64 ;; esac

command -v node >/dev/null 2>&1 || { echo "node is needed (the shared place is a small Node program)" >&2; exit 69; }

dist="$repo/examples/ledger-pwa/dist"
if [ ! -f "$dist/release.json" ]; then
  echo "== building the app (needs the wasm tools, see scripts/build-web.sh)"
  (cd "$repo" && ./scripts/build-web.sh) || { echo "the build failed. Fix it or copy a built dist/ into $dist" >&2; exit 70; }
fi

umask 077
mkdir -p "$state/store"
chmod 700 "$state"
tokenfile="$state/token"
if [ "$keep" = 1 ] && [ -s "$tokenfile" ]; then
  :
else
  node -e 'process.stdout.write(require("crypto").randomBytes(32).toString("base64url"))' > "$tokenfile"
fi
chmod 600 "$tokenfile"
token="$(cat "$tokenfile")"

pids=""
cleanup() {
  for p in $pids; do kill "$p" 2>/dev/null; done
  echo
  echo "stopped. The sealed records stay in $state/store (delete it when the throwaway circle is done)."
}
trap 'cleanup; exit 0' INT TERM

KIBIINA_STORE_TOKEN="$token" node "$repo/tools/blind-server.mjs" --dir "$state/store" --port "$port" --site "$dist" 2>"$state/host.log" &
pids="$pids $!"
i=0
until curl -fsS "http://127.0.0.1:$port/" >/dev/null 2>&1; do
  i=$((i + 1))
  [ "$i" -gt 50 ] && { echo "the host did not start. See $state/host.log" >&2; cat "$state/host.log" >&2; cleanup; exit 70; }
  sleep 0.2
done

frag="#store=%2Fstore&token=$token"
public=""

try_tailscale() {
  command -v tailscale >/dev/null 2>&1 || return 1
  name="$(tailscale status --json 2>/dev/null | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{console.log(String(JSON.parse(s).Self.DNSName).replace(/\.$/,""))}catch{}})')"
  [ -n "$name" ] || return 1
  tailscale funnel "$port" >"$state/tunnel.log" 2>&1 &
  pids="$pids $!"
  public="https://$name"
  return 0
}

try_cloudflared() {
  command -v cloudflared >/dev/null 2>&1 || return 1
  cloudflared tunnel --no-autoupdate --url "http://127.0.0.1:$port" >"$state/tunnel.log" 2>&1 &
  pids="$pids $!"
  j=0
  while [ "$j" -lt 60 ]; do
    u="$(grep -o 'https://[a-z0-9-]*\.trycloudflare\.com' "$state/tunnel.log" 2>/dev/null | head -n 1)"
    [ -n "$u" ] && { public="$u"; return 0; }
    j=$((j + 1)); sleep 0.5
  done
  return 1
}

case "$tunnel" in
  tailscale) try_tailscale || echo "tailscale did not give a name. Is it installed, signed in, with Funnel allowed? See $state/tunnel.log" >&2 ;;
  cloudflared) try_cloudflared || echo "cloudflared did not give an address. See $state/tunnel.log" >&2 ;;
  auto) try_tailscale || try_cloudflared || true ;;
  none) ;;
esac

echo
echo "On this machine (the circle's keeper):"
echo "  http://localhost:$port/$frag"
if [ -n "$public" ]; then
  echo
  echo "On the phone (open it in Chrome, then Install):"
  echo "  $public/$frag"
  command -v pbcopy >/dev/null 2>&1 && printf '%s' "$public/$frag" | pbcopy && echo "  (copied to the clipboard: paste it into a chat to yourself)"
  if command -v qrencode >/dev/null 2>&1; then
    echo
    qrencode -t ANSIUTF8 "$public/$frag"
  fi
  echo
  echo "Keep this window open. If it stops, the phone cannot sync until you start it again."
  case "$public" in
    *trycloudflare.com) echo "This address is new every run. A phone that opened an earlier one holds its circle under that old address, not this one (G-275). Do not restart during a demo." ;;
  esac
else
  echo
  echo "No tunnel, so only this machine can reach it. Install cloudflared (brew install cloudflared)"
  echo "or Tailscale with Funnel, then run again. See docs/LAB-RUN-2.md, section 'The way in'."
fi
echo
wait
