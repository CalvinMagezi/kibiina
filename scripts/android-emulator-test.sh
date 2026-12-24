#!/usr/bin/env bash
# The app's promises on a running emulator or phone (docs/app/PLAN.md, T6):
# install, make a circle, draw every screen, the engine comes back after being killed, and the app
# and its records come back after a restart, with no one touching it.
#
#   scripts/android-emulator-test.sh app-debug.apk app-debug-androidTest.apk [newer.apk N]
#
# With a second debug APK, build N and newer than the first, the app also updates itself to it
# through Android's own installer (ADR-0057), and its records must still be there.
# With KIBIINA_TEST_APP=<a signed .kibapp of examples/milk-log>, it also adds that sealed app and
# uses it inside the box, as a person would (ADR-0058, ADR-0068).
#
# Needs one device on adb. It ERASES the app's data on it, and it restarts it.
# Killing the engine needs `adb root`, which emulator images without Google
# Play allow and phones do not: on a phone that step is skipped.
set -euo pipefail

apk="${1:?the debug APK}"
test_apk="${2:?the test APK}"
newer="${3:-}"
newer_build="${4:-}"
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
      adb logcat -d -t 2000 | grep -iE 'kibiina|AndroidRuntime:? E|chromium|cr_' | tail -n 80 >&2 || true
      # What is on the screen, so that a failure says what was drawn instead.
      adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 && adb shell cat /sdcard/ui.xml |
        tr '>' '\n' | grep -oE '(text|content-desc|class)="[^"]+"' | grep -v '^class="android.widget.FrameLayout"' | head -n 80 >&2 || true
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

# The system's installer asks; tap its yes, as a person would.
tap_yes() {
  local xml at
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || return 1
  xml="$(adb shell cat /sdcard/ui.xml | tr '>' '\n')"
  at="$(grep -iE 'text="(install|update)"' <<<"$xml" | grep -o 'bounds="\[[0-9]*,[0-9]*\]\[[0-9]*,[0-9]*\]"' | head -n 1)"
  [ -n "$at" ] || return 1
  read -r x1 y1 x2 y2 <<<"$(tr -c '0-9\n' ' ' <<<"$at")"
  adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
}
has_build() { grep -q "versionCode=$1 " <<<"$(adb shell dumpsys package "$app")"; }

if [ -n "$newer" ]; then
  say "update to build $newer_build through Android's installer"
  adb push "$newer" /data/local/tmp/next.apk
  adb shell run-as "$app" cp /data/local/tmp/next.apk cache/next.apk
  adb shell appops set "$app" REQUEST_INSTALL_PACKAGES allow
  adb shell input keyevent KEYCODE_WAKEUP
  adb shell wm dismiss-keyguard || true
  # Ends when Android replaces the app.
  adb shell am instrument -w -e step install -e version "$newer_build" "$runner" &
  asking=$!
  wait_for "Android asks, and the person says yes" 180 tap_yes
  wait_for "build $newer_build is installed" 180 has_build "$newer_build"
  wait "$asking" || true
  say "the records came through the update"
  step check
fi

say "a picture goes on a record and comes back whole"
step photo

# What the screen says, one node to a line. The web view's words are in it too.
screen() {
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || return 1
  adb shell cat /sdcard/ui.xml | tr '>' '\n'
}
shows() { grep -q "$1" <<<"$(screen)"; }
# Tap the n-th node whose line matches, then wait a moment for the keyboard.
tap() {
  local at
  at="$(grep -E "$1" <<<"$(screen)" | grep -o 'bounds="\[[0-9]*,[0-9]*\]\[[0-9]*,[0-9]*\]"' | sed -n "${2:-1}p")"
  [ -n "$at" ] || { echo "FAILED: nothing to tap for $1" >&2; return 1; }
  read -r x1 y1 x2 y2 <<<"$(tr -c '0-9\n' ' ' <<<"$at")"
  adb shell input tap $(((x1 + x2) / 2)) $(((y1 + y2) / 2))
  sleep 2
}

if [ -n "${KIBIINA_TEST_APP:-}" ]; then
  say "add the sealed sample app"
  adb push "$KIBIINA_TEST_APP" /data/local/tmp/test-app.kibapp
  adb shell run-as "$app" cp /data/local/tmp/test-app.kibapp cache/test-app.kibapp
  step add_app
  adb shell input keyevent KEYCODE_WAKEUP
  adb shell wm dismiss-keyguard || true
  adb shell am start -W -n "$app/.MainActivity" --es open open-app:milk-log
  wait_for "the app draws inside the box" 120 shows 'Today: 0 litres'
  tap 'class="android.widget.EditText"' 1
  adb shell input text 4
  adb shell input keyevent KEYCODE_BACK
  sleep 2
  tap 'class="android.widget.EditText"' 2
  adb shell input text 19
  adb shell input keyevent KEYCODE_BACK
  sleep 2
  tap '(text|content-desc)="Save"' 1
  wait_for "the record is saved and drawn" 60 shows 'Cow 4: 19 litres'
fi

say "all passed"
