//! PDF-Export (util/exportPdf.ts, canvas/rasterize.tsx: rasterizeSheets, main/pdf.ts).
//!
//! Jede Seite wird mit demselben Zeichencode wie auf dem Bildschirm gezeichnet und in Blätter im
//! Seitenverhältnis von A4 geschnitten. Tinte und Text landen als echte Vektoren im PDF (scharf
//! auf jeder Zoomstufe, Text durchsuchbar und kopierbar); alles andere (Bilder, PDF-Seiten,
//! Formen, Tabellenraster) wird wie in der Electron-Fassung in ein Hintergrundbild gerendert
//! (die Shell zeichnet dafür in ein eigenes Framebuffer-Objekt).

use super::canvas::Canvas;
use super::doc::Doc;
use super::state::{State, Viewport};
use super::Env;
use crate::shell::{FrameOutput, OffscreenReq};
use egui::{pos2, vec2, Rect, Ui};
use pn_core::types::{PageElement, PdfPageElement, SectionNode, VaultTree};
use std::collections::HashMap;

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

/// Ein Blatt als JPEG.
pub struct Jpeg {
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
    Some(Jpeg { data })
}

/// Ein fertiges Blatt: Hintergrundbild plus Vektor-Ebene (in UI-Punkten des Blatts).
pub struct PdfSheet {
    pub jpeg: Jpeg,
    /// Grösse des Blatts in UI-Punkten (die Koordinaten von `texts` und `ink`).
    pub size: [f32; 2],
    pub texts: Vec<VText>,
    pub ink: Vec<VInk>,
    pub pages: Vec<VPage>,
}

/// Eine importierte PDF-Seite, die als Vektor über ihr Rasterbild gelegt wird: bleibt scharf
/// und durchsuchbar.
pub struct VPage {
    /// x, y, Breite, Höhe in UI-Punkten.
    pub rect: [f32; 4],
    pub doc: krilla::pdf::PdfDocument,
    /// Ab 0 gezählt.
    pub index: usize,
}

/// Darf diese PDF-Seite als Vektor obenauf? Nicht gedreht und nichts liegt über ihr, das nur im
/// Rasterbild steckt (Formen, Bilder, Tabellen) und sonst verdeckt würde. Text und Tinte kommen
/// ohnehin danach.
fn on_top(pd: &PdfPageElement, elements: &[PageElement]) -> bool {
    if pd.extra.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) != 0.0 {
        return false;
    }
    !elements.iter().any(|e| {
        if matches!(e, PageElement::Text(_)) || e.id() == pd.id || e.z() < pd.z {
            return false;
        }
        let (w, h) = super::doc::element_box(e);
        let (x, y) = (e.x(), e.y());
        x < pd.x + pd.w && x + w > pd.x && y < pd.y + pd.h && y + h > pd.y
    })
}

/// Ein Text, der als echte Schrift ins PDF kommt.
pub struct VText {
    pub clip: Rect,
    pub shape: egui::epaint::TextShape,
}

/// Ein Tintenstrich als gefüllter Umriss.
pub struct VInk {
    pub outline: Vec<[f32; 2]>,
    pub rgba: [u8; 4],
}

/// Seitengrösse in pt: A4-Breite, Höhe nach Seitenverhältnis (wie main/pdf.ts).
fn page_pt(size: [f32; 2]) -> (f64, f64) {
    let mut w = WIDTH_PT;
    let mut h = WIDTH_PT * size[1] as f64 / size[0].max(1.0) as f64;
    if h > MAX_HEIGHT_PT {
        w *= MAX_HEIGHT_PT / h;
        h = MAX_HEIGHT_PT;
    }
    (w, h)
}

/// Abschnitt (Index in `job.sections`) für jedes Zeichen der Zeilen, in Zeilenreihenfolge.
/// `None`, wenn die Zeichen nicht 1:1 dem Text entsprechen (z. B. gekürzt mit „…“).
fn glyph_sections(g: &egui::Galley) -> Option<Vec<usize>> {
    let job = &g.job;
    let mut chars = job.text.char_indices().filter(|(_, c)| *c != '\n');
    let mut out = Vec::new();
    for row in &g.rows {
        for gl in &row.row.glyphs {
            let (at, c) = chars.next()?;
            if c != gl.chr {
                return None;
            }
            out.push(job.sections.iter().position(|s| s.byte_range.contains(&egui::epaint::text::ByteIndex(at)))?);
        }
    }
    Some(out)
}

/// Kann dieser Text als Vektor-Text ins PDF? (Eingebaute Schrift, alle Zeichen vorhanden, nicht gedreht.)
fn text_is_vector(t: &egui::epaint::TextShape) -> bool {
    if t.angle != 0.0 || t.galley.rows.is_empty() {
        return false;
    }
    let Some(secs) = glyph_sections(&t.galley) else { return false };
    let mut faces: Vec<Option<ttf_parser::Face>> = t
        .galley
        .job
        .sections
        .iter()
        .map(|s| super::theme::font_bytes(&s.format.font_id.family).and_then(|b| ttf_parser::Face::parse(b, 0).ok()))
        .collect();
    let mut i = 0;
    for row in &t.galley.rows {
        for gl in &row.row.glyphs {
            let Some(face) = faces[secs[i]].as_mut() else { return false };
            if !gl.chr.is_whitespace() && face.glyph_index(gl.chr).is_none() {
                return false;
            }
            i += 1;
        }
    }
    true
}

/// Texte aus der Formenliste heraustrennen: sie kommen als Vektoren ins PDF, nicht ins Bild.
pub fn split_text(shapes: Vec<egui::epaint::ClippedShape>) -> (Vec<egui::epaint::ClippedShape>, Vec<VText>) {
    type T = egui::emath::TSTransform;
    fn walk(clip: Rect, tf: T, shape: egui::Shape, keep: &mut Vec<egui::epaint::ClippedShape>, texts: &mut Vec<VText>) {
        match shape {
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(clip, tf, s, keep, texts);
                }
            }
            egui::Shape::Text(t) if tf == T::IDENTITY && text_is_vector(&t) => texts.push(VText { clip, shape: t }),
            other => keep.push(egui::epaint::ClippedShape { clip_rect: clip, shape: other, transform_after_tessellation: tf }),
        }
    }
    let mut keep = Vec::new();
    let mut texts = Vec::new();
    for cs in shapes {
        walk(cs.clip_rect, cs.transform_after_tessellation, cs.shape, &mut keep, &mut texts);
    }
    (keep, texts)
}

fn fill(c: egui::Color32, opacity: f32) -> krilla::paint::Fill {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    krilla::paint::Fill {
        paint: krilla::color::rgb::Color::new(r, g, b).into(),
        opacity: krilla::num::NormalizedF32::new((a as f32 / 255.0 * opacity).clamp(0.0, 1.0)).unwrap_or(krilla::num::NormalizedF32::ONE),
        rule: krilla::paint::FillRule::NonZero,
    }
}

fn rect_path(r: Rect) -> Option<krilla::geom::Path> {
    let mut pb = krilla::geom::PathBuilder::new();
    pb.push_rect(krilla::geom::Rect::from_ltrb(r.left(), r.top(), r.right(), r.bottom())?);
    pb.finish()
}

fn draw_text(surface: &mut krilla::surface::Surface, t: &egui::epaint::TextShape, fonts: &mut Vec<(&'static [u8], krilla::text::Font)>) {
    use krilla::text::{GlyphId, KrillaGlyph};
    let g = &t.galley;
    let Some(secs) = glyph_sections(g) else { return };
    let color_of = |c: egui::Color32| if c == egui::Color32::PLACEHOLDER { t.fallback_color } else { c };
    let mut i = 0;
    for row in &g.rows {
        let origin = t.pos + row.pos.to_vec2();
        let (top, bottom) = (origin.y, origin.y + row.row.size.y);
        let glyphs = &row.row.glyphs;
        let mut a = 0;
        while a < glyphs.len() {
            let sec = secs[i + a];
            let mut b = a + 1;
            while b < glyphs.len() && secs[i + b] == sec {
                b += 1;
            }
            let run = &glyphs[a..b];
            let fmt = &g.job.sections[sec].format;
            let x0 = origin.x + run[0].pos.x;
            let last = run.last().unwrap();
            let x1 = origin.x + last.pos.x + last.advance_width;
            // Hintergrund, dann Schrift, dann Linien – wie egui.
            if fmt.background != egui::Color32::TRANSPARENT {
                if let Some(p) = rect_path(Rect::from_min_max(egui::pos2(x0, top), egui::pos2(x1, bottom))) {
                    surface.set_fill(Some(fill(color_of(fmt.background), t.opacity_factor)));
                    surface.draw_path(&p);
                }
            }
            let Some(bytes) = super::theme::font_bytes(&fmt.font_id.family) else {
                a = b;
                continue;
            };
            let Ok(face) = ttf_parser::Face::parse(bytes, 0) else {
                a = b;
                continue;
            };
            let font = match fonts.iter().find(|(d, _)| std::ptr::eq(*d, bytes)) {
                Some((_, f)) => f.clone(),
                None => {
                    let Some(f) = krilla::text::Font::new(krilla::Data::from(bytes), 0) else {
                        a = b;
                        continue;
                    };
                    fonts.push((bytes, f.clone()));
                    f
                }
            };
            // Schriftgrösse (em) aus den Vorschüben von egui bestimmen: so passt sie unabhängig
            // davon, wie egui die Grösse auslegt.
            let upem = face.units_per_em() as f32;
            let (mut ours, mut theirs) = (0.0f32, 0.0f32);
            for gl in run {
                if let Some(adv) = face.glyph_index(gl.chr).and_then(|id| face.glyph_hor_advance(id)) {
                    ours += gl.advance_width - fmt.extra_letter_spacing;
                    theirs += adv as f32 / upem;
                }
            }
            let em = if theirs > 0.0 && ours > 0.0 { ours / theirs } else { fmt.font_id.size };
            let mut text = String::new();
            let mut kg = Vec::with_capacity(run.len());
            for (k, gl) in run.iter().enumerate() {
                let start = text.len();
                text.push(gl.chr);
                let id = face.glyph_index(gl.chr).map(|g| g.0 as u32).unwrap_or(0);
                let next = run.get(k + 1).map(|n| n.pos.x).unwrap_or(gl.pos.x + gl.advance_width);
                kg.push(KrillaGlyph::new(GlyphId::new(id), (next - gl.pos.x) / em, 0.0, 0.0, 0.0, start..text.len(), None));
            }
            let color = t.override_text_color.unwrap_or_else(|| color_of(fmt.color));
            surface.set_fill(Some(fill(color, t.opacity_factor)));
            surface.draw_glyphs(krilla::geom::Point::from_xy(x0, origin.y + run[0].pos.y), &kg, font, &text, em, false);
            for (stroke, y) in [(fmt.underline, bottom - fmt.underline.width / 2.0), (fmt.strikethrough, (top + bottom) / 2.0)] {
                if stroke.width > 0.0 && stroke.color != egui::Color32::TRANSPARENT {
                    if let Some(p) = rect_path(Rect::from_min_max(egui::pos2(x0, y - stroke.width / 2.0), egui::pos2(x1, y + stroke.width / 2.0))) {
                        surface.set_fill(Some(fill(color_of(stroke.color), t.opacity_factor)));
                        surface.draw_path(&p);
                    }
                }
            }
            a = b;
        }
        // Unterstreichung des ganzen Texts
        if t.underline.width > 0.0 && t.underline.color != egui::Color32::TRANSPARENT && !glyphs.is_empty() {
            let y = bottom - t.underline.width / 2.0;
            let x1 = origin.x + glyphs.last().map(|g| g.pos.x + g.advance_width).unwrap_or(0.0);
            if let Some(p) = rect_path(Rect::from_min_max(egui::pos2(origin.x, y - t.underline.width / 2.0), egui::pos2(x1, y + t.underline.width / 2.0))) {
                surface.set_fill(Some(fill(color_of(t.underline.color), t.opacity_factor)));
                surface.draw_path(&p);
            }
        }
        i += glyphs.len();
    }
}

/// Baut das PDF: eine Seite pro Blatt, A4-Breite, Höhe nach Seitenverhältnis.
pub fn build_pdf(sheets: &[PdfSheet]) -> Result<Vec<u8>, String> {
    // Manche fremde PDFs lassen sich nicht übernehmen: dann bleibt es beim Rasterbild.
    build(sheets, true).or_else(|e| if sheets.iter().any(|s| !s.pages.is_empty()) { build(sheets, false) } else { Err(e) })
}

fn build(sheets: &[PdfSheet], vector_pages: bool) -> Result<Vec<u8>, String> {
    use krilla::geom::{PathBuilder, Size, Transform};
    let mut doc = krilla::Document::new();
    let mut fonts: Vec<(&'static [u8], krilla::text::Font)> = Vec::new();
    for sh in sheets {
        let (w, h) = page_pt(sh.size);
        let Some(settings) = krilla::page::PageSettings::from_wh(w as f32, h as f32) else { continue };
        let mut page = doc.start_page_with(settings);
        let mut surface = page.surface();
        let s = w as f32 / sh.size[0].max(1.0);
        surface.push_transform(&Transform::from_scale(s, s));
        let img = krilla::image::Image::from_jpeg(krilla::Data::from(sh.jpeg.data.clone()), true)?;
        if let Some(sz) = Size::from_wh(sh.size[0], sh.size[1]) {
            surface.draw_image(img, sz);
        }
        for p in sh.pages.iter().filter(|_| vector_pages) {
            let [x, y, pw, ph] = p.rect;
            let (Some(size), Some(back)) = (Size::from_wh(pw, ph), rect_path(Rect::from_min_size(egui::pos2(x, y), egui::vec2(pw, ph)))) else { continue };
            // Weiss darunter, sonst schimmert das Rasterbild um die scharfen Kanten.
            surface.set_fill(Some(fill(egui::Color32::WHITE, 1.0)));
            surface.draw_path(&back);
            surface.push_transform(&Transform::from_translate(x, y));
            surface.draw_pdf_page(&p.doc, size, p.index);
            surface.pop();
        }
        let sheet = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(sh.size[0], sh.size[1]));
        for t in &sh.texts {
            let clip = t.clip.intersect(sheet);
            if !clip.is_positive() {
                continue;
            }
            let clipped = rect_path(clip);
            if let Some(c) = &clipped {
                surface.push_clip_path(c, &krilla::paint::FillRule::NonZero);
            }
            draw_text(&mut surface, &t.shape, &mut fonts);
            if clipped.is_some() {
                surface.pop();
            }
        }
        for ink in &sh.ink {
            let mut pb = PathBuilder::new();
            let mut first = true;
            for p in &ink.outline {
                if first {
                    pb.move_to(p[0], p[1]);
                    first = false;
                } else {
                    pb.line_to(p[0], p[1]);
                }
            }
            pb.close();
            if let Some(path) = pb.finish() {
                let [r, g, b, a] = ink.rgba;
                surface.set_fill(Some(krilla::paint::Fill {
                    paint: krilla::color::rgb::Color::new(r, g, b).into(),
                    opacity: krilla::num::NormalizedF32::new(a as f32 / 255.0).unwrap_or(krilla::num::NormalizedF32::ONE),
                    rule: krilla::paint::FillRule::NonZero,
                }));
                surface.draw_path(&path);
            }
        }
        surface.pop();
        surface.finish();
        page.finish();
    }
    doc.finish().map_err(|e| format!("{e:?}"))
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
    pub images: Vec<PdfSheet>,
    /// Vektor-Ebene des Blatts, das gerade gerastert wird.
    pending: Option<([f32; 2], Vec<VText>, Vec<VInk>, Vec<VPage>)>,
    /// Geladene PDF-Anhänge; `None`: nicht lesbar.
    assets: HashMap<std::path::PathBuf, Option<(krilla::pdf::PdfDocument, usize)>>,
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
        Export { scope, files, index: 0, canvas: Canvas::default(), page: None, waiting: None, next_id: 1, images: Vec::new(), pending: None, error: None, retries: 0, assets: HashMap::new() }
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
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::unique("pdf-export"));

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
                let mut probe = Ui::new(ui.ctx().clone(), egui::Id::unique("pdf-export-probe"), egui::UiBuilder::new().layer_id(layer).max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(4000.0, 4000.0))));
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
        let mut sheet_ui = Ui::new(ui.ctx().clone(), egui::Id::unique("pdf-export-sheet"), egui::UiBuilder::new().layer_id(layer).max_rect(rect));
        // Tinte nicht ins Bild: sie kommt als Vektor-Umriss ins PDF.
        self.canvas.print_skip_ink = true;
        let busy = self.canvas.paint_print(&mut sheet_ui, st, env, doc, section, rect, v);
        self.canvas.print_skip_ink = false;
        let shapes: Vec<egui::epaint::ClippedShape> = ui.ctx().graphics_mut(|g| g.get_mut(layer).map(|l| std::mem::take(l).all_entries().cloned().collect()).unwrap_or_default());
        if busy && self.retries < 600 {
            // PDF-Seiten werden noch gerastert: im nächsten Bild noch einmal.
            self.retries += 1;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            return Step::Running;
        }
        self.retries = 0;
        let (shapes, texts) = split_text(shapes);
        let ink: Vec<VInk> = doc
            .as_ref()
            .map(|d| {
                d.strokes
                    .iter()
                    .filter(|s| s.is_fill())
                    .chain(d.strokes.iter().filter(|s| !s.is_fill()))
                    .flat_map(|s| {
                        // Löcher einer Farbfläche: Ringe zu einem Zug verbinden (hin und zurück auf
                        // derselben Kante), das füllt gerade/ungerade wie auf dem Bildschirm.
                        let mut rings = crate::ink::render::outlines(s, true);
                        if s.is_fill() && rings.len() > 1 {
                            let anchor = rings[0][0];
                            let mut joined = rings.remove(0);
                            joined.push(anchor);
                            for ring in rings.drain(..) {
                                joined.extend(ring.iter().copied());
                                joined.push(ring[0]);
                                joined.push(anchor);
                            }
                            rings = vec![joined];
                        }
                        let rgba = crate::ink::render::stroke_rgba(s);
                        rings.into_iter().map(move |ring| {
                            let outline = ring
                                .iter()
                                .map(|p| {
                                    let (x, y) = v.to_screen(p[0], p[1]);
                                    [rect.left() + x as f32, rect.top() + y as f32]
                                })
                                .collect();
                            VInk { outline, rgba }
                        })
                    })
                    .filter(|i| i.outline.len() >= 3)
                    .collect()
            })
            .unwrap_or_default();
        let mut pages = Vec::new();
        for e in doc.as_ref().map(|d| d.page.elements.as_slice()).unwrap_or_default() {
            let PageElement::Pdf(pd) = e else { continue };
            let (x, y) = v.to_screen(pd.x, pd.y);
            let r = Rect::from_min_size(pos2(rect.left() + x as f32, rect.top() + y as f32), vec2((pd.w * v.zoom) as f32, (pd.h * v.zoom) as f32));
            if !r.intersects(rect) || !on_top(pd, &doc.as_ref().unwrap().page.elements) {
                continue;
            }
            let Ok(path) = st.vault.asset_file(section, &pd.asset) else { continue };
            let loaded = self.assets.entry(path).or_insert_with_key(|path| {
                let pdf = std::sync::Arc::new(krilla::pdf::Pdf::new(pn_core::lock::read(path).ok()?).ok()?);
                let count = pdf.pages().len();
                Some((krilla::pdf::PdfDocument::new(pdf), count))
            });
            let index = (pd.page as usize).saturating_sub(1);
            if let Some((doc, _)) = loaded.as_ref().filter(|(_, count)| index < *count) {
                pages.push(VPage { rect: [r.left(), r.top(), r.width(), r.height()], doc: doc.clone(), index });
            }
        }
        self.pending = Some(([rect.width(), rect.height()], texts, ink, pages));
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
        match (image.as_ref().and_then(encode_jpeg), self.pending.take()) {
            (Some(jpeg), Some((size, texts, ink, pages))) => self.images.push(PdfSheet { jpeg, size, texts, ink, pages }),
            _ => {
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

    pub fn sample_sheet() -> PdfSheet {
        let ctx = egui::Context::default();
        crate::ui::theme::install_fonts_now(&ctx);
        let mut galley = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            let mut job = egui::text::LayoutJob::default();
            job.append("Hallo Welt, ", 0.0, egui::TextFormat::simple(egui::FontId::proportional(20.0), egui::Color32::BLACK));
            job.append("fett ", 0.0, egui::TextFormat::simple(egui::FontId::new(20.0, crate::ui::theme::family(true, false)), egui::Color32::RED));
            job.append("Zeile zwei", 0.0, egui::TextFormat::simple(egui::FontId::proportional(14.0), egui::Color32::BLACK));
            job.wrap.max_width = 180.0;
            galley = Some(ui.fonts_mut(|f| f.layout_job(job)));
        });
        frame.textures_delta.clear();
        let galley = galley.unwrap();
        let text = egui::epaint::TextShape::new(egui::pos2(40.0, 40.0), galley, egui::Color32::BLACK);
        let shapes = vec![egui::epaint::ClippedShape { clip_rect: Rect::EVERYTHING, shape: egui::Shape::Text(text), transform_after_tessellation: Default::default() }];
        let (keep, texts) = split_text(shapes);
        assert!(keep.is_empty(), "Text sollte als Vektor gehen");
        let img = egui::ColorImage::new([400, 300], vec![egui::Color32::WHITE; 400 * 300]);
        let ink = vec![VInk { outline: vec![[50.0, 200.0], [300.0, 210.0], [300.0, 220.0], [50.0, 212.0]], rgba: [20, 60, 200, 255] }];
        PdfSheet { jpeg: encode_jpeg(&img).unwrap(), size: [400.0, 300.0], texts, ink, pages: Vec::new() }
    }

    #[test]
    fn pdf_structure() {
        let pdf = build_pdf(&[sample_sheet()]).unwrap();
        let find = |needle: &[u8]| pdf.windows(needle.len()).position(|w| w == needle);
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(find(b"/FontFile2").is_some(), "Schrift eingebettet");
        assert!(find(b"/ToUnicode").is_some(), "Text durchsuchbar");
        assert!(find(b"/DCTDecode").is_some(), "Hintergrundbild");
        if let Ok(dir) = std::env::var("PN_PDF_SAMPLE") {
            std::fs::write(std::path::Path::new(&dir).join("sample.pdf"), &pdf).unwrap();
        }

        // Das erzeugte PDF als importierte Seite wieder einbetten: Text und Schrift bleiben Vektor.
        let source = krilla::pdf::Pdf::new(pdf.clone()).unwrap();
        let mut sheet = sample_sheet();
        sheet.texts.clear();
        sheet.pages.push(VPage { rect: [10.0, 10.0, 200.0, 150.0], doc: krilla::pdf::PdfDocument::new(std::sync::Arc::new(source)), index: 0 });
        let nested = build(&[sheet], true).unwrap();
        let has = |needle: &[u8]| nested.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"/Form"), "Seite als Vektor-Objekt");
        assert!(has(b"/FontFile2"), "Schrift der Quelle übernommen");
        assert_eq!(file_name("a/b\u{7}"), "a b.pdf");
        assert_eq!(file_name("  "), "Notizen.pdf");
    }
}
