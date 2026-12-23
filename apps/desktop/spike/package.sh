#!/usr/bin/env bash
# Build the four spike programs and weigh them as a person would download them.
#   macOS: a .app in a compressed disk image, one per chip and one universal.
#   Windows: an NSIS installer (LZMA), with the C runtime built in.
# Writes the programs to out/bin and prints "SIZE" lines.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
mkdir -p out/bin

build() { # target
  local t=$1
  cargo build --release --target "$t" -p spike-slint -p spike-page -p spike-egui
  local dir="target/$t/release" ext=""
  case $t in *windows*) ext=.exe ;; esac
  mkdir -p "out/$t"
  for b in spike-slint spike-page spike-egui; do cp "$dir/$b$ext" "out/$t/$b$ext"; done
  mv "out/$t/spike-egui$ext" "out/$t/spike-egui-glow$ext"
  cargo build --release --target "$t" -p spike-egui --no-default-features --features wgpu
  cp "$dir/spike-egui$ext" "out/$t/spike-egui-wgpu$ext"
}

bytes() { wc -c <"$1" | tr -d ' '; }

app_dmg() { # label name binary
  local root="out/dmg/$1-$2"
  mkdir -p "$root/Kibiina.app/Contents/MacOS"
  cp "$3" "$root/Kibiina.app/Contents/MacOS/kibiina-app"
  cat >"$root/Kibiina.app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>kibiina-app</string>
<key>CFBundleIdentifier</key><string>org.example.kibiina.spike</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
<key>LSMinimumSystemVersion</key><string>11.0</string>
</dict></plist>
PLIST
  codesign --force --sign - "$root/Kibiina.app" >/dev/null 2>&1
  hdiutil create -quiet -ov -format UDZO -srcfolder "$root" "$root.dmg"
  echo "SIZE | $1 | $2 | program $(bytes "$3") | download $(bytes "$root.dmg") |"
}

case "$(uname -s)" in
Darwin)
  export MACOSX_DEPLOYMENT_TARGET=11.0
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  build aarch64-apple-darwin
  build x86_64-apple-darwin
  for n in spike-slint spike-page spike-egui-glow spike-egui-wgpu; do
    for t in aarch64-apple-darwin x86_64-apple-darwin; do
      app_dmg "$t" "$n" "out/$t/$n"
      echo "MINOS | $t | $n | $(otool -l "out/$t/$n" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos/{print $2; exit} /LC_VERSION_MIN_MACOSX/{g=1} g&&/version/{print $2; exit}')"
    done
    lipo -create "out/aarch64-apple-darwin/$n" "out/x86_64-apple-darwin/$n" -output "out/$n-universal"
    app_dmg universal "$n" "out/$n-universal"
    native=$(uname -m | sed 's/arm64/aarch64/')-apple-darwin
    cp "out/$native/$n" "out/bin/$n"
  done
  ;;
MINGW* | MSYS*)
  # No Visual C++ runtime to install on an old machine.
  export RUSTFLAGS="-C target-feature=+crt-static"
  build x86_64-pc-windows-msvc
  makensis="/c/Program Files (x86)/NSIS/makensis.exe"
  for n in spike-slint spike-page spike-egui-glow spike-egui-wgpu; do
    bin="out/x86_64-pc-windows-msvc/$n.exe"
    cp "$bin" "out/bin/$n.exe"
    cat >"out/$n.nsi" <<NSI
SetCompressor /SOLID lzma
OutFile "$n-setup.exe"
InstallDir "\$LOCALAPPDATA\\Kibiina"
RequestExecutionLevel user
Section
  SetOutPath \$INSTDIR
  File "x86_64-pc-windows-msvc\\$n.exe"
  CreateShortcut "\$SMPROGRAMS\\Kibiina.lnk" "\$INSTDIR\\$n.exe"
  WriteUninstaller "\$INSTDIR\\uninstall.exe"
SectionEnd
Section "Uninstall"
  Delete "\$INSTDIR\\$n.exe"
  Delete "\$INSTDIR\\uninstall.exe"
  Delete "\$SMPROGRAMS\\Kibiina.lnk"
  RMDir \$INSTDIR
SectionEnd
NSI
    (cd out && MSYS_NO_PATHCONV=1 "$makensis" -V2 "$n.nsi" >/dev/null)
    echo "SIZE | windows-x86_64 | $n | program $(bytes "$bin") | download $(bytes "out/$n-setup.exe") |"
  done
  ;;
Linux)
  build x86_64-unknown-linux-gnu
  for n in spike-slint spike-page spike-egui-glow spike-egui-wgpu; do
    bin="out/x86_64-unknown-linux-gnu/$n"
    cp "$bin" "out/bin/$n"
    xz -9 -c "$bin" >"out/$n.xz"
    echo "SIZE | linux-x86_64 | $n | program $(bytes "$bin") | download $(bytes "out/$n.xz") |"
  done
  ;;
esac
