#!/usr/bin/env bash
set -euo pipefail

apk="$1"
mkdir -p screenshots
adb shell wm size 480x800
adb shell wm density 160
adb shell settings put global window_animation_scale 0
adb shell settings put global transition_animation_scale 0
adb shell settings put global animator_duration_scale 0
adb install -r "$apk"
adb logcat -c
adb shell am start -W -n org.luminary.browser/com.google.androidgamesdk.GameActivity

wait_log() {
    local expected="$1"
    for _ in {1..90}; do
        if adb logcat -d -s Luminary:I | grep -F "$expected" >/dev/null; then return; fi
        sleep 1
    done
    adb logcat -d > screenshots/logcat.txt
    echo "Missing marker: $expected" >&2
    exit 1
}
capture() { adb exec-out screencap -p > "screenshots/$1.png"; }
tap() { adb shell input tap "$1" "$2"; sleep 1; }

wait_log 'Mobile renderer ready'
sleep 3
capture home
# The emulator is configured above for 480x800 dp with 160 dpi.
# Address bar is the first 44 dp row immediately below the status bar.
tap 130 52
adb shell input text 'https://example.com'
adb shell input keyevent 66
wait_log 'SMOKE_HTTPS_EXAMPLE_COM'
sleep 3
capture website
adb shell input keyevent 4 || true
# Verify actual app process remains alive.
adb shell pidof org.luminary.browser
adb shell input keyevent 3
sleep 2
adb shell am start -W -n org.luminary.browser/com.google.androidgamesdk.GameActivity
sleep 3
adb shell pidof org.luminary.browser
capture resumed
adb logcat -d > screenshots/logcat.txt
if grep -E 'FATAL EXCEPTION|Fatal signal' screenshots/logcat.txt | grep -i Luminary; then
    exit 1
fi
