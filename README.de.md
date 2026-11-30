# Project Notes

[English](README.md) · [Mitwirken (engl.)](CONTRIBUTING.md) · [KI-Offenlegung (engl.)](AI_DISCLOSURE.md) · [Lizenz: GPL-3.0-or-later](LICENSE)

Eine OneNote-artige Notizapp für den Schreibtisch: freie Fläche statt Seitenränder, Stift und
Tastatur gleichberechtigt, und alles liegt als lesbare Dateien in einem Ordner deiner Wahl —
gern in Nextcloud, Dropbox oder einem git-Repo.

Dazu ein eingebauter Assistent, der deine Notizen wirklich kennt: er liest Text, Handschrift,
eingefügte PDF-Seiten und angehängte Office-Dateien, und er kann Seiten anlegen und ändern.
Wahlweise vollständig lokal über [Ollama](https://ollama.com).

> **Stand:** Ein persönliches Projekt. Ich baue Project Notes für mich selbst und nutze es jeden
> Tag. Offen ist es, falls es auch für jemand anderen praktisch ist. Es gibt keinen Fahrplan,
> kein Support-Versprechen und keine Garantie, dass ein Wunsch umgesetzt wird — Issues, Ideen und
> Pull Requests sind trotzdem willkommen. Dateiformat und Funktionen können sich noch ändern,
> also wichtige Notizen sichern.

## Was drin ist

- **Freie Fläche** mit Zoom und Verschieben, Hintergrund wahlweise liniert, kariert, punktiert
  oder leer. Text sitzt auf den Linien, auf jeder Zoomstufe.
- **Stift** mit Druckempfindlichkeit, Textmarker, Radierer und Lasso.
- **Blöcke**: Text (fett/kursiv, Überschriften, Listen, Einrückung, Farben), Tabellen, Formen,
  Bilder, PDF-Seiten, Dateianhänge und Tonaufnahmen.
- **Tags und Aufgaben**: Zeilen als Aufgabe (anklickbares Kästchen), Wichtig, Frage, Idee oder
  Definition markieren (Menüband oder Strg+1…5). *Übersicht* im Menüband sammelt alle offenen
  Aufgaben und Tags aus allen Notizbüchern.
- **Verknüpfungen** zwischen Seiten per `@` — wie eine Erwähnung im Chat.
- **Volltextsuche** über den ganzen Vault, inklusive transkribierter Handschrift.
- **Assistent** in der rechten Spalte: fragen, suchen lassen, ändern lassen (siehe unten).
- **Undo** über alles, was das Programm tut — auch über das, was der Assistent tut.

## Wie die Notizen liegen

Notizbuch, Abschnitt, Seite sind Ordner und Dateien, nichts weiter:

```
Vault/
  Mathe/                     ← Notizbuch      (.notebook.json: Reihenfolge, Farbe)
    Analysis/                ← Abschnitt      (.section.json)
      Ableitungen.page.json  ← Seite
      Ableitungen.ink.json   ← erkannte Handschrift (abgeleitet, jederzeit löschbar)
      .strokes/<Seiten-ID>/  ← die Striche der Seiten, in Häppchen à 250 Striche
      assets/                ← Bilder, PDFs, Anhänge, inhaltsadressiert benannt
  .trash/                    ← Gelöschtes, nach Zeitstempel
```

Die Striche liegen seit Version 2 des Dateiformats nicht mehr in der Seitendatei, sondern in
kleinen Häppchen-Dateien unter `.strokes/`. Nextcloud muss nach einer Schreibpause dann nur ein
paar KB hochladen statt der ganzen Seite. Jedes Gerät schreibt neue Striche in eigene Häppchen,
so kommen sich zwei Geräte nicht in die Quere. Seiten im alten Format werden ganz normal gelesen
und beim nächsten Speichern umgestellt.

Seiten **müssen** in einem Abschnitt liegen; eine Datei direkt im Notizbuch-Ordner taucht im
Fenster nicht auf. Geschrieben wird atomar, und wenn dieselbe Seite auf zwei Geräten verändert
wurde, legt das Programm eine Konfliktkopie an, statt etwas zu überschreiben.

Ein **Speicherort** ist ein solcher `Vault/`-Ordner. Man kann mehrere hinterlegen, z. B. einen in
der Nextcloud und einen auf dem Firmenserver (*Datei → Speicherorte*). Die Notizbücher aller
Speicherorte stehen zusammen in der Liste, jeweils unter dem Namen ihres Speicherorts. Seiten
lassen sich über Speicherorte hinweg verschieben. Ganze Notizbücher lassen sich in der linken Spalte per Drag&Drop auf einen anderen Speicherort
ziehen (verschieben, auch zwischen lokalem Ordner und Nextcloud).

**Updates:** Neue Versionen werden im Hintergrund geladen. Windows und AppImage installieren sie
beim Beenden. Bei deb und rpm erscheint ein Hinweis «Installieren und neu starten»; weil das
Root-Rechte braucht, fragt das System dabei nach dem Passwort. Flatpak aktualisiert die
Software-Verwaltung, die App weist nur auf die neue Version hin.

**Export:** Rechtsklick auf Notizbuch, Abschnitt oder Seite → *Als PDF exportieren*; ein Notizbuch
geht auch als einzelne `.projectnotes`-Datei (zum Weitergeben oder Sichern). Ein Doppelklick auf
eine `.projectnotes`-Datei oder *Notizbuch importieren* im Menü eines Speicherorts legt es als
neues Notizbuch an.

**Nextcloud-Platzhalter:** Öffnet das Nextcloud-Programm eine heruntergeladene Seite, soll das
nicht im Texteditor enden. Die Pakete (deb/rpm/Flatpak) ordnen deshalb die Dateien im Notizordner
Project Notes zu; läuft die App schon, passiert beim Öffnen nichts weiter.

Ein Ordner, der gerade nicht erreichbar ist,
wird als *nicht erreichbar* angezeigt und nie still neu angelegt. Einen Speicherort entfernen
heisst nur, ihn aus der Liste nehmen — die Dateien bleiben liegen.

## Entwicklung

Voraussetzung: Node 20 oder neuer.

```bash
npm install
npm run dev        # Entwicklungsfenster mit Hot Reload
npm run typecheck  # tsc --noEmit
npm run build      # electron-vite build
npm run dist       # Pakete bauen: .rpm, .deb, AppImage (Linux)
npm run dist:win   # Windows-Installer
```

Aufbau:

- `src/main/` – Electron-Hauptprozess: Vault, Suche, Dateiwächter, Assistent
- `src/main/ai/` – Agenten-Schleife, Werkzeuge, Anbieter, Office-Formate
- `src/preload/` – Preload-Bridge (`window.notes`)
- `src/renderer/` – Oberfläche (React, zustand)
- `src/shared/` – Typen und Hilfsfunktionen für beide Seiten
- `flatpak/` – Flatpak-Metadaten

## Der Assistent

Einzurichten unter *Datei → Assistent*. Ein Modell ist ein **Profil** aus Adresse, Protokoll,
Schlüssel und Modellnamen; man legt sich mehrere an und schaltet im Chat zwischen ihnen um.

| Woher | Adresse | Protokoll |
|---|---|---|
| Ollama auf diesem Rechner | `http://localhost:11434` | Ollama |
| Ollama Cloud | `https://ollama.com` + Schlüssel | Ollama |
| Groq, OpenRouter, Mistral … | z. B. `https://api.groq.com/openai/v1` + Schlüssel | OpenAI-kompatibel |

Für den lokalen Betrieb genügt `ollama serve` und ein Modell mit Werkzeug- und Bildverständnis,
etwa `ollama pull gemma4`. Zwei Modellplätze je Profil, weil das beste Werkzeugmodell und das
beste Vision-Modell selten dasselbe sind.

Der Assistent arbeitet von billig nach teuer: erst die Textübersicht einer Seite, dann die
gespeicherte Handschrift, dann die Textebene einer PDF — und erst zuletzt ein Bild. Handschrift
wird genau einmal erkannt und in `<Seite>.ink.json` gemerkt; erst wenn sich die Striche ändern,
rechnet er neu. Was er tut, steht aufklappbar im Verlauf, und unter jeder Antwort, die etwas
verändert hat, steht ein **„zurücknehmen"**.

Schlüssel liegen im Hauptprozess und werden nie ins Fenster gereicht. Der Assistent kommt an
nichts heran ausser an den Vault-Ordner. Bei einem Cloud-Anbieter verlässt der abgefragte Inhalt
den Rechner — bei lokalem Ollama nicht.

## Tastatur

| | |
|---|---|
| `Strg+Z` / `Strg+Y` | Rückgängig / Wiederholen |
| `Strg+F` | Suche |
| `Strg+K` | Verknüpfung einfügen (oder einfach `@` tippen) |
| `Tab` / `Shift+Tab` | Einrücken / ausrücken |
| `Strg+D` | Auswahl duplizieren |
| `Strg+0` | Zoom zurücksetzen |
| `Strg+<` / `Strg+>` | Schrift kleiner / größer |
| `Strg+F1` | Menüband ein- und ausklappen |
| `Esc` | Auswahl aufheben, Werkzeug zurücksetzen, Dialog schliessen |

## KI-Offenlegung

Ein grosser Teil des Codes wurde mit KI-Programmierassistenten geschrieben, unter Anleitung und
Prüfung des Maintainers. Details in [AI_DISCLOSURE.md](AI_DISCLOSURE.md).

## Lizenz

Copyright (C) 2026 Tim Bleuer

Project Notes ist freie Software: Du kannst sie unter den Bedingungen der GNU General Public
License, wie von der Free Software Foundation veröffentlicht, weitergeben und/oder verändern,
entweder gemäss Version 3 der Lizenz oder (nach deiner Wahl) jeder späteren Version. Das Programm
wird ohne jede Gewährleistung verbreitet. Verbindlich ist der englische Lizenztext in
[LICENSE](LICENSE).

OneNote ist eine Marke der Microsoft Corporation. Project Notes ist ein unabhängiges Projekt und
steht in keiner Verbindung zu Microsoft.
