#!/usr/bin/env python3
"""Testseite für den Vergleich: 8 Textblöcke, 400 Striche à 80 Punkte, 3 PDF-Seiten, SVG, Aufnahme.
Aufruf: BENCH_DIR=/tmp/pn-bench python3 mkvault.py  (vorher: node mkpdf.js $BENCH_DIR/skript.pdf)"""
import json, math, random, os, shutil
S = os.environ.get('BENCH_DIR', '/tmp/pn-bench')
HERE = os.path.dirname(os.path.abspath(__file__))
D = S + '/vault'
shutil.rmtree(D, ignore_errors=True)
sec = D + '/Notizbuch/Abschnitt'
os.makedirs(sec + '/assets')
shutil.copy(S + '/skript.pdf', sec + '/assets/skript.pdf')
open(sec + '/assets/logo.svg', 'w').write('<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><rect x="4" y="4" width="112" height="72" rx="10" fill="#1e6fd9"/><circle cx="40" cy="40" r="22" fill="#ffd23f"/></svg>')
shutil.copy(HERE + '/../../app/testdata/chromium-mediarecorder.webm', sec + '/assets/rec.webm')
json.dump({"v": 2, "sectionOrder": ["Abschnitt"]}, open(D + '/Notizbuch/.notebook.json', 'w'))
json.dump({"v": 2, "pageOrder": ["Bench.page.json"]}, open(sec + '/.section.json', 'w'))
random.seed(1)
els = []
for i in range(8):
    els.append({"kind": "text", "id": f"t{i}", "x": 60, "y": 40 + i * 90, "w": 520, "z": i, "html": f"<p><b>Abschnitt {i}</b>: Eine Folge konvergiert gegen a, wenn es zu jedem Epsilon ein N gibt.</p><ul><li>Punkt eins</li><li>Punkt zwei</li></ul>"})
for k in range(3):
    els.append({"kind": "pdf", "id": f"p{k}", "x": 640, "y": 40 + k * 1236, "w": 860, "h": 1216, "z": 20 + k, "asset": "skript.pdf", "page": k})
els.append({"kind": "image", "id": "i1", "x": 60, "y": 800, "w": 240, "h": 160, "z": 40, "asset": "logo.svg", "naturalW": 120, "naturalH": 80})
els.append({"kind": "audio", "id": "a1", "x": 60, "y": 1000, "z": 41, "asset": "rec.webm", "duration": 3, "created": "2026-12-11T10:00:00Z"})
strokes = []
for s in range(400):
    x0, y0 = random.uniform(40, 1400), random.uniform(40, 1600)
    pts = []
    bb = [1e9, 1e9, -1e9, -1e9]
    for j in range(80):
        x = x0 + j * 2.5
        y = y0 + 15 * math.sin(j / 6 + s)
        pts += [round(x, 2), round(y, 2), 0.5]
        bb = [min(bb[0], x), min(bb[1], y), max(bb[2], x), max(bb[3], y)]
    strokes.append({"id": f"s{s}", "tool": "pen", "color": "#1f1e1c", "size": 2, "points": pts, "bbox": bb})
page = {"v": 2, "id": "bench", "title": "Bench", "created": "2026-12-11T10:00:00Z", "modified": "2026-12-11T10:00:00Z", "background": "lines", "elements": els, "strokes": strokes}
json.dump(page, open(sec + '/Bench.page.json', 'w'))
for who in ['rust', 'electron']:
    ud = S + f'/ud-{who}'
    shutil.rmtree(ud, ignore_errors=True)
    os.makedirs(ud)
    json.dump({"spaces": [{"id": "01JBENCH000000000000000000", "name": "Bench", "path": D}]}, open(ud + '/settings.json', 'w'))
