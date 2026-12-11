//! Project Notes — Rust-Fassung.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ai;
mod audio;
mod dialogs;
mod assets;
mod ink;
mod instance;
mod shell;
mod ui;
mod updater;
mod watcher;

/// Startzeitpunkt und Zeitmarken (`PROJECT_NOTES_TRACE_START=1` gibt sie auf stderr aus).
pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

pub fn mark(what: &str) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("PROJECT_NOTES_TRACE_START").is_some()) {
        let t = START.get_or_init(std::time::Instant::now).elapsed();
        eprintln!("[start] {:>7.1} ms  {what}", t.as_secs_f64() * 1000.0);
    }
}

/// `PROJECT_NOTES_TRACE_FRAMES=1`: pro Bild die Zeiten für Aufbau, Zerlegen, Zeichnen und Anzeigen.
pub fn trace_frames() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PROJECT_NOTES_TRACE_FRAMES").is_some())
}

fn main() -> anyhow::Result<()> {
    START.get_or_init(std::time::Instant::now);
    mark("main");
    let ctx = egui::Context::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Läuft die App schon, bekommt sie die Argumente und holt ihr Fenster nach vorne.
    let c2 = ctx.clone();
    let Some(inst) = instance::acquire(&pn_core::platform::user_data_dir(), &args, move || c2.request_repaint()) else {
        return Ok(());
    };
    mark("Einzelinstanz");
    let c3 = ctx.clone();
    shell::run(
        "Project Notes",
        move || {
            let mut app = ui::App::new(&c3);
            app.attach_instance(inst, &args);
            mark("App::new");
            app
        },
        ctx,
    )
}
