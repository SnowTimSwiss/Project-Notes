//! Dateien auf die Seite bringen (insert.ts `filesToElements`) und die Nachfrage bei PDFs
//! (ImportDialog.tsx) — wie in OneNote: Ausdruck, Ausdruck + Datei oder nur als Anhang.

use super::doc;
use super::theme::{self, Palette};
use super::widgets::*;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Ui};
use pn_core::types::{FileElement, ImageElement, PageElement, PdfPageElement, VideoElement};
use pn_core::vault::Vault;
use std::path::{Path, PathBuf};

/// Breite, auf die eingefügte Folien/Bilder skaliert werden (Seiteneinheiten).
const TARGET_WIDTH: f64 = 860.0;
const PAGE_GAP: f64 = 28.0;
/// FILE_BOX aus elements.ts.
const FILE_BOX_H: f64 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfMode {
    Printout,
    PrintoutLink,
    Link,
}

pub fn is_pdf(f: &Path) -> bool {
    f.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case("pdf")).unwrap_or(false)
}

pub fn contains_pdf(files: &[PathBuf]) -> bool {
    files.iter().any(|f| is_pdf(f))
}

fn ext_of(f: &Path) -> String {
    f.extension().map(|e| e.to_string_lossy().to_string()).filter(|e| !e.is_empty()).unwrap_or_else(|| "bin".into())
}

fn is_image(f: &Path) -> bool {
    let e = ext_of(f).to_lowercase();
    IMAGES.contains(&e.as_str())
}

const IMAGES: [&str; 12] = ["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "ico", "avif", "tif", "tiff", "svg"];

/// Welche Dateien der Dialog zum Einfügen anbietet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Any,
    Image,
    Video,
}

impl Pick {
    /// Titel des Dialogs, Name und Endungen des Filters.
    pub fn dialog(self) -> (&'static str, Option<(&'static str, &'static [&'static str])>) {
        match self {
            Pick::Any => ("Datei einfügen", None),
            Pick::Image => ("Bild einfügen", Some(("Bilder", &IMAGES))),
            Pick::Video => ("Video einfügen", Some(("Videos", &crate::video::EXTENSIONS))),
        }
    }
}

/// Ein Video, das die App abspielen kann. Sonst der Grund, warum nicht — die Datei wird dann
/// zum Anhang.
fn video_element(vault: &Vault, section: &str, f: &Path, x: f64, y: f64, z: f64) -> Result<PageElement, String> {
    let m = crate::video::Movie::open(f)?;
    // Das erste Bild wirklich dekodieren: der Kopf allein verspricht manchmal zu viel.
    m.poster(320)?;
    let asset = vault.import_asset_file(section, f, &ext_of(f)).map_err(|e| e.to_string())?;
    // Hochkant gefilmtes soll nicht höher werden als ein Querformat breit ist.
    let scale = (TARGET_WIDTH / m.width.max(m.height)).min(1.0);
    Ok(PageElement::Video(VideoElement {
        id: doc::new_id(),
        x,
        y,
        w: (m.width * scale).round(),
        h: (m.height * scale).round(),
        z,
        asset,
        name: name_of(f),
        duration: (m.duration * 1000.0).round() / 1000.0,
        natural_w: m.width,
        natural_h: m.height,
        extra: Default::default(),
    }))
}

fn name_of(f: &Path) -> String {
    f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn image_element(vault: &Vault, section: &str, f: &Path, bytes: &[u8], x: f64, y: f64, z: f64) -> Option<PageElement> {
    let (nw, nh) = crate::assets::image_size(bytes)?;
    let asset = vault.import_asset(section, bytes, &ext_of(f)).ok()?;
    let scale = (TARGET_WIDTH / nw).min(1.0);
    Some(PageElement::Image(ImageElement {
        id: doc::new_id(),
        x,
        y,
        w: (nw * scale).round(),
        h: (nh * scale).round(),
        z,
        asset,
        natural_w: nw,
        natural_h: nh,
        extra: Default::default(),
    }))
}

/// Die PDF einmal als Ganzes ablegen und nur die Seitengrössen messen — gerastert wird erst beim
/// Anzeigen (siehe pdf.rs).
fn pdf_elements(vault: &Vault, section: &str, bytes: &[u8], x: f64, y: f64, z: f64) -> Vec<PageElement> {
    let Some(sizes) = super::pdf::page_sizes(bytes.to_vec()) else { return Vec::new() };
    if sizes.is_empty() {
        return Vec::new();
    }
    let Ok(asset) = vault.import_asset(section, bytes, "pdf") else { return Vec::new() };
    let mut out = Vec::new();
    let mut cy = y;
    for (i, (w, h)) in sizes.into_iter().enumerate() {
        let (w, h) = (w as f64, h as f64);
        let scale = (TARGET_WIDTH / w).min(1.0);
        let hh = (h * scale).round();
        out.push(PageElement::Pdf(PdfPageElement {
            id: doc::new_id(),
            x,
            y: cy,
            w: (w * scale).round(),
            h: hh,
            z: z + (i + 1) as f64,
            asset: asset.clone(),
            page: (i + 1) as u32,
            extra: Default::default(),
        }));
        cy += hh + PAGE_GAP;
    }
    out
}

/// Siehe `filesToElements` in insert.ts — was sich nicht zeichnen lässt, landet als Anhang.
/// Dazu kommen Hinweise: warum etwas fehlt oder nur als Anhang da ist.
pub fn files_to_elements(vault: &Vault, section: &str, files: &[PathBuf], at: (f64, f64), start_z: f64, mode: PdfMode) -> (Vec<PageElement>, Vec<String>) {
    let mut notes = Vec::new();
    let mut result: Vec<PageElement> = Vec::new();
    let mut cy = at.1;
    for f in files {
        let pdf = is_pdf(f);
        // Nur lesen, was gezeichnet wird: Anhänge können beliebig gross sein.
        let bytes = if pdf || is_image(f) { std::fs::read(f).unwrap_or_default() } else { Vec::new() };
        let failed = std::cell::RefCell::new(None);
        let attach = |result: &mut Vec<PageElement>, cy: &mut f64, z: f64| {
            let size = std::fs::metadata(f).map(|m| m.len() as f64).unwrap_or(0.0);
            let asset = match vault.import_asset_file(section, f, &ext_of(f)) {
                Ok(a) => a,
                Err(e) => {
                    *failed.borrow_mut() = Some(crate::i18n::tr(&format!("„{}“ konnte nicht eingefügt werden: {e}", name_of(f))).to_string());
                    return;
                }
            };
            result.push(PageElement::File(FileElement { id: doc::new_id(), x: at.0, y: *cy, z, asset, name: name_of(f), size, extra: Default::default() }));
            *cy += FILE_BOX_H + PAGE_GAP;
        };
        if pdf && mode == PdfMode::Link {
            let z = start_z + result.len() as f64;
            attach(&mut result, &mut cy, z);
            notes.extend(failed.take());
            continue;
        }
        if pdf && mode == PdfMode::PrintoutLink {
            let z = start_z + result.len() as f64;
            attach(&mut result, &mut cy, z);
        }
        let z = start_z + result.len() as f64;
        let drawn: Vec<PageElement> = if pdf {
            pdf_elements(vault, section, &bytes, at.0, cy, z)
        } else if is_image(f) {
            image_element(vault, section, f, &bytes, at.0, cy, z).into_iter().collect()
        } else if crate::video::is_video_ext(&ext_of(f)) {
            match video_element(vault, section, f, at.0, cy, z) {
                Ok(v) => vec![v],
                Err(e) => {
                    notes.push(e);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        if let Some(last) = drawn.last() {
            let (y, h) = match last {
                PageElement::Pdf(p) => (p.y, p.h),
                PageElement::Image(i) => (i.y, i.h),
                PageElement::Video(v) => (v.y, v.h),
                _ => (cy, 0.0),
            };
            cy = y + h + PAGE_GAP;
            result.extend(drawn);
        } else if mode != PdfMode::PrintoutLink {
            attach(&mut result, &mut cy, z);
        }
        notes.extend(failed.take());
    }
    (result, notes)
}

/// Die offene Nachfrage (store.ts `importPrompt`).
pub struct ImportPrompt {
    pub files: Vec<PathBuf>,
    pub file: String,
    pub section: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

const OPTIONS: [(PdfMode, &str, &str); 3] = [
    (PdfMode::Printout, "Als Bilder einfügen", "Jede PDF-Seite wird als Bild eingefügt. Du kannst direkt darauf schreiben und markieren."),
    (PdfMode::PrintoutLink, "Als Bilder und Anhang", "Die Seiten als Bilder, dazu die Originaldatei als Anhang."),
    (PdfMode::Link, "Nur als Anhang", "Nur die Datei als Anhang, die sich im passenden Programm öffnen lässt."),
];

pub enum DialogOut {
    Cancel,
    Pick(PdfMode),
}

/// Zeichnet den Dialog (über allem, blockiert die Seite); gibt die Wahl zurück, sobald es eine gibt.
pub fn dialog(ui: &mut Ui, prompt: &ImportPrompt, p: &Palette, dark: bool) -> Option<DialogOut> {
    let screen = ui.ctx().content_rect();
    let mut out = None;
    egui::Area::new(egui::Id::unique("import-dialog-backdrop")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
        let (bg, bresp) = ui.allocate_exact_size(screen.size(), Sense::click());
        let painter = ui.painter().clone();
        painter.rect_filled(bg, 0.0, if dark { Color32::from_black_alpha(140) } else { Color32::from_rgba_unmultiplied(32, 30, 29, 56) });

        let w = 420f32.min(screen.width() * 0.92);
        let inner = w - 32.0;
        let label = if prompt.files.len() == 1 {
            format!("„{}“", prompt.files[0].file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
        } else {
            format!("{} Dateien", prompt.files.len())
        };
        let title = galley(ui, "PDF einfügen", theme::bold(15.0), p.text);
        let hint = galley_wrap(ui, &format!("Wie soll {label} eingefügt werden?"), theme::body(12.5), p.dim, inner);
        let opts: Vec<_> = OPTIONS
            .iter()
            .map(|(m, t, h)| (*m, galley(ui, t, theme::semibold(13.0), p.text), galley_wrap(ui, h, theme::body(12.0), p.dim, inner - 24.0)))
            .collect();
        let cancel_g = galley(ui, "Abbrechen", theme::semibold(12.0), p.text);

        let opt_h: Vec<f32> = opts.iter().map(|(_, t, h)| 18.0 + t.size().y + 2.0 + h.size().y).collect();
        let cancel_h = 26.0;
        let h = 16.0 + title.size().y + 6.0 + hint.size().y + 12.0 + opt_h.iter().sum::<f32>() + 8.0 * (opts.len() as f32 - 1.0) + 12.0 + cancel_h + 16.0;
        let r = Rect::from_center_size(screen.center(), vec2(w, h));
        if bresp.clicked() && !r.contains(bresp.interact_pointer_pos().unwrap_or_default()) {
            out = Some(DialogOut::Cancel);
        }

        shadow_md(&painter, r, dark);
        painter.rect_filled(r, theme::R_LG, p.paper);
        painter.rect_stroke(r, theme::R_LG, (1.0, p.divider_soft), egui::StrokeKind::Inside);

        let id = egui::Id::unique("import-dialog");
        let x = r.left() + 16.0;
        let mut y = r.top() + 16.0;
        let th = title.size().y;
        painter.galley(pos2(x, y), title, Color32::PLACEHOLDER);
        y += th + 6.0;
        let hh = hint.size().y;
        painter.galley(pos2(x, y), hint, Color32::PLACEHOLDER);
        y += hh + 12.0;

        for (i, (mode, t, hg)) in opts.into_iter().enumerate() {
            let or = Rect::from_min_size(pos2(x, y), vec2(inner, opt_h[i]));
            let resp = ui.interact(or, id.with(i), Sense::click());
            let hov = resp.hovered();
            if hov {
                painter.rect_filled(or, 8.0, p.hover);
            }
            painter.rect_stroke(or, 8.0, (1.0, if hov { p.text } else { p.control() }), egui::StrokeKind::Inside);
            let tty = t.size().y;
            painter.galley(pos2(or.left() + 12.0, or.top() + 9.0), t, Color32::PLACEHOLDER);
            painter.galley(pos2(or.left() + 12.0, or.top() + 9.0 + tty + 2.0), hg, Color32::PLACEHOLDER);
            if resp.clicked() {
                out = Some(DialogOut::Pick(mode));
            }
            y += opt_h[i] + 8.0;
        }
        y += 4.0;

        // Abbrechen: .ghost.small, rechtsbündig
        let cw = cancel_g.size().x + 20.0;
        let cr = Rect::from_min_size(pos2(r.right() - 16.0 - cw, y), vec2(cw, cancel_h));
        let cresp = ui.interact(cr, id.with("cancel"), Sense::click());
        if cresp.hovered() {
            painter.rect_filled(cr, CornerRadius::ZERO, p.hover);
        }
        put(&painter, cancel_g, cr.center(), Align2::CENTER_CENTER);
        if cresp.clicked() {
            out = Some(DialogOut::Cancel);
        }
    });
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        out = Some(DialogOut::Cancel);
    }
    out
}

fn galley_wrap(ui: &Ui, text: &str, font: egui::FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let text = crate::i18n::tr(text);
    let mut job = egui::text::LayoutJob::single_section(text.to_string(), egui::TextFormat { font_id: font, color, ..Default::default() });
    job.wrap.max_width = max_w;
    ui.fonts_mut(|f| f.layout_job(job))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_of_attachments_and_images() {
        let dir = std::env::temp_dir().join(format!("pn-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault/NB/Sec")).unwrap();
        let img = dir.join("a.png");
        image::RgbaImage::new(1000, 500).save(&img).unwrap();
        let txt = dir.join("b.txt");
        std::fs::write(&txt, "hi").unwrap();
        let mut vault = Vault::new("test");
        vault.configure_spaces(&[pn_core::vault::SpaceEntry { id: "S".into(), name: "S".into(), path: dir.join("vault").to_string_lossy().to_string() }]);
        let (els, notes) = files_to_elements(&vault, "S/NB/Sec", &[img, txt], (10.0, 20.0), 5.0, PdfMode::Printout);
        assert_eq!(els.len(), 2);
        assert!(notes.is_empty());
        match &els[0] {
            PageElement::Image(i) => {
                assert_eq!((i.w, i.h, i.z), (860.0, 430.0, 5.0));
            }
            _ => panic!(),
        }
        match &els[1] {
            PageElement::File(f) => {
                assert_eq!((f.y, f.z), (20.0 + 430.0 + 28.0, 6.0));
                assert_eq!(f.name, "b.txt");
            }
            _ => panic!(),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn videos_become_players_or_attachments() {
        let dir = std::env::temp_dir().join(format!("pn-import-video-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault/NB/Sec")).unwrap();
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata");
        let broken = dir.join("kaputt.mp4");
        std::fs::write(&broken, b"kein Video").unwrap();
        let mut vault = Vault::new("test");
        vault.configure_spaces(&[pn_core::vault::SpaceEntry { id: "S".into(), name: "S".into(), path: dir.join("vault").to_string_lossy().to_string() }]);
        let files = [data.join("h264-aac.mp4"), data.join("h264-hochkant.mp4"), broken, dir.join("fehlt.mp4")];
        let (els, notes) = files_to_elements(&vault, "S/NB/Sec", &files, (10.0, 20.0), 5.0, PdfMode::Printout);
        assert_eq!(els.len(), 3);
        let PageElement::Video(v) = &els[0] else { panic!("{:?}", els[0]) };
        assert_eq!((v.w, v.h, v.name.as_str()), (160.0, 90.0, "h264-aac.mp4"));
        assert!((v.duration - 2.0).abs() < 0.15);
        assert_eq!(std::fs::read(vault.asset_file("S/NB/Sec", &v.asset).unwrap()).unwrap(), std::fs::read(&files[0]).unwrap());
        // Hochkant: angezeigte Grösse nach der Drehung.
        assert!(matches!(&els[1], PageElement::Video(v) if v.w < v.h));
        assert!(matches!(&els[2], PageElement::File(f) if f.size == 10.0));
        // Je ein Grund für die kaputte und zwei für die fehlende Datei.
        assert_eq!(notes.len(), 3, "{notes:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
