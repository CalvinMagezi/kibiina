#!/usr/bin/env bash
# The app's promises on a running emulator or phone (docs/app/PLAN.md, T6):
# install, make a circle, draw every screen, the engine comes back after being killed, and the app
# and its records come back after a restart, with no one touching it.
#
#   scripts/android-emulator-test.sh app-debug.apk app-debug-androidTest.apk
#
# Needs one device on adb. It ERASES the app's data on it, and it restarts it.
# Killing the engine needs `adb root`, which emulator images without Google
# Play allow and phones do not: on a phone that step is skipped.
set -euo pipefail

apk="${1:?the debug APK}"
test_apk="${2:?the test APK}"
app=org.kibiina.app
runner="$app.test/org.kibiina.app.SmokeInstrumentation"

say() { printf '== %s\n' "$*"; }

step() {
  local out
  out="$(adb shell am instrument -w -e step "$1" "$runner" | tr -d '\r')"
  echo "$out"
  grep -q '^INSTRUMENTATION_CODE: -1$' <<<"$out"
}

# No `exit` in awk: leaving early breaks the pipe behind it, which pipefail calls a failure.
engine_pid() { adb shell ps -A | tr -d '\r' | awk '$NF ~ /libkibiina\.so$/ && !found { print $2; found = 1 }'; }

# Not piped into grep -q: with pipefail an early match can still count as a failure.
service_up() { grep -q 'ServiceRecord.*KeepService' <<<"$(adb shell dumpsys activity services "$app")"; }

wait_for() {
  local what="$1" seconds="$2"
  shift 2
  local end=$((SECONDS + seconds))
  until "$@"; do
    if ((SECONDS >= end)); then
      echo "FAILED: $what, after ${seconds} s" >&2
      adb logcat -d -t 200 | grep -iE 'kibiina|AndroidRuntime' >&2 || true
      return 1
    fi
    sleep 2
  done
  say "ok: $what"
}

engine_running() { [ -n "$(engine_pid)" ]; }
engine_new() { local now; now="$(engine_pid)"; [ -n "$now" ] && [ "$now" != "$old" ]; }
booted() { [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = 1 ]; }

say "install"
adb uninstall "$app" >/dev/null 2>&1 || true
adb install -r "$apk"
adb install -r "$test_apk"

say "make a circle and a record"
step make

say "draw every screen"
step walk

say "the camera opens and hands frames to the reader"
adb shell pm grant "$app" android.permission.CAMERA
step scan
# The later steps start from an app that was never given it.
adb shell pm revoke "$app" android.permission.CAMERA

say "open the app: the service and engine start"
adb shell am start -W -n "$app/.MainActivity"
wait_for "the service runs" 60 service_up
wait_for "the engine runs" 60 engine_running

if grep -qE 'restarting adbd as root|already running as root' <<<"$(adb root || true)"; then
  timeout 60 adb wait-for-device
  old="$(engine_pid)"
  say "kill the engine ($old)"
  adb shell kill -9 "$old"
  wait_for "the engine is started again" 60 engine_new
fi

say "screen off and deep idle"
adb shell input keyevent KEYCODE_SLEEP
adb shell dumpsys deviceidle force-idle >/dev/null || true
sleep 20
wait_for "the service is still there" 10 service_up
adb shell dumpsys deviceidle unforce >/dev/null || true
adb shell input keyevent KEYCODE_WAKEUP

say "restart the device"
adb reboot
timeout 600 adb wait-for-device
wait_for "the device is up" 600 booted
# Nobody opens the app: the boot receiver has to.
wait_for "the service runs after the restart" 180 service_up
wait_for "the engine runs after the restart" 60 engine_running

say "the records are there, opened with the same phone key"
step check

say "all passed"
