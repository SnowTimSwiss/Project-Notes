# Schritte des Rauchtests (wird von emulator-test.sh eingebunden).
screen 1080 2340 480
check "handy: App ist zu sehen" front
shot handy-01-start
screen 2560 1600 320
check "tablet: App ist zu sehen" front
shot tablet-01-start
