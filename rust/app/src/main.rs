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

fn main() -> anyhow::Result<()> {
    let ctx = egui::Context::default();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Läuft die App schon, bekommt sie die Argumente und holt ihr Fenster nach vorne.
    let c2 = ctx.clone();
    let Some(inst) = instance::acquire(&pn_core::platform::user_data_dir(), &args, move || c2.request_repaint()) else {
        return Ok(());
    };
    let mut app = ui::App::new(&ctx);
    app.attach_instance(inst, &args);
    shell::run("Project Notes", app, ctx)
}
