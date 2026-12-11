//! Die offene Seite im Speicher, Änderungen als umkehrbare Ops (Port von `shared/ops.ts`).
//!
//! Striche liegen als `Arc<Stroke>`: unverändert bleibt derselbe Zeiger, so erkennt das Speichern
//! ohne Vergleich der Punkte, welche Striche neu sind (wie die Objektidentität in der
//! Electron-Fassung).

use pn_core::types::{Page, PageElement, Stroke};
use std::sync::Arc;

#[derive(Clone, Debug)]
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
    }
}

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
