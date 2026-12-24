# Reddit-Feedback: was wir daraus machen

Stand: 27.3.0. Abgeglichen mit dem Code auf `main`.

## Schon erledigt

| Wunsch | Stand |
| --- | --- |
| Gelöschte Striche kommen nach dem Sync zurück | Lösch-Markierungen |
| Handschrift per Suche/grep finden | Suche liest `.ink.json`; der Assistent schreibt Abschriften dorthin zurück, dazu optional im Hintergrund |
| Vorher/Nachher vor KI-Änderungen | für Texte |
| Regelmässige Sicherungen | automatische Sicherungen je Speicherort |
| Schriftart wählen, CJK als Kästchen, deutsche Reste im Englischen | behoben |
| Formen füllen | gibt es (offenbar schlecht zu finden) |

## Offen

### 1. Zuerst: Fehler und Datensicherheit

1. **Absturz beim Assistenten-Knopf ohne lokales Modell (Windows).** Nicht nachgestellt und damit
   nicht als behoben zu betrachten. Den Weg vom Knopf bis zur ersten Netzanfrage auf Panics
   durchsehen, Test ohne erreichbaren Anbieter schreiben. Die `crash.log` kann frühestens ab dem
   4. Januar kommen.
2. **Version vor KI-Änderungen und grossem Löschen festhalten.** Der Verlauf sichert höchstens alle
   10 Minuten. Vor einer KI-Änderung und bevor Radierer oder Lasso viele Striche entfernen, eine
   Version erzwingen (`record_version(…, force = true)` gibt es schon). Klein, grosser Nutzen.
3. **Verlauf brauchbarer machen:** Version mit der aktuellen Seite vergleichen; Versionen benennen
   und dauerhaft behalten.

### 2. Stift und Formen

4. **Linie und Pfeil mit zwei Endpunkten** zum Ziehen statt eines Rahmens. Klein bis mittel.
5. **Handschrift drehen** (Lasso-Auswahl). Drehen geht heute nur bei Bildern, PDF-Seiten und
   flächigen Formen. Mittel.
6. **Gestrichelte und gepunktete Striche.** Neues optionales Feld am Strich; ältere Versionen
   zeigen solche Striche durchgezogen. Mittel.
7. **Füllen sichtbarer machen** (bei ausgewählter Form direkt anbieten). Klein.

### 3. Grössere Brocken, erst nach Entscheid

8. **PDFs beim Export als Vektoren.** Tinte und Text sind schon Vektoren, importierte PDF-Seiten
   werden als Bild gerendert. Mittel.
9. **Ton, der zu den Strichen springt.** Zweimal genannt. Striche haben heute keine Zeitstempel;
   braucht ein Feld im Format und gilt nur für neue Aufnahmen. Mittel bis gross.
10. **Tinte mit weniger Verzögerung.** Erst messen. Front-Buffer-Zeichnen ist pro Plattform
    eigener Aufwand; eine Vorhersage des nächsten Punkts wäre der billige erste Schritt.
11. **Android und Tablets.** Läuft getrennt auf dem Branch `android`; die Oberfläche am Handy
    braucht noch eine eigene Runde.

## Bewusst nicht

- Datenbank oder Export-Werkzeug auf der Kommandozeile: Die Notizen sind schon lesbare Dateien.
- Fremde Tinten-Bibliothek übernehmen: andere Lizenz, erst nach Messung (Punkt 10) wieder ansehen.

## Vorschlag

Nächste Version (27.4): Punkte 1, 2, 4 und 7. Danach 5, 6 und 3.
