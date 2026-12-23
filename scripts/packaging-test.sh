#!/usr/bin/env bash
# Test the install road end to end, the same way a device would use it:
# pack the command, install from the tarball, refuse a damaged copy, run the
# device check from the installed copy. CI runs this on every pull request.
#
#   ./scripts/packaging-test.sh                                 this machine's own target
#   KIBIINA_TARGET=x86_64-unknown-linux-musl ./scripts/packaging-test.sh
#
# Slow on a small machine (an optimised build with link-time optimisation).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
target="${KIBIINA_TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
version="0.0.0-packaging-test"

echo "== shell scripts parse and lint"
for f in scripts/install.sh scripts/bootstrap.sh scripts/device-smoke.sh scripts/package.sh scripts/packaging-test.sh scripts/hub-service.sh; do
  sh -n "$f" 2>/dev/null || bash -n "$f"
done
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck scripts/install.sh scripts/bootstrap.sh scripts/device-smoke.sh scripts/package.sh scripts/packaging-test.sh scripts/hub-service.sh
else
  echo "shellcheck is not installed: skipped"
fi

echo "== pack"
./scripts/package.sh --target "$target" --out "$work/dist" --version "$version"
tarball="$work/dist/kibiina-$version-$target.tar.gz"
test -f "$tarball"
test -f "$tarball.sha256"

echo "== packing the same build twice gives the same bytes (tar and gzip are deterministic)"
./scripts/package.sh --target "$target" --out "$work/dist2" --version "$version" >/dev/null
if cmp -s "$tarball" "$work/dist2/kibiina-$version-$target.tar.gz"; then
  echo "identical"
else
  echo "FAIL: packing is not deterministic" >&2
  exit 1
fi

echo "== install from the file, checked by its checksum"
want="$(cut -d ' ' -f 1 "$tarball.sha256")"
sh scripts/install.sh --file "$tarball" --sha256 "$want" --dir "$work/bin"
"$work/bin/kibiina" --version | grep -q '^kibiina '
test -x "$work/bin/kibiina-device-check"

echo "== the lab kit in the tarball runs from where it was unpacked"
mkdir "$work/unpacked"
tar -xzf "$tarball" -C "$work/unpacked"
unpacked="$work/unpacked/kibiina-$version-$target"
sh scripts/lab/lab-kit-test.sh "$unpacked/kibiina" "$unpacked/lab"

echo "== the hub service file, written from the tarball without touching this machine"
DESTDIR="$work/root" sh "$unpacked/kibiina-hub-service" install \
  --address hub.example --expect 1a2b-3c4d-5e6f-7081 >/dev/null
unit="$work/root/etc/systemd/system/kibiina-hub.service"
test -x "$work/root/usr/local/bin/kibiina"
grep -q '^ExecStart=/usr/local/bin/kibiina --home /var/lib/kibiina-hub hub --public --address hub.example --listen 0.0.0.0:8787 --expect 1a2b-3c4d-5e6f-7081 --no-line$' "$unit"
grep -q '^User=kibiina-hub$' "$unit"
if command -v systemd-analyze >/dev/null 2>&1; then
  # The unit's command and user do not exist on this machine, which is not a fault in it.
  sed -e "s|^ExecStart=/usr/local/bin/kibiina |ExecStart=$work/root/usr/local/bin/kibiina |" \
    -e '/^User=/d' -e '/^Group=/d' "$unit" >"$work/kibiina-hub-check.service"
  systemd-analyze verify "$work/kibiina-hub-check.service" 2>"$work/verify" || { cat "$work/verify" >&2; exit 1; }
  if grep -i 'kibiina-hub-check' "$work/verify"; then
    echo "FAIL: systemd does not like the unit" >&2
    exit 1
  fi
fi
# The command line in the file starts a real hub.
words="$(sed -n 's/^ExecStart=[^ ]* //p' "$unit" | sed "s|/var/lib/kibiina-hub|$work/hubhome|; s|0.0.0.0:8787|127.0.0.1:0|")"
# shellcheck disable=SC2086
"$work/root/usr/local/bin/kibiina" $words >"$work/hub.log" 2>&1 &
hub_pid=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
  grep -q 'open internet' "$work/hub.log" && break
  sleep 1
done
grep -q 'open internet' "$work/hub.log" || { cat "$work/hub.log" >&2; kill "$hub_pid" 2>/dev/null; exit 1; }
# Asking for the line binds nothing, so it needs the port in the words.
asked="$(printf '%s' "$words" | sed 's|127.0.0.1:0|127.0.0.1:8787|')"
# shellcheck disable=SC2086
line="$("$work/root/usr/local/bin/kibiina" $asked --show-line)" || { kill "$hub_pid" 2>/dev/null; exit 1; }
kill "$hub_pid"
case "$line" in
  khub://*@hub.example:*) ;;
  *) echo "FAIL: the line was not shown" >&2; exit 1 ;;
esac
secret="${line#*:*:}"
if grep -q "${secret%@*}" "$work/hub.log"; then
  echo "FAIL: the link secret went to the hub's log" >&2
  exit 1
fi
# The single quotes are the point: these words must arrive unexpanded.
# shellcheck disable=SC2016
for bad in 'x$(id)' 'a b' '-x' 'a;b' 'a]b;c' 'a%h' 'a"b' 'a\b' 'a
ExecStartPre=/bin/true'; do
  if DESTDIR="$work/root2" sh "$unpacked/kibiina-hub-service" install --address "$bad" --expect 1a2b3c4d5e6f7081 2>/dev/null; then
    echo "FAIL: $bad went into a service file" >&2
    exit 1
  fi
done
if DESTDIR="$work/root2" sh "$unpacked/kibiina-hub-service" install --address hub.example 2>/dev/null; then
  echo "FAIL: a hub with no owner was installed" >&2
  exit 1
fi
DESTDIR="$work/root" sh "$unpacked/kibiina-hub-service" uninstall >/dev/null
test ! -e "$unit"

echo "== a wrong checksum is refused"
if sh scripts/install.sh --file "$tarball" --sha256 "$(printf '0%.0s' $(seq 1 64))" --dir "$work/bin2" 2>"$work/err"; then
  echo "FAIL: a wrong checksum was accepted" >&2
  exit 1
fi
grep -q "does not match" "$work/err"
test ! -e "$work/bin2/kibiina"

echo "== a damaged file is refused"
cp "$tarball" "$work/damaged.tar.gz"
printf 'x' >> "$work/damaged.tar.gz"
if sh scripts/install.sh --file "$work/damaged.tar.gz" --sha256 "$want" --dir "$work/bin3" 2>/dev/null; then
  echo "FAIL: a damaged file was accepted" >&2
  exit 1
fi

echo "== a 32-bit Android phone is told to build from source"
mkdir "$work/fake-uname"
cat > "$work/fake-uname/uname" <<'FAKE'
#!/bin/sh
case "$1" in
  -s) echo Linux ;;
  -m) echo armv8l ;;
  -o) echo Android ;;
  *) echo Linux ;;
esac
FAKE
chmod 755 "$work/fake-uname/uname"
if PATH="$work/fake-uname:$PATH" sh scripts/install.sh --file "$tarball" --dir "$work/bin5" 2>"$work/err"; then
  echo "FAIL: a 32-bit phone was given a 64-bit file" >&2
  exit 1
fi
grep -q "docs/ANDROID.md" "$work/err"
test ! -e "$work/bin5/kibiina"

echo "== an installer that does not know its repository says so"
if sh scripts/install.sh --dir "$work/bin4" 2>"$work/err"; then
  echo "FAIL: installed with no source" >&2
  exit 1
fi
grep -q "KIBIINA_REPO" "$work/err"

echo "== the bootstrap plans its steps without changing anything"
HOME="$work/boot-home" sh scripts/bootstrap.sh --dry-run --from-source >"$work/boot.out" </dev/null
grep -q "dry run" "$work/boot.out"
grep -q "would run: cargo install --locked" "$work/boot.out"
test ! -e "$work/boot-home/.local/bin/kibiina"
echo "== the bootstrap piped in with no repository says what to set"
if (cd "$work" && HOME="$work/boot-home" sh <"$root/scripts/bootstrap.sh" 2>"$work/err"); then
  echo "FAIL: the bootstrap ran with no idea where to fetch from" >&2
  exit 1
fi
grep -q "KIBIINA_REPO" "$work/err"

case "$target" in
  *-linux-musl)
    echo "== the Linux build is static"
    if command -v ldd >/dev/null 2>&1 && ! ldd "$work/bin/kibiina" 2>&1 | grep -qi 'not a dynamic\|statically linked'; then
      echo "FAIL: the musl build depends on shared libraries" >&2
      ldd "$work/bin/kibiina" >&2 || true
      exit 1
    fi
    ;;
esac

echo "== the installed command passes the device check"
KIBIINA_BIN="$work/bin/kibiina" KIBIINA_SMOKE_RECORDS=50 sh "$work/bin/kibiina-device-check"

echo "packaging test passed"
