//! Eingebettete Dateien: Fenstersymbol.

pub fn window_icon() -> Option<winit::icon::Icon> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    winit::icon::RgbaIcon::new(img.into_raw(), w, h).ok().map(Into::into)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(4096)];
    let s = String::from_utf8_lossy(head);
    let t = s.trim_start_matches('\u{feff}').trim_start();
    t.starts_with('<') && s.contains("<svg")
}

fn svg_tree(bytes: &[u8]) -> Option<resvg::usvg::Tree> {
    if !looks_like_svg(bytes) {
        return None;
    }
    // Ohne resources_dir lädt usvg nichts von der Platte nach; nur eingebettete data:-Bilder.
    resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()).ok()
}

/// Natürliche Grösse eines Bildes (Pixel; bei SVG die Grösse aus width/height bzw. viewBox).
pub fn image_size(bytes: &[u8]) -> Option<(f64, f64)> {
    if let Ok(img) = image::load_from_memory(bytes) {
        return Some((img.width() as f64, img.height() as f64));
    }
    let t = svg_tree(bytes)?;
    Some((t.size().width() as f64, t.size().height() as f64))
}

/// Bild dekodieren, auch SVG (wie Chromium in der Electron-Fassung). SVG wird so gerastert, dass
/// die längere Seite `max_side` Pixel hat, damit es auch vergrössert scharf bleibt.
pub fn decode_image(bytes: &[u8], max_side: u32) -> Option<image::DynamicImage> {
    if let Ok(img) = image::load_from_memory(bytes) {
        return Some(img);
    }
    let tree = svg_tree(bytes)?;
    let (w, h) = (tree.size().width(), tree.size().height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let s = max_side as f32 / w.max(h);
    let (pw, ph) = (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1));
    let mut pix = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(pw as f32 / w, ph as f32 / h), &mut pix.as_mut());
    // tiny-skia speichert vormultipliziertes Alpha
    let mut data = pix.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    image::RgbaImage::from_raw(pw, ph, data).map(image::DynamicImage::ImageRgba8)
}

#[cfg(test)]
mod tests {
    #[test]
    fn svg_wird_gerastert() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#f00"/></svg>"##;
        assert_eq!(super::image_size(svg), Some((40.0, 20.0)));
        let img = super::decode_image(svg, 400).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (400, 200));
        assert_eq!(img.get_pixel(10, 10).0, [255, 0, 0, 255]);
        assert!(super::decode_image(b"kein bild", 100).is_none());
    }
}
