# Project Notes für Android (Testfassung)

Dieselbe App wie am Desktop: Oberfläche, Seitenformat und Speicherlogik kommen aus `rust/app` und
`rust/core`. Hier liegt nur die Hülle (Java-Activity, Gradle-Projekt, `android_main`).

## Bauen

Nötig: Android-SDK (Plattform 35), NDK 27, `cargo-ndk`, die Rust-Ziele `aarch64-linux-android` und
`x86_64-linux-android`, JDK 17 oder neuer.

```bash
export ANDROID_HOME=/pfad/zum/sdk ANDROID_NDK_HOME=$ANDROID_HOME/ndk/27.2.12479018
./build.sh
```

Die APK liegt danach in `gradle/app/build/outputs/apk/debug/app-debug.apk` (arm64 und x86_64,
Android 10 oder neuer). Sie ist mit dem Debug-Schlüssel signiert und nicht für den Play Store.

## Handy und Tablet

- Unter 600 dp Breite (Handy) steht immer eine Spalte da: Notizbücher → Seiten → Seite. Oben eine
  Kopfleiste (Zurück, Suche, Assistent, Menü), unten die Werkzeuge und Register.
- Aus anderen Apps lassen sich Bilder, PDFs, Ton und .projectnotes-Dateien per „Teilen“ auf die offene Seite holen.
- Langes Drücken öffnet die Kontextmenüs.
- Ab 600 dp (Tablet) gilt die Aufteilung vom Desktop; hochkant sind die Spalten schmaler.
- Die Werkzeugleiste lässt sich seitlich wischen.
- Die Zurück-Geste schliesst, was offen ist, und geht dann eine Ebene nach oben.

Die Handy-Ansicht lässt sich am Desktop ausprobieren: `PN_TOUCH=360x780 cargo run -p project-notes`.

## Notizen und Synchronisation

Ohne weitere Einstellung liegen die Notizen im privaten Speicher der App. Für Syncthing, Nextcloud
und Ähnliches unter *Speicherorte* einen Ordner auf dem Gerät hinzufügen; dafür fragt Android nach
dem Zugriff auf alle Dateien.

## Unterschiede zum Desktop

- Keine Update-Prüfung und keine Wahl des Stiftgeräts.
- API-Schlüssel liegen in den Einstellungen im privaten App-Speicher (kein Schlüsselbund).
- Exporte (PDF, `.projectnotes`) gehen über den Speichern-Dialog von Android.

## Test im Emulator

`emulator-test.sh <ordner>` installiert die APK in einem laufenden Emulator, geht die Schritte in
`emulator-steps.sh` durch und legt Bildschirmfotos in den Ordner. Der GitHub-Workflow
`.github/workflows/android.yml` macht das bei jedem Push auf `android`.
