#!/bin/bash
# Rauchtest im laufenden Emulator/Gerät. Screenshots landen in $1.
set -u
OUT=${1:-shots}; mkdir -p "$OUT"
APK=$(dirname "$0")/gradle/app/build/outputs/apk/debug/app-debug.apk
ID=ch.tim.projectnotes
FAILED=0
check() { if eval "$2"; then echo "OK   $1"; else echo "FEHLT $1"; FAILED=1; why; fi; }
front() { adb shell dumpsys activity activities | grep -m1 -E "topResumedActivity|mResumedActivity" | grep -q $ID; }
why() {
    echo "--- Protokoll"
    adb logcat -d | grep -E "RustStdoutStderr|ProjectNotes|AndroidRuntime|DEBUG +:|libEGL" | cut -c20-300 | head -30
}
shot() {
    sleep "${2:-2}"; adb exec-out screencap -p > "$OUT/$1.png"
    adb logcat -d | grep -q -E "panicked|FATAL" && { echo "Absturz vor Bild $1"; FAILED=1; }
}
# Koordinaten in Punkten (dp) der App: "tap" von oben, "tapb" vom unteren Rand aus.
bar() { adb shell dumpsys window | grep -m1 -E "type=$1|$2" | grep -oE "frame=\[[0-9]+,[0-9]+\]\[[0-9]+,[0-9]+\]" | head -1; }
insets() {
    TOP=$(bar statusBars ITYPE_STATUS_BAR | grep -oE "[0-9]+\]$" | tr -d ']')
    BOTTOM=$(bar navigationBars ITYPE_NAVIGATION_BAR | grep -oE "^frame=\[[0-9]+,[0-9]+" | grep -oE "[0-9]+$")
    TOP=${TOP:-132}; BOTTOM=${BOTTOM:-$1}
    echo "Ränder: oben $TOP, unten ab $BOTTOM"
}
tap() { adb shell input tap $(($1 * SCALE)) $((TOP + $2 * SCALE)); sleep 2; }
tapb() { adb shell input tap $(($1 * SCALE)) $((BOTTOM - $2 * SCALE)); sleep 2; }
longpress() { adb shell input swipe $(($1 * SCALE)) $((TOP + $2 * SCALE)) $(($1 * SCALE)) $((TOP + $2 * SCALE)) 1500; sleep 2; }
key() { adb shell input keyevent "$1"; sleep 2; }
type_text() { adb shell input text "$1"; sleep 2; }

adb install -r "$APK" >/dev/null
adb shell settings put secure show_ime_with_hard_keyboard 1
screen() {
    adb shell am force-stop $ID; adb shell wm size "$1x$2"; adb shell wm density "$3"; SCALE=$(($3 / 160)); sleep 5
    adb logcat -c; adb shell am start -W -n $ID/.MainActivity >/dev/null; sleep 8; insets "$2"
}

steps=$(dirname "$0")/emulator-steps.sh
source "$steps"

adb shell wm size reset; adb shell wm density reset
if [ -n "${LOG_IMAGES:-}" ]; then
    for f in "$OUT"/*.png; do
        echo "IMG $(basename "$f" .png) $(convert "$f" -resize 600x600 -quality 60 jpg:- | base64 -w0)"
    done
fi
exit $FAILED
