//! Nextcloud-Platzhalter (virtuelle Dateien, „Suffix"-Modus). Eine nicht heruntergeladene Datei
//! liegt als `<Name>.nextcloud` auf der Platte; das Öffnen über xdg-open stösst den Download an.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const PLACEHOLDER_SUFFIX: &str = ".nextcloud";
const RETRY_AFTER: Duration = Duration::from_secs(60);

static REQUESTED: Mutex<Option<HashMap<PathBuf, Instant>>> = Mutex::new(None);

pub fn hydrate(placeholder: &Path) {
    let mut g = REQUESTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let map = g.get_or_insert_with(HashMap::new);
    if let Some(t) = map.get(placeholder) {
        if t.elapsed() < RETRY_AFTER {
            return;
        }
    }
    map.insert(placeholder.to_path_buf(), Instant::now());
    let p = placeholder.to_path_buf();
    std::thread::spawn(move || {
        let _ = crate::platform::open_path(&p);
    });
}

fn with_suffix(p: &Path) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(PLACEHOLDER_SUFFIX);
    PathBuf::from(s)
}

/// Stellt sicher, dass `path` lokal vorliegt (wartet bei einem Platzhalter auf den Download).
pub fn ensure_local(path: &Path, timeout_ms: u64) -> anyhow::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let ph = with_suffix(path);
    if !ph.exists() {
        return Ok(());
    }
    hydrate(&ph);
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(300));
        if path.exists() {
            return Ok(());
        }
    }
    anyhow::bail!("Nextcloud lädt die Datei noch herunter: {}", path.display())
}
