//! PDF-Seiten (PdfPageBlock.tsx): gerendert mit hayro in einem eigenen Thread, in √2-Stufen je
//! nach Zoom, nur in der Nähe des sichtbaren Bereichs (sonst wird der Speicher wieder frei).

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub const STEP: f64 = std::f64::consts::SQRT_2;
const MAX_SCALE: f64 = 4.0;
const MIN_SCALE: f64 = 0.5;
/// Wie viele Dokumente der Thread offen hält.
const DOC_CACHE: usize = 4;

pub fn step_of(x: f64) -> i32 {
    ((x.max(1e-3)).ln() / STEP.ln() - 1e-9).ceil() as i32
}

/// Zielbreite in Pixeln für eine Seite mit Breite `w` (Seitenpixel) bei `zoom` und `ppp`.
pub fn target_px(w: f64, zoom: f64, ppp: f64) -> (i32, f64) {
    let zs = step_of(zoom);
    let s = step_of(w * STEP.powi(zs) * ppp);
    (s, STEP.powi(s))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub asset: String,
    pub page: u32,
}

struct Req {
    key: Key,
    path: PathBuf,
    step: i32,
    target: f64,
    dark: bool,
}

struct Done {
    key: Key,
    step: i32,
    dark: bool,
    image: Option<ColorImage>,
}

pub struct PdfPages {
    tx: Sender<Req>,
    rx: Receiver<Done>,
    textures: HashMap<Key, (i32, bool, TextureHandle)>,
    pending: HashSet<(Key, i32, bool)>,
    pub failed: HashSet<Key>,
    /// In diesem Bild angefragt (alles andere fliegt aus dem Speicher).
    seen: HashSet<Key>,
}

/// CSS `invert(1) hue-rotate(180deg)` auf ein Pixel (wie `theme::invert_hue`).
fn invert_hue(px: &mut [u8]) {
    let (r, g, b) = (1.0 - px[0] as f32 / 255.0, 1.0 - px[1] as f32 / 255.0, 1.0 - px[2] as f32 / 255.0);
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    px[0] = q(-0.574 * r + 1.430 * g + 0.144 * b);
    px[1] = q(0.426 * r + 0.430 * g + 0.144 * b);
    px[2] = q(0.426 * r + 1.430 * g - 0.856 * b);
}

fn render(docs: &mut Vec<(PathBuf, Arc<hayro::hayro_syntax::Pdf>)>, req: &Req) -> Option<ColorImage> {
    let pdf = match docs.iter().position(|(p, _)| *p == req.path) {
        Some(i) => {
            let d = docs.remove(i);
            docs.insert(0, d);
            docs[0].1.clone()
        }
        None => {
            let data = pn_core::lock::read(&req.path).ok()?;
            let pdf = Arc::new(hayro::hayro_syntax::Pdf::new(data).ok()?);
            docs.insert(0, (req.path.clone(), pdf.clone()));
            docs.truncate(DOC_CACHE);
            pdf
        }
    };
    let pages = pdf.pages();
    let page = pages.get(req.key.page.checked_sub(1)? as usize)?;
    let (w, _h) = page.render_dimensions();
    let scale = (req.target / w as f64).clamp(MIN_SCALE, MAX_SCALE) as f32;
    let cache = hayro::RenderCache::new();
    let settings = hayro::hayro_interpret::InterpreterSettings::default();
    let pix = hayro::render(
        page,
        &cache,
        &settings,
        &hayro::RenderSettings::default(),
        &hayro::PixmapSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE },
    );
    let size = [pix.width() as usize, pix.height() as usize];
    let mut bytes = pix.data_as_u8_slice().to_vec();
    if req.dark {
        for px in bytes.chunks_exact_mut(4) {
            invert_hue(px);
        }
    }
    // Weisser Hintergrund: vormultipliziert = gerade.
    Some(ColorImage::from_rgba_premultiplied(size, &bytes))
}

impl PdfPages {
    pub fn new(ctx: &Context) -> PdfPages {
        let (tx, jobs) = channel::<Req>();
        let (out, rx) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("pdf".into())
            .spawn(move || {
                let mut docs = Vec::new();
                let mut queue: Vec<Req> = Vec::new();
                loop {
                    if queue.is_empty() {
                        match jobs.recv() {
                            Ok(r) => queue.push(r),
                            Err(_) => return,
                        }
                    }
                    while let Ok(r) = jobs.try_recv() {
                        // Neuere Anfrage für dieselbe Seite ersetzt die ältere.
                        queue.retain(|q| q.key != r.key);
                        queue.push(r);
                    }
                    let req = queue.remove(0);
                    let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(&mut docs, &req))).ok().flatten();
                    if out.send(Done { key: req.key, step: req.step, dark: req.dark, image }).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("PDF-Thread");
        PdfPages { tx, rx, textures: HashMap::new(), pending: HashSet::new(), failed: HashSet::new(), seen: HashSet::new() }
    }

    /// Zu Beginn jedes Bildes: fertige Seiten als Textur übernehmen.
    pub fn begin_frame(&mut self, ctx: &Context) {
        while let Ok(d) = self.rx.try_recv() {
            self.pending.remove(&(d.key.clone(), d.step, d.dark));
            match d.image {
                Some(img) => {
                    let name = format!("pdf-{}-{}", d.key.asset, d.key.page);
                    let tex = ctx.load_texture(name, img, TextureOptions::LINEAR);
                    self.textures.insert(d.key.clone(), (d.step, d.dark, tex));
                    self.failed.remove(&d.key);
                }
                None => {
                    self.failed.insert(d.key);
                }
            }
        }
        self.seen.clear();
    }

    /// Textur für eine Seite in der Nähe des Bildschirms (fordert bei Bedarf eine schärfere an).
    pub fn texture(&mut self, key: &Key, path: impl FnOnce() -> Option<PathBuf>, step: i32, target: f64, dark: bool) -> Option<TextureHandle> {
        self.seen.insert(key.clone());
        let have = self.textures.get(key).map(|(s, d, t)| (*s, *d, t.clone()));
        let fresh = have.as_ref().map(|(s, d, _)| *s == step && *d == dark).unwrap_or(false);
        if !fresh && !self.failed.contains(key) && !self.pending.contains(&(key.clone(), step, dark)) {
            if let Some(p) = path() {
                // Der Worker ersetzt ältere Anfragen derselben Seite: deren Einträge sonst nie frei.
                self.pending.retain(|(k, _, _)| k != key);
                self.pending.insert((key.clone(), step, dark));
                let _ = self.tx.send(Req { key: key.clone(), path: p, step, target, dark });
            }
        }
        // Solange die neue Stufe rechnet, die alte zeigen (aber nie hell im Dunkelmodus).
        have.filter(|(_, d, _)| *d == dark).map(|(_, _, t)| t)
    }

    /// Am Ende des Bildes: Seiten ausserhalb der Nähe freigeben.
    pub fn end_frame(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.textures.retain(|k, _| seen.contains(k));
        self.seen = seen;
    }

    /// Wird noch irgendeine Seite gerastert?
    pub fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn is_pending(&self, key: &Key) -> bool {
        self.pending.iter().any(|(k, _, _)| k == key)
    }
}

/// Seitenzahl und Grösse (Punkte) eines PDFs — für den Import.
pub fn page_sizes(bytes: Vec<u8>) -> Option<Vec<(f32, f32)>> {
    let pdf = hayro::hayro_syntax::Pdf::new(bytes).ok()?;
    Some(pdf.pages().iter().map(|p| p.render_dimensions()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(step_of(1.0), 0);
        assert_eq!(step_of(1.41), 1);
        assert_eq!(step_of(2.0), 2);
        let (_, px) = target_px(600.0, 1.0, 1.0);
        assert!(px >= 600.0 && px < 600.0 * 1.42);
    }
}

/* ---------- Textebene (für den Assistenten: read_pdf) ---------- */

struct TextDevice {
    /// (x, y, Schriftgrösse, Text) je Glyphe, in Gerätekoordinaten (y nach unten).
    glyphs: Vec<(f64, f64, f64, String)>,
}

impl<'a> hayro::hayro_interpret::Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &hayro::hayro_interpret::kurbo::BezPath, _: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {}
    fn push_clip_path(&mut self, _: &hayro::hayro_interpret::ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<hayro::hayro_interpret::SoftMask<'a>>, _: hayro::hayro_interpret::BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>, props: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {
        for g in run.glyphs() {
            let Some(u) = g.as_unicode() else { continue };
            let text = match u {
                hayro::hayro_interpret::hayro_cmap::BfString::Char(c) => c.to_string(),
                hayro::hayro_interpret::hayro_cmap::BfString::String(s) => s,
            };
            let t = props.transform * g.transform();
            let c = t.as_coeffs();
            let size = (c[2] * c[2] + c[3] * c[3]).sqrt();
            self.glyphs.push((c[4], c[5], size, text));
        }
    }
    fn draw_image(&mut self, _: hayro::hayro_interpret::Image<'a, '_>, _: hayro::hayro_interpret::ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Textebene der Seiten `from..=to` (1-basiert), wie util/aiBridge.ts: pdfText.
pub fn pdf_text(path: &std::path::Path, from: u32, to: u32) -> Result<String, String> {
    use hayro::hayro_interpret::{Context as ICtx, InterpreterCache, InterpreterSettings, RectExt, TransformExt};
    let data = pn_core::lock::read(path).map_err(|e| e.to_string())?;
    let pdf = hayro::hayro_syntax::Pdf::new(data).map_err(|_| "Die PDF-Datei konnte nicht gelesen werden.".to_string())?;
    let pages = pdf.pages();
    let total = pages.len() as u32;
    let mut out = Vec::new();
    for n in from.max(1)..=to.min(total) {
        let page = &pages[(n - 1) as usize];
        let cache = InterpreterCache::new();
        let transform = page.initial_transform(true).to_kurbo();
        let (w, h) = page.render_dimensions();
        let bbox = hayro::hayro_interpret::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64);
        let _ = page.intersected_crop_box().to_kurbo();
        let mut ctx = ICtx::new(transform, bbox, &cache, page.xref(), InterpreterSettings::default());
        let mut dev = TextDevice { glyphs: Vec::new() };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hayro::hayro_interpret::interpret_page(page, &mut ctx, &mut dev)));
        // Zeilen über die y-Lage trennen (wie pdf.js-Textstücke), Leerzeichen über Abstände.
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        let mut last: Option<(f64, f64, f64)> = None;
        for (x, y, size, t) in dev.glyphs {
            if let Some((lx, ly, ls)) = last {
                if (y - ly).abs() > 2.0 {
                    lines.push(line.trim().to_string());
                    line.clear();
                } else if x - lx > ls.max(size) * 0.25 && !line.ends_with(' ') && !t.starts_with(' ') {
                    line.push(' ');
                }
            }
            // Ende der Glyphe grob schätzen: halbe Schriftgrösse je Zeichen.
            let adv = size * 0.5 * t.chars().count() as f64;
            line.push_str(&t);
            last = Some((x + adv, y, size));
        }
        if !line.trim().is_empty() {
            lines.push(line.trim().to_string());
        }
        out.push(format!("--- Seite {n} von {total} ---\n{}", lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")));
    }
    Ok(out.join("\n\n"))
}
