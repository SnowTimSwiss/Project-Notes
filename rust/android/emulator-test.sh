#!/bin/bash
# Rauchtest im laufenden Emulator/Gerät: starten, Seite öffnen, über die Bildschirmtastatur
# tippen, mit dem Stift schreiben, gespeicherte Dateien prüfen. Screenshots landen in $1.
set -u
OUT=${1:-shots}; mkdir -p "$OUT"
APK=$(dirname "$0")/gradle/app/build/outputs/apk/debug/app-debug.apk
ID=ch.tim.projectnotes.prototype
NOTES="files/Notizen/Ausprobieren/Erste Schritte"
FAILED=0
check() { if eval "$2"; then echo "OK   $1"; else echo "FEHLT $1"; FAILED=1; fi; }
shot() {
    sleep "${2:-3}"; adb exec-out screencap -p > "$OUT/$1.png"
    adb logcat -d | grep -q panicked && echo "Panic vor Bild $1"
}
# Koordinaten in dp ab dem oberen Rand des Inhalts (unter der Statusleiste).
tap() { adb shell input tap $(( $1 * SCALE )) $(( ($2 + BAR) * SCALE )); sleep 2; }
page() { adb shell "run-as $ID cat '$NOTES/Willkommen.page.json'"; }
alive() { [ -n "$(adb shell pidof $ID)" ]; }
# Der Prozess kann noch laufen, obwohl die Oberfläche abgestürzt ist: es zählt, was vorne ist.
front() { adb shell dumpsys activity activities | grep -m1 -E "topResumedActivity|mResumedActivity" | grep -q $ID; }
why() {
    echo "--- Protokoll der App"
    adb logcat -d | grep -E "projectnotes|RustStdoutStderr|pnandroid|AndroidRuntime|DEBUG +:|libEGL" | cut -c20-300 | head -40
}
crashes() { adb logcat -d | grep -E -A6 "FATAL|panicked|Fatal signal|AndroidRuntime: .*Exception" | head -20 | grep . && FAILED=1; }

adb install -r "$APK" >/dev/null
adb shell settings put secure show_ime_with_hard_keyboard 1

run() { # Name, Breite, Höhe (Pixel), Dichte, Faktor
    echo "== $1"; SCALE=$5
    adb shell wm size "$2x$3"; adb shell wm density "$4"
    adb shell pm clear $ID >/dev/null; sleep 5; adb logcat -c
    adb shell am start -W -n $ID/ch.tim.projectnotes.MainActivity >/dev/null
    sleep 5
    # Höhe der Statusleiste in dp: so weit unten beginnt die Oberfläche.
    px=$(adb shell dumpsys window | grep -m1 -o 'type=statusBars[^]]*]\[[0-9]*,[0-9]*\]' | grep -o '[0-9]*\]$' | tr -d ']')
    BAR=$(( ${px:-$((24 * SCALE))} / SCALE )); echo "Statusleiste: ${BAR} dp"
    shot "$1-1-start" 8
    check "$1: ist nach dem Start zu sehen" front
    front || why
}

# Handy: 360 × 780 dp
run handy 1080 2340 480 3
tap 100 75;  shot handy-2-seiten
tap 100 80;  shot handy-3-seite
tap 80 145;  shot handy-4-tastatur 5
before=$(page)
# Tasten der Bildschirmtastatur antippen (nicht "input text", das umgeht die Tastatur).
W=1080; H=2340
for x in 0.50 0.25 0.70; do adb shell input tap "$(awk "BEGIN{print int($W*$x)}")" $((H - 520)); sleep 1; done
shot handy-5-getippt 4
check "handy: Bildschirmtastatur ändert den Text" '[ "$(page)" != "$before" ]'
check "handy: ist nach dem Tippen zu sehen" front
echo "Tastatur sichtbar: $(adb shell dumpsys input_method | grep -o -m1 'mInputShown=[a-z]*')"
adb shell input keyevent KEYCODE_BACK; shot handy-5b-zurueck 3
tap 33 128   # Fertig
adb shell input stylus swipe 200 1400 900 1700 600; shot handy-6-stift
check "handy: Stiftstrich gespeichert" 'adb shell "run-as $ID ls -R \"files/Notizen/Ausprobieren/Erste Schritte/.strokes\"" | grep -q json'
check "handy: läuft am Ende" front
crashes

# Tablet quer: 1280 × 800 dp
run tablet 2560 1600 320 2
tap 60 75; tap 300 40; shot tablet-2-seite
adb shell input stylus swipe 1100 600 1900 900 600; shot tablet-3-stift
check "tablet: läuft am Ende" front
# Drehen darf die App weder beenden noch neu starten.
pid=$(adb shell pidof $ID); adb shell wm size 1600x2560; shot tablet-4-hochkant 6
check "tablet: übersteht das Drehen" 'front && [ "$(adb shell pidof $ID)" = "$pid" ]'
crashes
adb shell wm size reset; adb shell wm density reset
# Kleine Bilder ins Protokoll, falls man an die Artefakte nicht herankommt.
if [ -n "${LOG_IMAGES:-}" ]; then
    for f in "$OUT"/*.png; do
        echo "IMG $(basename "$f" .png) $(convert "$f" -resize 400x400 -quality 55 jpg:- | base64 -w0)"
    done
fi
exit $FAILED
