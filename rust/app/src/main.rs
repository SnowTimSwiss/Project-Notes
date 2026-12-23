//! Desktop-Programm; alles Weitere liegt in der Bibliothek (`lib.rs`).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    #[cfg(not(target_os = "android"))]
    project_notes::run_desktop()?;
    Ok(())
}
