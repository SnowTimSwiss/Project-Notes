# Stand der Rust-Fassung gegenüber Electron 26.8.3

Legende: ✅ fertig · 🟡 teilweise · ⬜ offen

## Daten und Kompatibilität
- ✅ Vault-Format v2 (Spaces, Notizbücher, Abschnitte bis Tiefe 3, Seiten, Reihenfolge, Farben)
- ✅ Striche in Häppchen pro Gerät (`.strokes/`), Lesen alter Seiten mit Strichen im Seiten-JSON
- ✅ Konfliktkopien, atomisches Schreiben, Papierkorb, Nextcloud-Platzhalter
- ✅ settings.json am selben Ort (`~/.config/Project Notes`, `%APPDATA%\Project Notes`), unbekannte Felder bleiben erhalten
- ✅ JSON wird wie `JSON.stringify` geschrieben (ganze Zahlen ohne `.0`)
- 🟡 Einstellungen aus localStorage (Spaltenbreiten, Stiftfarbe, Viewport je Seite) liegen jetzt in settings.json unter `ui`. Die alten Werte aus localStorage werden nicht übernommen, sie fallen auf die Standardwerte zurück.

## Oberfläche
- ✅ Menüband: Register, Suchfeld (Optik), Schnellzugriff, Status, Dunkelmodus, Einklappen
- ✅ Start / Zeichnen / Einfügen / Ansicht mit allen Gruppen (Optik); Werkzeuge, Farben, Formen, Hintergrund und Zoom funktionieren
- ✅ Notizbuchspalte: Speicherorte, Notizbücher, Abschnitte, Gruppen, Umbenennen, Farben, Papierkorb, Ziehen und Umsortieren, Kontextmenüs
- ✅ Seitenliste: Öffnen, Neue Seite unter der aktuellen, Umbenennen, Umsortieren, Seite in einen anderen Abschnitt ziehen
- ✅ Spalten einklappen und in der Breite ziehen
- ✅ Datei-Ansicht (Informationen, Speicherorte, Assistent-Profile, Tastenkürzel)
- ✅ Hinweiszeile, Willkommensbildschirm, Bestätigungsdialoge
- ⬜ Suche (Ergebnisse), Tag-Übersicht, Verknüpfungs-Auswahl, Import-Dialog, Update-Hinweis

## Seite
- ✅ Hintergrund liniert/Raster/Punkte, Pan, Zoom (Strg+Rad, Pinch), Bildlaufleisten
- ✅ Tinte: Stift mit Druck, Marker, Radierer (auch Radierer-Ende), Lasso, Handballen-Sperre (700 ms)
- ✅ Formen aufziehen, Auswahl verschieben/skalieren, Marquee, Duplizieren, Ebenen, Löschen, Undo/Redo
- ✅ Darstellung: Textblöcke (Rich Text, Listen, Tags), Tabellen, Formen, Bilder, Dateien, Audio (Optik)
- ⬜ **Texteditor** (Tippen, Formatieren): als Nächstes dran
- ⬜ Tabellen bearbeiten, PDF-Seiten anzeigen, Audio abspielen/aufnehmen, Dateien öffnen
- 🟡 Dateien per Drag & Drop (Bilder und Anhänge ja, PDF-Import noch nicht)

## Plattform
- ✅ Stift unter Wayland und Windows (winit 0.31: Druck, Radierer)
- ⬜ Stift unter X11 (XInput2), Mausemulation geht schon
- ⬜ Dateiwächter (Änderungen anderer Geräte), Einzelinstanz, Dateizuordnung
- ⬜ KI-Assistent, PDF-Export, .projectnotes-Archiv
- ⬜ Updater-kompatible Pakete (deb/rpm/AppImage/NSIS/Flatpak)
