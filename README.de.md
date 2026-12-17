# Project Notes

[English](README.md) · [Mitwirken (engl.)](CONTRIBUTING.md) · [KI-Offenlegung (engl.)](AI_DISCLOSURE.md) · [Lizenz: GPL-3.0-or-later](LICENSE)

Project Notes ist eine Notizapp für den Desktop, ähnlich wie OneNote. Statt fester Seitenränder
gibt es eine freie Fläche, Stift und Tastatur sind gleichberechtigt, und jede Notiz liegt als
lesbare Datei in einem Ordner deiner Wahl. So lässt sich alles einfach über Proton Drive,
Nextcloud oder Ähnliches synchronisieren.

Dazu kommt ein eingebauter Assistent, der deine Notizen tatsächlich kennt. Er liest getippten
Text, Handschrift, eingefügte PDF-Seiten und angehängte Office-Dateien, und er kann Seiten
anlegen und bearbeiten. Er läuft auf Wunsch komplett lokal über [Ollama](https://ollama.com)
oder über eine beliebige OpenAI-kompatible API.

> **Stand:** Das ist ein persönliches Projekt. Ich baue Project Notes für mich selbst, nutze es
> jeden Tag und stelle es offen zur Verfügung, falls es auch anderen etwas bringt. Ich arbeite in
> meiner Freizeit daran, deshalb kann manches etwas dauern. Issues, Ideen und Pull Requests sind
> trotzdem sehr willkommen. Dateiformat und Funktionen können sich noch ändern, also mach bitte
> Sicherungen von Notizen, die dir wichtig sind.

## Funktionen

- **Freie Fläche** mit Zoom und Verschieben, Hintergrund liniert, kariert, punktiert oder leer.
  Der Text bleibt auf jeder Zoomstufe sauber auf den Linien.
- **Stift** mit Druckempfindlichkeit, dazu Textmarker, Radierer und Lasso.
- **Blöcke** für Text (fett, kursiv, Überschriften, Listen, Einrückung, Farben), Tabellen,
  Formen, Bilder, PDF-Seiten, Dateianhänge und Tonaufnahmen.
- **Tags und Aufgaben:** Zeilen als Aufgabe mit anklickbarem Kästchen markieren, oder als
  Wichtig, Frage, Idee oder Definition (im Menüband oder mit Strg+1…5). Die *Übersicht* im
  Menüband sammelt alle offenen Aufgaben und Tags aus allen Notizbüchern.
- **Verknüpfungen** zwischen Seiten: `@` tippen und Seite auswählen, wie eine Erwähnung im Chat.
- **Volltextsuche** über den ganzen Vault, auch in transkribierter Handschrift.
- **Assistent** in der rechten Spalte. Du kannst ihm Fragen stellen, ihn suchen lassen oder ihn
  Änderungen machen lassen (mehr dazu unten).
- **Rückgängig** für alles, was die App tut, auch für Änderungen des Assistenten.

## Wie die Notizen gespeichert werden

Notizbücher, Abschnitte und Seiten sind ganz normale Ordner und Dateien:

```
Vault/
  Mathe/                     ← Notizbuch      (.notebook.json: Reihenfolge, Farbe)
    Analysis/                ← Abschnitt      (.section.json)
      Ableitungen.page.json  ← Seite
      Ableitungen.ink.json   ← erkannte Handschrift (abgeleitet, jederzeit löschbar)
      .strokes/<Seiten-ID>/  ← die Striche der Seite, in Häppchen à 250 Striche
      assets/                ← Bilder, PDFs, Anhänge, inhaltsadressiert benannt
  .trash/                    ← Gelöschtes, nach Zeitstempel
```

Seit Version 2 des Dateiformats liegen die Striche nicht mehr in der Seitendatei selbst, sondern
in kleinen Häppchen-Dateien unter `.strokes/`. Wenn du eine Schreibpause machst, muss deine
Cloud nur noch ein paar KB hochladen statt der ganzen Seite. Jedes Gerät schreibt neue Striche
in eigene Häppchen, so kommen sich zwei Geräte nicht in die Quere. Seiten im alten Format lassen
sich ganz normal öffnen und werden beim nächsten Speichern umgestellt.

Seiten **müssen** in einem Abschnitt liegen. Eine Datei, die direkt im Notizbuch-Ordner liegt,
taucht in der App nicht auf. Gespeichert wird atomar, und wenn dieselbe Seite auf zwei Geräten
geändert wurde, legt die App eine Konfliktkopie an, statt etwas zu überschreiben.

Ein **Speicherort** ist ein solcher `Vault/`-Ordner. Du kannst mehrere hinterlegen, zum Beispiel
einen in der Nextcloud und einen auf dem Firmenserver (*Datei → Speicherorte*). Die Notizbücher
aller Speicherorte erscheinen zusammen in einer Liste, jeweils unter dem Namen ihres
Speicherorts. Seiten lassen sich zwischen Speicherorten verschieben, und ganze Notizbücher
kannst du in der linken Spalte per Drag & Drop auf einen anderen Speicherort ziehen, auch von
einem lokalen Ordner in die Nextcloud.

Ist ein Ordner gerade nicht erreichbar, wird er als *nicht erreichbar* angezeigt und nie still
neu angelegt. Wenn du einen Speicherort entfernst, verschwindet er nur aus der Liste. Die Dateien
bleiben, wo sie sind.

**Updates:** Neue Versionen werden im Hintergrund heruntergeladen. Unter Windows werden sie
beim Beenden installiert. Bei deb und rpm erscheint der Hinweis «Installieren
und neu starten». Weil dafür Root-Rechte nötig sind, fragt das System nach deinem Passwort.
Flatpak-Updates kommen über die Software-Verwaltung, die App weist dann nur auf die neue Version
hin.

**Export:** Rechtsklick auf ein Notizbuch, einen Abschnitt oder eine Seite und dann *Als PDF
exportieren*. Ein Notizbuch kannst du auch als einzelne `.projectnotes`-Datei exportieren, zum
Weitergeben oder als Sicherung. Mit einem Doppelklick auf so eine Datei oder über *Notizbuch
importieren* im Menü eines Speicherorts kommt es als neues Notizbuch dazu.

**Nextcloud-Platzhalter:** Wenn der Nextcloud-Client eine frisch heruntergeladene Seite öffnet,
soll sie nicht im Texteditor landen. Deshalb verknüpfen die deb-, rpm- und Flatpak-Pakete die
Dateien im Notizordner mit Project Notes. Läuft die App schon, passiert sonst nichts weiter.

## Der Assistent

Eingerichtet wird er unter *Datei → Assistent*. Jedes Modell ist ein **Profil** aus Adresse,
Protokoll, Schlüssel und Modellname. Du kannst beliebig viele anlegen und im Chat zwischen ihnen
wechseln.

| Woher | Adresse | Protokoll |
|---|---|---|
| Ollama auf diesem Rechner | `http://localhost:11434` | Ollama |
| Ollama Cloud | `https://ollama.com` + Schlüssel | Ollama |
| Groq, OpenRouter, Mistral … | z. B. `https://api.groq.com/openai/v1` + Schlüssel | OpenAI-kompatibel |

Für den lokalen Betrieb reichen `ollama serve` und ein Modell, das Werkzeuge und Bilder
versteht, etwa `ollama pull gemma4`. Jedes Profil hat zwei Modellplätze, weil das beste Modell
für Werkzeuge selten auch das beste für Bilder ist.

Der Assistent nimmt immer zuerst den günstigsten Weg. Er schaut sich erst die Textübersicht
einer Seite an, dann die gespeicherte Handschrift, dann die Textebene einer PDF, und erst wenn
das alles nicht reicht, ein Bild. Handschrift wird nur einmal erkannt und in `<Seite>.ink.json`
gespeichert. Neu erkannt wird sie erst, wenn sich die Striche ändern. Was der Assistent macht,
steht aufklappbar im Verlauf, und unter jeder Antwort, die etwas geändert hat, gibt es ein
**«zurücknehmen»**.

**Datenschutz:** API-Schlüssel gehen nur an den Anbieter, zu dem sie gehören.
Der Assistent kommt an nichts heran, was ausserhalb des Vault-Ordners liegt. Mit einem
Cloud-Anbieter wird der abgefragte Inhalt an diesen Anbieter geschickt. Mit lokalem Ollama
verlässt nichts deinen Rechner.

## Tastenkürzel

| | |
|---|---|
| `Strg+Z` / `Strg+Y` | Rückgängig / Wiederholen |
| `Strg+F` | Suche |
| `Strg+K` | Verknüpfung einfügen (oder einfach `@` tippen) |
| `Tab` / `Shift+Tab` | Einrücken / Ausrücken |
| `Strg+D` | Auswahl duplizieren |
| `Strg+0` | Zoom zurücksetzen |
| `Strg+<` / `Strg+>` | Schrift kleiner / grösser |
| `Strg+F1` | Menüband ein- und ausklappen |
| `Esc` | Auswahl aufheben, Werkzeug zurücksetzen, Dialog schliessen |

## Installation

Fertige Pakete (rpm, deb, Flatpak und ein Windows-Installer) hängen an jedem
[GitHub-Release](https://github.com/SnowTimSwiss/Project-Notes/releases).

Unter Nix und NixOS startest du die App direkt aus dem Repository oder nimmst das Flake in
deine Konfiguration auf:

```bash
nix run github:SnowTimSwiss/Project-Notes
```

Ab Version 27 ist Project Notes in Rust statt mit Electron geschrieben. Notizen, Einstellungen und
der Update-Weg bleiben gleich: Eine installierte 26.x aktualisiert sich wie bei jedem anderen
Update auf 27. Die neue Fassung startet etwa dreimal so schnell, braucht halb so viel
Arbeitsspeicher, und die Pakete sind rund 15-mal kleiner ([Messungen](rust/progress/BENCHMARK.md)).

## Entwicklung

Die App liegt in [`rust/`](rust/README.md). Du brauchst eine aktuelle Rust-Toolchain, unter
Linux zusätzlich die Entwicklungsdateien von ALSA, xkbcommon und Wayland (Debian/Ubuntu:
`libasound2-dev libxkbcommon-dev libwayland-dev pkg-config`).

```bash
cd rust
cargo run --release
```

```bash
cd rust
cargo test
```

Pakete baut der Release-Workflow; von Hand geht es mit `rust/packaging/linux/build.sh` bzw.
`rust/packaging/windows/build.ps1` (Details in [rust/README.md](rust/README.md)).

Wo was liegt:

- `rust/core/`: Datenmodell, Vault, Suche, Tags, Archiv, Assistent-Anbieter, Office-Formate
- `rust/app/`: Fenster und Stifteingabe, Oberfläche (egui), Tinte auf der GPU, PDF, Audio, Updater
- `rust/packaging/`: deb, rpm, Windows-Installer und Flatpak; `flake.nix` im Hauptordner baut das Nix-Paket
- `rust/PARITY.md`: Vergleich Funktion für Funktion mit der Electron-Fassung
- `flatpak/`, `build/`: Desktop-Datei, Metainfo, MIME-Typen und Symbole für die Pakete

## KI-Offenlegung

Ein grosser Teil des Codes ist mit KI-Programmierassistenten entstanden. Ich gebe die Richtung
vor, prüfe die Änderungen und teste sie. Mehr dazu in [AI_DISCLOSURE.md](AI_DISCLOSURE.md).

## Lizenz

Copyright (C) 2026 Tim Bleuer

Project Notes ist freie Software. Du kannst sie unter den Bedingungen der GNU General Public
License, wie von der Free Software Foundation veröffentlicht, weitergeben und/oder verändern,
entweder gemäss Version 3 der Lizenz oder (nach deiner Wahl) jeder späteren Version. Das Programm
wird ohne jede Gewährleistung verbreitet. Verbindlich ist der englische Lizenztext in
[LICENSE](LICENSE).

OneNote ist eine Marke der Microsoft Corporation. Project Notes ist ein unabhängiges Projekt und
steht in keiner Verbindung zu Microsoft.
