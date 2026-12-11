# Rust-Fassung gegen Electron 26.8.3 (Stand 11.12.2026)

Gemessen in einem Linux-Container (4 Kerne) unter Xvfb **ohne GPU**: beide Fassungen zeichnen
mit Mesa/llvmpipe in Software. Electron 44 aus dem Repository (`electron-vite build`), Rust als
Release-Build. Dieselbe Testseite für beide: 8 Textblöcke, 400 Striche mit je 80 Punkten,
3 PDF-Seiten, ein SVG-Bild, eine Aufnahme (`bench/mkvault.py`). Startwerte sind Mediane aus
5 Läufen, alles andere aus 3.

| | Rust | Electron | |
|---|---:|---:|---|
| Fenster erscheint nach dem Start | 35 ms¹ | 200 ms | 5–6× schneller |
| Oberfläche fertig gezeichnet | 395 ms¹ | 509 ms | ~20 % schneller |
| Testseite öffnen bis zum fertigen Bild | 374 ms | 303 ms | gleich auf (Messraster ~80 ms) |
| Arbeitsspeicher (PSS, ganzer Prozessbaum) mit offener Seite | 192 MB | 396 MB | halb so viel |
| Prozesse | 1 | 6 | |
| CPU im Leerlauf | 0,1–0,2 % | 0,0 % | beide praktisch null |
| CPU-Zeit für 80 Mausrad-Schritte (ohne GPU) | 36,5 s | 2,4 s | **Rust 15× mehr**, siehe unten |
| deb-Paket | 8,4 MB | 128,6 MB | 15× kleiner |
| installiert (deb) | 28,7 MB | 393 MB | 14× kleiner |
| AppImage | 12,0 MB | 161,7 MB | 13× kleiner |
| rpm | 12,1 MB | 106,4 MB | 9× kleiner |

¹ Nach dem Start-Umbau (Schriften und Notizbuch-Daten werden in einem eigenen Thread geladen,
während Fenster und OpenGL entstehen; die Zwischenablage wird erst bei Bedarf geöffnet).
Vorher 53 / 403 ms im direkten Wechsel-Vergleich (Median aus 8), in der ersten Messung 62 / 411 ms.
Mit `PROJECT_NOTES_TRACE_START=1` schreibt die App die Zeitpunkte der Startschritte auf stderr:
erstes Bild gezeigt nach ~210–250 ms, davon ~60 ms OpenGL-Aufbau und ~60 ms Puffertausch –
beides fast nur Software-OpenGL (llvmpipe) dieses Testrechners; mit einer (i)GPU fällt das weg.

Die Electron-Paketgrössen stammen aus dem Release v26.8.3. Den Windows-Installer der Rust-Fassung
gibt es erst nach dem ersten Release-Lauf; das Programm allein ist unter Linux 29 MB gross.

## Viel Geschriebenes

Stress-Seite aus `bench/mkheavy.py`: 12 000 Striche mit Druck (420 000 Punkte, etwa 28 A4-Seiten
Handschrift, gespeichert wie von der App in 48 Häppchen unter `.strokes/`) und 120 Textblöcke.
`bench/heavy.sh` misst mit `PROJECT_NOTES_TRACE_FRAMES=1` die Zeit, die die App pro Bild selbst
braucht (Oberfläche aufbauen, zerlegen, GL-Befehle absetzen; ohne Puffertausch):

| App-Zeit pro Bild (Median / 95 %) | vorher | jetzt |
|---|---:|---:|
| Scrollen | 29,0 / 35,2 ms | 4,9 / 6,2 ms |
| Zoomen | 33,3 / 49,5 ms | 4,4 / 22,1 ms |
| Schreiben mit der Maus | 27,7 / 38,1 ms | 1,9 / 2,9 ms |
| Seite öffnen (Einlesen + Zerlegen + Hochladen) | ≈ 160 + 440 + 110 ms | ≈ 60 + 120 + 80 ms |

Was sich geändert hat, ohne dass sich am Bild etwas ändert (alt und neu sind an mehreren
Scrollpositionen pixelgleich):

- **Nur sichtbare Striche zeichnen.** Vorher ging in jedem Bild der ganze Vertex-Puffer an die
  GPU, auch alles ausserhalb des Fensters. Jetzt kennt der Renderer den Rahmen jedes Strichs und
  zeichnet nur die Index-Bereiche, die ins Bild ragen, in derselben Reihenfolge.
- **Tinten-Häppchen direkt einlesen** statt über `serde_json::Value` (etwa dreimal so schnell).
  Ist ein Strich kaputt, liest die App das Häppchen wie bisher tolerant und lässt nur ihn weg.
- **Striche beim Öffnen auf alle Kerne verteilt zerlegen**, mit einem Zerleger pro Thread.
  Unveränderte Striche erkennt der Cache jetzt am selben `Arc`, ohne alle Punkte neu zu hashen.

Zum Vergleich mit Electron auf derselben Seite (CPU-Sekunden, ganzer Prozessbaum, ohne GPU):
Öffnen 0,9 / 0,6 s, Scrollen 35,9 / 2,1 s, Schreiben 11,4 / 3,9 s, Speicher 497 / 627 MB. Das
ist dasselbe Bild wie im Abschnitt unten: Die Summe ist fast ganz Software-OpenGL für das ganze
Fenster in jedem Bild (die Rust-Fassung zeichnet jetzt auch mehr Bilder pro Sekunde, weil jedes
billiger ist). Mit einer GPU, auch einer iGPU, bleiben davon die 2–5 ms App-Zeit pro Bild.

## Scrollen ohne GPU

Ohne Grafikkarte ist die Rust-Fassung beim Scrollen und Zoomen deutlich teurer. Die Zeit liegt zu
95 % in den llvmpipe-Threads von Mesa, also in der Software-Nachbildung der GPU, nicht im
Programm (das Programm selbst braucht 0,8 s). Mit einer fast leeren Seite ist es genauso teuer,
und ohne Multisampling ändert sich nichts. Es liegt also an der Bildwiederholung: egui zeichnet
in jedem Bild das ganze Fenster neu und rendert während des Scrollens durchgehend, Chromium
zeichnet nur die geänderten Kacheln.

Mit einer echten GPU kostet das kaum etwas. Ohne GPU, also in virtuellen Maschinen, über
Remote-Desktop oder mit Windows' „Microsoft Basic Render Driver“, hat die Rust-Fassung dagegen
spürbar mehr Last. Gegenmittel wären: nur die geänderten Bereiche neu zeichnen oder die
Bildrate bei Software-Rendering begrenzen.

Nicht gemessen, weil es in diesem Container nicht geht: echte GPU, Windows, Stiftlatenz.

## Selbst messen

```bash
export BENCH_DIR=/tmp/pn-bench; mkdir -p $BENCH_DIR
node rust/progress/bench/mkpdf.js $BENCH_DIR/skript.pdf     # braucht Playwright
python3 rust/progress/bench/mkvault.py
Xvfb :99 -screen 0 1400x900x24 &
rust/progress/bench/start.sh rust      # ms bis Fenster, ms bis Oberfläche
rust/progress/bench/run.sh rust        # Fenster, Seite öffnen, PSS MB, CPU % Leerlauf, Prozesse
rust/progress/bench/scroll.sh rust     # CPU-Sekunden für 80 Mausrad-Schritte
rust/progress/bench/heavy.sh           # Stress-Seite: App-Zeit pro Bild je Phase (legt sie selbst an)
```

Für Electron dasselbe mit `electron` (vorher `npm ci && npx electron-vite build`). Die
Bildschirmfotos `13-bench-rust.png` und `13-bench-electron.png` zeigen die Testseite in beiden
Fassungen.
