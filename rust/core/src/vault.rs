//! Speicherorte, Notizbücher, Abschnitte, Seiten — Port von `main/vault.ts`.
//!
//! Jeder Vault-Pfad beginnt mit der Kennung des Speicherorts: `01J8…/Mathe/Analysis/X.page.json`.
//! Auf der Platte liegt dieselbe Struktur wie bei der Electron-Fassung.

use crate::fsutil::*;
use crate::inkstore::{peek_page_id, InkStore};
use crate::placeholders::{ensure_local, hydrate, PLACEHOLDER_SUFFIX};
use crate::types::*;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

const TRASH_DIR: &str = ".trash";
const MAX_SECTION_DEPTH: usize = 3;
/// Anleitung für KI-Agenten in jedem Speicherort; die erste Zeile trägt die Fassung.
const AGENTS_MD: &str = include_str!("vault_agents.md");
const AGENTS_MARK: &str = "<!-- project-notes:agents ";
const CLAUDE_MD: &str = "<!-- Von Project Notes angelegt. Die Anleitung steht in AGENTS.md. -->\n@AGENTS.md\n";

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SpaceEntry {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug)]
struct Space {
    id: String,
    name: String,
    path: PathBuf,
    available: bool,
}

pub struct Vault {
    spaces: Vec<Space>,
    pub ink: std::sync::Arc<InkStore>,
    /// Geschützte Abschnitte gar nicht anfassen, auch wenn sie entsperrt sind (Assistent).
    hide_protected: bool,
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Meta {
    page_order: Option<Vec<String>>,
    section_order: Option<Vec<String>>,
    notebook_order: Option<Vec<String>>,
    color: Option<String>,
}

fn history_on(space: &Path) -> bool {
    read_json::<Value>(&space.join("vault.json")).and_then(|m| m.get("history").and_then(Value::as_bool)).unwrap_or(true)
}

pub fn sanitize_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if (c as u32) < 0x20 || c as u32 == 0x7f || c == '/' || c == '\\' { ' ' } else { c })
        .collect();
    s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_start_matches(['.', ' ']).trim();
    let s: String = s.chars().take(120).collect();
    let s = s.trim().to_string();
    if s.is_empty() { "Ohne Titel".into() } else { s }
}

/// Ersetzt `old` durch `new` in den Reihenfolge-Listen der Metadaten von `dir`.
fn rename_in_order(dir: &Path, old: &str, new: &str) {
    for name in ["vault.json", ".section.json", ".notebook.json"] {
        let file = dir.join(name);
        let Some(mut meta) = read_json::<Map<String, Value>>(&file) else { continue };
        let mut changed = false;
        for key in ["pageOrder", "sectionOrder", "notebookOrder"] {
            if let Some(Value::Array(list)) = meta.get_mut(key) {
                for v in list.iter_mut() {
                    if v.as_str() == Some(old) {
                        *v = Value::String(new.to_string());
                        changed = true;
                    }
                }
            }
        }
        if changed {
            let _ = write_atomic(&file, &pretty(&Value::Object(meta)));
        }
    }
}

fn order_by(mut names: Vec<String>, order: Option<&Vec<String>>) -> Vec<String> {
    match order {
        Some(order) if !order.is_empty() => {
            let known: Vec<String> = order.iter().filter(|n| names.contains(n)).cloned().collect();
            let mut rest: Vec<String> = names.into_iter().filter(|n| !known.contains(n)).collect();
            rest.sort_by(|a, b| de_collate(a, b));
            let mut out = known;
            // Doppelte Einträge in der Reihenfolge nicht verdoppeln.
            let mut seen = std::collections::HashSet::new();
            out.retain(|n| seen.insert(n.clone()));
            out.extend(rest);
            out
        }
        _ => {
            names.sort_by(|a, b| de_collate(a, b));
            names
        }
    }
}

/// `f` für jeden Eintrag, in mehreren Threads und in der ursprünglichen Reihenfolge. Auf einem
/// Netzlaufwerk kostet jede Anfrage Wartezeit; gleichzeitig gestellt, überlappen sie sich.
pub(crate) fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    const THREADS: usize = 8;
    if items.len() < 2 {
        return items.iter().map(f).collect();
    }
    let size = items.len().div_ceil(THREADS);
    std::thread::scope(|s| {
        let parts: Vec<_> = items.chunks(size).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<_>>())).collect();
        parts.into_iter().flat_map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    })
}

/// Ordner? Verknüpfungen werden verfolgt, alles andere weiss der Verzeichniseintrag schon.
fn is_dir_entry(e: &std::fs::DirEntry) -> bool {
    match e.file_type() {
        Ok(t) if !t.is_symlink() => t.is_dir(),
        _ => e.path().is_dir(),
    }
}

fn entry_mtime_ms(e: &std::fs::DirEntry) -> f64 {
    match e.metadata() {
        Ok(m) if !m.file_type().is_symlink() => m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0),
        _ => mtime_ms(&e.path()).unwrap_or(0.0),
    }
}

fn subdirs(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with('.') || n == "assets" {
                continue;
            }
            if is_dir_entry(&e) {
                out.push(n);
            }
        }
    }
    out
}

fn file_title(path: &Path) -> String {
    let n = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    n.strip_suffix(PAGE_SUFFIX).unwrap_or(&n).to_string()
}

fn basename(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Dateiname einer Anlage: Anfang der Prüfsumme und die Endung.
fn asset_name(sha256: &[u8], ext: &str) -> String {
    let mut safe: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_lowercase();
    if safe.is_empty() {
        safe = "bin".into();
    }
    format!("{}.{safe}", &hex::encode(sha256)[..32])
}

impl Vault {
    pub fn new(device: &str) -> Vault {
        Vault { spaces: Vec::new(), ink: std::sync::Arc::new(InkStore::new(device)), hide_protected: false }
    }

    /// Zweite Instanz mit denselben Speicherorten, nur zum Lesen (Suche im Hintergrund).
    pub fn reader(&self) -> Vault {
        Vault { spaces: self.spaces.clone(), ink: std::sync::Arc::new(InkStore::new("reader")), hide_protected: self.hide_protected }
    }

    /// Zweite Instanz mit denselben Speicherorten und demselben Tintenspeicher — zum Schreiben
    /// aus einem anderen Thread (Assistent).
    pub fn shared(&self) -> Vault {
        Vault { spaces: self.spaces.clone(), ink: self.ink.clone(), hide_protected: self.hide_protected }
    }

    pub fn configure_spaces(&mut self, entries: &[SpaceEntry]) {
        self.spaces = entries
            .iter()
            .map(|e| {
                let path = absolutize(Path::new(&e.path));
                Space { id: e.id.clone(), name: e.name.clone(), available: path.is_dir(), path }
            })
            .collect();
    }

    /// Wie [`Self::configure_spaces`], aber ohne auf die Platte zu schauen: beim Start darf ein
    /// langsames oder fehlendes Netzlaufwerk das Fenster nicht aufhalten. Ob ein Speicherort
    /// erreichbar ist, klärt erst das nächste [`Self::read_tree`].
    pub fn configure_spaces_lazy(&mut self, entries: &[SpaceEntry]) {
        self.spaces = entries
            .iter()
            .map(|e| Space { id: e.id.clone(), name: e.name.clone(), available: true, path: absolutize(Path::new(&e.path)) })
            .collect();
    }

    /// Kennung und Ordner jedes erreichbaren Speicherorts (für den Dateiwächter).
    pub fn space_roots(&self) -> Vec<(String, PathBuf)> {
        self.spaces.iter().filter(|s| s.available).map(|s| (s.id.clone(), s.path.clone())).collect()
    }

    pub fn space_infos(&mut self) -> Vec<SpaceInfo> {
        for s in &mut self.spaces {
            s.available = s.path.is_dir();
        }
        self.spaces
            .iter()
            .map(|s| SpaceInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                path: s.path.to_string_lossy().to_string(),
                available: s.available,
            })
            .collect()
    }

    pub fn reachable_spaces(&self) -> Vec<(String, PathBuf)> {
        self.spaces.iter().filter(|s| s.available).map(|s| (s.id.clone(), s.path.clone())).collect()
    }

    fn locate(&self, rel: &str) -> Result<(&Space, String)> {
        let mut parts = rel.split('/');
        let id = parts.next().unwrap_or("");
        let space = self.spaces.iter().find(|s| s.id == id).ok_or_else(|| anyhow!("Unbekannter Speicherort: {rel}"))?;
        if !space.path.is_dir() {
            bail!("Der Speicherort „{}“ ist gerade nicht erreichbar.", space.name);
        }
        Ok((space, parts.collect::<Vec<_>>().join("/")))
    }

    /// Vault-Pfad → absoluter Pfad; verhindert Ausbrüche aus dem Speicherort.
    pub fn abs(&self, rel: &str) -> Result<PathBuf> {
        let (space, rest) = self.locate(rel)?;
        let mut target = space.path.clone();
        for c in Path::new(&rest).components() {
            match c {
                Component::Normal(p) => target.push(p),
                Component::CurDir => {}
                Component::ParentDir => {
                    if !target.pop() || !target.starts_with(&space.path) {
                        bail!("Der Pfad liegt ausserhalb des Speicherorts: {rel}");
                    }
                }
                _ => bail!("Der Pfad liegt ausserhalb des Speicherorts: {rel}"),
            }
        }
        if !target.starts_with(&space.path) {
            bail!("Der Pfad liegt ausserhalb des Speicherorts: {rel}");
        }
        if self.hide_protected && crate::lock::protected_root(&target).is_some() {
            bail!("Dieser Abschnitt ist passwortgeschützt und für den Assistenten nicht sichtbar.");
        }
        Ok(target)
    }

    /// Dieselbe Instanz, die geschützte Abschnitte nicht öffnet.
    pub fn without_protected(mut self) -> Vault {
        self.hide_protected = true;
        self
    }

    /// Absoluter Pfad → Vault-Pfad.
    pub fn rel(&self, absolute: &Path) -> Result<String> {
        let space = self
            .spaces
            .iter()
            .filter(|s| absolute.starts_with(&s.path))
            .max_by_key(|s| s.path.as_os_str().len())
            .ok_or_else(|| anyhow!("Der Pfad liegt in keinem Speicherort: {}", absolute.display()))?;
        let inside = absolute.strip_prefix(&space.path).unwrap();
        let mut parts = vec![space.id.clone()];
        for c in inside.components() {
            if let Component::Normal(p) = c {
                parts.push(p.to_string_lossy().to_string());
            }
        }
        Ok(parts.join("/"))
    }

    pub fn init_space(path: &Path) -> Result<()> {
        if !path.is_dir() {
            return Ok(());
        }
        let meta = path.join("vault.json");
        if !meta.exists() {
            write_atomic(&meta, &pretty(&serde_json::json!({"v": SCHEMA_VERSION, "notebookOrder": []})))?;
        }
        let _ = Self::write_agent_guide(path);
        Ok(())
    }

    /// Legt `AGENTS.md` (und ein `CLAUDE.md`, das darauf verweist) an, damit KI-Agenten wie
    /// Claude Code direkt im Speicherort arbeiten können. Eine von der App stammende, ältere
    /// Fassung wird ersetzt; eine Datei ohne die Kennzeile (selbst geschrieben oder bearbeitet)
    /// bleibt unangetastet.
    pub fn write_agent_guide(path: &Path) -> Result<()> {
        let agents = path.join("AGENTS.md");
        let current = std::fs::read_to_string(&agents).ok();
        let ours = current.as_deref().map(|c| c.starts_with(AGENTS_MARK));
        let outdated = current.as_deref().map(|c| c.lines().next() != AGENTS_MD.lines().next()).unwrap_or(true);
        if current.is_none() || (ours == Some(true) && outdated) {
            write_atomic(&agents, AGENTS_MD)?;
        }
        let claude = path.join("CLAUDE.md");
        if !claude.exists() {
            write_atomic(&claude, CLAUDE_MD)?;
        }
        Ok(())
    }

    fn read_section(&self, dir: &Path, depth: usize) -> SectionNode {
        let _ = ensure_local(&dir.join(".section.json"), 5_000);
        let meta: Meta = read_json(&dir.join(".section.json")).unwrap_or_default();
        // Ein einziges Auflisten liefert Namen und Unterordner; die Änderungszeit kommt aus dem
        // Verzeichniseintrag (unter Windows ohne zusätzliche Anfrage ans Laufwerk).
        let mut names = Vec::new();
        let mut dirs = Vec::new();
        let mut modified = std::collections::HashMap::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if is_dir_entry(&e) {
                    if !n.starts_with('.') && n != "assets" {
                        dirs.push(n.clone());
                    }
                } else if n.ends_with(PAGE_SUFFIX) {
                    modified.insert(n.clone(), entry_mtime_ms(&e));
                }
                names.push(n);
            }
        }
        for f in &names {
            if f.ends_with(&format!("{PAGE_SUFFIX}{PLACEHOLDER_SUFFIX}")) {
                hydrate(&dir.join(f));
            }
        }
        let files = order_by(
            names.iter().filter(|f| f.ends_with(PAGE_SUFFIX)).cloned().collect(),
            meta.page_order.as_ref(),
        );
        let pages = files
            .iter()
            .filter_map(|f| {
                let p = dir.join(f);
                Some(PageRef {
                    title: f[..f.len() - PAGE_SUFFIX.len()].to_string(),
                    file: self.rel(&p).ok()?,
                    modified: modified.get(f).copied().unwrap_or(0.0),
                })
            })
            .collect();
        let sections = if depth < MAX_SECTION_DEPTH {
            par_map(&order_by(dirs, meta.section_order.as_ref()), |n| self.read_section(&dir.join(n), depth + 1))
        } else {
            Vec::new()
        };
        SectionNode {
            protected: names.iter().any(|n| n == crate::lock::MARKER),
            name: basename(dir),
            path: self.rel(dir).unwrap_or_default(),
            color: meta.color,
            pages,
            sections,
        }
    }

    fn read_space_notebooks(&self, space: &Space) -> Vec<NotebookNode> {
        let _ = ensure_local(&space.path.join("vault.json"), 5_000);
        let vmeta: Meta = read_json(&space.path.join("vault.json")).unwrap_or_default();
        par_map(&order_by(subdirs(&space.path), vmeta.notebook_order.as_ref()), |nb| {
                let nb_dir = space.path.join(nb);
                let _ = ensure_local(&nb_dir.join(".notebook.json"), 5_000);
                let meta: Meta = read_json(&nb_dir.join(".notebook.json")).unwrap_or_default();
                let sections = par_map(&order_by(subdirs(&nb_dir), meta.section_order.as_ref()), |s| self.read_section(&nb_dir.join(s), 1));
                NotebookNode {
                    name: nb.clone(),
                    path: self.rel(&nb_dir).unwrap_or_default(),
                    color: meta.color,
                    space_id: space.id.clone(),
                    space_name: space.name.clone(),
                    sections,
                }
        })
    }

    pub fn read_tree(&mut self) -> VaultTree {
        let spaces = self.space_infos();
        let notebooks = self
            .spaces
            .iter()
            .filter(|s| s.available)
            .flat_map(|s| self.read_space_notebooks(s))
            .collect();
        VaultTree { spaces, notebooks }
    }

    pub fn create_notebook(&self, name: &str, space_id: &str) -> Result<String> {
        let (space, _) = self.locate(space_id)?;
        let dir = unique_path(&space.path, &sanitize_name(name), "");
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join(".notebook.json"), &pretty(&serde_json::json!({"v": SCHEMA_VERSION, "sectionOrder": []})))?;
        self.rel(&dir)
    }

    pub fn create_section(&self, parent: &str, name: &str) -> Result<String> {
        let dir = unique_path(&self.abs(parent)?, &sanitize_name(name), "");
        std::fs::create_dir_all(&dir)?;
        write_atomic(&dir.join(".section.json"), &pretty(&serde_json::json!({"v": SCHEMA_VERSION, "pageOrder": []})))?;
        self.rel(&dir)
    }

    pub fn create_page(&self, section: &str, title: &str) -> Result<String> {
        let dir = self.abs(section)?;
        let file = unique_path(&dir, &sanitize_name(title), PAGE_SUFFIX);
        let mut page = Page::new(&file_title(&file));
        page.id = ulid::Ulid::generate().to_string();
        write_atomic(&file, &crate::fsutil::to_json(&page)?)?;
        self.rel(&file)
    }

    /// Liest eine Seite; `with_strokes = false` spart das Lesen der Häppchen (Suche, Tags).
    pub fn read_page(&self, rel: &str, with_strokes: bool) -> Result<LoadedPage> {
        let path = self.abs(rel)?;
        ensure_local(&path, 30_000)?;
        if crate::lock::state(&path) == crate::lock::State::Locked {
            bail!("Der Abschnitt ist gesperrt.");
        }
        let raw = crate::lock::read_to_string(&path).with_context(|| format!("{}", path.display()))?;
        let mtime = mtime_ms(&path).unwrap_or(0.0);
        let mut page = parse_page(&raw)?;
        page.title = file_title(&path);
        if !page.id.is_empty() && with_strokes {
            let inline = std::mem::take(&mut page.strokes);
            page.strokes = self.ink.read_strokes(&path, &page.id, inline);
        }
        Ok(LoadedPage { page, file: rel.to_string(), mtime_ms: mtime })
    }

    fn save_conflict_copy(&self, path: &Path, expected: Option<f64>) -> Result<Option<String>> {
        let Some(expected) = expected else { return Ok(None) };
        let Some(actual) = mtime_ms(path) else { return Ok(None) };
        if (actual - expected).abs() <= 1.0 {
            return Ok(None);
        }
        let title = file_title(path);
        let target = unique_path(path.parent().unwrap(), &format!("{title} (Konflikt {})", stamp()), PAGE_SUFFIX);
        match crate::lock::read_to_string(path).ok().and_then(|r| serde_json::from_str::<Value>(&r).ok()) {
            Some(Value::Object(mut theirs)) => {
                theirs.insert("id".into(), Value::String(ulid::Ulid::generate().to_string()));
                write_atomic(&target, &crate::fsutil::to_json(&Value::Object(theirs))?)?;
            }
            _ => {
                std::fs::copy(path, &target)?;
            }
        }
        Ok(Some(self.rel(&target)?))
    }

    fn inline_strokes(path: &Path) -> Vec<Stroke> {
        crate::lock::read_to_string(path)
            .ok()
            .and_then(|r| parse_page(&r).ok())
            .map(|p| p.strokes)
            .unwrap_or_default()
    }

    /// Speichert nur, was sich geändert hat: die Seitendatei und die betroffenen Häppchen.
    pub fn write_page_delta(
        &self,
        rel: &str,
        page: &Page,
        upserts: Vec<Stroke>,
        removes: Vec<String>,
        expected: Option<f64>,
        written: &mut Vec<PathBuf>,
    ) -> Result<SaveResult> {
        let path = self.abs(rel)?;
        let conflict_file = self.save_conflict_copy(&path, expected)?;
        let mut page = page.clone();
        if page.id.is_empty() {
            page.id = ulid::Ulid::generate().to_string();
        }
        // Vor dem Überschreiben den bisherigen Stand in den Verlauf legen (höchstens alle paar
        // Minuten). Ein Fehler dabei darf das Speichern nicht verhindern.
        let _ = self.record_version(&path, &page.id, false);
        let files = self.ink.write_strokes(&path, &page.id, upserts, removes, || Self::inline_strokes(&path))?;
        written.extend(files);
        written.push(path.clone());
        write_atomic(&path, &page_json(&page, &file_title(&path))?)?;
        Ok(SaveResult { mtime_ms: mtime_ms(&path).unwrap_or(0.0), conflict_file, id: Some(page.id) })
    }

    /// Der Stand auf der Platte, mit allen Strichen. Liest mit eigenem Tintenspeicher, damit das
    /// Merken des Speicherns unberührt bleibt.
    fn page_on_disk(&self, path: &Path, page_id: &str) -> Option<Page> {
        let raw = crate::lock::read_to_string(path).ok()?;
        let mut page = parse_page(&raw).ok()?;
        if page.id != page_id {
            return None;
        }
        let inline = std::mem::take(&mut page.strokes);
        page.strokes = InkStore::new("reader").read_strokes(path, page_id, inline);
        Some(page)
    }

    fn record_version(&self, path: &Path, page_id: &str, force: bool) -> Result<bool> {
        let now = chrono::Utc::now().timestamp_millis();
        crate::history::record(path, page_id, self.ink.device(), now, force, || {
            // Erst hier fragen: nur wenn wirklich eine Version fällig ist, wird vault.json gelesen.
            let off = !force && self.spaces.iter().find(|s| path.starts_with(&s.path)).is_some_and(|s| !history_on(&s.path));
            if off { None } else { self.page_on_disk(path, page_id) }
        })
    }

    /// Wird in diesem Speicherort ein Versionsverlauf geführt? Ohne Angabe: ja.
    pub fn history_enabled(&self, rel: &str) -> bool {
        let id = rel.split('/').next().unwrap_or("");
        self.spaces.iter().find(|s| s.id == id).map(|s| history_on(&s.path)).unwrap_or(true)
    }

    /// Verlauf für einen Speicherort ein- oder ausschalten. Steht in dessen `vault.json` und gilt
    /// so auf allen Geräten. Vorhandene Versionen bleiben liegen.
    pub fn set_history_enabled(&self, space_id: &str, on: bool) -> Result<()> {
        let meta_file = self.abs(space_id)?.join("vault.json");
        let mut meta: Map<String, Value> = read_json(&meta_file).unwrap_or_else(|| {
            let mut m = Map::new();
            m.insert("v".into(), SCHEMA_VERSION.into());
            m
        });
        if on {
            meta.remove("history");
        } else {
            meta.insert("history".into(), Value::Bool(false));
        }
        write_atomic(&meta_file, &pretty(&Value::Object(meta)))?;
        Ok(())
    }

    /// Den gespeicherten Stand sofort als Version festhalten (vor dem Wiederherstellen).
    pub fn snapshot_now(&self, rel: &str) -> Result<()> {
        let path = self.abs(rel)?;
        if let Some(id) = peek_page_id(&path) {
            self.record_version(&path, &id, true)?;
        }
        Ok(())
    }

    /// `page` (der Stand vor einer grossen Änderung) sofort als Version festhalten. Anders als
    /// [`Self::snapshot_now`] muss er dafür nicht auf der Platte stehen.
    pub fn keep_version(&self, rel: &str, page: &Page) -> Result<()> {
        if !self.history_enabled(rel) {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        crate::history::record(&self.abs(rel)?, &page.id, self.ink.device(), now, true, || Some(page.clone()))?;
        Ok(())
    }

    /// Einer Version einen Namen geben (sie wird dann nie ausgedünnt) oder ihn wieder entfernen.
    pub fn name_version(&self, rel: &str, version: &str, name: Option<&str>) -> Result<()> {
        let path = self.abs(rel)?;
        let id = peek_page_id(&path).ok_or_else(|| anyhow!("Die Seite lässt sich nicht lesen."))?;
        crate::history::set_name(&path, &id, version, name)
    }

    /// Frühere Versionen einer Seite, neueste zuerst.
    pub fn versions(&self, rel: &str) -> Vec<crate::history::VersionInfo> {
        let Ok(path) = self.abs(rel) else { return Vec::new() };
        peek_page_id(&path).map(|id| crate::history::list(&path, &id)).unwrap_or_default()
    }

    pub fn load_version(&self, rel: &str, version: &str) -> Result<Page> {
        let base = self.read_page(rel, false)?.page;
        crate::history::load(&self.abs(rel)?, &base.id, version, &base)
    }

    /// Eine frühere Version als eigene Seite neben das Original legen.
    pub fn copy_version(&self, rel: &str, version: &str, title: &str) -> Result<String> {
        let mut page = self.load_version(rel, version)?;
        let section = rel.rsplit_once('/').map(|(a, _)| a).ok_or_else(|| anyhow!("Ungültiger Pfad: {rel}"))?;
        let file = unique_path(&self.abs(section)?, &sanitize_name(title), PAGE_SUFFIX);
        page.id = ulid::Ulid::generate().to_string();
        page.title = file_title(&file);
        let new_rel = self.rel(&file)?;
        self.write_page(&new_rel, &page, None, &mut Vec::new())?;
        Ok(new_rel)
    }

    /// Speichert eine vollständige Seite: Unterschied zu den Häppchen wird hier ermittelt.
    pub fn write_page(&self, rel: &str, page: &Page, expected: Option<f64>, written: &mut Vec<PathBuf>) -> Result<SaveResult> {
        let path = self.abs(rel)?;
        let mut page = page.clone();
        if page.id.is_empty() {
            page.id = ulid::Ulid::generate().to_string();
        }
        let (upserts, removes) = self.ink.diff_strokes(&path, &page.id, || Self::inline_strokes(&path), &page.strokes);
        self.write_page_delta(rel, &page, upserts, removes, expected, written)
    }

    fn carry_strokes(&self, from_page: &Path, to_page: &Path) {
        let Some(id) = peek_page_id(to_page) else { return };
        let dir = from_page.parent().unwrap();
        let mut share = false;
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if !n.ends_with(PAGE_SUFFIX) || e.path() == from_page {
                    continue;
                }
                if peek_page_id(&e.path()).as_deref() == Some(id.as_str()) {
                    share = true;
                    break;
                }
            }
        }
        let _ = self.ink.move_strokes(from_page, to_page, &id, share);
        crate::history::carry(from_page, to_page, &id, share);
        self.ink.forget(from_page, &id);
    }

    fn ink_path(&self, rel: &str) -> Result<PathBuf> {
        let p = self.abs(rel)?;
        let s = p.to_string_lossy();
        Ok(PathBuf::from(format!("{}{}", &s[..s.len() - PAGE_SUFFIX.len()], INK_SUFFIX)))
    }

    pub fn read_ink(&self, rel: &str) -> InkCache {
        self.ink_path(rel)
            .ok()
            .and_then(|p| read_json(&p))
            .unwrap_or(InkCache { v: SCHEMA_VERSION, blocks: vec![] })
    }

    pub fn write_ink(&self, rel: &str, cache: &InkCache) -> Result<()> {
        let mut c = cache.clone();
        c.v = SCHEMA_VERSION;
        write_atomic(&self.ink_path(rel)?, &crate::fsutil::to_json(&c)?)?;
        Ok(())
    }

    fn move_ink_beside(from_page: &Path, to_page: Option<&Path>) {
        let side = |p: &Path| {
            let s = p.to_string_lossy();
            PathBuf::from(format!("{}{}", &s[..s.len() - PAGE_SUFFIX.len()], INK_SUFFIX))
        };
        let from = side(from_page);
        if !from.exists() {
            return;
        }
        match to_page {
            None => {
                let _ = std::fs::remove_file(from);
            }
            Some(t) => {
                let _ = move_file(&from, &side(t));
            }
        }
    }

    pub fn rename_entry(&self, rel: &str, new_name: &str) -> Result<String> {
        let from = self.abs(rel)?;
        let is_page = rel.ends_with(PAGE_SUFFIX);
        let suffix = if is_page { PAGE_SUFFIX } else { "" };
        let dir = from.parent().unwrap();
        let wanted = dir.join(format!("{}{suffix}", sanitize_name(new_name)));
        // Unveränderter Name: nichts tun (sonst entstünde „Name 2“, weil die Datei ja existiert).
        if wanted == from {
            return Ok(rel.to_string());
        }
        // Nur Gross-/Kleinschreibung geändert: auf Windows/macOS ist das dieselbe Datei.
        let case_only = wanted.to_string_lossy().to_lowercase() == from.to_string_lossy().to_lowercase();
        let target = if case_only { wanted } else { unique_path(dir, &sanitize_name(new_name), suffix) };
        std::fs::rename(&from, &target)?;
        // Die gespeicherte Reihenfolge kennt den alten Namen: dort ersetzen, sonst rutscht
        // der umbenannte Eintrag ans Ende.
        if let (Some(old), Some(new)) = (from.file_name(), target.file_name()) {
            rename_in_order(dir, &old.to_string_lossy(), &new.to_string_lossy());
        }
        if is_page {
            Self::move_ink_beside(&from, Some(&target));
            if let Ok(raw) = crate::lock::read_to_string(&target) {
                if let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(&raw) {
                    obj.insert("title".into(), Value::String(file_title(&target)));
                    write_atomic(&target, &crate::fsutil::to_json(&Value::Object(obj))?)?;
                }
            }
        }
        self.rel(&target)
    }

    pub fn move_page(&self, rel: &str, target_section: &str) -> Result<String> {
        let from = self.abs(rel)?;
        let target_dir = self.abs(target_section)?;
        let source_dir = from.parent().unwrap().to_path_buf();
        if source_dir == target_dir {
            return Ok(rel.to_string());
        }
        // Vorher prüfen: halb verschoben wäre schlimmer als gar nicht.
        if [&source_dir, &target_dir].iter().any(|d| crate::lock::state(d) == crate::lock::State::Locked) {
            bail!("Der Abschnitt ist gesperrt. Entsperre ihn, um Seiten zu verschieben.");
        }
        let mut moved = Vec::new();
        if let Ok(raw) = crate::lock::read_to_string(&from) {
            if let Ok(page) = parse_page(&raw) {
                let assets: std::collections::BTreeSet<String> =
                    page.elements.iter().filter_map(|e| e.asset().map(String::from)).collect();
                if !assets.is_empty() {
                    let ta = target_dir.join("assets");
                    std::fs::create_dir_all(&ta)?;
                    for a in assets {
                        let a = basename(Path::new(&a));
                        let src = source_dir.join("assets").join(&a);
                        let dest = ta.join(&a);
                        if !dest.exists() && src.exists() {
                            std::fs::copy(src, &dest)?;
                            moved.push(dest);
                        }
                    }
                }
            }
        }
        let target = unique_path(&target_dir, &file_title(&from), PAGE_SUFFIX);
        move_file(&from, &target)?;
        Self::move_ink_beside(&from, Some(&target));
        self.carry_strokes(&from, &target);
        // Zwischen geschützt und offen (oder zwei Passwörtern) die Dateien umschlüsseln.
        let side = target.to_string_lossy().strip_suffix(PAGE_SUFFIX).map(|s| PathBuf::from(format!("{s}{INK_SUFFIX}")));
        moved.extend(side);
        moved.push(target.clone());
        if let Some(id) = peek_page_id(&target) {
            moved.push(crate::inkstore::strokes_dir(&target, &id));
            moved.push(crate::history::dir_of(&target, &id));
        }
        for path in moved {
            crate::lock::conform(&path)?;
        }
        self.rel(&target)
    }

    pub fn assert_no_placeholders(dir: &Path) -> Result<()> {
        for e in std::fs::read_dir(dir)?.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if e.path().is_dir() {
                if n != TRASH_DIR {
                    Self::assert_no_placeholders(&e.path())?;
                }
            } else if n.ends_with(PLACEHOLDER_SUFFIX) {
                bail!("Das Notizbuch enthält noch nicht heruntergeladene Nextcloud-Dateien. Bitte warten, bis alles synchronisiert ist, und es dann erneut versuchen.");
            }
        }
        Ok(())
    }

    pub fn move_notebook(&self, rel: &str, target_space: &str) -> Result<String> {
        if rel.split('/').count() != 2 {
            bail!("Auf diese Weise lassen sich nur ganze Notizbücher verschieben.");
        }
        let from = self.abs(rel)?;
        let (source, _) = self.locate(rel)?;
        let (target, _) = self.locate(target_space)?;
        if source.id == target.id {
            return Ok(rel.to_string());
        }
        Self::assert_no_placeholders(&from)?;
        let dest = unique_path(&target.path, &basename(&from), "");
        if let Err(e) = std::fs::rename(&from, &dest) {
            if e.kind() == std::io::ErrorKind::NotFound {
                return Err(e.into());
            }
            if let Err(ce) = copy_dir_all(&from, &dest) {
                let _ = std::fs::remove_dir_all(&dest);
                return Err(ce.into());
            }
            std::fs::remove_dir_all(&from)?;
        }
        self.rel(&dest)
    }

    /// Löschen heisst: in `<Speicherort>/.trash/<Zeit>/` verschieben. Liefert den Ort im Papierkorb.
    pub fn trash_entry(&self, rel: &str) -> Result<String> {
        let from = self.abs(rel)?;
        let (space, _) = self.locate(rel)?;
        // Striche und Verlauf lassen sich nur mitnehmen, wenn die Seite lesbar ist.
        if rel.ends_with(PAGE_SUFFIX) && crate::lock::state(&from) == crate::lock::State::Locked {
            bail!("Der Abschnitt ist gesperrt.");
        }
        let trash = space.path.join(TRASH_DIR).join(stamp());
        std::fs::create_dir_all(&trash)?;
        let target = trash.join(basename(&from));
        std::fs::rename(&from, &target)?;
        if rel.ends_with(PAGE_SUFFIX) {
            Self::move_ink_beside(&from, Some(&target));
            self.carry_strokes(&from, &target);
        }
        self.rel(&target)
    }

    /// Papierkorb eines Speicherorts: wie viele Seiten/Ordner darin liegen und wie viele Bytes.
    pub fn trash_info(&self, space_id: &str) -> (usize, u64) {
        fn size(p: &Path) -> u64 {
            match std::fs::symlink_metadata(p) {
                Ok(m) if m.is_dir() => std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| size(&e.path())).sum()).unwrap_or(0),
                Ok(m) => m.len(),
                Err(_) => 0,
            }
        }
        let Ok((space, _)) = self.locate(space_id) else { return (0, 0) };
        let trash = space.path.join(TRASH_DIR);
        let mut count = 0;
        for stamp in std::fs::read_dir(&trash).into_iter().flatten().flatten() {
            count += std::fs::read_dir(stamp.path())
                .map(|rd| rd.flatten().filter(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    n.ends_with(PAGE_SUFFIX) || (!n.starts_with('.') && e.path().is_dir())
                })
                .count())
                .unwrap_or(1);
        }
        (count, size(&trash))
    }

    /// Leert den Papierkorb eines Speicherorts endgültig.
    pub fn empty_trash(&self, space_id: &str) -> Result<()> {
        let (space, _) = self.locate(space_id)?;
        let trash = space.path.join(TRASH_DIR);
        if trash.exists() {
            std::fs::remove_dir_all(&trash)?;
        }
        Ok(())
    }

    pub fn restore_entry(&self, trash_rel: &str, original_rel: &str) -> Result<String> {
        let from = self.abs(trash_rel)?;
        let wanted = self.abs(original_rel)?;
        let is_page = original_rel.ends_with(PAGE_SUFFIX);
        let base = if is_page { file_title(&wanted) } else { basename(&wanted) };
        std::fs::create_dir_all(wanted.parent().unwrap())?;
        let target = unique_path(wanted.parent().unwrap(), &base, if is_page { PAGE_SUFFIX } else { "" });
        if original_rel.ends_with(PAGE_SUFFIX) && crate::lock::state(&target) == crate::lock::State::Locked {
            bail!("Der Abschnitt ist gesperrt.");
        }
        std::fs::rename(&from, &target)?;
        if is_page {
            Self::move_ink_beside(&from, Some(&target));
            self.carry_strokes(&from, &target);
        }
        self.rel(&target)
    }

    /// Zustand des Passwortschutzes eines Abschnitts.
    pub fn lock_state(&self, rel: &str) -> crate::lock::State {
        self.abs(rel).map(|p| crate::lock::state(&p)).unwrap_or(crate::lock::State::Unprotected)
    }

    pub fn protect_section(&self, rel: &str, password: &str) -> Result<()> {
        let dir = self.abs(rel)?;
        Self::assert_no_placeholders(&dir)?;
        crate::lock::protect(&dir, password)?;
        Ok(())
    }

    /// `false` bei falschem Passwort.
    pub fn unlock_section(&self, rel: &str, password: &str) -> Result<bool> {
        let dir = self.abs(rel)?;
        let root = crate::lock::protected_root(&dir).context("Dieser Ordner ist nicht geschützt.")?;
        Ok(crate::lock::unlock(&root, password)?)
    }

    pub fn lock_section(&self, rel: &str) {
        if let Some(root) = self.abs(rel).ok().and_then(|d| crate::lock::protected_root(&d)) {
            crate::lock::lock(&root);
        }
    }

    /// `false` bei falschem Passwort.
    pub fn unprotect_section(&self, rel: &str, password: &str) -> Result<bool> {
        let dir = self.abs(rel)?;
        Self::assert_no_placeholders(&dir)?;
        let trash = self.locate(rel)?.0.path.join(".trash");
        Ok(crate::lock::unprotect(&dir, password, &trash)?)
    }

    /// Inhaltsadressiert unter `<Abschnitt>/assets/` ablegen; liefert den Dateinamen.
    pub fn import_asset(&self, section: &str, bytes: &[u8], ext: &str) -> Result<String> {
        let dir = self.abs(section)?.join("assets");
        std::fs::create_dir_all(&dir)?;
        let name = asset_name(&Sha256::digest(bytes), ext);
        let target = dir.join(&name);
        if !target.exists() {
            crate::fsutil::write_atomic_bytes(&target, bytes)?;
        }
        Ok(name)
    }

    /// Wie [`Self::import_asset`], aber aus einer Datei: grosse Videos werden durchgereicht, ohne
    /// ganz im Speicher zu liegen. In geschützten Abschnitten geht das nicht, dort wird am Stück
    /// verschlüsselt.
    pub fn import_asset_file(&self, section: &str, file: &Path, ext: &str) -> Result<String> {
        let dir = self.abs(section)?.join("assets");
        if crate::lock::protected_root(&dir).is_some() {
            return self.import_asset(section, &std::fs::read(file)?, ext);
        }
        std::fs::create_dir_all(&dir)?;
        let (hash, tmp) = crate::fsutil::copy_hashed(file, &dir)?;
        let name = asset_name(&hash, ext);
        let target = dir.join(&name);
        if target.exists() {
            let _ = std::fs::remove_file(&tmp);
        } else if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        crate::fsutil::sync_dir(&target);
        Ok(name)
    }

    pub fn asset_file(&self, section: &str, asset: &str) -> Result<PathBuf> {
        Ok(self.abs(section)?.join("assets").join(basename(Path::new(asset))))
    }

    pub fn read_asset(&self, section: &str, asset: &str) -> Result<Vec<u8>> {
        let f = self.asset_file(section, asset)?;
        ensure_local(&f, 30_000)?;
        Ok(crate::lock::read(&f)?)
    }

    pub fn set_color(&self, rel: &str, color: Option<&str>) -> Result<()> {
        let dir = self.abs(rel)?;
        let meta_file = if dir.join(".section.json").exists() { dir.join(".section.json") } else { dir.join(".notebook.json") };
        let mut meta: Map<String, Value> = read_json(&meta_file).unwrap_or_else(|| {
            let mut m = Map::new();
            m.insert("v".into(), SCHEMA_VERSION.into());
            m
        });
        match color {
            Some(c) => {
                meta.insert("color".into(), Value::String(c.into()));
            }
            None => {
                meta.remove("color");
            }
        }
        write_atomic(&meta_file, &pretty(&Value::Object(meta)))?;
        Ok(())
    }

    pub fn set_order(&self, container: &str, order: &[String]) -> Result<()> {
        let dir = self.abs(container)?;
        let is_root = !container.contains('/');
        let meta_file = if is_root {
            dir.join("vault.json")
        } else if dir.join(".section.json").exists() {
            dir.join(".section.json")
        } else {
            dir.join(".notebook.json")
        };
        let key = if is_root {
            "notebookOrder"
        } else if order.iter().any(|n| n.ends_with(PAGE_SUFFIX)) {
            "pageOrder"
        } else {
            "sectionOrder"
        };
        let mut meta: Map<String, Value> = read_json(&meta_file).unwrap_or_else(|| {
            let mut m = Map::new();
            m.insert("v".into(), SCHEMA_VERSION.into());
            m
        });
        meta.insert(key.into(), Value::Array(order.iter().map(|s| Value::String(s.clone())).collect()));
        write_atomic(&meta_file, &pretty(&Value::Object(meta)))?;
        Ok(())
    }

    /// Alle Seiten-Dateien (Vault-Pfade) aller erreichbaren Speicherorte.
    pub fn all_pages(&mut self) -> Vec<(String, NotebookNode, String)> {
        let tree = self.read_tree();
        let mut out = Vec::new();
        tree.for_each_section(|nb, s| {
            for p in &s.pages {
                out.push((p.file.clone(), nb.clone(), s.name.clone()));
            }
        });
        out
    }
}

fn absolutize(p: &Path) -> PathBuf {
    let p = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
    // Wie path.resolve: . und .. auflösen, ohne Symlinks zu folgen.
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// Wie `JSON.stringify(x, null, 2)`.
pub fn pretty(v: &Value) -> String {
    crate::fsutil::to_json_pretty(v).unwrap_or_default()
}

/// Liest eine Seite und behält Elemente unbekannter Art.
pub fn parse_page(raw: &str) -> Result<Page> {
    let value: Value = serde_json::from_str(raw)?;
    let foreign: Vec<Value> = match value.get("elements") {
        Some(Value::Array(items)) => items
            .iter()
            .filter(|v| serde_json::from_value::<PageElement>((*v).clone()).is_err())
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let mut page: Page = serde_json::from_value(value)?;
    page.foreign = foreign;
    Ok(page)
}

/// Die Seitendatei ohne Striche, in fester Schlüssel-Reihenfolge (ID vorne, siehe peek_page_id).
pub fn page_json(page: &Page, title: &str) -> Result<String> {
    let mut obj = Map::new();
    obj.insert("v".into(), SCHEMA_VERSION.into());
    obj.insert("id".into(), Value::String(page.id.clone()));
    obj.insert("title".into(), Value::String(title.into()));
    obj.insert("created".into(), Value::String(page.created.clone()));
    obj.insert("modified".into(), Value::String(now_iso()));
    obj.insert("background".into(), serde_json::to_value(page.background)?);
    for (k, v) in &page.extra {
        if !matches!(k.as_str(), "v" | "id" | "title" | "created" | "modified" | "background" | "elements" | "strokes") {
            obj.insert(k.clone(), v.clone());
        }
    }
    let mut elements: Vec<Value> = page.elements.iter().map(serde_json::to_value).collect::<Result<_, _>>()?;
    elements.extend(page.foreign.iter().cloned());
    obj.insert("elements".into(), Value::Array(elements));
    obj.insert("strokes".into(), Value::Array(vec![]));
    Ok(crate::fsutil::to_json(&Value::Object(obj))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("pn-test-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn stroke(id: &str) -> Stroke {
        Stroke {
            id: id.into(),
            tool: InkTool::Pen,
            color: "#000".into(),
            size: 2.0,
            points: vec![0.0, 0.0, 0.5, 10.0, 10.0, 0.5],
            bbox: [0.0, 0.0, 10.0, 10.0],
            extra: Default::default(),
        }
    }

    #[test]
    fn agent_guide() {
        let root = tmp();
        Vault::init_space(&root).unwrap();
        let a = std::fs::read_to_string(root.join("AGENTS.md")).unwrap();
        assert!(a.starts_with(AGENTS_MARK) && a.contains(".page.json"));
        assert!(std::fs::read_to_string(root.join("CLAUDE.md")).unwrap().contains("@AGENTS.md"));
        // Ältere Fassung der App wird ersetzt …
        std::fs::write(root.join("AGENTS.md"), "<!-- project-notes:agents v0 -->\nalt").unwrap();
        Vault::init_space(&root).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), AGENTS_MD);
        // … eine eigene Datei nicht.
        std::fs::write(root.join("AGENTS.md"), "meins").unwrap();
        Vault::init_space(&root).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("AGENTS.md")).unwrap(), "meins");
        // Kein Notizbuch daraus.
        let mut v = Vault::new("devA");
        v.configure_spaces(&[SpaceEntry { id: "S1".into(), name: "Test".into(), path: root.to_string_lossy().into() }]);
        assert!(v.read_tree().notebooks.is_empty());
    }

    #[test]
    fn history_switch_is_stored_per_space() {
        let root = std::env::temp_dir().join(format!("pn-hsw-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&root).unwrap();
        let mut v = Vault::new("test");
        v.configure_spaces(&[SpaceEntry { id: "S1".into(), name: "Test".into(), path: root.to_string_lossy().into() }]);
        Vault::init_space(&root).unwrap();
        assert!(v.history_enabled("S1"));
        v.set_history_enabled("S1", false).unwrap();
        // Andere Einträge in vault.json dürfen den Schalter nicht verlieren.
        v.set_order("S1", &[]).unwrap();
        assert!(!v.history_enabled("S1/Mathe/A.page.json"));
        v.set_history_enabled("S1", true).unwrap();
        assert!(v.history_enabled("S1"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn create_write_read_roundtrip() {
        let root = tmp();
        let mut v = Vault::new("devA");
        v.configure_spaces(&[SpaceEntry { id: "S1".into(), name: "Test".into(), path: root.to_string_lossy().into() }]);
        Vault::init_space(&root).unwrap();
        let nb = v.create_notebook("Mathe", "S1").unwrap();
        let sec = v.create_section(&nb, "Analysis").unwrap();
        let page = v.create_page(&sec, "Ableitungen").unwrap();
        assert_eq!(page, "S1/Mathe/Analysis/Ableitungen.page.json");
        let mut lp = v.read_page(&page, true).unwrap();
        lp.page.strokes.push(stroke("a"));
        lp.page.strokes.push(stroke("b"));
        let mut w = vec![];
        let res = v.write_page(&page, &lp.page, Some(lp.mtime_ms), &mut w).unwrap();
        assert!(res.conflict_file.is_none());
        // Seitendatei hat keine Striche, Häppchen schon.
        let raw = std::fs::read_to_string(root.join("Mathe/Analysis/Ableitungen.page.json")).unwrap();
        assert!(raw.contains("\"strokes\":[]"));
        let v2 = Vault::new("devB");
        let mut v2 = v2;
        v2.configure_spaces(&[SpaceEntry { id: "S1".into(), name: "Test".into(), path: root.to_string_lossy().into() }]);
        let back = v2.read_page(&page, true).unwrap();
        assert_eq!(back.page.strokes.len(), 2);
        // Radieren auf Gerät B ändert das Häppchen von A.
        let mut p2 = back.page.clone();
        p2.strokes.retain(|s| s.id != "a");
        v2.write_page(&page, &p2, Some(back.mtime_ms), &mut w).unwrap();
        let again = v.read_page(&page, true).unwrap();
        assert_eq!(again.page.strokes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["b"]);
        let tree = v.read_tree();
        assert_eq!(tree.notebooks[0].sections[0].pages[0].title, "Ableitungen");
        // Umbenennen, Verschieben, Papierkorb.
        let renamed = v.rename_entry(&page, "Integrale").unwrap();
        assert!(renamed.ends_with("Integrale.page.json"));
        // Gleicher Name: bleibt (früher wurde daraus „Integrale 2“).
        assert_eq!(v.rename_entry(&renamed, "Integrale").unwrap(), renamed);
        let sec2 = v.create_section(&nb, "Algebra").unwrap();
        // Umbenennen behält den Platz in der gespeicherten Reihenfolge.
        let sec3 = v.create_section(&nb, "Zahlen").unwrap();
        let first = sec2.rsplit('/').next().unwrap().to_string();
        let second = sec3.rsplit('/').next().unwrap().to_string();
        let mut order: Vec<String> = v.read_tree().notebooks[0].sections.iter().map(|s| s.name.clone()).collect();
        order.retain(|n| n != &second);
        order.insert(0, second.clone());
        v.set_order(&nb, &order).unwrap();
        let sec3b = v.rename_entry(&sec3, "Aaa umbenannt").unwrap();
        let names: Vec<String> = v.read_tree().notebooks[0].sections.iter().map(|s| s.name.clone()).collect();
        assert_eq!(names[0], "Aaa umbenannt", "{names:?} / {first}");
        let _ = sec3b;
        let moved = v.move_page(&renamed, &sec2).unwrap();
        assert_eq!(v.read_page(&moved, true).unwrap().page.strokes.len(), 1);
        let trashed = v.trash_entry(&moved).unwrap();
        let restored = v.restore_entry(&trashed, &moved).unwrap();
        assert_eq!(v.read_page(&restored, true).unwrap().page.strokes.len(), 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn legacy_inline_strokes_migrate() {
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        std::fs::create_dir_all(root.join("NB/Sec")).unwrap();
        let mut p = Page::new("Alt");
        p.id = "OLDID".into();
        p.v = 1;
        p.strokes = vec![stroke("x"), stroke("y")];
        std::fs::write(root.join("NB/Sec/Alt.page.json"), serde_json::to_string(&p).unwrap()).unwrap();
        let lp = v.read_page("S/NB/Sec/Alt.page.json", true).unwrap();
        assert_eq!(lp.page.strokes.len(), 2);
        let mut w = vec![];
        v.write_page("S/NB/Sec/Alt.page.json", &lp.page, Some(lp.mtime_ms), &mut w).unwrap();
        let raw = std::fs::read_to_string(root.join("NB/Sec/Alt.page.json")).unwrap();
        assert!(raw.contains("\"strokes\":[]"));
        let v2 = {
            let mut v2 = Vault::new("other");
            v2.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
            v2
        };
        assert_eq!(v2.read_page("S/NB/Sec/Alt.page.json", true).unwrap().page.strokes.len(), 2);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn search_finds_transcribed_handwriting() {
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        let nb = v.create_notebook("N", "S").unwrap();
        let sec = v.create_section(&nb, "A").unwrap();
        let page = v.create_page(&sec, "P").unwrap();
        let tree = v.read_tree();
        let mut cache = crate::search::SearchCache::default();
        assert!(cache.search(&v, &tree, "kettenregel", None, None).is_empty());

        // Die Abschrift kommt erst nach der ersten Suche dazu: der Zwischenspeicher muss das merken.
        let block = InkTranscript {
            handle: "ink1".into(),
            hash: "h".into(),
            bbox: [0.0; 4],
            kind: "text".into(),
            text: "Die Kettenregel".into(),
            model: "m".into(),
            at: String::new(),
        };
        v.write_ink(&page, &InkCache { v: 1, blocks: vec![block] }).unwrap();
        let hits = cache.search(&v, &tree, "kettenregel", None, None);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].snippet.contains("Kettenregel"));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn search_finds_chinese_japanese_and_korean() {
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        let nb = v.create_notebook("N", "S").unwrap();
        let sec = v.create_section(&nb, "A").unwrap();
        v.create_page(&sec, "中文标题 日本語の勉強 한글 공부").unwrap();
        let tree = v.read_tree();
        let mut cache = crate::search::SearchCache::default();
        // Ohne Leerzeichen zwischen den Wörtern: auch ein Teil aus der Mitte muss treffen.
        for query in ["标题", "の勉", "공부"] {
            assert_eq!(cache.search(&v, &tree, query, None, None).len(), 1, "{query}");
        }
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn protected_section_keeps_no_plain_text_on_disk() {
        use crate::lock::State;
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        let nb = v.create_notebook("N", "S").unwrap();
        let sec = v.create_section(&nb, "Geheim").unwrap();
        let open = v.create_section(&nb, "Offen").unwrap();
        let page = v.create_page(&sec, "P").unwrap();
        let mut p = v.read_page(&page, true).unwrap().page;
        let asset = v.import_asset(&sec, b"GEHEIMES BILD", "bin").unwrap();
        p.elements.push(serde_json::from_value(serde_json::json!({"kind":"text","id":"t","x":0,"y":0,"w":10,"z":1,"html":"GEHEIMER TEXT"})).unwrap());
        p.elements.push(serde_json::from_value(serde_json::json!({"kind":"image","id":"i","x":0,"y":0,"w":10,"h":10,"naturalW":10,"naturalH":10,"z":2,"asset":asset})).unwrap());
        p.strokes.push(serde_json::from_value(serde_json::json!({"id":"s","tool":"pen","color":"#123456","size":2,"points":[1,2,0.5],"bbox":[1,2,1,2]})).unwrap());
        let mut written = Vec::new();
        v.write_page(&page, &p, None, &mut written).unwrap();
        v.write_ink(&page, &InkCache { v: 1, blocks: vec![] }).unwrap();
        v.snapshot_now(&page).unwrap();

        v.protect_section(&sec, "pw").unwrap();
        fn files(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.path().is_dir() { files(&e.path(), out) } else { out.push(e.path()) }
            }
        }
        let plain = |dir: &Path| {
            let mut all = Vec::new();
            files(dir, &mut all);
            all.into_iter().filter(|f| !matches!(f.file_name().unwrap().to_str().unwrap(), ".locked.json" | ".section.json") && !crate::lock::is_sealed(&std::fs::read(f).unwrap())).collect::<Vec<_>>()
        };
        let sec_dir = v.abs(&sec).unwrap();
        assert_eq!(plain(&sec_dir), Vec::<PathBuf>::new());
        // Weiter benutzbar, auch für neue Striche und Bilder.
        let loaded = v.read_page(&page, true).unwrap().page;
        assert_eq!(loaded.strokes.len(), 1);
        assert_eq!(v.read_asset(&sec, &asset).unwrap(), b"GEHEIMES BILD");
        v.import_asset(&sec, b"neu", "bin").unwrap();
        v.write_page(&page, &loaded, None, &mut written).unwrap();
        assert_eq!(plain(&sec_dir), Vec::<PathBuf>::new());

        let tree = v.read_tree();
        let mut cache = crate::search::SearchCache::default();
        assert_eq!(cache.search(&v, &tree, "geheimer", None, None).len(), 1);
        assert!(v.shared().without_protected().read_page(&page, true).is_err());

        crate::lock::lock(&sec_dir);
        assert_eq!(v.lock_state(&sec), State::Locked);
        assert!(v.read_page(&page, true).is_err());
        assert!(cache.search(&v, &tree, "geheimer", None, None).is_empty());
        assert!(v.move_page(&page, &open).is_err());

        // Verschieben entschlüsselt, Zurückschieben verschlüsselt wieder.
        assert!(crate::lock::unlock(&sec_dir, "pw").unwrap());
        let moved = v.move_page(&page, &open).unwrap();
        let open_dir = v.abs(&open).unwrap();
        assert!(!crate::lock::is_sealed(&std::fs::read(v.abs(&moved).unwrap()).unwrap()));
        assert_eq!(v.read_page(&moved, true).unwrap().page.strokes.len(), 1);
        let mut all = Vec::new();
        files(&open_dir, &mut all);
        assert!(all.iter().all(|f| !crate::lock::is_sealed(&std::fs::read(f).unwrap())), "{all:?}");
        v.move_page(&moved, &sec).unwrap();
        assert_eq!(plain(&sec_dir), Vec::<PathBuf>::new());

        // Eine Sicherung enthält nur Verschlüsseltes und lässt sich mit demselben Passwort öffnen.
        let file = root.join("sicherung.projectnotes");
        crate::archive::export_notebook(&v, &nb, &file).unwrap();
        crate::lock::lock(&sec_dir);
        let copy = crate::archive::import_archive(&v, &file, "S").unwrap().remove(0);
        let copied = format!("{copy}/Geheim");
        assert_eq!(v.lock_state(&copied), State::Locked);
        assert!(v.unlock_section(&copied, "pw").unwrap());
        assert_eq!(v.read_page(&format!("{copied}/P.page.json"), true).unwrap().page.strokes.len(), 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn files_are_imported_without_reading_them_whole() {
        let root = tmp();
        let _ = std::fs::remove_dir_all(root.join("Notiz/Film"));
        std::fs::create_dir_all(root.join("Notiz/Film")).unwrap();
        let mut v = Vault::new("devC");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        let src = root.join("film.mp4");
        let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &bytes).unwrap();
        // Gleicher Name wie beim Import aus dem Speicher; zweimal einfügen ergibt eine Datei.
        let a = v.import_asset_file("S/Notiz/Film", &src, "MP4").unwrap();
        assert_eq!(v.import_asset_file("S/Notiz/Film", &src, "mp4").unwrap(), a);
        let files: Vec<_> = std::fs::read_dir(root.join("Notiz/Film/assets")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(files, [std::ffi::OsString::from(&a)]);
        assert_eq!(v.import_asset("S/Notiz/Film", &bytes, "mp4").unwrap(), a);
        assert_eq!(v.read_asset("S/Notiz/Film", &a).unwrap(), bytes);
        // In einem geschützten Abschnitt liegt auch das Video verschlüsselt.
        let dir = root.join("Notiz/Film");
        crate::lock::protect(&dir, "geheim").unwrap();
        std::fs::write(&src, b"streng geheimer Film").unwrap();
        let b = v.import_asset_file("S/Notiz/Film", &src, "mp4").unwrap();
        let raw = std::fs::read(dir.join("assets").join(&b)).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"geheim"));
        assert_eq!(v.read_asset("S/Notiz/Film", &b).unwrap(), b"streng geheimer Film");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn video_elements_are_stored_and_found() {
        let raw = r#"{"v":2,"id":"P","title":"T","elements":[{"kind":"video","id":"a","x":1,"y":2,"w":320,"h":180,"z":3,"asset":"ab.mp4","name":"Ferien.mp4","duration":12.5,"naturalW":1920,"naturalH":1080,"neu":true}],"strokes":[]}"#;
        let page = parse_page(raw).unwrap();
        let PageElement::Video(v) = &page.elements[0] else { panic!() };
        assert_eq!((v.name.as_str(), v.natural_w, page.elements[0].kind_name()), ("Ferien.mp4", 1920.0, "video"));
        assert_eq!(page.elements[0].asset(), Some("ab.mp4"));
        let again = serde_json::to_value(&page.elements[0]).unwrap();
        assert_eq!((&again["naturalH"], &again["neu"]), (&serde_json::json!(1080.0), &serde_json::json!(true)));
    }

    #[test]
    fn conflict_copy_on_foreign_change() {
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        let nb = v.create_notebook("N", "S").unwrap();
        let sec = v.create_section(&nb, "A").unwrap();
        let page = v.create_page(&sec, "P").unwrap();
        let lp = v.read_page(&page, true).unwrap();
        let mut w = vec![];
        let r = v.write_page(&page, &lp.page, Some(lp.mtime_ms - 5000.0), &mut w).unwrap();
        assert!(r.conflict_file.unwrap().contains("(Konflikt "));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn path_escape_rejected() {
        let root = tmp();
        let mut v = Vault::new("dev");
        v.configure_spaces(&[SpaceEntry { id: "S".into(), name: "x".into(), path: root.to_string_lossy().into() }]);
        assert!(v.abs("S/../../etc/passwd").is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
