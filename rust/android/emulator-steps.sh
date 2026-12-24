# Schritte des Rauchtests (wird von emulator-test.sh eingebunden).
FILES=files
data() { adb shell run-as $ID find . -name "$1" 2>/dev/null; }
on_disk() { adb shell run-as $ID grep -rl "$1" . 2>/dev/null | grep -q .; }

adb shell pm clear $ID >/dev/null
# Androids einmaligen Vollbild-Hinweis unterdrücken: er würde alle weiteren Taps schlucken.
adb shell settings put secure immersive_mode_confirmations confirmed
screen 1080 2340 480
check "handy: App ist zu sehen" front
shot handy-01-einrichtung
key 66            # Weiter
tap 111 358       # Standardordner anlegen
shot handy-02-ordner
key 66; key 66    # Weiter, Los geht's
shot handy-03-notizbuecher
tapb 90 27        # Neues Notizbuch
type_text Schule; key 66
tap 94 200        # + Abschnitt
type_text Mathe; key 66
tap 100 178       # Abschnitt öffnen
shot handy-04-seiten
tapb 90 28        # Neue Seite
shot handy-05-neue-seite
key 66
tap 100 200       # in die Seite tippen
type_text Pythagoras
shot handy-06-tippen 3
key 4             # Tastatur zu
shot handy-07-tastatur-zu
tapb 135 22       # Zeichnen
tapb 130 57       # Stift
adb shell input stylus swipe $((60 * SCALE)) $((TOP + 420 * SCALE)) $((300 * SCALE)) $((TOP + 470 * SCALE)) 600
shot handy-08-stift 3
key 4             # zurück zum Zeiger
tapb 45 22        # Register Start
tap 60 520        # weit unten schreiben: die Tastatur darf die Marke nicht verdecken
type_text Unten
shot handy-09-unten-schreiben 3
key 4             # Tastatur zu
tap 289 26        # Assistent
shot handy-10-assistent
key 4; key 4      # Tastatur zu, Assistent zu
tap 334 26        # Menü
shot handy-11-menue
tap 90 87         # Vollbild zum Schreiben
shot handy-12-vollbild 3
key 4             # Vollbild beenden
check "handy: Text ist gespeichert" "on_disk Pythagoras"
key 4; shot handy-13-zurueck-1
key 4; shot handy-14-zurueck-2
key 4; key 4
check "handy: Zurück führt aus der App" "! front"
adb shell am start -W -n $ID/.MainActivity >/dev/null; sleep 4
check "handy: App läuft noch" front
shot handy-15-wieder-da

# Langes Drücken auf eine Seite öffnet ihr Kontextmenü (Umbenennen, Papierkorb …).
longpress 100 148
shot handy-17-lange-gedrueckt
key 4

# "Teilen" aus einer anderen App (hier aus der Seitenliste): ein Bild kommt auf die offene Seite.
adb shell mkdir -p /sdcard/Pictures
adb shell screencap -p /sdcard/Pictures/geteilt.png
adb shell am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d file:///sdcard/Pictures/geteilt.png >/dev/null; sleep 5
MEDIA=$(adb shell content query --uri content://media/external/images/media --projection _id:_display_name | grep geteilt.png | grep -oE "_id=[0-9]+" | cut -d= -f2 | head -1)
# Die Testshell kann die Leseerlaubnis nicht mitgeben (eine echte App tut das): darum hier so.
adb shell appops set $ID MANAGE_EXTERNAL_STORAGE allow
adb shell am start -W -a android.intent.action.SEND -t image/png --grant-read-uri-permission --eu android.intent.extra.STREAM content://media/external/images/media/${MEDIA:-1} -n $ID/.MainActivity
shot handy-16-geteilt 5
echo "Bild in der Mediathek: ${MEDIA:-keins}"
adb logcat -d | grep -E " pn *:|ProjectNotes|Geteilte|Permission Denial|FileNotFound|android.intent.action.SEND" | cut -c20-300 | tail -15
check "handy: geteiltes Bild ist gespeichert" "adb shell run-as $ID find files -name '*.png' | grep -q png"

screen 2560 1600 320
check "tablet: App ist zu sehen" front
shot tablet-01-quer
screen 1600 2560 320
shot tablet-02-hochkant
