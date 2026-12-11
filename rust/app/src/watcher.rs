//! Beobachtet die Speicherorte (watcher.ts): Änderungen von anderen Geräten (Nextcloud) laden die
//! offene Seite neu, neue/gelöschte Dateien frischen den Baum auf.

use notify::{EventKind, RecursiveMode, Watcher as _};
use pn_core::inkstore::STROKES_DIR;
use pn_core::types::{INK_SUFFIX, PAGE_SUFFIX};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Was die App tun soll.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Baum neu einlesen (mit den betroffenen Pfaden, um eigene Schreibvorgänge auszublenden).
    Tree(Vec<PathBuf>),
    /// Diese Seite (Vault-Pfad) wurde von aussen geändert.
    Page(String),
    /// Ein Strich-Häppchen (absoluter Pfad) wurde von aussen geändert.
    Chunk(PathBuf),
}

/// Erst melden, wenn die Datei so lange still war (awaitWriteFinish).
const STABLE: Duration = Duration::from_millis(400);
/// Baum-Ereignisse zusammenfassen.
const TREE_DEBOUNCE: Duration = Duration::from_millis(250);

pub struct Watcher {
    _inner: Vec<notify::RecommendedWatcher>,
    pub rx: Receiver<Change>,
    pub targets: Vec<(String, PathBuf)>,
}

fn ignored(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else { return true };
    let s = rel.to_string_lossy();
    if s.ends_with(INK_SUFFIX) || is_tmp(&s) {
        return true;
    }
    rel.components().any(|c| {
        let seg = c.as_os_str().to_string_lossy();
        seg.starts_with('.') && seg != STROKES_DIR
    })
}

/// `.tmp-<Ziffern>` (atomares Schreiben).
fn is_tmp(s: &str) -> bool {
    s.match_indices(".tmp-").any(|(i, _)| s[i + 5..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
}

fn in_strokes(path: &Path) -> bool {
    path.components().any(|c| c.as_os_str() == STROKES_DIR)
}

pub fn to_vault_path(id: &str, root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root).ok()?;
    let mut parts = vec![id.to_string()];
    parts.extend(rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()));
    Some(parts.join("/"))
}

impl Watcher {
    pub fn start(targets: Vec<(String, PathBuf)>, wake: impl Fn() + Send + 'static) -> Watcher {
        let (raw_tx, raw_rx) = channel::<(usize, notify::Event)>();
        let mut inner = Vec::new();
        for (i, (_, root)) in targets.iter().enumerate() {
            let tx = raw_tx.clone();
            let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(ev) = res {
                    let _ = tx.send((i, ev));
                }
            });
            if let Ok(mut w) = w {
                if w.watch(root, RecursiveMode::Recursive).is_ok() {
                    inner.push(w);
                }
            }
        }
        drop(raw_tx);
        let (tx, rx) = channel::<Change>();
        let t2 = targets.clone();
        std::thread::spawn(move || {
            // Pfad → (Ziel, letzte Änderung, Seite?)
            let mut pending: HashMap<PathBuf, (usize, Instant)> = HashMap::new();
            let mut tree_at: Option<Instant> = None;
            let mut tree_paths: Vec<PathBuf> = Vec::new();
            loop {
                let timeout = Duration::from_millis(50);
                match raw_rx.recv_timeout(timeout) {
                    Ok((i, ev)) => {
                        let root = &t2[i].1;
                        let structural = matches!(ev.kind, EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)));
                        for p in ev.paths {
                            if ignored(root, &p) {
                                continue;
                            }
                            if in_strokes(&p) {
                                // Häppchen gehören zur Seite, nicht zum Baum.
                                if !p.is_dir() && matches!(ev.kind, EventKind::Create(_) | EventKind::Modify(_)) {
                                    pending.insert(p, (i, Instant::now()));
                                }
                                continue;
                            }
                            if structural {
                                tree_at = Some(Instant::now());
                                if !tree_paths.contains(&p) {
                                    tree_paths.push(p.clone());
                                }
                            }
                            // Auch Umbenennen über die Datei (atomares Schreiben, Nextcloud).
                            if matches!(ev.kind, EventKind::Modify(_) | EventKind::Create(_))
                                && p.to_string_lossy().ends_with(PAGE_SUFFIX)
                                && p.is_file()
                            {
                                pending.insert(p, (i, Instant::now()));
                            }
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
                let mut sent = false;
                if tree_at.map(|t| t.elapsed() >= TREE_DEBOUNCE).unwrap_or(false) {
                    tree_at = None;
                    if tx.send(Change::Tree(std::mem::take(&mut tree_paths))).is_err() {
                        return;
                    }
                    sent = true;
                }
                let ready: Vec<PathBuf> = pending.iter().filter(|(_, (_, t))| t.elapsed() >= STABLE).map(|(p, _)| p.clone()).collect();
                for p in ready {
                    let (i, _) = pending.remove(&p).unwrap();
                    let change = if in_strokes(&p) {
                        Change::Chunk(p)
                    } else {
                        match to_vault_path(&t2[i].0, &t2[i].1, &p) {
                            Some(v) => Change::Page(v),
                            None => continue,
                        }
                    };
                    if tx.send(change).is_err() {
                        return;
                    }
                    sent = true;
                }
                if sent {
                    wake();
                }
            }
        });
        Watcher { _inner: inner, rx, targets }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let root = Path::new("/v");
        assert!(ignored(root, Path::new("/v/NB/.git/x")));
        assert!(!ignored(root, Path::new("/v/NB/S/.strokes/abc/1.json")));
        assert!(ignored(root, Path::new("/v/NB/S/A.ink.json")));
        assert!(ignored(root, Path::new("/v/NB/S/A.page.json.tmp-123")));
        assert!(!ignored(root, Path::new("/v/NB/S/A.page.json")));
        assert_eq!(to_vault_path("ID", root, Path::new("/v/NB/S/A.page.json")).as_deref(), Some("ID/NB/S/A.page.json"));
    }

    #[test]
    fn reports_external_page_change() {
        let dir = std::env::temp_dir().join(format!("pn-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("NB/S")).unwrap();
        let page = dir.join("NB/S/A.page.json");
        std::fs::write(&page, "{}").unwrap();
        let w = Watcher::start(vec![("ID".into(), dir.clone())], || {});
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(dir.join("NB/S/A.page.json.tmp-7"), "{\"x\":1}").unwrap();
        std::fs::rename(dir.join("NB/S/A.page.json.tmp-7"), &page).unwrap();
        std::fs::write(dir.join("NB/S/B.page.json"), "{}").unwrap();
        let mut got = Vec::new();
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if let Ok(c) = w.rx.recv_timeout(Duration::from_millis(100)) {
                got.push(c);
            }
        }
        assert!(got.contains(&Change::Page("ID/NB/S/A.page.json".into())), "{got:?}");
        assert!(got.iter().any(|c| matches!(c, Change::Tree(p) if p.iter().any(|p| p.ends_with("B.page.json")))), "{got:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
