//! Dateidialoge unter Android: die Systemauswahl über `MainActivity`. Gleiche Schnittstelle wie
//! `dialogs.rs`, die Aufrufe laufen in eigenen Threads.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

/// Dateityp-Filter: (Beschreibung, Endung ohne Punkt).
pub type Filter = (&'static str, &'static str);

pub fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static, wake: impl Fn() + Send + 'static) -> Receiver<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
        wake();
    });
    rx
}

pub fn open_files(_title: &str, filter: Option<Filter>, multiple: bool) -> Vec<PathBuf> {
    let mime = match filter.map(|f| f.1) {
        Some("pdf") => "application/pdf",
        Some("png" | "jpg") => "image/*",
        _ => "",
    };
    crate::android::pick_files(multiple, mime)
}

/// Geschrieben wird zuerst in den Zwischenspeicher; danach wählt man den Ort
/// (`android::save_as`, siehe `App::poll_jobs`).
pub fn save_file(_title: &str, default_name: &str, filter: Option<Filter>) -> Option<PathBuf> {
    let dir = std::env::temp_dir().join("export");
    std::fs::create_dir_all(&dir).ok()?;
    let mut name = default_name.replace('/', "_");
    if let Some((_, ext)) = filter {
        if !name.to_lowercase().ends_with(&format!(".{ext}")) {
            name = format!("{name}.{ext}");
        }
    }
    let path = dir.join(name);
    let _ = std::fs::remove_file(&path);
    Some(path)
}

pub fn pick_directory(_title: &str) -> Option<PathBuf> {
    if !crate::android::request_all_files() {
        // Die Freigabe ist jetzt offen; danach noch einmal wählen.
        return None;
    }
    crate::android::pick_folder()
}
