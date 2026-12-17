//! Geteilte Ansicht: rechts neben der Seite eine Anlage (PDF oder Bild) ansehen, ohne die App zu verlassen.

use super::pdf::{self, PdfPages};
use super::theme::{self, Palette};
use super::widgets::{galley_elided, ghost_btn, hline, put};
use egui::{pos2, vec2, Align, Align2, Rect, Sense, TextureHandle, Ui};
use pn_core::vault::Vault;

/// Endungen, die sich in der geteilten Ansicht zeigen lassen.
pub fn previewable(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "pdf" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp")
}

enum Content {
    /// Seitengrössen (Punkte) aller Seiten.
    Pdf(Vec<(f32, f32)>),
    Image(TextureHandle),
}

struct Viewer {
    section: String,
    asset: String,
    name: String,
    content: Content,
    zoom: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    /// Im Programm des Systems öffnen.
    External,
}

pub struct SplitView {
    /// Anteil der Breite, den die Anlage belegt.
    pub frac: f32,
    viewer: Option<Viewer>,
    pdf: Option<PdfPages>,
}

impl Default for SplitView {
    fn default() -> Self {
        SplitView { frac: 0.45, viewer: None, pdf: None }
    }
}

impl SplitView {
    pub fn is_open(&self) -> bool {
        self.viewer.is_some()
    }

    pub fn close(&mut self) {
        self.viewer = None;
    }

    /// Name und Datei der gezeigten Anlage (für „Im Programm öffnen“).
    pub fn current(&self) -> Option<(String, String, String)> {
        self.viewer.as_ref().map(|v| (v.section.clone(), v.asset.clone(), v.name.clone()))
    }

    pub fn open(&mut self, ctx: &egui::Context, vault: &Vault, section: &str, asset: &str, name: &str) -> Result<(), String> {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        let content = if ext == "pdf" {
            let path = vault.asset_file(section, asset).map_err(|e| e.to_string())?;
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let sizes = pdf::page_sizes(bytes).filter(|s| !s.is_empty()).ok_or_else(|| format!("„{name}“ ist kein lesbares PDF."))?;
            Content::Pdf(sizes)
        } else {
            let bytes = vault.read_asset(section, asset).map_err(|e| e.to_string())?;
            let img = crate::assets::decode_image(&bytes, 3000).ok_or_else(|| format!("„{name}“ ist kein lesbares Bild."))?;
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            Content::Image(ctx.load_texture(format!("split-{asset}"), ci, egui::TextureOptions::LINEAR))
        };
        self.viewer = Some(Viewer { section: section.to_string(), asset: asset.to_string(), name: name.to_string(), content, zoom: 1.0 });
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, p: &Palette, vault: &Vault, dark: bool, rect: Rect) -> Action {
        let Some(v) = self.viewer.as_mut() else { return Action::None };
        let mut action = Action::None;
        ui.painter().rect_filled(rect, 0.0, p.surface);

        // Kopfzeile: Name links, Knöpfe rechts.
        const HEAD: f32 = 36.0;
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(head.shrink2(vec2(8.0, 4.0))).layout(egui::Layout::right_to_left(Align::Center)));
        if ghost_btn(&mut hui, p, "✕", 13.0, 26.0, true).on_hover_text("Schliessen").clicked() {
            action = Action::Close;
        }
        if ghost_btn(&mut hui, p, "Im Programm öffnen", 12.0, 26.0, true).clicked() {
            action = Action::External;
        }
        if ghost_btn(&mut hui, p, "+", 13.0, 26.0, true).on_hover_text("Vergrössern (Strg + Mausrad)").clicked() {
            v.zoom = (v.zoom * 1.25).min(6.0);
        }
        if ghost_btn(&mut hui, p, "−", 13.0, 26.0, true).on_hover_text("Verkleinern").clicked() {
            v.zoom = (v.zoom / 1.25).max(0.3);
        }
        let used = hui.min_rect().left();
        let g = galley_elided(ui, &v.name, theme::semibold(13.0), p.text, (used - rect.left() - 20.0).max(40.0));
        put(ui.painter(), g, pos2(rect.left() + 12.0, head.center().y), Align2::LEFT_CENTER);
        hline(ui.painter(), rect.left(), rect.right(), head.bottom(), 1.0, p.divider);

        let body = Rect::from_min_max(pos2(rect.left(), head.bottom() + 1.0), rect.max);
        let hovering = ui.input(|i| i.pointer.hover_pos()).map(|h| body.contains(h)).unwrap_or(false);
        if hovering {
            let z = ui.input(|i| i.zoom_delta());
            if z != 1.0 {
                v.zoom = (v.zoom * z).clamp(0.3, 6.0);
            }
        }
        let width = ((body.width() - 28.0) * v.zoom).max(60.0);
        let ppp = ui.ctx().pixels_per_point() as f64;
        let mut pdf = self.pdf.take();
        let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(Align::Min)));
        bui.set_clip_rect(body);
        egui::ScrollArea::both().id_salt("split-scroll").auto_shrink(false).show(&mut bui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
            ui.add_space(8.0);
            match &v.content {
                Content::Pdf(sizes) => {
                    let pdf = pdf.get_or_insert_with(|| PdfPages::new(ui.ctx()));
                    pdf.begin_frame(ui.ctx());
                    for (i, (pw, ph)) in sizes.iter().enumerate() {
                        let h = width * ph / pw.max(1.0);
                        let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                        let r = r.translate(vec2(14.0, 0.0));
                        if !ui.is_rect_visible(r) {
                            continue;
                        }
                        let key = pdf::Key { asset: format!("{}\u{0}{}", v.section, v.asset), page: i as u32 + 1 };
                        let (step, target) = pdf::target_px(width as f64, 1.0, ppp);
                        let tex = pdf.texture(&key, || vault.asset_file(&v.section, &v.asset).ok(), step, target, dark);
                        if pdf.is_pending(&key) {
                            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                        }
                        ui.painter().rect_filled(r, 0.0, p.paper);
                        if let Some(t) = tex {
                            ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        rect_outline(ui, r, p);
                    }
                    pdf.end_frame();
                }
                Content::Image(t) => {
                    let s = t.resolution_vec2();
                    let h = width * s.y / s.x.max(1.0);
                    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
                    let r = r.translate(vec2(14.0, 0.0));
                    ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    rect_outline(ui, r, p);
                }
            }
            ui.add_space(8.0);
        });
        self.pdf = pdf;
        action
    }
}

fn rect_outline(ui: &Ui, r: Rect, p: &Palette) {
    ui.painter().rect_stroke(r, 0.0, egui::Stroke::new(1.0, p.divider_soft), egui::StrokeKind::Outside);
}
