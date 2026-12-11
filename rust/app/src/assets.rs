//! Eingebettete Dateien: Fenstersymbol.

pub fn window_icon() -> Option<winit::icon::Icon> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    winit::icon::RgbaIcon::new(img.into_raw(), w, h).ok().map(Into::into)
}
