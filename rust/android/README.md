# Project Notes für Android (Prototyp)

Zum Ausprobieren, ob Tastatur, Stift und Layout taugen. Nicht für echte Notizen.

- Handy: eine Ansicht nach der anderen. Tablet: Liste neben der Seite. Breit: Abschnitte, Seiten, Seite.
- Seite öffnen, Textblöcke ohne Formatierung bearbeiten, mit Stift oder Finger schreiben,
  mit zwei Fingern verschieben und zoomen.
- Notizen liegen im privaten Ordner der App, im selben Format wie am Desktop. Noch kein Sync.
- Fehlt noch: Formatierung, Bilder, PDFs, Audio, Passwortschutz, Radierer, Rückgängig.

## Bauen

    ./build.sh

## Im Emulator testen

    ./emulator-test.sh shots    # braucht ein laufendes Gerät; läuft auch in GitHub Actions

## Layout ohne Gerät ansehen

    cargo run --bin preview -- 390 844    # Handy
    cargo run --bin preview -- 1280 800   # Tablet
