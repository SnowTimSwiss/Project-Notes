//! Project Notes — Rust-Fassung.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod assets;
mod ink;
mod shell;
mod ui;
mod watcher;

fn main() -> anyhow::Result<()> {
    let ctx = egui::Context::default();
    let app = ui::App::new(&ctx);
    shell::run("Project Notes", app, ctx)
}
