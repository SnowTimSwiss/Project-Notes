//! Die offene Seite im Speicher, Änderungen als umkehrbare Ops (Port von `shared/ops.ts`).
//!
//! Striche liegen als `Arc<Stroke>`: unverändert bleibt derselbe Zeiger, so erkennt das Speichern
//! ohne Vergleich der Punkte, welche Striche neu sind (wie die Objektidentität in der
//! Electron-Fassung).

use pn_core::types::{Page, PageElement, Stroke};
use std::sync::Arc;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Op {
    AddStroke(Arc<Stroke>),
    DelStroke(Arc<Stroke>),
    UpdStroke { before: Arc<Stroke>, after: Arc<Stroke> },
    AddEl(PageElement),
    DelEl(PageElement),
    UpdEl { before: PageElement, after: PageElement },
}

impl Op {
    pub fn invert(&self) -> Op {
        match self {
            Op::AddStroke(s) => Op::DelStroke(s.clone()),
            Op::DelStroke(s) => Op::AddStroke(s.clone()),
            Op::UpdStroke { before, after } => Op::UpdStroke { before: after.clone(), after: before.clone() },
            Op::AddEl(e) => Op::DelEl(e.clone()),
            Op::DelEl(e) => Op::AddEl(e.clone()),
            Op::UpdEl { before, after } => Op::UpdEl { before: after.clone(), after: before.clone() },
        }
    }
}

#[derive(Clone)]
pub struct Doc {
    /// Seite ohne Striche (`strokes` bleibt leer).
    pub page: Page,
    pub strokes: Vec<Arc<Stroke>>,
    /// Zählt jede Änderung an den Strichen — der Tinten-Renderer lädt nur bei Änderung neu.
    pub ink_rev: u64,
}

impl Doc {
    pub fn from_page(mut page: Page) -> Doc {
        let strokes = std::mem::take(&mut page.strokes).into_iter().map(Arc::new).collect();
        Doc { page, strokes, ink_rev: 1 }
    }

    pub fn to_page(&self) -> Page {
        let mut p = self.page.clone();
        p.strokes = self.strokes.iter().map(|s| (**s).clone()).collect();
        p
    }

    pub fn apply(&mut self, ops: &[Op]) {
        for op in ops {
            match op {
                Op::AddStroke(s) => {
                    self.strokes.push(s.clone());
                    self.ink_rev += 1;
                }
                Op::DelStroke(s) => {
                    self.strokes.retain(|x| x.id != s.id);
                    self.ink_rev += 1;
                }
                Op::UpdStroke { after, .. } => {
                    if let Some(x) = self.strokes.iter_mut().find(|x| x.id == after.id) {
                        *x = after.clone();
                    }
                    self.ink_rev += 1;
                }
                Op::AddEl(e) => self.page.elements.push(e.clone()),
                Op::DelEl(e) => self.page.elements.retain(|x| x.id() != e.id()),
                Op::UpdEl { after, .. } => {
                    if let Some(x) = self.page.elements.iter_mut().find(|x| x.id() == after.id()) {
                        *x = after.clone();
                    }
                }
            }
        }
    }

    pub fn element(&self, id: &str) -> Option<&PageElement> {
        self.page.elements.iter().find(|e| e.id() == id)
    }

    pub fn top_z(&self) -> f64 {
        self.page.elements.iter().map(|e| e.z()).fold(0.0, f64::max) + 1.0
    }

    pub fn stroke(&self, id: &str) -> Option<&Arc<Stroke>> {
        self.strokes.iter().find(|s| s.id == id)
    }
}

/// Grösse eines Elements für Auswahl, Marquee und Bildlauf (wie `shared/elements.ts`).
pub fn element_box(el: &PageElement) -> (f64, f64) {
    match el {
        PageElement::Table(t) => (t.col_widths.iter().sum(), t.rows.len() as f64 * 34.0),
        PageElement::Image(e) => (e.w, e.h),
        PageElement::Pdf(e) => (e.w, e.h),
        PageElement::Shape(e) => (e.w, e.h),
        PageElement::Text(e) => (e.w, 60.0),
        PageElement::File(_) => (250.0, 52.0),
        PageElement::Audio(_) => (320.0, 88.0),
        PageElement::Video(e) => (e.w, e.h),
    }
}

/// Gehen durch `ops` viel Tinte oder Inhalte verloren? Dann lohnt sich vorher eine Version.
pub fn loses_much(ops: &[Op]) -> bool {
    let (mut strokes, mut elements) = (0isize, 0isize);
    let mut content = false;
    for op in ops {
        match op {
            Op::DelStroke(_) => strokes += 1,
            Op::AddStroke(_) => strokes -= 1,
            Op::DelEl(e) => {
                elements += 1;
                content |= match e {
                    PageElement::Text(t) => !t.html.trim().is_empty(),
                    _ => true,
                };
            }
            Op::AddEl(_) => elements -= 1,
            _ => {}
        }
    }
    strokes >= BIG_LOSS_STROKES || elements >= 3 || (elements > 0 && content)
}

pub const BIG_LOSS_STROKES: isize = 15;

pub fn bottom_edge(elements: &[PageElement]) -> f64 {
    elements.iter().map(|e| e.y() + element_box(e).1).fold(0.0, f64::max)
}

pub fn translate_stroke(s: &Stroke, dx: f64, dy: f64) -> Stroke {
    let mut n = s.clone();
    for i in (0..n.points.len()).step_by(3) {
        n.points[i] += dx;
        n.points[i + 1] += dy;
    }
    n.bbox = [s.bbox[0] + dx, s.bbox[1] + dy, s.bbox[2] + dx, s.bbox[3] + dy];
    n
}

/// Strich um `center` drehen (Grad, im Uhrzeigersinn auf dem Bildschirm).
pub fn rotate_stroke(s: &Stroke, center: (f64, f64), deg: f64) -> Stroke {
    let (sn, cs) = deg.to_radians().sin_cos();
    let mut n = s.clone();
    for p in n.points.chunks_exact_mut(3) {
        let (dx, dy) = (p[0] - center.0, p[1] - center.1);
        p[0] = round2(center.0 + dx * cs - dy * sn);
        p[1] = round2(center.1 + dx * sn + dy * cs);
    }
    n.bbox = bbox_of(&n.points);
    n
}

pub fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

pub fn bbox_of(flat: &[f64]) -> [f64; 4] {
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for c in flat.chunks_exact(3) {
        b[0] = b[0].min(c[0]);
        b[1] = b[1].min(c[1]);
        b[2] = b[2].max(c[0]);
        b[3] = b[3].max(c[1]);
    }
    b
}

pub fn stroke_hits_point(s: &Stroke, x: f64, y: f64, radius: f64) -> bool {
    let [x0, y0, x1, y1] = s.bbox;
    let pad = radius + s.size;
    if x < x0 - pad || x > x1 + pad || y < y0 - pad || y > y1 + pad {
        return false;
    }
    let limit = (radius + s.size / 2.0).powi(2);
    s.points.chunks_exact(3).any(|c| (c[0] - x).powi(2) + (c[1] - y).powi(2) <= limit)
}

/// Teilradierer: schneidet aus einem Strich alles heraus, was im Kreis (x, y, r) liegt (die
/// Strichbreite zählt mit). `None`, wenn der Kreis den Strich nicht berührt; sonst die übrigen
/// Stücke als flache Punktlisten (x, y, Druck), jedes mit mindestens zwei Punkten. An den
/// Schnittstellen entstehen neue Punkte genau auf dem Kreisrand, der Druck wird interpoliert.
pub fn cut_stroke(s: &Stroke, x: f64, y: f64, r: f64) -> Option<Vec<Vec<f64>>> {
    let pts: Vec<[f64; 3]> = s.points.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
    let r = r + s.size / 2.0;
    let inside = |p: &[f64; 3]| (p[0] - x).powi(2) + (p[1] - y).powi(2) <= r * r;
    if pts.len() < 2 {
        return pts.first().filter(|p| inside(p)).map(|_| Vec::new());
    }
    let mut touched = false;
    let mut pieces: Vec<Vec<[f64; 3]>> = Vec::new();
    let mut cur: Vec<[f64; 3]> = Vec::new();
    let flush = |cur: &mut Vec<[f64; 3]>, pieces: &mut Vec<Vec<[f64; 3]>>| {
        let piece = std::mem::take(cur);
        let len: f64 = piece.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum();
        if piece.len() >= 2 && len > 0.25 {
            pieces.push(piece);
        }
    };
    if inside(&pts[0]) {
        touched = true;
    } else {
        cur.push(pts[0]);
    }
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (fx, fy) = (a[0] - x, a[1] - y);
        let qa = dx * dx + dy * dy;
        let qb = 2.0 * (fx * dx + fy * dy);
        let qc = fx * fx + fy * fy - r * r;
        let disc = qb * qb - 4.0 * qa * qc;
        if qa < 1e-12 || disc <= 0.0 {
            // Doppelter Punkt oder Segment am Kreis vorbei.
            if inside(&b) {
                touched = true;
                flush(&mut cur, &mut pieces);
            } else {
                cur.push(b);
            }
            continue;
        }
        let sq = disc.sqrt();
        let (t0, t1) = ((-qb - sq) / (2.0 * qa), (-qb + sq) / (2.0 * qa));
        if t1 <= 0.0 || t0 >= 1.0 {
            cur.push(b);
            continue;
        }
        touched = true;
        let lerp = |t: f64| [a[0] + dx * t, a[1] + dy * t, a[2] + (b[2] - a[2]) * t];
        if t0 > 0.0 {
            cur.push(lerp(t0));
        }
        flush(&mut cur, &mut pieces);
        if t1 < 1.0 {
            cur.push(lerp(t1));
            cur.push(b);
        }
    }
    flush(&mut cur, &mut pieces);
    if !touched {
        return None;
    }
    let round = |v: f64| (v * 100.0).round() / 100.0;
    Some(pieces.into_iter().map(|p| p.into_iter().flat_map(|q| [round(q[0]), round(q[1]), (q[2] * 1000.0).round() / 1000.0]).collect()).collect())
}

pub fn point_in_polygon(x: f64, y: f64, poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn new_id() -> String {
    ulid::Ulid::generate().to_string()
}

#[cfg(test)]
mod cut_tests {
    use super::cut_stroke;
    use pn_core::types::{InkTool, Stroke};

    fn line(n: usize) -> Stroke {
        let points: Vec<f64> = (0..n).flat_map(|i| [i as f64 * 10.0, 0.0, 0.5]).collect();
        Stroke { id: "s".into(), tool: InkTool::Pen, color: "#000".into(), size: 2.0, bbox: super::bbox_of(&points), points, extra: Default::default() }
    }

    #[test]
    fn untouched_stroke_stays() {
        assert!(cut_stroke(&line(11), 50.0, 40.0, 5.0).is_none());
    }

    #[test]
    fn middle_cut_gives_two_pieces_ending_on_the_circle() {
        let pieces = cut_stroke(&line(11), 50.0, 0.0, 4.0).unwrap();
        assert_eq!(pieces.len(), 2);
        // r = 4 + Breite/2 = 5: Schnitt bei x = 45 und x = 55
        let a = &pieces[0];
        assert_eq!(a[a.len() - 3], 45.0);
        assert_eq!(pieces[1][0], 55.0);
        assert_eq!(pieces[1][pieces[1].len() - 3], 100.0);
    }

    #[test]
    fn cut_between_sparse_points_still_splits() {
        // Punkte nur bei 0 und 100: der Kreis liegt zwischen ihnen.
        let mut s = line(2);
        s.points = vec![0.0, 0.0, 0.5, 100.0, 0.0, 0.5];
        let pieces = cut_stroke(&s, 50.0, 0.0, 4.0).unwrap();
        assert_eq!(pieces.len(), 2);
    }

    #[test]
    fn erasing_an_end_or_everything() {
        let end = cut_stroke(&line(11), 0.0, 0.0, 4.0).unwrap();
        assert_eq!(end.len(), 1);
        assert_eq!(end[0][0], 5.0);
        assert!(cut_stroke(&line(3), 10.0, 0.0, 30.0).unwrap().is_empty());
    }
}
