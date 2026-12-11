//! PDF-Export (util/exportPdf.ts, canvas/rasterize.tsx: rasterizeSheets, main/pdf.ts).
//!
//! Jede Seite wird mit demselben Zeichencode wie auf dem Bildschirm in ein unsichtbares Bild
//! gerendert (die Shell zeichnet dafür in ein eigenes Framebuffer-Objekt), in Blätter im
//! Seitenverhältnis von A4 geschnitten und als JPEG in ein von Hand geschriebenes PDF gelegt —
//! genau wie in der Electron-Fassung.

use super::canvas::Canvas;
use super::doc::Doc;
use super::state::{State, Viewport};
use super::Env;
use crate::shell::{FrameOutput, OffscreenReq};
use egui::{pos2, vec2, Rect, Ui};
use pn_core::types::{SectionNode, VaultTree};

const PADDING: f64 = 24.0;
const MIN_WIDTH: f64 = 800.0;
const WIDTH_PX: f64 = 1600.0;
const WIDTH_PT: f64 = 595.28;
const MAX_HEIGHT_PT: f64 = 14000.0;
const JPEG_QUALITY: u8 = 92;

#[derive(Clone, Debug)]
pub enum Scope {
    Page { file: String, title: String },
    Section { path: String, name: String },
    Notebook { path: String, name: String },
}

impl Scope {
    pub fn name(&self) -> &str {
        match self {
            Scope::Page { title, .. } => title,
            Scope::Section { name, .. } | Scope::Notebook { name, .. } => name,
        }
    }
}

fn find_section<'a>(sections: &'a [SectionNode], path: &str) -> Option<&'a SectionNode> {
    for s in sections {
        if s.path == path {
            return Some(s);
        }
        if let Some(inner) = find_section(&s.sections, path) {
            return Some(inner);
        }
    }
    None
}

fn files_of(sections: &[&SectionNode]) -> Vec<String> {
    let mut out = Vec::new();
    for s in sections {
        out.extend(s.pages.iter().map(|p| p.file.clone()));
        let inner: Vec<&SectionNode> = s.sections.iter().collect();
        out.extend(files_of(&inner));
    }
    out
}

/// Alle Seitendateien eines Bereichs in Lesereihenfolge.
pub fn pages_of(tree: &VaultTree, scope: &Scope) -> Vec<String> {
    match scope {
        Scope::Page { file, .. } => vec![file.clone()],
        Scope::Section { path, .. } => {
            let roots: Vec<SectionNode> = tree.notebooks.iter().flat_map(|nb| nb.sections.clone()).collect();
            find_section(&roots, path).map(|s| files_of(&[s])).unwrap_or_default()
        }
        Scope::Notebook { path, .. } => tree
            .notebooks
            .iter()
            .find(|n| &n.path == path)
            .map(|nb| files_of(&nb.sections.iter().collect::<Vec<_>>()))
            .unwrap_or_default(),
    }
}

/// Ein Blatt: Ausschnitt in Seitenkoordinaten (x, y, Breite, Höhe) und Bildgrösse in Pixeln.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    pub region: [f64; 4],
    pub scale: f64,
    pub px: [u32; 2],
}

/// rasterizeSheets: volle Breite, mindestens 800 px, in Blätter mit Höhe = Breite · √2.
pub fn sheets_for(bounds: [f64; 4]) -> Vec<Sheet> {
    let x0 = bounds[0] - PADDING;
    let y0 = bounds[1] - PADDING;
    let w = MIN_WIDTH.max(bounds[2] - bounds[0] + PADDING * 2.0);
    let h = (bounds[3] - bounds[1] + PADDING * 2.0).max(1.0);
    let scale = (WIDTH_PX / w).min(2.0);
    let sheet_h = w * std::f64::consts::SQRT_2;
    let mut out = Vec::new();
    let mut top = 0.0;
    while top < h {
        let slice_h = sheet_h.min(h - top);
        out.push(Sheet {
            region: [x0, y0 + top, w, slice_h],
            scale,
            px: [((w * scale).round() as u32).max(1), ((slice_h * scale).round() as u32).max(1)],
        });
        top += sheet_h;
    }
    out
}

/// Ein Blatt als JPEG samt Pixelgrösse.
pub struct Jpeg {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

pub fn encode_jpeg(img: &egui::ColorImage) -> Option<Jpeg> {
    let [w, h] = img.resolution();
    let mut rgb = Vec::with_capacity(w * h * 3);
    for p in img.pixels() {
        rgb.extend_from_slice(&[p.r(), p.g(), p.b()]);
    }
    let mut data = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, JPEG_QUALITY);
    enc.encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).ok()?;
    Some(Jpeg { w: w as u32, h: h as u32, data })
}

/// main/pdf.ts: buildPdf — eine Seite pro Bild, A4-Breite, Höhe nach Seitenverhältnis.
pub fn build_pdf(images: &[Jpeg]) -> Vec<u8> {
    struct P<'a> {
        img: &'a Jpeg,
        w: f64,
        h: f64,
    }
    let pages: Vec<P> = images
        .iter()
        .map(|img| {
            let mut w = WIDTH_PT;
            let mut h = WIDTH_PT * img.h as f64 / img.w.max(1) as f64;
            if h > MAX_HEIGHT_PT {
                w *= MAX_HEIGHT_PT / h;
                h = MAX_HEIGHT_PT;
            }
            P { img, w, h }
        })
        .collect();

    let mut out: Vec<u8> = Vec::new();
    let mut offsets = vec![0usize; 3 + pages.len() * 3];
    out.extend_from_slice(&[0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x34, 0x0a, 0x25, 0xe2, 0xe3, 0xcf, 0xd3, 0x0a]);
    fn object(out: &mut Vec<u8>, offsets: &mut [usize], n: usize, body: &[&[u8]]) {
        offsets[n] = out.len();
        out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
        for part in body {
            out.extend_from_slice(part);
        }
        out.extend_from_slice(b"\nendobj\n");
    }
    object(&mut out, &mut offsets, 1, &[b"<< /Type /Catalog /Pages 2 0 R >>"]);
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 3 + i * 3)).collect();
    let pages_obj = format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" "));
    object(&mut out, &mut offsets, 2, &[pages_obj.as_bytes()]);
    for (i, p) in pages.iter().enumerate() {
        let n = 3 + i * 3;
        let content = format!("q {:.2} 0 0 {:.2} 0 0 cm /Im0 Do Q", p.w, p.h);
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
            p.w,
            p.h,
            n + 2,
            n + 1
        );
        object(&mut out, &mut offsets, n, &[page.as_bytes()]);
        let stream = format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content);
        object(&mut out, &mut offsets, n + 1, &[stream.as_bytes()]);
        let head = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            p.img.w,
            p.img.h,
            p.img.data.len()
        );
        object(&mut out, &mut offsets, n + 2, &[head.as_bytes(), &p.img.data, b"\nendstream"]);
    }
    let count = 3 + pages.len() * 3;
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
    for off in offsets.iter().take(count).skip(1) {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    out
}

/// Dateiname wie im Hauptprozess: Steuerzeichen und Schrägstriche werden zu Leerzeichen.
pub fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || c == '/' || c == '\\' { ' ' } else { c }).collect();
    let clean = clean.trim();
    format!("{}.pdf", if clean.is_empty() { "Notizen" } else { clean })
}

/// Ein laufender Export. Wird Bild für Bild weitergeschaltet, damit das Fenster nicht einfriert.
pub struct Export {
    pub scope: Scope,
    files: Vec<String>,
    index: usize,
    canvas: Canvas,
    page: Option<(Option<Doc>, String, Vec<Sheet>, usize)>,
    waiting: Option<u64>,
    next_id: u64,
    pub images: Vec<Jpeg>,
    pub error: Option<String>,
    /// Bilder, in denen noch nachgeladen wurde (PDF-Seiten) — gegen endloses Warten.
    retries: u32,
}

pub enum Step {
    Running,
    Done,
}

impl Export {
    pub fn gpu_lost(&mut self) {
        self.canvas.gpu_lost();
    }

    pub fn new(scope: Scope, files: Vec<String>) -> Export {
        Export { scope, files, index: 0, canvas: Canvas::default(), page: None, waiting: None, next_id: 1, images: Vec::new(), error: None, retries: 0 }
    }

    pub fn page_count(&self) -> usize {
        self.files.len()
    }

    fn load(&self, st: &State, file: &str) -> Result<Doc, String> {
        if st.current_file.as_deref() == Some(file) {
            if let Some(d) = &st.doc {
                // Die offene Seite: sie kann ungespeicherte Änderungen enthalten.
                return Ok(Doc::from_page(d.to_page()));
            }
        }
        st.vault.read_page(file, true).map(|l| Doc::from_page(l.page)).map_err(|e| e.to_string())
    }

    /// Ein Schritt pro Bild.
    pub fn step(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, out: &mut FrameOutput) -> Step {
        if self.error.is_some() {
            return Step::Done;
        }
        if self.waiting.is_some() {
            return Step::Running;
        }
        let ppp = ui.ctx().pixels_per_point() as f64;
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::new("pdf-export"));

        if self.page.is_none() {
            loop {
                let Some(file) = self.files.get(self.index).cloned() else { return Step::Done };
                st.set_notice(&format!("PDF wird vorbereitet … Seite {} von {}", self.index + 1, self.files.len()), None);
                let doc = match self.load(st, &file) {
                    Ok(d) => d,
                    Err(e) => {
                        self.error = Some(e);
                        return Step::Done;
                    }
                };
                if doc.page.elements.is_empty() && doc.strokes.is_empty() {
                    self.index += 1;
                    continue;
                }
                let section = file.rsplit_once('/').map(|(s, _)| s.to_string()).unwrap_or_default();
                // Einmal ganz zeichnen, damit die Texthöhen bekannt sind (für den belegten Bereich).
                let mut slot = Some(doc);
                let mut probe = Ui::new(ui.ctx().clone(), egui::Id::new("pdf-export-probe"), egui::UiBuilder::new().layer_id(layer).max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(4000.0, 4000.0))));
                let pr = probe.max_rect();
                self.canvas.paint_print(&mut probe, st, env, &mut slot, &section, pr, Viewport { tx: 0.0, ty: 0.0, zoom: 1.0 / ppp });
                ui.ctx().graphics_mut(|g| {
                    if let Some(l) = g.get_mut(layer) {
                        *l = Default::default();
                    }
                });
                let sheets = sheets_for(self.canvas.content_bounds(slot.as_ref().unwrap()));
                self.page = Some((slot, section, sheets, 0));
                break;
            }
        }

        let (doc, section, sheets, i) = self.page.as_mut().unwrap();
        let sheet = sheets[*i];
        let zoom = sheet.scale / ppp;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(sheet.px[0] as f32 / ppp as f32, sheet.px[1] as f32 / ppp as f32));
        let v = Viewport { tx: -sheet.region[0] * zoom, ty: -sheet.region[1] * zoom, zoom };
        let mut sheet_ui = Ui::new(ui.ctx().clone(), egui::Id::new("pdf-export-sheet"), egui::UiBuilder::new().layer_id(layer).max_rect(rect));
        let busy = self.canvas.paint_print(&mut sheet_ui, st, env, doc, section, rect, v);
        let shapes: Vec<egui::epaint::ClippedShape> = ui.ctx().graphics_mut(|g| g.get_mut(layer).map(|l| std::mem::take(l).all_entries().cloned().collect()).unwrap_or_default());
        if busy && self.retries < 600 {
            // PDF-Seiten werden noch gerastert: im nächsten Bild noch einmal.
            self.retries += 1;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            return Step::Running;
        }
        self.retries = 0;
        let id = self.next_id;
        self.next_id += 1;
        self.waiting = Some(id);
        out.offscreen.push(OffscreenReq { id, size_px: sheet.px, shapes });
        Step::Running
    }

    /// Ein gezeichnetes Blatt ist zurück.
    pub fn deliver(&mut self, id: u64, image: Option<egui::ColorImage>) {
        if self.waiting != Some(id) {
            return;
        }
        self.waiting = None;
        match image.as_ref().and_then(encode_jpeg) {
            Some(j) => self.images.push(j),
            None => {
                self.error = Some("Eine Seite konnte nicht in ein Bild umgewandelt werden.".into());
                return;
            }
        }
        if let Some((_, _, sheets, i)) = &mut self.page {
            *i += 1;
            if *i >= sheets.len() {
                self.page = None;
                self.index += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_cover_the_page() {
        let s = sheets_for([0.0, 0.0, 100.0, 100.0]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].region[2], 800.0);
        assert_eq!(s[0].px, [1600, 296]);
        let long = sheets_for([0.0, 0.0, 752.0, 3000.0]);
        assert_eq!(long.len(), 3);
        assert!((long[1].region[1] - (-24.0 + 800.0 * std::f64::consts::SQRT_2)).abs() < 1e-9);
    }

    #[test]
    fn pdf_structure() {
        let img = egui::ColorImage::new([20, 30], vec![egui::Color32::WHITE; 600]);
        let j = encode_jpeg(&img).unwrap();
        let pdf = build_pdf(&[j]);
        let find = |needle: &[u8]| pdf.windows(needle.len()).position(|w| w == needle);
        assert!(pdf.starts_with(b"%PDF-1.4"));
        assert!(find(b"/MediaBox [0 0 595.28 892.92]").is_some());
        // xref-Einträge zeigen auf die Objekte
        let sx = find(b"startxref\n").unwrap() + 10;
        let tail = String::from_utf8_lossy(&pdf[sx..]);
        let xref_at: usize = tail.lines().next().unwrap().parse().unwrap();
        assert!(pdf[xref_at..].starts_with(b"xref"));
        let pos = find(b"3 0 obj").unwrap();
        assert!(find(format!("{pos:010} 00000 n").as_bytes()).is_some());
        assert_eq!(file_name("a/b\u{7}"), "a b.pdf");
        assert_eq!(file_name("  "), "Notizen.pdf");
    }
}
