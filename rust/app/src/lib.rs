//! Project Notes — Rust-Fassung. Bibliothek für das Desktop-Programm und die Android-App.

mod ai;
mod audio;
#[cfg_attr(target_os = "android", path = "dialogs_android.rs")]
mod dialogs;
mod i18n;
mod assets;
#[cfg(target_os = "android")]
pub mod android;
mod ink;
mod instance;
mod memstat;
#[cfg_attr(target_os = "android", path = "secrets_android.rs")]
mod secrets;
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

/// Schreibt jeden Panic (auch aus Hintergrund-Threads) nach `crash.log` im Datenordner, damit ein
/// Absturz eine Spur hinterlässt. Die Datei wird auf die letzten ~64 KB gekürzt.
fn install_crash_log() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = pn_core::platform::user_data_dir().join("crash.log");
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(keine Meldung)".into());
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        let when = pn_core::types::now_iso();
        let entry = format!(
            "--- {when}  Project Notes {}  {} {}\nThread „{thread}“: {msg}\n  bei {at}\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::backtrace::Backtrace::force_capture()
        );
        let mut old = std::fs::read_to_string(&path).unwrap_or_default();
        if old.len() > 64 * 1024 {
            let cut = old.len() - 48 * 1024;
            let cut = (cut..old.len()).find(|&i| old.is_char_boundary(i)).unwrap_or(old.len());
            old = old[cut..].to_string();
        }
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
        let _ = std::fs::write(&path, old + &entry);
        default(info);
    }));
}

#[cfg(not(target_os = "android"))]
pub fn run_desktop() -> anyhow::Result<()> {
    START.get_or_init(std::time::Instant::now);
    install_crash_log();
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

#[cfg(target_os = "android")]
pub(crate) fn run_android(android: android::AndroidApp) -> anyhow::Result<()> {
    START.get_or_init(std::time::Instant::now);
    install_crash_log();
    let ctx = egui::Context::default();
    let c2 = ctx.clone();
    shell::run_android("Project Notes", move || ui::App::new(&c2), ctx, android)
}
