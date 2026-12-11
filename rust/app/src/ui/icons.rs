//! Die SVG-Symbole der Electron-Fassung, mit resvg gerastert und als Textur zwischengespeichert.
//! Gerastert wird in Weiss; die Farbe kommt beim Zeichnen als Tönung dazu (wie `currentColor`).

use super::icons_data::ICONS;
use egui::{Color32, Rect, TextureHandle, TextureOptions};
use std::collections::HashMap;

#[derive(Default)]
pub struct Icons {
    cache: HashMap<(&'static str, u32), TextureHandle>,
}

fn svg_for(name: &str) -> Option<&'static str> {
    ICONS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

fn rasterize(body: &str, px: u32) -> Option<egui::ColorImage> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">{body}</svg>"##
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pix = resvg::tiny_skia::Pixmap::new(px, px)?;
    let s = px as f32 / 16.0;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pix.as_mut());
    // Nur die Deckkraft zählt: weiss mit Alpha, getönt beim Zeichnen.
    let data: Vec<Color32> = pix
        .pixels()
        .iter()
        .map(|p| Color32::from_rgba_premultiplied(p.alpha(), p.alpha(), p.alpha(), p.alpha()))
        .collect();
    Some(egui::ColorImage::new([px as usize, px as usize], data))
}

impl Icons {
    pub fn texture(&mut self, ctx: &egui::Context, name: &'static str, size: f32) -> Option<TextureHandle> {
        let px = (size * ctx.pixels_per_point()).round().max(1.0) as u32;
        if let Some(t) = self.cache.get(&(name, px)) {
            return Some(t.clone());
        }
        let img = rasterize(svg_for(name)?, px)?;
        let tex = ctx.load_texture(format!("icon-{name}-{px}"), img, TextureOptions::LINEAR);
        self.cache.insert((name, px), tex.clone());
        Some(tex)
    }

    /// Zeichnet ein Symbol zentriert in `rect`.
    pub fn paint(&mut self, painter: &egui::Painter, name: &'static str, center: egui::Pos2, size: f32, color: Color32) {
        if let Some(t) = self.texture(painter.ctx(), name, size) {
            let r = Rect::from_center_size(center, egui::vec2(size, size));
            painter.image(t.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), color);
        }
    }
}
