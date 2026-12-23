#!/usr/bin/env bash
# Build the `kibiina` command for Android, as the libraries the app ships
# (docs/app/PLAN.md: libkibiina.so is a program the app starts, not a JNI library).
#
#   ./scripts/build-android-engine.sh                 arm64 and 32-bit arm
#   KIBIINA_ABIS=x86_64 ./scripts/build-android-engine.sh   for an emulator
#
# Writes <out>/<abi>/libkibiina.so (default out: target/android-jni, which the
# Gradle build reads). Needs the Android NDK (ANDROID_NDK_HOME) and
# `rustup target add aarch64-linux-android armv7-linux-androideabi`. CI does
# this on every merge (.github/workflows/app.yml), so no laptop needs any of it.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

api=26 # Android 8, the oldest we support (ADR-0050)
out="${1:-$root/target/android-jni}"
ndk="${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the Android NDK folder}"
tools="$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)"
[ -x "$tools/llvm-readelf" ] || { echo "build-android-engine: no NDK tools under $ndk" >&2; exit 1; }

export CARGO_PROFILE_RELEASE_STRIP=true
export CARGO_PROFILE_RELEASE_LTO=true
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
# 16 KB pages: newer phones load a program only if its parts start on 16 KB lines.
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"

# abi  rust-target  clang-prefix
wanted="${KIBIINA_ABIS:-arm64-v8a armeabi-v7a}"
while read -r abi target clang; do
  case " $wanted " in *" $abi "*) ;; *) continue ;; esac
  under="$(printf '%s' "$target" | tr '-' '_')"
  upper="$(printf '%s' "$under" | tr '[:lower:]' '[:upper:]')"
  export "CC_${under}=$tools/$clang$api-clang"
  export "AR_${under}=$tools/llvm-ar"
  export "CARGO_TARGET_${upper}_LINKER=$tools/$clang$api-clang"
  echo "== build the engine for $abi"
  cargo build --release --locked -p kibiina-cli --target "$target"
  mkdir -p "$out/$abi"
  cp "${CARGO_TARGET_DIR:-target}/$target/release/kibiina" "$out/$abi/libkibiina.so"
  # Every loadable part must sit on a 16 KB line, or a newer phone refuses to start it.
  "$tools/llvm-readelf" -lW "$out/$abi/libkibiina.so" | awk -v abi="$abi" '
    $1 == "LOAD" { n++; if ($NF != "0x4000" && $NF != "0x10000") { bad = 1; print abi ": a part is aligned to " $NF > "/dev/stderr" } }
    END { exit (bad || n == 0) }'
  ls -l "$out/$abi/libkibiina.so"
done <<'ABIS'
arm64-v8a aarch64-linux-android aarch64-linux-android
armeabi-v7a armv7-linux-androideabi armv7a-linux-androideabi
x86_64 x86_64-linux-android x86_64-linux-android
ABIS
