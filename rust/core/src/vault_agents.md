<!-- project-notes:agents v1 -->
# Project Notes – Anleitung für KI-Agenten

> **Für Menschen:** Diese Datei hat die App Project Notes angelegt. Sie richtet sich an
> KI-Agenten wie Claude Code. Startest du einen solchen Agenten in diesem Ordner, kann er deine
> Notizen lesen und bearbeiten, über dein normales Abo und ohne API-Schlüssel in der App.
> Die App aktualisiert die Datei bei neuen Versionen. Lösch die erste Zeile, wenn du sie selbst
> anpassen willst; dann lässt die App sie in Ruhe.

## Für dich als Agent: Worum geht es?

Du arbeitest in einem **Speicherort** (Vault) der Notiz-App **Project Notes**. Das ist ein
digitales Notizbuch ähnlich wie OneNote: unendlich grosse Seiten mit Text, Stift-Strichen,
Bildern, PDFs, Tabellen, Formen und Audio. Es gibt keine Datenbank und keinen Server: Alles
liegt als JSON-Dateien in diesem Ordner, oft über Nextcloud oder Ähnliches synchronisiert.

Der Mensch, der dich hier gestartet hat, will meist eines davon:

- Fragen zu den Notizen beantworten („Was steht in meinen Analysis-Notizen über Ableitungen?“).
- Zusammenfassungen, Lernkarten oder Übersichten erstellen, oft als **neue Seite** in einem Abschnitt.
- Offene Aufgaben (`data-tag="todo"`) oder andere Tags über alle Notizbücher sammeln.
- Bestehende Seiten ergänzen, ordnen oder Notizbücher und Abschnitte anlegen.

Die App läuft dabei vielleicht gerade. Sie bemerkt deine Dateiänderungen von selbst und zeigt
sie an. Du musst nichts neu laden oder starten. Lies zuerst die Ordnerstruktur (Notizbücher und
Abschnitte sind einfach Ordner), dann die passenden `.page.json`-Dateien. Inhalt steht vor
allem in `elements[].html` der Textelemente.

## Ordnerstruktur

```text
<Speicherort>/
  vault.json                    {"v":2,"notebookOrder":[…]}  Reihenfolge der Notizbücher
  AGENTS.md, CLAUDE.md          diese Anleitung
  .trash/                       Papierkorb der App: nicht anfassen
  <Notizbuch>/                  ein Ordner = ein Notizbuch
    .notebook.json              {"v":2,"sectionOrder":[…],"color":"#…"}
    <Abschnitt>/                ein Ordner = ein Abschnitt (bis 3 Ebenen tief verschachtelbar)
      .section.json             {"v":2,"pageOrder":[…],"sectionOrder":[…],"color":"#…"}
      <Titel>.page.json         eine Seite; der Dateiname ist der Seitentitel
      assets/                   Bilder, PDFs, Dateien, Audio dieser Seiten (Name = Hash)
      .strokes/<Seiten-ID>/     Stift-Striche der Seite, in Häppchen
      <Unter-Abschnitt>/        …
```

- Reihenfolgen (`notebookOrder`, `sectionOrder`, `pageOrder`) enthalten Ordner- bzw.
  Dateinamen. Was dort fehlt, wird hinten angehängt. Du musst sie also nicht pflegen.
- Dateien und Ordner, die mit `.` beginnen, verwaltet die App. Lies sie bei Bedarf, aber ändere
  sie nicht (ausser Farbe und Reihenfolge in den `.json`-Metadateien).

## Eine Seite (`<Titel>.page.json`)

```json
{
  "v": 2,
  "id": "01JABCDEF0123456789XYZABCD",
  "title": "Titel",
  "created": "2026-12-14T09:30:00.000Z",
  "modified": "2026-12-14T09:45:00.000Z",
  "background": "lines",
  "elements": [ … ],
  "strokes": []
}
```

- `title` ist nur eine Kopie: Massgebend ist der **Dateiname**. Umbenennen heisst Datei umbenennen.
- `id`: eine eindeutige ULID. Bei neuen Seiten eine frische ULID setzen. Nie zwei Seiten mit
  derselben ID haben, und die ID bestehender Seiten nicht ändern (sonst gehen ihre Striche
  verloren).
- `background`: `blank`, `lines`, `grid` oder `dots`.
- Koordinaten sind Pixel auf der Seite: Ursprung oben links, `y` wächst nach unten. Gut lesbarer
  Inhalt beginnt etwa bei `x = 40, y = 40`. `z` legt die Stapelreihenfolge fest (grösser = oben).
- Unbekannte Felder bleiben erhalten. Lass Felder, die du nicht kennst, einfach stehen.

### Elemente (`elements`)

Jedes Element hat `kind`, eine eindeutige `id` (ULID oder beliebiger eindeutiger Text), `x`,
`y` und `z`.

| `kind`  | weitere Felder |
|---------|----------------|
| `text`  | `w` (Breite in px, z. B. 600), `html` |
| `image` | `w`, `h`, `asset`, `naturalW`, `naturalH` |
| `pdf`   | `w`, `h`, `asset`, `page` (Seitennummer ab 1) |
| `table` | `colWidths` (px je Spalte), `rows` (Liste von Zeilen, jede Zelle ein HTML-Text) |
| `shape` | `w`, `h`, `shape` (`rect` `rounded` `ellipse` `triangle` `diamond` `line` `arrow`), `stroke` (Farbe), `fill` (Farbe oder `null`), `strokeWidth` |
| `file`  | `asset`, `name`, `size` (Bytes) |
| `audio` | `asset`, `duration` (Sekunden), `created` |

`asset` ist ein Dateiname im Ordner `assets/` desselben Abschnitts.

### Text-HTML

Erlaubt ist ein kleines HTML-Subset:

- Blöcke: `<div>`, `<p>`, `<h1>`–`<h3>`, `<ul>`/`<ol>` mit `<li>`, `<blockquote>`, `<pre>`.
- Inline: `<b>`, `<i>`, `<u>`, `<s>`, `<sup>`, `<sub>`, `<code>`, `<a href="…">`, `<br>`.
- Farben und Ausrichtung über `style` (`color`, `background-color`, `text-align`, `margin-left`).
- **Tags** an einer Zeile: `<div data-tag="todo">Blatt 3 lösen</div>`. Erlaubte Tags: `todo`,
  `done`, `important`, `question`, `idea`, `definition`. Die App sammelt sie im Tags-Fenster.
  Eine erledigte Aufgabe ist `data-tag="done"`.

Beispiel für ein Textelement:

```json
{"kind":"text","id":"01JABC…","x":40,"y":40,"w":640,"z":1,
 "html":"<h1>Ableitungen</h1><div>Die <b>Ableitung</b> misst die Steigung.</div><ul><li>Potenzregel</li><li>Produktregel</li></ul><div data-tag=\"todo\">Übungsblatt 4</div>"}
```

### Stift-Striche

Handschrift liegt nicht in der Seitendatei, sondern unter
`.strokes/<Seiten-ID>/<ULID>-<Gerät>.json` als `{"v":1,"strokes":[…]}`. Ein Strich ist
`{"id","tool":"pen"|"highlighter","color","size","points":[x,y,Druck,…],"bbox":[x0,y0,x1,y1]}`.
Du kannst die Striche lesen (z. B. um zu sehen, wo auf der Seite etwas gezeichnet ist), solltest
sie aber nicht ändern. Handschrift lässt sich daraus nicht zuverlässig als Text lesen.

## Regeln für Agenten

1. **Neue Seite:** `<Abschnitt>/<Titel>.page.json` mit frischer `id`, `"v": 2`, `created` und
   `modified` als ISO-Zeit in UTC sowie `"strokes": []` anlegen. Der Titel darf keine
   `/ \ : * ? " < > |` enthalten.
2. **Seite ändern:** die Datei lesen, nur die betroffenen Elemente ändern, `modified`
   aktualisieren und die ganze Datei zurückschreiben. `id` und `strokes` nicht anfassen.
   Vorhandene Inhalte nicht ungefragt löschen.
3. **Neues Notizbuch / neuer Abschnitt:** einfach einen Ordner anlegen. Die Metadatei ist
   optional.
4. **Löschen:** nur, wenn der Mensch es ausdrücklich will. Lieber in `.trash/` verschieben als
   endgültig löschen.
5. Gültiges JSON schreiben (UTF-8, ohne Kommentare). Eine kaputte Seite kann die App nicht öffnen.
6. Ist die Seite gerade in der App offen und wird dort bearbeitet, kann es Konflikte geben. Die
   App legt dann eine Kopie „(Konflikt …)“ an. Am besten nur Seiten ändern, die gerade nicht
   bearbeitet werden.
7. Antworte dem Menschen in der Sprache, in der er schreibt (meist Deutsch).
