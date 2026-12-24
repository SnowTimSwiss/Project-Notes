# Reddit-Feedback: was wir daraus machen

Ausgangsstand: 27.3.0.

## Schon erledigt

| Wunsch | Stand |
| --- | --- |
| Gelöschte Striche kommen nach dem Sync zurück | Lösch-Markierungen |
| Handschrift per Suche/grep finden | Suche liest `.ink.json`; der Assistent schreibt Abschriften dorthin zurück, dazu optional im Hintergrund |
| Vorher/Nachher vor KI-Änderungen | für Texte |
| Regelmässige Sicherungen | automatische Sicherungen je Speicherort |
| Schriftart wählen, CJK als Kästchen, deutsche Reste im Englischen | behoben |

## Umgesetzt auf dem Branch `reddit-feedback`

| Wunsch | Stand |
| --- | --- |
| Version vor KI-Änderungen und grossem Löschen | wird jetzt erzwungen |
| Versionen vergleichen, benennen, behalten | im Versionsverlauf; benannte werden nie ausgedünnt |
| Füllen wie mit einem Farbeimer | Werkzeug «Füllen»: gezeichnete Flächen und Formen, Löcher bleiben frei |
| Gestrichelte und gepunktete Linien | Auswahl «Linienart» |
| Linie und Pfeil an den Enden ziehen | zwei Griffe statt Rahmen |
| Handschrift drehen | Drehgriff über der Auswahl |
| Importierte PDFs beim Export scharf | bleiben Vektoren, sofern nicht gedreht und nichts darüber liegt |

Ältere Versionen der App zeigen Füllflächen nur als Umrisse und gestrichelte Linien durchgezogen.

## Offen

- **Absturz beim Assistenten-Knopf ohne lokales Modell (Windows).** Nicht nachgestellt und damit
  nicht als behoben zu betrachten. Unter Linux ohne Ollama erscheint eine Fehlermeldung, kein
  Absturz. Behoben ist ein gefundener Absturz bei sehr niedrigem Panel; ob es derselbe ist, zeigt
  erst eine `crash.log` (frühestens ab dem 4. Januar).
- **Tinte mit weniger Verzögerung.** Vorerst zurückgestellt; erst messen.
- **Ton, der zu den Strichen springt.** Wird nicht umgesetzt.
- **Android und Tablets.** Läuft getrennt auf dem Branch `android`.

## Bewusst nicht

- Datenbank oder Export-Werkzeug auf der Kommandozeile: Die Notizen sind schon lesbare Dateien.
- Fremde Tinten-Bibliothek übernehmen: andere Lizenz, erst nach Messung (Punkt 10) wieder ansehen.
