#!/usr/bin/env bash
# Build the desktop app and pack it as a person would download it.
#
#   apps/desktop/package.sh --target aarch64-apple-darwin --out dist/app
#   apps/desktop/package.sh --target x86_64-apple-darwin --out dist/app
#   apps/desktop/package.sh --target x86_64-pc-windows-msvc --out dist/app
#
# On a Mac: Kibiina.app in a disk image, signed only for itself (no identity).
# On Windows: kibiina-app.exe with the C runtime inside and the licences.
# The Windows file installs itself when its name holds "setup" (ADR-0057).
# With KIBIINA_BUILD_NUMBER set the build knows its number and can update itself.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
target=""
out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) target="${2:?--target needs a value}"; shift 2 ;;
    --out) out="${2:?--out needs a folder}"; shift 2 ;;
    *) echo "package.sh: unknown option $1" >&2; exit 64 ;;
  esac
done
[ -n "$target" ] && [ -n "$out" ] || { echo "package.sh: give --target and --out" >&2; exit 64; }
mkdir -p "$out"
out="$(cd "$out" && pwd)"

export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
case "$target" in
  *-apple-darwin) export MACOSX_DEPLOYMENT_TARGET=11.0 ;;
  # No Visual C++ runtime to install on an old machine.
  *-windows-msvc) export RUSTFLAGS="$RUSTFLAGS -C target-feature=+crt-static" ;;
esac

cargo build --manifest-path "$here/Cargo.toml" --release --locked --target "$target" -p kibiina-app
built="$here/target/$target/release"

python="$(command -v python3 || command -v python)"
notices="$(mktemp -d)/THIRD-PARTY-NOTICES.txt"
"$python" -I "$root/scripts/notices.py" --manifest "$here/Cargo.toml" --package kibiina-app \
  --target "$target" --out "$notices"

case "$target" in
  *-apple-darwin)
    version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$here/Cargo.toml" | head -n 1)"
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    app="$stage/Kibiina.app/Contents"
    mkdir -p "$app/MacOS"
    cp "$built/kibiina-app" "$app/MacOS/kibiina-app"
    cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$notices" "$stage/"
    ln -s /Applications "$stage/Applications"
    # LSUIElement: in the menu bar, not the Dock.
    cat >"$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>kibiina-app</string>
<key>CFBundleIdentifier</key><string>org.kibiina.app</string>
<key>CFBundleName</key><string>Kibiina</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>${KIBIINA_BUILD_NUMBER:-0}</string>
<key>LSUIElement</key><true/>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSLocalNetworkUsageDescription</key><string>Kibiina looks for your other devices and your keeper on this network.</string>
</dict></plist>
PLIST
    codesign --force --sign - "$stage/Kibiina.app"
    chip=intel
    case "$target" in aarch64-*) chip=apple-chip ;; esac
    hdiutil create -quiet -ov -format UDZO -volname Kibiina -srcfolder "$stage" "$out/Kibiina-$chip.dmg"
    ls -l "$out/Kibiina-$chip.dmg"
    ;;
  *-windows-msvc)
    cp "$built/kibiina-app.exe" "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$notices" "$out/"
    ls -l "$out"
    ;;
  *) echo "package.sh: the desktop app ships for macOS and Windows only" >&2; exit 64 ;;
esac
