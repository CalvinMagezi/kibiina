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
for f in scripts/install.sh scripts/bootstrap.sh scripts/device-smoke.sh scripts/package.sh scripts/packaging-test.sh; do
  sh -n "$f" 2>/dev/null || bash -n "$f"
done
if command -v shellcheck >/dev/null 2>&1; then
  shellcheck scripts/install.sh scripts/bootstrap.sh scripts/device-smoke.sh scripts/package.sh scripts/packaging-test.sh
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
