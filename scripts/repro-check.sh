#!/usr/bin/env bash
# Build the command twice from the same commit, in two folders with different names
# and lengths, and compare the bytes. A release must not depend on where it was
# built. Run by the release workflow (a dry run and every tag), and by anyone:
#
#   ./scripts/repro-check.sh                       this machine's own target
#   ./scripts/repro-check.sh --target x86_64-unknown-linux-musl
#
# To check a release on your own machine, check out its tag and give the version and
# the release's SHA256SUMS (or just the checksum of your target's tarball):
#
#   ./scripts/repro-check.sh --target x86_64-unknown-linux-musl --version 0.0.0-lab.1 --expect SHA256SUMS
#
# The two builds share the cargo download cache (CARGO_HOME) but nothing else. Without
# --expect this says nothing about another machine. With rustup, the compiler named in
# release/rust-version is used, as the release does.
# The scratch folders go under $TMPDIR and are removed at the end. A build takes
# minutes on a small machine and a few GB of disk each.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target=""
version="0.0.0-repro"
expect=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) target="${2:?--target needs a value}"; shift 2 ;;
    --version) version="${2:?--version needs a value}"; shift 2 ;;
    --expect) expect="${2:?--expect needs a checksum or a SHA256SUMS file}"; shift 2 ;;
    -h | --help) sed -n '2,19p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "repro-check: unknown option $1" >&2; exit 64 ;;
  esac
done
if [ -z "${RUSTUP_TOOLCHAIN:-}" ] && [ -f "$root/release/rust-version" ] && command -v rustup >/dev/null 2>&1; then
  RUSTUP_TOOLCHAIN="$(cat "$root/release/rust-version")"
  export RUSTUP_TOOLCHAIN
fi
[ -n "$target" ] || target="$(rustc -vV | sed -n 's/^host: //p')"
# What to compare with is read now, before an hour of building.
if [ -n "$expect" ]; then
  if [ -f "$expect" ]; then
    expect="$(awk -v n="kibiina-$version-$target.tar.gz" '$2 == n { print $1 }' "$expect")"
  fi
  case "$expect" in
    *[!0-9a-f]* | "") echo "repro-check: no checksum for kibiina-$version-$target.tar.gz in --expect" >&2; exit 64 ;;
  esac
fi

git -C "$root" diff --quiet HEAD -- || { echo "repro-check: the working tree has changes; commit or stash them (the builds use the last commit)" >&2; exit 1; }

work="$(mktemp -d "${TMPDIR:-/tmp}/kibiina-repro.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/a" "$work/second-build-in-a-longer-folder-name"
dir_a="$work/a/src"
dir_b="$work/second-build-in-a-longer-folder-name/checkout"
git clone -q --no-hardlinks "$root" "$dir_a"
git clone -q --no-hardlinks "$root" "$dir_b"
head="$(git -C "$root" rev-parse HEAD)"
git -C "$dir_a" checkout -q "$head"
git -C "$dir_b" checkout -q "$head"

for d in "$dir_a" "$dir_b"; do
  echo "== build in $d"
  (cd "$d" && ./scripts/package.sh --target "$target" --version "$version" --out "$d/out" >/dev/null)
done

name="kibiina-$version-$target"
sum_a="$(sha256sum "$dir_a/out/$name.tar.gz" | cut -d ' ' -f 1)"
sum_b="$(sha256sum "$dir_b/out/$name.tar.gz" | cut -d ' ' -f 1)"
echo "first : $sum_a"
echo "second: $sum_b"
echo "compiler: $(cd "$dir_a" && rustc -V)"
if [ "$sum_a" = "$sum_b" ]; then
  echo "repro-check: the same bytes from two folders"
  if [ -n "$expect" ] && [ "$sum_a" != "$expect" ]; then
    echo "repro-check: DIFFERENT from the other build, which is $expect" >&2
    exit 1
  fi
  [ -z "$expect" ] || echo "repro-check: the same bytes as the other build"
  exit 0
fi

mkdir -p "$work/xa" "$work/xb"
tar -xzf "$dir_a/out/$name.tar.gz" -C "$work/xa"
tar -xzf "$dir_b/out/$name.tar.gz" -C "$work/xb"
echo "repro-check: DIFFERENT. Files that differ:" >&2
diff -rq "$work/xa" "$work/xb" >&2 || true
cmp -l "$work/xa/$name/kibiina" "$work/xb/$name/kibiina" 2>/dev/null | wc -l | xargs echo "bytes that differ in the command:" >&2
exit 1
