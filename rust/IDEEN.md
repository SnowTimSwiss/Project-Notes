# Feature-Ideen (beim Umschreiben aufgefallen)

Nur Ideen, nichts davon ist umgesetzt. Die Rust-Fassung bleibt zuerst 1:1 bei der Electron-Fassung.

- **Druckempfindlicher Radierer**: Der Radius könnte mit dem Stiftdruck wachsen (fester drücken = breiter radieren). Die Druckdaten kommen jetzt ungefiltert an.
- **Neigung für den Marker**: winit liefert die Stiftneigung. Ein schräg gehaltener Marker könnte breiter zeichnen, wie ein echter Textmarker.
- **Teil-Radierer**: Statt ganzer Striche nur den berührten Teil löschen, also den Strich an der Stelle teilen. Das GPU-Netz pro Strich macht das günstig.
- **Tinte glätten nach dem Absetzen**: Optional ein „Formerkennung light“: grob gezeichnete Linien, Kreise und Rechtecke beim Absetzen in saubere Formen umwandeln (Halten am Ende des Strichs).
- **Seitenvorschau in der Seitenliste**: Mit dem GPU-Renderer ist eine kleine Vorschau der Tinte pro Seite fast gratis.
- **Mehrere Fenster**: Eine zweite Seite nebeneinander öffnen (z. B. Aufgabe links, Notizen rechts). Mit der eigenen Fensterschicht ist das jetzt machbar.
- **Präsentationsmodus**: Seite im Vollbild, Stift als Laserpointer (Striche verblassen nach 2 s).
- **Offline-Handschrifterkennung**: Für die Suche in Handschrift ohne KI-Dienst (z. B. ein kleines ONNX-Modell). Die Suche würde dann auch ohne Ollama Handschrift finden.
- **Speicherverbrauch anzeigen** in „Datei → Informationen“, damit man den Effizienzgewinn sieht.
- **Audio**: Lautstärke und das ⋮-Menü (Geschwindigkeit 1.5×/2×, Herunterladen) wirklich bedienbar machen. Electron zeigt nur den Chromium-Player. Ausserdem eine Wellenform statt des schlichten Balkens, die Daten haben wir beim Dekodieren ohnehin.
- **Stiftgerät wählen** (`PROJECT_NOTES_PEN_DEVICE`): Bei mehreren Tabletts lässt sich das Gerät heute nur über eine Umgebungsvariable festlegen. Eine Auswahl in den Einstellungen wäre besser.

## Schwachstellen der Electron-Fassung (beim Portieren aufgefallen, nicht blind kopiert)

Diese Punkte übernehme ich vorerst 1:1, damit das Update nahtlos bleibt, sie sollten aber verbessert werden:

- **API-Schlüssel im Klartext**: Die Schlüssel der KI-Profile stehen unverschlüsselt in `settings.json`. Besser wäre der Schlüsselbund des Systems (Secret Service, Keychain, Windows Credential Manager), dann bliebe in `settings.json` nur ein Verweis. Die Migration ist einfach: beim ersten Start umziehen.
- **Fehlermeldung ohne Verbindung**: Sie sagt immer „Läuft Ollama?“, auch bei Groq oder OpenRouter. Sie sollte vom Anbieter abhängen.
- **„Vorher fragen“ beim Assistenten**: Die Einstellung lag in Electron im localStorage und ging beim Wechsel des Rechners verloren. Sie gehört in `settings.json`.
- **Rücknahme-Protokoll des Assistenten**: Es lebt nur im Speicher; nach einem Neustart lässt sich „zurücknehmen“ nicht mehr ausführen. Man könnte es als `.ai-journal.json` im Vault ablegen.
- **`read_page` liest von der Platte**: Ungespeicherte Änderungen auf der offenen Seite sieht das Modell nicht. Die Rust-Fassung speichert deshalb vor jeder Frage.
- **PDF-Export als Bilder**: Jedes Blatt ist ein JPEG. Text ist im PDF weder durchsuchbar noch auswählbar, und die Dateien werden gross. Text und Tinte als Vektoren zu schreiben wäre deutlich besser; die Bausteine dafür (Glyphen-Layout, Tinten-Netze) gibt es in Rust bereits.
- **PDF-Export von Anlagen und Aufnahmen**: Electron druckt dafür nur einen gestrichelten Platzhalter. Die Rust-Fassung druckt die echten Blöcke.
- **Abbrechen beim Assistenten**: Ein laufender Netzaufruf wird erst beim nächsten Datenstück wirklich beendet. Das Panel gibt sofort frei, die Antwort wird verworfen.
- **Assistent öffnet Ausführbares**: `open_attachment` reichte in Electron jede Datei ans System weiter, auch .exe, .sh oder .bat. Die Rust-Fassung lehnt ausführbare Endungen ab; der Benutzer kann sie selbst per Doppelklick öffnen.
- **Mathe im Chat**: LaTeX wird nur grob in Unicode übersetzt (Brüche als „(a)/(b)“). Ein kleiner Formelsatz (Brüche gestapelt, Wurzeln mit Strich) wäre mit egui-Galerien machbar.
- **„vorher fragen“-Einstellung**: liegt jetzt unter `ui.aiConfirmEdits` in `settings.json`; der alte Wert aus dem localStorage wird noch nicht übernommen (Standard ist „an“, also sicher).
- **Update-Hinweis „Später“**: lag im localStorage (`ui-update-dismissed`), jetzt unter `ui.updateDismissed` in `settings.json`.
- **Updates signieren**: Heute schützt nur die SHA-512 aus der latest.yml, die im selben Release liegt. Wer das Release ändern kann, kann beides tauschen. Eine Signatur (z. B. minisign) mit einem Schlüssel, der in der App steckt, wäre robuster.
