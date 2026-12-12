//! Formerkennung für Freihand-Striche: grob gezeichnete Linien, Kreise, Ellipsen, Drei- und
//! Rechtecke werden zu sauberen Formen. Ausgelöst wird sie nur, wenn man den Stift am Ende des
//! Strichs kurz ruhig hält (sonst würden handgeschriebene „o“ und „l“ zu Kreisen und Linien).
//!
//! Ergebnis sind wieder Tintenpunkte (x, y, Druck): die Form bleibt ein Strich mit Farbe und
//! Stärke des Stifts, lässt sich radieren, verschieben und mit Strg+Z auf den Rohstrich zurücksetzen.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Line,
    Ellipse,
    Circle,
    Triangle,
    Rectangle,
    Quad,
}

type P = [f64; 2];

fn dist(a: P, b: P) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Abstand von p zur Strecke a–b.
fn seg_dist(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-12 {
        return dist(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

fn path_len(pts: &[P]) -> f64 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// Douglas–Peucker: Indizes der Eckpunkte.
fn simplify(pts: &[P], eps: f64, out: &mut Vec<usize>, lo: usize, hi: usize) {
    if hi <= lo + 1 {
        return;
    }
    let (mut best, mut at) = (0.0, lo);
    for i in lo + 1..hi {
        let d = seg_dist(pts[i], pts[lo], pts[hi]);
        if d > best {
            best = d;
            at = i;
        }
    }
    if best > eps {
        simplify(pts, eps, out, lo, at);
        out.push(at);
        simplify(pts, eps, out, at, hi);
    }
}

/// Erkennt die Form und liefert sie als Punktfolge (Seitenkoordinaten). `None`, wenn der Strich
/// keiner Form klar genug ähnelt.
pub fn recognize(points: &[[f64; 3]]) -> Option<(Shape, Vec<P>)> {
    let pts: Vec<P> = points.iter().map(|p| [p[0], p[1]]).collect();
    if pts.len() < 3 {
        return None;
    }
    let len = path_len(&pts);
    let (first, last) = (pts[0], pts[pts.len() - 1]);
    let span = dist(first, last);
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in &pts {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let diag = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
    if diag < 12.0 {
        return None;
    }

    // Linie: Enden weit auseinander, alles nahe der Verbindung.
    if span > 0.85 * len {
        let dev = pts.iter().map(|&p| seg_dist(p, first, last)).fold(0.0, f64::max);
        if dev <= (0.06 * span).max(2.5) {
            return Some((Shape::Line, vec![first, last]));
        }
        return None;
    }

    // Ab hier nur geschlossene Formen: Ende nahe am Anfang.
    if span > 0.22 * len.max(1.0) && span > 0.3 * diag {
        return None;
    }

    // Vieleck über vereinfachten geschlossenen Pfad.
    let mut closed = pts.clone();
    closed.push(first);
    let eps = 0.07 * diag;
    let mut idx = vec![0];
    simplify(&closed, eps, &mut idx, 0, closed.len() - 1);
    idx.push(closed.len() - 1);
    let mut corners: Vec<P> = idx.iter().map(|&i| closed[i]).collect();
    corners.pop(); // Ende = Anfang
    // Der Startpunkt ist oft keine echte Ecke (mitten auf einer Seite begonnen).
    if corners.len() >= 4 {
        let n = corners.len();
        let (prev, cur, next) = (corners[n - 1], corners[0], corners[1]);
        if seg_dist(cur, prev, next) < eps {
            corners.remove(0);
        }
    }
    let poly_err = |cs: &[P]| -> f64 {
        let n = cs.len();
        let worst = pts.iter().map(|&p| (0..n).map(|i| seg_dist(p, cs[i], cs[(i + 1) % n])).fold(f64::MAX, f64::min)).fold(0.0, f64::max);
        worst / diag
    };

    // Ellipse: mittlerer Abstand vom normierten Radius 1.
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (rx, ry) = (((x1 - x0) / 2.0).max(1.0), ((y1 - y0) / 2.0).max(1.0));
    let ell_err = pts.iter().map(|p| ((((p[0] - cx) / rx).powi(2) + ((p[1] - cy) / ry).powi(2)).sqrt() - 1.0).abs()).sum::<f64>() / pts.len() as f64;

    if (3..=4).contains(&corners.len()) && poly_err(&corners) < 0.06 && ell_err > 0.06 {
        if corners.len() == 3 {
            return Some((Shape::Triangle, corners));
        }
        // Rechtwinklig? Dann als Rechteck, bei fast achsparallelen Seiten exakt ausgerichtet.
        let angle_ok = (0..4).all(|i| {
            let (a, b, c) = (corners[(i + 3) % 4], corners[i], corners[(i + 1) % 4]);
            let (u, v) = ([a[0] - b[0], a[1] - b[1]], [c[0] - b[0], c[1] - b[1]]);
            let cos = (u[0] * v[0] + u[1] * v[1]) / ((u[0].hypot(u[1])) * (v[0].hypot(v[1]))).max(1e-9);
            cos.abs() < 0.26 // ±15° um 90°
        });
        if angle_ok {
            let e = [corners[1][0] - corners[0][0], corners[1][1] - corners[0][1]];
            let tilt = e[1].atan2(e[0]).to_degrees().rem_euclid(90.0);
            if tilt < 8.0 || tilt > 82.0 {
                return Some((Shape::Rectangle, vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]));
            }
            return Some((Shape::Rectangle, corners));
        }
        return Some((Shape::Quad, corners));
    }
    if ell_err < 0.09 {
        let ratio = rx.min(ry) / rx.max(ry);
        let n = 72;
        if ratio > 0.85 {
            let r = (rx + ry) / 2.0;
            return Some((Shape::Circle, (0..=n).map(|i| {
                let t = i as f64 / n as f64 * std::f64::consts::TAU;
                [cx + r * t.cos(), cy + r * t.sin()]
            }).collect()));
        }
        return Some((Shape::Ellipse, (0..=n).map(|i| {
            let t = i as f64 / n as f64 * std::f64::consts::TAU;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        }).collect()));
    }
    None
}

/// Macht aus der Form einen Tintenzug: Ecken bleiben Ecken, lange Seiten bekommen
/// Zwischenpunkte (gleichmässiger Druck = Mittel des Rohstrichs).
pub fn to_ink(shape: Shape, outline: &[P], pressure: f64) -> Vec<f64> {
    let mut pts: Vec<P> = outline.to_vec();
    if matches!(shape, Shape::Triangle | Shape::Rectangle | Shape::Quad) {
        pts.push(pts[0]);
    }
    let mut out = Vec::new();
    let mut push = |p: P| out.extend_from_slice(&[(p[0] * 100.0).round() / 100.0, (p[1] * 100.0).round() / 100.0, (pressure * 1000.0).round() / 1000.0]);
    push(pts[0]);
    for w in pts.windows(2) {
        let n = (dist(w[0], w[1]) / 6.0).ceil().max(1.0) as usize;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wobble(pts: Vec<P>) -> Vec<[f64; 3]> {
        pts.iter().enumerate().map(|(i, p)| [p[0] + ((i * 7) % 5) as f64 * 0.4 - 0.8, p[1] + ((i * 3) % 5) as f64 * 0.4 - 0.8, 0.5]).collect()
    }

    fn along(cs: &[P], closed: bool) -> Vec<P> {
        let mut v = Vec::new();
        let n = if closed { cs.len() } else { cs.len() - 1 };
        for i in 0..n {
            let (a, b) = (cs[i], cs[(i + 1) % cs.len()]);
            for k in 0..20 {
                let t = k as f64 / 20.0;
                v.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            }
        }
        v.push(if closed { cs[0] } else { cs[cs.len() - 1] });
        v
    }

    #[test]
    fn line() {
        let s = wobble(along(&[[0.0, 0.0], [200.0, 30.0]], false));
        assert_eq!(recognize(&s).unwrap().0, Shape::Line);
    }

    #[test]
    fn circle_and_ellipse() {
        let c: Vec<P> = (0..=60).map(|i| {
            let t = i as f64 / 60.0 * std::f64::consts::TAU;
            [100.0 + 50.0 * t.cos(), 100.0 + 50.0 * t.sin()]
        }).collect();
        assert_eq!(recognize(&wobble(c)).unwrap().0, Shape::Circle);
        let e: Vec<P> = (0..=60).map(|i| {
            let t = i as f64 / 60.0 * std::f64::consts::TAU;
            [100.0 + 90.0 * t.cos(), 100.0 + 40.0 * t.sin()]
        }).collect();
        assert_eq!(recognize(&wobble(e)).unwrap().0, Shape::Ellipse);
    }

    #[test]
    fn rectangle_snaps_to_axes() {
        let s = wobble(along(&[[10.0, 10.0], [210.0, 12.0], [208.0, 110.0], [9.0, 108.0]], true));
        let (shape, cs) = recognize(&s).unwrap();
        assert_eq!(shape, Shape::Rectangle);
        assert_eq!(cs.len(), 4);
        assert_eq!(cs[0][1], cs[1][1]);
    }

    #[test]
    fn triangle() {
        let s = wobble(along(&[[0.0, 100.0], [60.0, 0.0], [120.0, 100.0]], true));
        assert_eq!(recognize(&s).unwrap().0, Shape::Triangle);
    }

    #[test]
    fn scribble_and_tiny_strokes_are_left_alone() {
        // Zickzack (Schrift) ist keine Form.
        let z: Vec<P> = (0..40).map(|i| [i as f64 * 5.0, if i % 2 == 0 { 0.0 } else { 30.0 }]).collect();
        assert!(recognize(&wobble(z)).is_none());
        // Ein kleines „o“ ist zu klein.
        let o: Vec<P> = (0..=30).map(|i| {
            let t = i as f64 / 30.0 * std::f64::consts::TAU;
            [3.0 * t.cos(), 3.0 * t.sin()]
        }).collect();
        assert!(recognize(&wobble(o)).is_none());
    }

    #[test]
    fn ink_closes_polygons() {
        let ink = to_ink(Shape::Triangle, &[[0.0, 0.0], [30.0, 0.0], [0.0, 30.0]], 0.5);
        assert_eq!(&ink[..2], &ink[ink.len() - 3..ink.len() - 1]);
    }
}
