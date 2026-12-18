#!/bin/sh
# Smoke test of the phone app on an emulator: start, a pairing link, the QR scanner,
# the report, Arabic. Fails on any crash. Screenshots go to the current folder.
set -e
APK=${1:-app-release.apk}

shot() { adb exec-out screencap -p > "$1.png"; }
alive() { adb shell pidof app.iruist >/dev/null || { echo "app not running after: $1"; exit 1; }; }
# Tap the element whose text starts with $1 (Compose text shows up in the UI dump),
# scrolling the left column up to find it, as a person would.
find() {
  adb shell uiautomator dump /sdcard/ui.xml >/dev/null
  adb shell cat /sdcard/ui.xml | tr '>' '\n' | grep "text=\"$1" | head -1 |
    sed -n 's/.*bounds="\[\([0-9]*\),\([0-9]*\)\]\[\([0-9]*\),\([0-9]*\)\]".*/\1 \2 \3 \4/p'
}
tap() {
  size=$(adb shell wm size | sed -n 's/.*: \([0-9]*\)x\([0-9]*\).*/\1 \2/p' | tail -1)
  w=${size% *}; h=${size#* }
  # Landscape app: the long side is the width.
  [ "$w" -lt "$h" ] && { t=$w; w=$h; h=$t; }
  for i in 1 2 3 4; do
    b=$(find "$1")
    [ -n "$b" ] && break
    adb shell input swipe $((w / 4)) $((h * 3 / 4)) $((w / 4)) $((h / 4)) 300
    sleep 1
  done
  [ -n "$b" ] || { echo "no element with text: $1"; return 1; }
  set -- $b
  adb shell input tap $(( ($1 + $3) / 2 )) $(( ($2 + $4) / 2 ))
}

adb shell settings put secure immersive_mode_confirmations confirmed
adb install -r "$APK"
adb shell pm grant app.iruist android.permission.CAMERA
adb shell pm grant app.iruist android.permission.RECORD_AUDIO
adb logcat -c

adb shell am start -W -n app.iruist/.MainActivity
sleep 12; alive start; shot start

# QR scanner: Google's where Play services exist, the open-source one otherwise.
tap "Scan the PC"
sleep 8; alive scanner; shot scanner
adb shell input keyevent BACK; sleep 3

# Report: opens the share sheet with the text.
tap "Send report"
sleep 5; alive report; shot report
adb shell input keyevent BACK; sleep 2

adb shell am start -W -a android.intent.action.VIEW -d "'iruist://pair?n=Test&h=10.0.2.2&p=47824&fp=0000000000000000000000000000000000000000000000000000000000000000&c=123456'"
sleep 8; alive pairlink; shot pair

adb shell cmd locale set-app-locales app.iruist --locales ar || true
adb shell am force-stop app.iruist
adb shell am start -W -n app.iruist/.MainActivity
sleep 10; alive arabic; shot arabic

adb logcat -d -b crash > crash.txt
cat crash.txt
test ! -s crash.txt
