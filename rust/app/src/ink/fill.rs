//! Farbeimer: eine von Tinte umschlossene Fläche füllen.
//!
//! Die Striche der Umgebung werden in ein Raster gezeichnet, vom Tipp-Punkt aus wird geflutet und
//! der Rand der Fläche wieder als Polygon abgelesen. Gespeichert wird er als normaler Strich mit
//! `"fill": true`: Jeder Punkt ist `[x, y, neu]`, `neu = 1` beginnt einen weiteren Ring (Löcher).
//! So synchronisieren, verschieben und löschen sich Füllungen wie Handschrift.

use pn_core::types::{InkTool, Stroke};
use std::collections::HashMap;
use std::sync::Arc;

/// Lücken bis etwa doppelt so breit gelten als geschlossen (Seiteneinheiten).
const GAP: f64 = 2.0;
/// Mehr Rasterzellen werden nicht angelegt; die Zellen werden dann gröber.
const MAX_CELLS: f64 = 3_000_000.0;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum FillError {
    /// Die Fläche läuft aus dem sichtbaren Bereich hinaus.
    Open,
    /// Genau auf eine Linie getippt.
    OnLine,
}

/// Ringe (`[x, y, neu]`) der Fläche um `seed` innerhalb von `area` (x0, y0, x1, y1).
pub fn flood(strokes: &[Arc<Stroke>], area: [f64; 4], seed: (f64, f64), cell: f64) -> Result<Vec<f64>, FillError> {
    let (aw, ah) = ((area[2] - area[0]).max(1.0), (area[3] - area[1]).max(1.0));
    let cell = cell.max((aw * ah / MAX_CELLS).sqrt()).max(0.25);
    let (w, h) = ((aw / cell).ceil() as usize + 1, (ah / cell).ceil() as usize + 1);
    let mut wall = vec![false; w * h];
    for s in strokes {
        if s.is_fill() || s.tool == InkTool::Highlighter {
            continue;
        }
        let r = s.size / 2.0 * 0.8 + GAP;
        if s.bbox[2] + r < area[0] || s.bbox[0] - r > area[2] || s.bbox[3] + r < area[1] || s.bbox[1] - r > area[3] {
            continue;
        }
        let pts: Vec<(f64, f64)> = s.points.chunks_exact(3).map(|p| (p[0] - area[0], p[1] - area[1])).collect();
        for i in 0..pts.len() {
            draw_segment(&mut wall, w, h, cell, pts[i], pts[(i + 1).min(pts.len() - 1)], r);
        }
    }

    let (sx, sy) = (((seed.0 - area[0]) / cell) as isize, ((seed.1 - area[1]) / cell) as isize);
    if sx < 0 || sy < 0 || sx >= w as isize || sy >= h as isize {
        return Err(FillError::Open);
    }
    let start = sy as usize * w + sx as usize;
    if wall[start] {
        return Err(FillError::OnLine);
    }
    let mut inside = vec![false; w * h];
    inside[start] = true;
    let mut todo = vec![start];
    while let Some(i) = todo.pop() {
        let (x, y) = (i % w, i / w);
        if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
            return Err(FillError::Open);
        }
        for n in [i - 1, i + 1, i - w, i + w] {
            if !inside[n] && !wall[n] {
                inside[n] = true;
                todo.push(n);
            }
        }
    }

    // Unter die Linien wachsen lassen, damit zwischen Strich und Farbe kein Spalt bleibt.
    for _ in 0..((GAP / cell).ceil() as usize + 1) {
        let grow: Vec<usize> = (0..w * h)
            .filter(|&i| {
                let (x, y) = (i % w, i / w);
                wall[i] && !inside[i] && x > 0 && y > 0 && x < w - 1 && y < h - 1 && [i - 1, i + 1, i - w, i + w].iter().any(|&n| inside[n])
            })
            .collect();
        for i in grow {
            inside[i] = true;
        }
    }

    let mut out = Vec::new();
    for ring in trace(&inside, w, h) {
        let pts: Vec<(f64, f64)> = ring.iter().map(|&(x, y)| (area[0] + x as f64 * cell, area[1] + y as f64 * cell)).collect();
        let simple = simplify(&pts, cell * 0.9);
        if simple.len() < 3 {
            continue;
        }
        for (i, (x, y)) in simple.iter().enumerate() {
            out.extend([(x * 100.0).round() / 100.0, (y * 100.0).round() / 100.0, if i == 0 { 1.0 } else { 0.0 }]);
        }
    }
    Ok(out)
}

fn draw_segment(wall: &mut [bool], w: usize, h: usize, cell: f64, a: (f64, f64), b: (f64, f64), r: f64) {
    let x0 = (((a.0.min(b.0) - r) / cell).floor().max(0.0)) as usize;
    let y0 = (((a.1.min(b.1) - r) / cell).floor().max(0.0)) as usize;
    let x1 = (((a.0.max(b.0) + r) / cell).ceil().max(0.0) as usize).min(w - 1);
    let y1 = (((a.1.max(b.1) + r) / cell).ceil().max(0.0) as usize).min(h - 1);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = ((x as f64 + 0.5) * cell, (y as f64 + 0.5) * cell);
            let t = if l2 == 0.0 { 0.0 } else { (((px - a.0) * dx + (py - a.1) * dy) / l2).clamp(0.0, 1.0) };
            if (px - a.0 - t * dx).powi(2) + (py - a.1 - t * dy).powi(2) <= r * r {
                wall[y * w + x] = true;
            }
        }
    }
}

/// Ränder zwischen innen und aussen als geschlossene Züge über die Zellecken.
fn trace(inside: &[bool], w: usize, h: usize) -> Vec<Vec<(usize, usize)>> {
    let mut next: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            if !inside[i] {
                continue;
            }
            let mut edge = |from, to| next.entry(from).or_default().push(to);
            if !inside[i - w] {
                edge((x, y), (x + 1, y));
            }
            if !inside[i + 1] {
                edge((x + 1, y), (x + 1, y + 1));
            }
            if !inside[i + w] {
                edge((x + 1, y + 1), (x, y + 1));
            }
            if !inside[i - 1] {
                edge((x, y + 1), (x, y));
            }
        }
    }
    let mut starts: Vec<(usize, usize)> = next.keys().copied().collect();
    starts.sort_unstable_by_key(|&(x, y)| (y, x));
    let mut rings = Vec::new();
    for start in starts {
        while next.get(&start).is_some_and(|v| !v.is_empty()) {
            let mut ring = vec![start];
            let mut at = start;
            while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
                if to == start {
                    break;
                }
                ring.push(to);
                at = to;
            }
            rings.push(ring);
        }
    }
    rings
}

/// Douglas-Peucker für einen geschlossenen Zug.
fn simplify(pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let far = (1..pts.len()).max_by(|&a, &b| dist2(pts[0], pts[a]).total_cmp(&dist2(pts[0], pts[b]))).unwrap_or(1);
    let mut closed = pts.to_vec();
    closed.push(pts[0]);
    let mut keep = vec![false; closed.len()];
    keep[0] = true;
    keep[far] = true;
    let mut todo = vec![(0, far), (far, closed.len() - 1)];
    while let Some((a, b)) = todo.pop() {
        let (p, q) = (closed[a], closed[b]);
        let len = dist2(p, q).sqrt();
        let off = |r: (f64, f64)| if len == 0.0 { dist2(p, r).sqrt() } else { ((q.0 - p.0) * (p.1 - r.1) - (p.0 - r.0) * (q.1 - p.1)).abs() / len };
        if let Some((i, d)) = (a + 1..b).map(|i| (i, off(closed[i]))).max_by(|x, y| x.1.total_cmp(&y.1)) {
            if d > eps {
                keep[i] = true;
                todo.push((a, i));
                todo.push((i, b));
            }
        }
    }
    (0..pts.len()).filter(|&i| keep[i]).map(|i| pts[i]).collect()
}

fn dist2(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// Ringe einer gespeicherten Füllung.
pub fn rings(points: &[f64]) -> Vec<Vec<[f64; 2]>> {
    let mut out: Vec<Vec<[f64; 2]>> = Vec::new();
    for p in points.chunks_exact(3) {
        if p[2] >= 0.5 || out.is_empty() {
            out.push(Vec::new());
        }
        if let Some(r) = out.last_mut() {
            r.push([p[0], p[1]]);
        }
    }
    out
}

/// Liegt der Punkt in der gefüllten Fläche (gerade/ungerade, Löcher zählen nicht)?
pub fn contains(points: &[f64], x: f64, y: f64) -> bool {
    let mut inside = false;
    for ring in rings(points) {
        let mut j = ring.len() - 1;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[j]);
            if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pts: &[(f64, f64)]) -> Arc<Stroke> {
        let points: Vec<f64> = pts.iter().flat_map(|&(x, y)| [x, y, 0.5]).collect();
        let bbox = crate::ui::doc::bbox_of(&points);
        Arc::new(Stroke { id: "s".into(), tool: InkTool::Pen, color: "#000".into(), size: 2.0, points, bbox, extra: Default::default() })
    }

    fn square(a: f64, b: f64) -> Arc<Stroke> {
        line(&[(a, a), (b, a), (b, b), (a, b), (a, a)])
    }

    #[test]
    fn fills_closed_shapes_and_leaves_holes() {
        let strokes = [square(20.0, 120.0), square(60.0, 80.0)];
        let f = flood(&strokes, [0.0, 0.0, 200.0, 200.0], (30.0, 30.0), 1.0).unwrap();
        assert_eq!(rings(&f).len(), 2);
        assert!(contains(&f, 30.0, 30.0));
        assert!(contains(&f, 21.0, 70.0), "die Farbe reicht bis unter die Linie");
        assert!(!contains(&f, 70.0, 70.0), "das innere Quadrat bleibt frei");
        assert!(!contains(&f, 10.0, 10.0));
    }

    #[test]
    fn open_outlines_and_lines_are_refused() {
        let gap = [line(&[(20.0, 20.0), (120.0, 20.0), (120.0, 120.0), (20.0, 120.0), (20.0, 50.0)])];
        assert_eq!(flood(&gap, [0.0, 0.0, 200.0, 200.0], (60.0, 60.0), 1.0), Err(FillError::Open));
        let shut = [square(20.0, 120.0)];
        assert_eq!(flood(&shut, [0.0, 0.0, 200.0, 200.0], (20.0, 60.0), 1.0), Err(FillError::OnLine));
        // Eine kleine Lücke von gut 3 Einheiten zählt als zu.
        let small = [line(&[(20.0, 20.0), (120.0, 20.0), (120.0, 120.0), (20.0, 120.0), (20.0, 23.5)])];
        assert!(flood(&small, [0.0, 0.0, 200.0, 200.0], (60.0, 60.0), 1.0).is_ok());
    }
}
