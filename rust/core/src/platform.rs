//! Betriebssystem-Anbindung: Dateien öffnen, Pfade der Einstellungen.

use std::path::{Path, PathBuf};

/// Öffnet eine Datei/URL im Standardprogramm. Liefert bei Misserfolg die Fehlermeldung.
pub fn open_path(path: &Path) -> Result<(), String> {
    open_target(path.as_os_str())
}

pub fn open_url(url: &str) -> Result<(), String> {
    open_target(std::ffi::OsStr::new(url))
}

/// Unter Android öffnet die App selbst (Intent); hier hinterlegt sie, wie.
#[cfg(target_os = "android")]
pub static OPENER: std::sync::OnceLock<fn(&str) -> Result<(), String>> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
fn open_target(target: &std::ffi::OsStr) -> Result<(), String> {
    match OPENER.get() {
        Some(open) => open(&target.to_string_lossy()),
        None => Err("Konnte nicht geöffnet werden".into()),
    }
}

#[cfg(not(target_os = "android"))]
fn open_target(target: &std::ffi::OsStr) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg("start").arg("");
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(target);
    match cmd.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("Konnte nicht geöffnet werden (Status {s}).")),
        Err(e) => Err(e.to_string()),
    }
}

/// Vorgeschlagener Ordner für Notizen beim ersten Einrichten (`Dokumente/Project Notes`).
pub fn suggested_notes_dir() -> Option<PathBuf> {
    let base = dirs::document_dir().or_else(dirs::home_dir)?;
    Some(base.join("Project Notes"))
}

/// Derselbe Ordner wie Electrons `app.getPath('userData')` für „Project Notes" — damit Einstellungen
/// und Speicherorte nach dem Update einfach weiter gelten.
pub fn user_data_dir() -> PathBuf {
    if let Ok(p) = std::env::var("PROJECT_NOTES_USER_DATA") {
        return PathBuf::from(p);
    }
    #[cfg(target_os = "macos")]
    let base = dirs::home_dir().unwrap_or_default().join("Library/Application Support");
    #[cfg(not(target_os = "macos"))]
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Project Notes")
}
