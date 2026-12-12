//! Kleine Seitenvorschau für die Seitenliste: Tinte und grobe Umrisse der Objekte, im
//! Hintergrund mit tiny-skia gerastert und pro Datei und Änderungszeit zwischengespeichert.

use super::theme;
use egui::{Color32, ColorImage, TextureHandle};
use pn_core::types::{InkTool, Page, PageElement};
use pn_core::vault::Vault;
use resvg::tiny_skia::{self, Paint, PathBuilder, Pixmap, Rect as SkRect, Stroke as SkStroke, Transform};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};

/// Grösse in Punkten (gerastert mit doppelter Auflösung).
pub const W: f32 = 56.0;
pub const H: f32 = 40.0;
const SCALE: u32 = 2;

struct Job {
    vault: Vault,
    file: String,
    modified: f64,
    dark: bool,
}

type Done = (String, f64, bool, Option<ColorImage>);

pub struct Thumbs {
    /// Datei → (Änderungszeit, dunkel, Textur; `None` = leere Seite).
    cache: HashMap<String, (f64, bool, Option<TextureHandle>)>,
    pending: HashSet<String>,
    jobs: Option<Sender<Job>>,
    done: Option<Receiver<Done>>,
}

impl Default for Thumbs {
    fn default() -> Self {
        Thumbs { cache: HashMap::new(), pending: HashSet::new(), jobs: None, done: None }
    }
}

impl Thumbs {
    fn worker(&mut self, ctx: &egui::Context) -> &Sender<Job> {
        if self.jobs.is_none() {
            let (jtx, jrx) = channel::<Job>();
            let (dtx, drx) = channel::<Done>();
            let ctx = ctx.clone();
            let _ = std::thread::Builder::new().name("thumbs".into()).spawn(move || {
                while let Ok(job) = jrx.recv() {
                    let img = job.vault.read_page(&job.file, true).ok().and_then(|lp| rasterize(&lp.page, job.dark));
                    if dtx.send((job.file, job.modified, job.dark, img)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
            self.jobs = Some(jtx);
            self.done = Some(drx);
        }
        self.jobs.as_ref().unwrap()
    }

    /// Vorschau für eine Seite; stösst bei Bedarf das Rastern an. `None`, solange sie fehlt
    /// oder die Seite leer ist.
    pub fn get(&mut self, ctx: &egui::Context, vault: &Vault, file: &str, modified: f64, dark: bool) -> Option<TextureHandle> {
        if let Some(rx) = &self.done {
            for (f, m, d, img) in rx.try_iter() {
                self.pending.remove(&f);
                let tex = img.map(|i| ctx.load_texture(format!("thumb:{f}"), i, egui::TextureOptions::LINEAR));
                self.cache.insert(f, (m, d, tex));
            }
        }
        let fresh = self.cache.get(file).map(|(m, d, _)| *m == modified && *d == dark).unwrap_or(false);
        if !fresh && !self.pending.contains(file) {
            self.pending.insert(file.to_string());
            let job = Job { vault: vault.reader(), file: file.to_string(), modified, dark };
            let _ = self.worker(ctx).send(job);
        }
        // Bis die neue da ist, die alte zeigen (kein Flackern beim Speichern).
        self.cache.get(file).and_then(|(_, _, t)| t.clone())
    }
}

fn sk_color(c: Color32, alpha: f32) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(c.r(), c.g(), c.b(), (c.a() as f32 * alpha) as u8)
}

/// Rastert die Seite in eine Vorschau (transparenter Grund).
pub fn rasterize(page: &Page, dark: bool) -> Option<ColorImage> {
    let (pw, ph) = ((W as u32) * SCALE, (H as u32) * SCALE);
    // Belegter Bereich
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut grow = |a: f64, b: f64, c: f64, d: f64| {
        x0 = x0.min(a);
        y0 = y0.min(b);
        x1 = x1.max(c);
        y1 = y1.max(d);
    };
    for s in &page.strokes {
        grow(s.bbox[0] - s.size, s.bbox[1] - s.size, s.bbox[2] + s.size, s.bbox[3] + s.size);
    }
    for e in &page.elements {
        let (w, h) = super::doc::element_box(e);
        grow(e.x(), e.y(), e.x() + w, e.y() + h);
    }
    if x0 > x1 {
        return None;
    }
    // Ausschnitt ab der linken oberen Ecke des Inhalts, mindestens 500 Punkte breit (ein
    // einzelnes Wort soll nicht die ganze Vorschau füllen).
    let aspect = (pw as f64) / (ph as f64);
    let mut vw = (x1 - x0).max(500.0);
    let mut vh = y1 - y0;
    if vw / vh.max(1.0) < aspect {
        vw = vh * aspect;
    } else {
        vh = vw / aspect;
    }
    let pad = 0.04 * vw;
    let s = (pw as f64) / (vw + 2.0 * pad);
    let tx = |x: f64| ((x - x0 + pad) * s) as f32;
    let ty = |y: f64| ((y - y0 + pad) * s) as f32;
    let _ = vh;

    let mut pix = Pixmap::new(pw, ph)?;
    let ink_default = if dark { Color32::from_gray(230) } else { Color32::from_rgb(0x1b, 0x1d, 0x22) };
    let muted = if dark { Color32::from_gray(110) } else { Color32::from_gray(185) };
    let block = if dark { Color32::from_gray(70) } else { Color32::from_gray(222) };
    let fill = |pix: &mut Pixmap, r: Option<SkRect>, c: Color32| {
        if let Some(r) = r {
            let mut paint = Paint::default();
            paint.set_color(sk_color(c, 1.0));
            pix.fill_rect(r, &paint, Transform::identity(), None);
        }
    };
    let outline = |pix: &mut Pixmap, r: Option<SkRect>, c: Color32| {
        if let Some(r) = r {
            let path = PathBuilder::from_rect(r);
            let mut paint = Paint::default();
            paint.set_color(sk_color(c, 1.0));
            paint.anti_alias = true;
            pix.stroke_path(&path, &paint, &SkStroke { width: 1.0, ..Default::default() }, Transform::identity(), None);
        }
    };
    for e in &page.elements {
        let (w, h) = super::doc::element_box(e);
        let r = SkRect::from_xywh(tx(e.x()), ty(e.y()), (w * s) as f32, (h * s) as f32);
        match e {
            PageElement::Text(t) => {
                // Textzeilen als graue Balken, ungefähr so viele wie der Text Zeilen hat.
                let text_len = super::richtext::parse_html(&t.html).blocks.iter().map(|b| b.text().chars().count().max(1)).collect::<Vec<_>>();
                let row_h = (24.0 * s) as f32;
                let mut y = ty(e.y()) + row_h * 0.35;
                let full = (t.w * s) as f32;
                'outer: for n in text_len {
                    let mut left = n as f32;
                    while left > 0.0 {
                        let frac = (left / (t.w as f32 / 8.5)).min(1.0);
                        fill(&mut pix, SkRect::from_xywh(tx(e.x()), y, (full * frac).max(2.0), (row_h * 0.38).max(1.2)), muted);
                        y += row_h;
                        left -= t.w as f32 / 8.5;
                        if y > ph as f32 {
                            break 'outer;
                        }
                    }
                }
            }
            PageElement::Image(_) | PageElement::Pdf(_) => fill(&mut pix, r, block),
            _ => outline(&mut pix, r, muted),
        }
    }
    for st in &page.strokes {
        let pts: Vec<f64> = st.points.clone();
        if pts.len() < 3 {
            continue;
        }
        let mut pb = PathBuilder::new();
        pb.move_to(tx(pts[0]), ty(pts[1]));
        if pts.len() == 3 {
            pb.line_to(tx(pts[0]) + 0.01, ty(pts[1]));
        }
        for c in pts.chunks_exact(3).skip(1) {
            pb.line_to(tx(c[0]), ty(c[1]));
        }
        let Some(path) = pb.finish() else { continue };
        let mut c = theme::parse_css_color(&st.color).unwrap_or(ink_default);
        if dark {
            c = theme::invert_hue(c);
        }
        let hl = st.tool == InkTool::Highlighter;
        let mut paint = Paint::default();
        paint.set_color(sk_color(c, if hl { 0.4 } else { 1.0 }));
        paint.anti_alias = true;
        let stroke = SkStroke { width: ((st.size * s) as f32).max(0.7), line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        pix.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
    let data = pix.take();
    // tiny-skia liefert vormultipliziertes RGBA.
    Some(ColorImage::from_rgba_premultiplied([pw as usize, ph as usize], &data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pn_core::types::Stroke;

    #[test]
    fn empty_page_has_no_thumb_and_ink_shows_up() {
        let mut page = Page::new("x");
        assert!(rasterize(&page, false).is_none());
        let points = vec![10.0, 10.0, 0.5, 300.0, 200.0, 0.5];
        page.strokes.push(Stroke { id: "a".into(), tool: InkTool::Pen, color: "#000000".into(), size: 4.0, bbox: [10.0, 10.0, 300.0, 200.0], points, extra: Default::default() });
        let img = rasterize(&page, false).unwrap();
        assert_eq!(img.resolution(), [112, 80]);
        assert!(img.pixels().iter().any(|p| p.a() > 200));
    }
}
