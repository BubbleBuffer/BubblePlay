#!/usr/bin/env bash
# The update from the last native build to this app, in the running emulator (.github/workflows/android-update-emulator.yml).
# Test keys and made-up PCs only. APKS holds old.apk, old-test.apk, new.apk, new-test.apk and shipped.apk, all signed with one test key;
# OUT receives screenshots, the screens as text, and logcat.
set -euo pipefail

ID=de.bubblebuffer.bubbleplay
RUNNER="$ID.test/androidx.test.runner.AndroidJUnitRunner"
mkdir -p "$OUT"
trap 'adb logcat -d > "$OUT/logcat.txt" || true' EXIT

fail() { echo "FAILED: $*" >&2; exit 1; }

# instrument <class#method> [extra am arguments]; am itself exits 0 when a test fails.
instrument() {
  local test=$1; shift
  local out
  out="$(adb shell am instrument -w -e class "$test" "$@" "$RUNNER" | tr -d '\r')"
  echo "$out"
  grep -q '^OK (1 test)' <<<"$out" || fail "$test"
}

# Waits until the screen shows <text>, and keeps the picture as <name>.
shows() {
  local name=$1 text=$2
  for _ in $(seq 1 45); do
    adb shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1 || true
    adb shell cat /sdcard/ui.xml > "$OUT/$name.xml" 2>/dev/null || true
    if grep -qF "$text" "$OUT/$name.xml"; then
      adb exec-out screencap -p > "$OUT/$name.png"
      echo "$name shows: $text"
      return
    fi
    sleep 2
  done
  adb exec-out screencap -p > "$OUT/$name.png" || true
  fail "$name does not show: $text"
}

version() { adb shell dumpsys package "$ID" | tr -d '\r' | sed -n 's/.*versionCode=\([0-9]*\).*/\1/p' | head -1; }
key_hash() { adb shell sha256sum "/data/data/$ID/files/device-key.bpkey" | cut -d' ' -f1; }
no_crash() { ! adb logcat -d -b crash | grep -F "$ID" || fail "the app crashed"; }
open_app() { adb shell am start -W -n "$ID/$ID.ui.MainActivity" -a android.intent.action.MAIN -c android.intent.category.LAUNCHER; }

install_old() {
  adb uninstall "$ID" >/dev/null 2>&1 || true
  adb uninstall "$ID.test" >/dev/null 2>&1 || true
  adb install -t "$APKS/old.apk"
  adb install -t "$APKS/old-test.apk"
  # After removing the newer app, ActivityManager may still be finishing the old task cleanup; it can otherwise
  # kill the instrumentation process that starts in the same UID before the test attaches.
  sleep 3
}
update() {
  local before; before="$(version)"
  adb uninstall "$ID.test" >/dev/null
  adb install -r -t "$APKS/new.apk"
  adb install -t "$APKS/new-test.apk"
  echo "versionCode $before -> $(version)"
  [ "$(version)" -gt "$before" ] || fail "the update does not outrank the old app"
}

adb root; adb wait-for-device
adb logcat -c || true

echo "== a paired phone, updated while the old app is in the background"
install_old
instrument "$ID.OldAppWritesTest"
# The old app keeps the key and the PC list on its own screen: it asks for the key once after each start.
open_app
sleep 8
adb exec-out screencap -p > "$OUT/1-old-app.png"
hash="$(key_hash)"
adb shell input keyevent HOME
update
open_app # the first start, cut off
adb shell am force-stop "$ID"
[ "$(key_hash)" = "$hash" ] || fail "the first start changed the key file"
open_app
shows 2-after-update "Studio PC"
grep -qF Laptop "$OUT/2-after-update.xml" || fail "the second PC is gone"
[ "$(key_hash)" = "$hash" ] || fail "the update changed the key file"
no_crash
for method in theKeyThePcsAndTheSettingsAreTheOnesOfTheOldApp aWriteThatWasCutOffLosesNoKey aKeyThatCannotBeOpenedIsKeptAndTriedAgain; do
  instrument "$ID.flutter.UpdateTest#$method"
done
# What the old app offered to other apps still arrives.
adb shell "am start -W -a android.intent.action.VIEW -d 'bubbleplay://pair?test=1' $ID"
open_app
shows 3-still-there "Studio PC"
no_crash

echo "== a key with a passphrase"
install_old
instrument "$ID.OldAppWritesTest" -e passphrase "'made for this test'"
update
instrument "$ID.flutter.UpdateTest#aKeyWithAPassphraseAsksForItAndStaysTheSame"

echo "== a fresh install"
adb uninstall "$ID" >/dev/null
adb install -t "$APKS/new.apk"
instrument "$ID.flutter.UpdateTest#aFreshInstallHasNoKeyAndAsksForOne"
open_app
shows 4-fresh-install "Set up this device"
no_crash
# No test runs inside this one: it keeps no more code than the published app, and would not start if a rule were missing.
echo "== the app as it is published"
install_old
instrument "$ID.OldAppWritesTest"
hash="$(key_hash)"
adb uninstall "$ID.test" >/dev/null
adb install -r -t "$APKS/shipped.apk"
open_app
shows 5-published-update "Studio PC"
[ "$(key_hash)" = "$hash" ] || fail "the published app changed the key file"
adb shell "am start -W -a android.intent.action.VIEW -d 'bubbleplay://pair?test=1' $ID"
sleep 3
adb shell "am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT hello $ID"
sleep 3
no_crash
adb uninstall "$ID" >/dev/null
adb install -t "$APKS/shipped.apk"
open_app
shows 6-published-fresh "Set up this device"
no_crash
echo "The update keeps the key, the PCs and the settings."
