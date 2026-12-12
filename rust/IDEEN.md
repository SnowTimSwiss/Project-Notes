# Ideen und Pläne

## Umgesetzt (27.x)

- **Teil-Radierer** (umschaltbar unter Zeichnen → Optionen): löscht nur den berührten Teil, der Strich wird an der Stelle geteilt.
- **Formerkennung** (umschaltbar): Strich am Ende kurz halten → Linie, Kreis, Ellipse, Dreieck, Rechteck, Viereck. Rückgängig holt den Originalstrich zurück.
- **Stiftgerät wählen**: Datei → Stift (X11). Die Umgebungsvariable gibt es weiterhin.
- **Speicherverbrauch** in Datei → Informationen.
- **Audio-Wellenform** statt des schlichten Balkens.
- **Drag & Drop mit Platz machen**: Seiten, Abschnitte und Notizbücher rücken animiert zur Seite. Neue Abschnitte landen unter dem aktuellen.
- **API-Schlüssel im Schlüsselbund** (Windows-Anmeldeinformationen, Secret Service, macOS). Wenn kein Schlüsselbund nutzbar ist, bleiben sie in `settings.json`.
- **Fehlermeldung je Anbieter** (Ollama lokal, anderer lokaler Server, Cloud-Dienst).
- **Rücknahme-Protokoll des Assistenten** übersteht einen Neustart (`ai-journal.json` im Datenordner).
- **PDF-Export**: Tinte und Text als Vektoren (scharf, Text durchsuchbar und kopierbar). Bilder und Formen bleiben Hintergrundbild.
- **Formelsatz im Chat**: `$$…$$` wird gesetzt (Brüche, Wurzeln, Grenzen, Klammern).
- **Signierte Updates** (Ed25519): wird aktiv, sobald ein Schlüssel eingetragen ist, siehe `packaging/update-signing.md`.
- Die *Seitenvorschau* in der Seitenliste war kurz drin und ist wieder entfernt, weil sie zu viel Platz brauchte.

## Geplant, noch nicht umgesetzt

### Druckempfindlicher Radierer
- Radius = Grundradius × (0,5 + 1,5 × Druck), über ein paar Ereignisse geglättet (gleitender Mittelwert), damit er nicht flackert.
- Der Radier-Kreis unter dem Stift zeigt den aktuellen Radius. Bei der Maus gilt fester Druck 0,5, also der heutige Radius.
- Teil- und Ganz-Radierer nehmen den Radius schon pro Aufruf (`erase_at`, `cut_stroke`), es ändert sich also nur die Berechnung. Ein- und ausschaltbar unter Datei → Stift.
- Aufwand: klein (etwa eine Stunde).

### Schräg gehaltener Marker
- **Eingabe**: Die Neigung liefern unter X11 die XInput2-Achsen „Abs Tilt X/Y“, unter Windows `POINTER_PEN_INFO.tiltX/tiltY` und unter Wayland tablet-v2. winit reicht sie heute nicht durch, deshalb liest der Stiftpfad sie selbst (wie schon den Druck unter X11).
- **Speicherformat**: Ein Punkt hat `[x, y, Druck]`. Der Marker ignoriert den Druck (feste Breite), sein dritter Wert kann daher die Breite tragen: Faktor = 1 + 1,5 × sin(Neigung). Alte Fassungen lesen das als Druck und ignorieren es beim Marker. Das Format bleibt also kompatibel.
- **Später**: eine echte Keilspitze (breit quer, schmal längs) über die Neigungsrichtung. Dafür braucht es einen eigenen Umriss statt perfect-freehand.
- Aufwand: mittel, vor allem die Eingabe je Plattform.

### Mehrere Fenster
- **Empfehlung, Schritt 1: geteilte Ansicht im selben Fenster.** Links und rechts je eine Seite, mit beweglichem Trenner. Die Zeichenfläche ist schon ein eigenständiges Widget; es braucht nur einen zweiten `Canvas` mit eigenem Viewport. Das bringt etwa 70 % des Nutzens für 30 % des Aufwands.
- **Schritt 2: echte zweite Fenster.**
  - `State` aufteilen in den gemeinsamen Arbeitsbereich (Vault, Baum, Einstellungen, Rückgängig je Seite) und eine Ansicht je Fenster (offene Seite, Viewport, Werkzeug, Auswahl).
  - Die Shell verwaltet eine Liste `WindowId → (egui::Context, Painter, Ansicht)` mit geteilten GL-Kontexten, damit der Tinten-Puffer und die Texturen nur einmal existieren.
  - Ist dieselbe Seite in zwei Fenstern offen, teilen sie ein `Doc`; Änderungen erscheinen in beiden sofort.
  - Einstieg: „In neuem Fenster öffnen“ im Kontextmenü einer Seite.
- Aufwand: Schritt 1 ein bis zwei Tage, Schritt 2 mehrere Tage.

### Präsentationsmodus
- F5 schaltet in rahmenloses Vollbild (`set_fullscreen`). Menüband, Notizbücher und Seitenliste verschwinden, die Seite füllt die Breite. Esc beendet.
- Navigation: Pfeiltasten und Bild↑/↓ blättern bildschirmweise; am Seitenende geht es zur nächsten Seite des Abschnitts. Präsentations-Fernbedienungen senden genau diese Tasten.
- **Laserpointer**: Striche werden nicht gespeichert und verblassen nach etwa 1,5 s (Alpha nach Alter, neu zeichnen, solange etwas sichtbar ist). Der Zeiger erscheint als roter, leuchtender Punkt.
- Normaler Stift bleibt möglich (Anmerkungen landen auf der Seite und lassen sich rückgängig machen).
- Später, mit mehreren Fenstern: eine Referentenansicht auf dem zweiten Bildschirm.
- Aufwand: etwa ein Tag.

### Handschrifterkennung (offline, für die Suche)
Heute kann nur der KI-Assistent Handschrift lesen, und zwar über ein Bildmodell. Vorschlag für eine Erkennung ohne KI-Dienst:

1. **Gemeinsamer Unterbau: der Index.**
   - Striche werden zu Zeilen und Wörtern gruppiert (zeitliche Reihenfolge plus Abstand der Umrissboxen).
   - Je Gruppe werden der erkannte Text und die Box in der Tinten-Datei der Seite abgelegt. Ändern sich die Striche, wird die Gruppe ungültig.
   - Die Suche (`pn_core::search`) durchsucht diesen Text mit und markiert Treffer als Box auf der Seite.
   - Diesen Index können alle Erkenner füllen, auch die schon vorhandene KI-Bilderkennung (deren Ergebnisse würden dann zwischengespeichert statt jedes Mal neu gelesen).
2. **Windows**: der eingebaute Erkenner (`Windows.UI.Input.Inking.InkRecognizerContainer`). Er arbeitet offline und direkt auf den Strichen (genauer als auf Bildern), Deutsch geht über das Sprachpaket, es gibt keinen Download. Das ist der beste erste Schritt.
3. **Linux/macOS**:
   - Jede Zeile mit tiny-skia als Graustufenbild rendern.
   - Ein Handschrift-Modell vom Typ TrOCR über ONNX Runtime (`ort`-Crate) in einem Hintergrund-Thread laufen lassen.
   - Das Modell (je nach Grösse etwa 60–300 MB) wird erst auf Wunsch geladen, nicht mitgeliefert.
   - Für Deutsch braucht es ein auf deutsche Handschrift nachtrainiertes Modell; die Auswahl wäre vorher an echten Notizen zu prüfen.
4. Reihenfolge: zuerst Index + Suche mit der KI-Erkennung als Quelle, dann Windows-Erkenner, dann ONNX.

Aufwand: gross (Index etwa ein Tag, Windows-Erkenner ein bis zwei Tage, ONNX-Weg mehrere Tage inklusive Modellwahl).

## Offene Schwachstellen

- **Abbrechen beim Assistenten**: Ein laufender Netzaufruf endet erst beim nächsten Datenstück. Das Panel gibt sofort frei, die Antwort wird verworfen.
- **`read_page` liest von der Platte**: Deshalb speichert die Rust-Fassung vor jeder Frage.
- **PDF-Export**: Text, der von einem Bild überdeckt wird, liegt im PDF über dem Bild, denn die Vektor-Ebene liegt über dem Hintergrundbild.
