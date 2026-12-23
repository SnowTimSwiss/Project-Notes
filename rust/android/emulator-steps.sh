# Schritte des Rauchtests (wird von emulator-test.sh eingebunden).
FILES=files
data() { adb shell run-as $ID find . -name "$1" 2>/dev/null; }
on_disk() { adb shell run-as $ID grep -rl "$1" . 2>/dev/null | grep -q .; }

adb shell pm clear $ID >/dev/null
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
key 4             # Tastatur/Textfeld zu
tapb 135 22       # Zeichnen
tapb 130 57       # Stift
adb shell input stylus swipe $((60 * SCALE)) $((TOP + 420 * SCALE)) $((300 * SCALE)) $((TOP + 470 * SCALE)) 600
shot handy-07-stift 3
tap 289 26        # Assistent
shot handy-08-assistent
key 4; key 4      # Tastatur zu, Assistent zu
tap 334 26        # Menü
shot handy-09-menue
key 4             # Menü zu
check "handy: Text ist gespeichert" "on_disk Pythagoras"
key 4; shot handy-10-zurueck-1
key 4; shot handy-11-zurueck-2
key 4; shot handy-12-zurueck-3
check "handy: App läuft noch" front

screen 2560 1600 320
check "tablet: App ist zu sehen" front
shot tablet-01-quer
screen 1600 2560 320
shot tablet-02-hochkant
