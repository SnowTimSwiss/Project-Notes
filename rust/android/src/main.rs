//! Vorschau am Desktop, um das Layout bei verschiedenen Breiten anzusehen:
//! `cargo run --bin preview -- 390 844` (Handy) oder `-- 1280 800` (Tablet).

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1).filter_map(|a| a.parse::<f32>().ok());
    let size = [args.next().unwrap_or(1280.0), args.next().unwrap_or(800.0)];
    let vault = pnandroid::store::open(&std::env::temp_dir().join("pn-android-preview"))?;
    let mut options = pnandroid::options();
    options.viewport = egui::ViewportBuilder::default().with_inner_size(size);
    eframe::run_native("Project Notes (Vorschau)", options, Box::new(|_| Ok(Box::new(pnandroid::App::new(vault, None)))))?;
    Ok(())
}
