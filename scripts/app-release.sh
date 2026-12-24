#!/usr/bin/env bash
# Sign the app's builds for one release, on the publisher's own offline machine (ADR-0057,
# docs/app/UPDATES.md). Nothing here sends anything anywhere.
#
#   scripts/app-release.sh --files <downloads of the draft release> --key <publisher.key> \
#       --keystore <android release keystore> --alias <key alias> --out <new folder>
#
# Needs: the `kibiina` command built from the same commit (KIBIINA), and Android's build tools
# (ANDROID_HOME). Asks for the key passphrase once per kind of device, and the keystore's once.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
files="" key="" keystore="" alias="" out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --files) files="${2:?}"; shift 2 ;;
    --key) key="${2:?}"; shift 2 ;;
    --keystore) keystore="${2:?}"; shift 2 ;;
    --alias) alias="${2:?}"; shift 2 ;;
    --out) out="${2:?}"; shift 2 ;;
    *) echo "app-release.sh: unknown option $1" >&2; exit 64 ;;
  esac
done
for need in files key keystore alias out; do
  [ -n "${!need}" ] || { echo "app-release.sh: give --$need" >&2; exit 64; }
done
[ ! -e "$out" ] || { echo "app-release.sh: $out exists already" >&2; exit 64; }

kibiina="${KIBIINA:-kibiina}"
command -v "$kibiina" >/dev/null || { echo "app-release.sh: set KIBIINA to the kibiina command" >&2; exit 69; }
tools="$(find "${ANDROID_HOME:?set ANDROID_HOME}/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -1)"
sum=(sha256sum)
command -v sha256sum >/dev/null || sum=(shasum -a 256)

pin="$(grep -v '^[[:space:]]*#' "$root/release/publisher.pin" | grep -v '^[[:space:]]*$' | head -n 1 || true)"
[ -n "$pin" ] || { echo "app-release.sh: record the publisher in release/publisher.pin first" >&2; exit 65; }

echo "== Checking the downloads"
(cd "$files" && for list in SHA256SUMS-android SHA256SUMS-windows SHA256SUMS-macos; do
  "${sum[@]}" -c "$list"
done)

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$out" "$work/android" "$work/windows" "$work/macos_apple_chip" "$work/macos_intel"

echo "== Signing the Android app"
"$tools/apksigner" sign --ks "$keystore" --ks-key-alias "$alias" --min-sdk-version 26 \
  --out "$work/android/kibiina.apk" "$files/kibiina-unsigned.apk"
"$tools/apksigner" verify --print-certs "$work/android/kibiina.apk"
build="$("$tools/aapt2" dump badging "$work/android/kibiina.apk" | sed -n "s/^package: name='org\.kibiina\.app' versionCode='\([0-9]*\)'.*/\1/p")"
[ -n "$build" ] || { echo "app-release.sh: the APK is not org.kibiina.app with a build number" >&2; exit 65; }
echo "Build $build"

cp "$files/kibiina-app.exe" "$work/windows/"
tar -C "$work/macos_apple_chip" -xf "$files/Kibiina-apple-chip.app.tar"
tar -C "$work/macos_intel" -xf "$files/Kibiina-intel.app.tar"

# The desktop programs must be the same build as the APK, or a computer would be told it
# updated when it did not.
for program in "$work/windows/kibiina-app.exe" \
  "$work/macos_apple_chip/Kibiina.app/Contents/MacOS/kibiina-app" \
  "$work/macos_intel/Kibiina.app/Contents/MacOS/kibiina-app"; do
  LC_ALL=C grep -aqF "kibiina-build=$build;" "$program" ||
    { echo "app-release.sh: ${program#"$work/"} is not build $build. Download the whole draft release again." >&2; exit 65; }
done

# pack <folder> <release name> <entry>
pack() {
  local file="$out/$2-$build.kibapp"
  "$kibiina" app pack "$1" --app "$2" --version "$build" --entry "$3" --key "$key" --out "$file"
  # What a phone would do: take it only from the publisher every build was made with. A key that
  # names witnesses stops here until they approve (docs/APP_DELIVERY.md).
  KIBIINA_HOME="$work/check-$2" "$kibiina" app install "$file" --pin "$pin" >/dev/null ||
    { echo "app-release.sh: $file is not from the publisher in release/publisher.pin" >&2; exit 65; }
}
echo "== Signing the updates"
pack "$work/android" kibiina-android kibiina.apk
pack "$work/windows" kibiina-windows-x86-64 kibiina-app.exe
pack "$work/macos_apple_chip" kibiina-macos-apple-chip Kibiina.app/Contents/MacOS/kibiina-app
pack "$work/macos_intel" kibiina-macos-intel Kibiina.app/Contents/MacOS/kibiina-app

cp "$work/android/kibiina.apk" "$out/Kibiina.apk"
cp "$files/kibiina-app.exe" "$out/Kibiina-setup.exe"
cp "$files/kibiina-app.exe" "$out/Kibiina-portable.exe"
cp "$files/Kibiina-apple-chip.dmg" "$files/Kibiina-intel.dmg" "$out/"

python3 -I "$root/scripts/download-page.py" --files "$out" --build "$build" --publisher "$pin"
(cd "$out" && "${sum[@]}" ./*.apk ./*.exe ./*.dmg ./*.kibapp >SHA256SUMS)

cat <<DONE

Signed. In $out: the downloads, the update files (.kibapp), index.html and SHA256SUMS.
Next, when you are back online:
  gh release upload app-v$build "$out"/* && gh release edit app-v$build --draft=false
The page works from any web host, a USB stick or a folder shared over the local network.
DONE
