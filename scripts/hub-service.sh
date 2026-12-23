#!/bin/sh
# Run a Kibiina hub as a service on a small Linux machine with a public address
# (docs/HUB.md, "A hub on the internet"). The hub only ever holds sealed files.
#
#   sudo sh hub-service.sh install --address hub.example --expect 1a2b-3c4d-5e6f-7081
#   sudo sh hub-service.sh line         # the line your devices link with
#   sudo sh hub-service.sh uninstall    # stops it, keeps the sealed files
#
# Options:
#   --address A      the name or address your devices reach this machine at.
#                    May be given up to four times.
#   --expect NUMBER  the number `kibiina status` shows on your own device. Only
#                    that device can become the hub's owner. Needed the first time.
#   --owner KEY      the same with all 64 digits.
#   --port N         TCP port (default 8787).
#   --max-bytes N    the most the hub stores (default 1 GiB).
#   --name NAME      a second hub on the same machine, for another circle: give
#                    each its own name and port.
#   --bin FILE       the kibiina command to install (default: the one beside this
#                    script, else the one on the PATH).
#   --purge          with uninstall: delete the sealed files and keys too.
#
# DESTDIR=<folder> writes the files under that folder and touches nothing else
# (no user, no systemd). Used by the tests, and to read the unit before trusting it.
set -eu

say() { printf '%s\n' "$*"; }
die() { printf 'hub-service: %s\n' "$*" >&2; exit 1; }
usage() { sed -n '2,29p' "$0" | sed 's/^# \{0,1\}//'; }

# Every value ends up in a service file, so each is held to the few characters
# it can need: nothing that systemd or a shell reads as more than text.
only() { # value, allowed characters, what
  case "$1" in
    "" | -*) die "$3 is empty or starts with a dash" ;;
    *[!$2]*) die "$3 has a character it cannot have: $1" ;;
  esac
}

[ $# -gt 0 ] || { usage; exit 64; }
action="$1"
shift
case "$action" in
  install | line | uninstall) ;;
  -h | --help) usage; exit 0 ;;
  *) die "unknown action $action (try --help)" ;;
esac

addresses=""
count=0
expect=""
owner=""
port=8787
max_bytes=""
name=""
bin=""
purge=0
while [ $# -gt 0 ]; do
  case "$1" in
    --address)
      [ $# -ge 2 ] || die "--address needs a value"
      # A ] comes first in the set and a - last, or they are not read as themselves.
      only "$2" ']A-Za-z0-9.:_[-' "--address"
      addresses="$addresses --address $2"
      count=$((count + 1))
      shift 2 ;;
    --expect) [ $# -ge 2 ] || die "--expect needs a value"; only "$2" '0-9a-fA-F-' "--expect"; expect="$2"; shift 2 ;;
    --owner) [ $# -ge 2 ] || die "--owner needs a value"; only "$2" '0-9a-fA-F' "--owner"; owner="$2"; shift 2 ;;
    --port) [ $# -ge 2 ] || die "--port needs a value"; only "$2" '0-9' "--port"; port="$2"; shift 2 ;;
    --max-bytes) [ $# -ge 2 ] || die "--max-bytes needs a value"; only "$2" '0-9' "--max-bytes"; max_bytes="$2"; shift 2 ;;
    --name) [ $# -ge 2 ] || die "--name needs a value"; only "$2" 'a-z0-9-' "--name"; name="$2"; shift 2 ;;
    --bin) [ $# -ge 2 ] || die "--bin needs a file"; bin="$2"; shift 2 ;;
    --purge) purge=1; shift ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option $1 (try --help)" ;;
  esac
done

destdir="${DESTDIR:-}"
service="kibiina-hub${name:+-$name}"
unit="$destdir/etc/systemd/system/$service.service"
state="/var/lib/$service"
command_path="/usr/local/bin/kibiina"

if [ -z "$destdir" ]; then
  [ "$(id -u)" = 0 ] || die "run this with sudo: it adds a user and a service"
  command -v systemctl >/dev/null 2>&1 || die "this machine has no systemd. Run 'kibiina hub --public ...' under your own service manager (docs/HUB.md)"
fi

show_line() {
  [ -f "$unit" ] || die "no hub called $service is installed here"
  # The same settings the service runs with. Each word was checked when the
  # unit was written; set -f keeps [ ] in an address from matching file names.
  set -f
  # shellcheck disable=SC2046
  set -- $(sed -n 's/^ExecStart=[^ ]* //p' "$unit")
  set +f
  runuser -u "$service" -- "$command_path" "$@" --show-line
}

case "$action" in
  line)
    [ -z "$destdir" ] || die "line needs the real service, not DESTDIR"
    show_line
    exit 0 ;;
  uninstall)
    if [ -z "$destdir" ]; then
      systemctl disable --now "$service" 2>/dev/null || true
    fi
    rm -f "$unit"
    if [ -z "$destdir" ]; then
      systemctl daemon-reload
      if [ "$purge" = 1 ]; then
        rm -rf "$state"
        userdel "$service" 2>/dev/null || true
        say "Removed $service with its sealed files and keys."
      else
        say "Stopped and removed $service. Its sealed files and keys are still in $state."
      fi
    fi
    exit 0 ;;
esac

[ "$count" -ge 1 ] || die "install needs --address, the name or address your devices reach this machine at"
[ "$count" -le 4 ] || die "--address may be given 4 times at most"
if [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then die "--port needs a number from 1 to 65535"; fi
if [ -z "$expect$owner" ] && [ ! -f "$destdir$state/hub.roster" ]; then
  die "the first install needs --expect with the number 'kibiina status' shows on your own device"
fi

if [ -z "$bin" ]; then
  here="$(dirname "$0")"
  if [ -x "$here/kibiina" ]; then
    bin="$here/kibiina"
  else
    bin="$(command -v kibiina || true)"
  fi
fi
if [ -z "$bin" ] || [ ! -x "$bin" ]; then die "no kibiina command found. Say where it is with --bin"; fi

args="--home $state hub --public$addresses --listen 0.0.0.0:$port"
[ -z "$expect" ] || args="$args --expect $expect"
[ -z "$owner" ] || args="$args --owner $owner"
[ -z "$max_bytes" ] || args="$args --max-bytes $max_bytes"
args="$args --no-line"

mkdir -p "$destdir/usr/local/bin" "$(dirname "$unit")"
if [ "$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")" != "$destdir$command_path" ]; then
  # Beside, then renamed: a hub that is running keeps the old file open.
  cp "$bin" "$destdir$command_path.new"
  chmod 755 "$destdir$command_path.new"
  mv "$destdir$command_path.new" "$destdir$command_path"
fi

if [ -z "$destdir" ] && ! id "$service" >/dev/null 2>&1; then
  useradd --system --no-create-home --home-dir "$state" --shell /usr/sbin/nologin "$service"
fi

# The settings below take everything from the hub that it does not need. It
# reads and writes its own folder, and talks over the network. Nothing else.
cat >"$unit" <<UNIT
[Unit]
Description=Kibiina hub ($service)
After=network-online.target
Wants=network-online.target

[Service]
User=$service
Group=$service
ExecStart=$command_path $args
Restart=on-failure
RestartSec=5
StateDirectory=$service
StateDirectoryMode=0700
UMask=0077
NoNewPrivileges=yes
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectClock=yes
ProtectHostname=yes
ProtectKernelLogs=yes
ProtectKernelModules=yes
ProtectKernelTunables=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
RestrictRealtime=yes
RestrictSUIDSGID=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
SystemCallArchitectures=native
SystemCallFilter=@system-service
LimitNOFILE=4096
TasksMax=512
MemoryMax=256M

[Install]
WantedBy=multi-user.target
UNIT
chmod 644 "$unit"

if [ -n "$destdir" ]; then
  say "Wrote $unit"
  exit 0
fi

systemctl daemon-reload
systemctl enable "$service" >/dev/null 2>&1
systemctl restart "$service"
tries=0
until line="$(show_line 2>/dev/null)"; do
  tries=$((tries + 1))
  [ "$tries" -lt 10 ] || die "the hub did not start. See: journalctl -u $service"
  sleep 1
done
sleep 1
systemctl is-active --quiet "$service" || die "the hub stopped. See: journalctl -u $service"

say "The hub is running as $service."
say "Open TCP port $port in this machine's firewall and at your provider."
say "On your own device first, then the others, run:"
say "  kibiina link $line"
say "The line holds a secret. Send it only to people you trust."
