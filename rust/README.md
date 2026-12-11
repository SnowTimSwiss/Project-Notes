# Project Notes – Rust-Fassung

Ab Version 27 ersetzt diese Fassung die Electron-App (`../src`). Datenformat, `settings.json`,
Paketnamen und Update-Dateien sind gleich, deshalb aktualisiert sich eine installierte
Electron-Fassung über ihren eingebauten Updater direkt hierher. Was wie weit ist, steht in
[PARITY.md](PARITY.md); Ideen, die beim Umschreiben aufgefallen sind, in [IDEEN.md](IDEEN.md).

## Aufbau

- `core/`: Datenmodell, Vault, Suche, Tags, Archiv, KI-Anbieter, Office-Dateien, localStorage-Leser (ohne Oberfläche)
- `app/`: Fenster und Stift (winit, glutin), Oberfläche (egui), Tinte auf der GPU, PDF, Audio, Updater
- `packaging/`: Pakete für Linux, Windows und Flatpak
- `progress/`: Screenshots vom Fortschritt

## Bauen und testen

Linux braucht die Entwicklungsdateien von ALSA, xkbcommon und Wayland
(Debian/Ubuntu: `libasound2-dev libxkbcommon-dev libwayland-dev pkg-config`).

```bash
cargo run --release
```

```bash
cargo test
```

## Pakete

Die Pakete entstehen im Release-Workflow (`.github/workflows/release.yml`). Von Hand:

```bash
packaging/linux/build.sh target/dist
```

Das braucht zusätzlich `dpkg-deb`, `rpmbuild` und `appimagetool` (oder `APPIMAGETOOL=/pfad`) und
legt deb, rpm, AppImage und `latest-linux.yml` ab. Unter Windows (mit NSIS):

```powershell
pwsh packaging\windows\build.ps1 -OutDir target\dist
```

Flatpak: `flatpak-builder --user --install build packaging/flatpak/ch.tim.projectnotes.yml`.

## Umgebungsvariablen

- `PROJECT_NOTES_USER_DATA`: anderer Ordner für `settings.json` (Tests)
- `PROJECT_NOTES_PEN_DEVICE`: Namensteil des Stiftgeräts unter X11, falls es nicht erkannt wird
- `PROJECT_NOTES_UPDATE_FEED`: andere Update-Quelle als GitHub (Tests)
- `PROJECT_NOTES_PACKAGE_TYPE`: Installationsart erzwingen (`deb`, `rpm`, `appimage`, `nsis`, `flatpak`)
- `PROJECT_NOTES_TRACE_START`: Zeitpunkte der Startschritte auf stderr ausgeben
- `PROJECT_NOTES_TRACE_FRAMES`: pro Bild die Zeiten für Aufbau, Zerlegen, Zeichnen und Anzeigen ausgeben
