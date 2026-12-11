# Stand der Rust-Fassung gegenüber Electron 26.8.3

Legende: ✅ fertig · 🟡 teilweise · ⬜ offen

## Daten und Kompatibilität
- ✅ Vault-Format v2 (Spaces, Notizbücher, Abschnitte bis Tiefe 3, Seiten, Reihenfolge, Farben)
- ✅ Striche in Häppchen pro Gerät (`.strokes/`), Lesen alter Seiten mit Strichen im Seiten-JSON
- ✅ Konfliktkopien, atomisches Schreiben, Papierkorb, Nextcloud-Platzhalter
- ✅ settings.json am selben Ort (`~/.config/Project Notes`, `%APPDATA%\Project Notes`), unbekannte Felder bleiben erhalten
- ✅ JSON wird wie `JSON.stringify` geschrieben (ganze Zahlen ohne `.0`)
- ✅ Einstellungen aus localStorage (Spaltenbreiten, Stiftfarbe, Viewport je Seite, Design, „vorher fragen“, ausgeblendete Hinweise, Update „Später“) liegen in settings.json unter `ui`. Beim ersten Start werden die Werte der Electron-Fassung aus Chromiums LevelDB (`Local Storage/leveldb`, .log und Snappy-Tabellen) übernommen; geprüft mit einem echten Chromium-Profil

## Oberfläche
- ✅ Menüband: Register, Suchfeld (Optik), Schnellzugriff, Status, Dunkelmodus, Einklappen
- ✅ Start / Zeichnen / Einfügen / Ansicht mit allen Gruppen (Optik); Werkzeuge, Farben, Formen, Hintergrund und Zoom funktionieren
- ✅ Notizbuchspalte: Speicherorte, Notizbücher, Abschnitte, Gruppen, Umbenennen, Farben, Papierkorb, Ziehen und Umsortieren, Kontextmenüs
- ✅ Seitenliste: Öffnen, Neue Seite unter der aktuellen, Umbenennen, Umsortieren, Seite in einen anderen Abschnitt ziehen
- ✅ Spalten einklappen und in der Breite ziehen
- ✅ Datei-Ansicht (Informationen, Speicherorte, Assistent-Profile, Tastenkürzel)
- ✅ Hinweiszeile, Willkommensbildschirm, Bestätigungsdialoge
- ✅ Suche mit Ergebnisliste (Umlaut-/Tippfehler-tolerant, eigener Thread), Tag-Übersicht, Verknüpfungs-Auswahl (@ und Ctrl+K), PDF-Import-Dialog
- ✅ Updates wie main/updater.ts: GitHub-Release, latest(-linux).yml, SHA-512, Download mit Fortschritt; AppImage/Windows beim Beenden oder „Jetzt neu starten“, deb/rpm per pkexec mit Prüfung durch root, Flatpak/sonst nur Hinweis. Hinweis unten links wie UpdateBanner.tsx. Getestet mit lokalem Release-Server (AppImage und deb)

## Seite
- ✅ Hintergrund liniert/Raster/Punkte, Pan, Zoom (Strg+Rad, Pinch), Bildlaufleisten
- ✅ Tinte: Stift mit Druck, Marker, Radierer (auch Radierer-Ende), Lasso, Handballen-Sperre (700 ms)
- ✅ Formen aufziehen, Auswahl verschieben/skalieren, Marquee, Duplizieren, Ebenen, Löschen, Undo/Redo
- ✅ Darstellung: Textblöcke (Rich Text, Listen, Tags), Tabellen, Formen, Bilder, Dateien, Audio (Optik)
- ✅ **Texteditor** in Textblöcken und Tabellenzellen: Schreibmarke, Auswahl (Maus, Doppel-/Dreifachklick, Umschalt+Pfeile, Strg für Wörter), Tippen, IME, Kopieren/Ausschneiden/Einfügen (mit Format innerhalb der App, Webadressen werden Links), eigenes Undo im Text
- ✅ Formatieren über Menüband und Tastatur: Fett/Kursiv/Unterstrichen/Durchgestrichen, Farbe, Hervorhebung, Grösse (auch Strg+</>), Formatvorlagen, Format löschen, Listen, Einzug (Tab), Ausrichtung, Tags (Strg+1–5)
- ✅ Verhalten wie in Electron: Tags vererben sich beim Zeilenumbruch (erledigt → offen), Enter auf leerer getaggter Zeile/leerem Listenpunkt beendet die Reihe, „- “/„1. “ wird zur Liste, Häkchen anklicken schaltet um, leere neue Textblöcke verschwinden, ein Undo-Eintrag pro Bearbeitung
- ✅ Links anklicken (Web im Browser, `note://` öffnet Seite/Abschnitt/Notizbuch)
- ✅ Gezoomter Text wird scharf neu gesetzt statt gestreckt; hoch-/tiefgestellter Text sitzt richtig
- ✅ „@“-Verknüpfungsauswahl, Zeilen/Spalten der Tabelle per Knopf, Spaltenbreite ziehen
- ✅ PDF-Seiten anzeigen (hayro, eigener Thread, √2-Schärfestufen, Speicher nur nahe am Sichtbaren, Dunkelmodus invertiert)
- ✅ Anlagen per Doppelklick öffnen (Rückfrage bei ausführbaren Dateien), Dateien und Bilder aus der Zwischenablage auf die Seite
- ✅ Audio: Aufnahmen der alten Version (WebM/Opus aus Chromium) abspielen, Player wie Chromiums <audio> (Play/Pause, Springen, Zeit), neue Aufnahmen als Ogg/Opus (spielt auch in der Electron-Fassung), Abzeichen mit Laufzeit, Aufnahme landet auf der Startseite, Rückfrage beim Schliessen
- ✅ Lautsprecher wie bei Chromium: Klick schaltet stumm, darüberfahren zeigt den Regler; ⋮-Menü mit „Herunterladen“ (Systemdialog) und Wiedergabegeschwindigkeit 0,25–2 mit gleicher Tonhöhe (WSOLA, wie `playbackRate`). Ohne Soundkarte im Container nur die Bedienung und die Zeitdehnung (Test) geprüft, nicht das Hören
- ✅ Paket-Abhängigkeit `libxkbcommon-x11` ergänzt (ohne sie startet winit unter X11 nicht)
- ✅ Dateien einfügen per Knopf (Systemdialog, Mehrfachauswahl) und Drag & Drop an der Ablagestelle; PDF mit Nachfrage (Ausdruck / Ausdruck + Datei / Anhang), Bilder auf 860 px, Abstände wie insert.ts
- ✅ SVG-Bilder werden als Bild eingefügt und angezeigt (resvg, scharf gerastert)

## Plattform
- ✅ Stift unter Wayland und Windows (winit 0.31: Druck, Radierer)
- ✅ Stift unter X11 über XInput2 (eigene Verbindung im Hintergrund): Druck aus „Abs Pressure“, Radierer-Ende, Seitentasten, doppelte Maus-Ereignisse werden unterdrückt. Getestet mit einem simulierten Gerät, noch nicht mit echtem Wacom/libinput-Tablett. Gerät mit ungewöhnlichem Namen: `PROJECT_NOTES_PEN_DEVICE=<Namensteil>`
- ✅ Erholung nach einem GPU-Reset (main/display.ts): OpenGL-Kontext mit Robustness, vor jedem Bild `glGetGraphicsResetStatus`; dazu Neuaufbau beim Aufwachen aus dem Standby (sofort und nach 2 s) und mit F5. Neuaufbau = neuer Kontext, neue Zeichenfläche, neuer Renderer; Schriftatlas, Bilder, PDF-Seiten, Symbole und Tinte werden neu hochgeladen (geprüft: pixelgleich nach F5). Ein echter Treiber-Reset liess sich hier ohne GPU nicht auslösen
- ✅ Dateiwächter: Änderungen anderer Geräte laden die offene Seite neu (bei ungespeicherten Änderungen Hinweis + Konfliktkopie), Strich-Häppchen, Baum-Aktualisierung; eigene Schreibvorgänge werden ausgeblendet
- ✅ Einzelinstanz: ein zweiter Start reicht Argumente weiter und holt das Fenster nach vorne; .projectnotes per Doppelklick wird importiert
- ✅ Dateizuordnung: .projectnotes und die Notizdateien (MIME-Typen unter Linux, Registry unter Windows)
- ✅ .projectnotes-Archiv exportieren/importieren (byte-kompatibel, Schutz gegen Pfade ausserhalb)
- ✅ System-Dateidialoge (Öffnen, Speichern, Ordner) ohne das Fenster zu blockieren
- ✅ PDF-Export (Seite, Abschnitt, Notizbuch): derselbe Zeichencode in ein unsichtbares GPU-Bild, A4-Blätter, JPEG 92, PDF-Aufbau wie main/pdf.ts
- ✅ KI-Assistent: Panel (Verlauf, Werkzeugzeilen zum Aufklappen, Kurzbefehle, Modellwahl, „vorher fragen“, Rückfrage-Karte, „zurücknehmen“), alle 24 Werkzeuge, Ollama und OpenAI-kompatible Dienste, Rastern über die Offscreen-Fläche, Handschrift-Transkripte (.ink.json), Office-Bearbeitung, „Verbindung prüfen“ und „Assistent testen“. Mit nachgebautem Ollama-Server getestet, noch nicht mit einem echten Modell
- ✅ Updater-kompatible Pakete (`rust/packaging/`): deb/rpm/AppImage mit `latest-linux.yml` (`linux/build.sh`), NSIS-Installer mit `latest.yml` (`windows/installer.nsi`, `build.ps1`), Flatpak im Freedesktop-SDK (`flatpak/`). Gleicher Paketname, Ort (`/opt/Project Notes`, `%LOCALAPPDATA%\Programs\project-notes`), gleiche Registry-GUID und Dateinamen wie electron-builder, damit die Electron-Fassung sich per Update hierher aktualisiert. Wechsel von einem Electron-deb (mit dessen echten Skripten) auf das neue deb getestet; NSIS nur mit makensis unter Linux gebaut, nicht unter Windows ausgeführt
- ✅ Release-Workflow baut die Rust-Fassung; eigener Workflow für Build und Tests (Linux, Windows)
