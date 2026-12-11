#!/usr/bin/env python3
"""Stress-Seite "viel Geschriebenes": ~10 A4-Seiten Handschrift (Wörter als einzelne Striche mit
Druck), 120 Textblöcke mit Absätzen und Listen. Legt $BENCH_DIR/vault-heavy und
$BENCH_DIR/ud-{rust,electron}-heavy an.  Aufruf: BENCH_DIR=/tmp/pn-bench python3 mkheavy.py [striche]"""
import json, math, random, os, shutil, sys
S = os.environ.get('BENCH_DIR', '/tmp/pn-bench')
N = int(sys.argv[1]) if len(sys.argv) > 1 else 12000
D = S + '/vault-heavy'
shutil.rmtree(D, ignore_errors=True)
sec = D + '/Notizbuch/Abschnitt'
os.makedirs(sec + '/assets')
json.dump({"v": 2, "sectionOrder": ["Abschnitt"]}, open(D + '/Notizbuch/.notebook.json', 'w'))
json.dump({"v": 2, "pageOrder": ["Viel.page.json"]}, open(sec + '/.section.json', 'w'))
random.seed(2)
els = []
for i in range(120):
    els.append({"kind": "text", "id": f"t{i}", "x": 1000, "y": 40 + i * 110, "w": 560, "z": i,
                "html": f"<h2>Satz {i}</h2><p>Sei <b>f</b> stetig auf [a, b] und differenzierbar auf (a, b). Dann gibt es ein ξ mit f'(ξ) = (f(b) − f(a)) / (b − a). <i>Beweis</i> über den Satz von Rolle.</p><ul><li>Voraussetzung prüfen</li><li>Hilfsfunktion g bilden</li></ul>"})
strokes = []
x, y = 40.0, 60.0
for s in range(N):
    # ein "Wort": 25–45 Punkte, Schlaufen wie Schreibschrift
    n = random.randint(25, 45)
    w = random.uniform(30, 90)
    pts, bb = [], [1e9, 1e9, -1e9, -1e9]
    ph = random.uniform(0, 6)
    for j in range(n):
        t = j / (n - 1)
        px = x + t * w + 3 * math.sin(t * 14 + ph)
        py = y - 9 * abs(math.sin(t * 7 + ph)) + random.uniform(-0.4, 0.4)
        pr = 0.35 + 0.4 * math.sin(math.pi * t)
        pts += [round(px, 2), round(py, 2), round(pr, 3)]
        bb = [min(bb[0], px), min(bb[1], py), max(bb[2], px), max(bb[3], py)]
    strokes.append({"id": f"s{s}", "tool": "pen", "color": random.choice(["#1f1e1c", "#1f1e1c", "#1e4fd9"]),
                    "size": 2, "points": pts, "bbox": bb})
    x += w + random.uniform(10, 20)
    if x > 920:
        x, y = 40.0, y + 32
# Wie die App selbst speichert: Striche in Häppchen zu 250 unter .strokes/<Seiten-ID>/
page = {"v": 2, "id": "viel", "title": "Viel", "created": "2026-12-11T10:00:00Z", "modified": "2026-12-11T10:00:00Z",
        "background": "lines", "elements": els, "strokes": []}
json.dump(page, open(sec + '/Viel.page.json', 'w'))
ink = sec + '/.strokes/viel'
os.makedirs(ink)
for c in range(0, N, 250):
    json.dump({"v": 1, "strokes": strokes[c:c + 250]}, open(f"{ink}/01JBENCH{c // 250:018d}-bench.json", 'w'))
print(f"{N} Striche, {sum(len(s['points'])//3 for s in strokes)} Punkte, Seitenhöhe {y:.0f} px, "
      f"Tinte {sum(os.path.getsize(ink + '/' + f) for f in os.listdir(ink))/1e6:.1f} MB in {len(os.listdir(ink))} Häppchen")
for who in ['rust', 'electron']:
    ud = S + f'/ud-{who}-heavy'
    shutil.rmtree(ud, ignore_errors=True)
    os.makedirs(ud)
    json.dump({"spaces": [{"id": "01JBENCH000000000000000001", "name": "Viel", "path": D}]}, open(ud + '/settings.json', 'w'))
