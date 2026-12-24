//! Versionsverlauf einer Seite: `<Abschnitt>/.history/<Seiten-ID>/`.
//!
//! - `v-<ms>-<Gerät>.json`: eine Version (Elemente, Hintergrund, Schlüssel der Striche).
//! - `s-<ms>-<Gerät>.json`: die Striche, die mit dieser Version neu dazukamen.
//! - `k-<ms>-<Gerät>.json`: Name der Version `v-<ms>-<Gerät>.json`; benannte Versionen bleiben.
//!
//! Striche werden so nur einmal gesichert, und jedes Gerät schreibt und löscht ausschliesslich
//! seine eigenen Dateien; Sync-Programme bekommen deshalb keine Konflikte.

use crate::fsutil::{read_json, to_json, write_atomic};
use crate::types::*;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const HISTORY_DIR: &str = ".history";
/// Frühestens so lange nach der letzten Version entsteht die nächste.
const INTERVAL_MS: i64 = 10 * 60 * 1000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Mehr Versionen behält ein Gerät pro Seite nicht.
const MAX_VERSIONS: usize = 60;

#[derive(Serialize, Deserialize)]
struct Version {
    v: u32,
    at: i64,
    background: PageBackground,
    elements: Vec<Value>,
    strokes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VersionInfo {
    /// Dateiname (`v-….json`).
    pub file: String,
    /// Zeitpunkt in Millisekunden seit 1970.
    pub at: i64,
    pub device: String,
    pub elements: usize,
    pub strokes: usize,
    /// Anfang des ersten Textblocks, zum Wiedererkennen.
    pub snippet: String,
    /// Selbst vergebener Name.
    pub name: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Label {
    name: String,
}

/// Datei mit dem Namen zu einer Version.
fn label_file(version: &str) -> String {
    format!("k-{}", &version[2..])
}

pub fn set_name(page_abs: &Path, page_id: &str, version: &str, name: Option<&str>) -> Result<()> {
    if parse_name(version, "v-").is_none() || version.contains(['/', '\\']) {
        return Err(anyhow!("Ungültige Version: {version}"));
    }
    let file = dir_of(page_abs, page_id).join(label_file(version));
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => write_atomic(&file, &to_json(&Label { name: name.to_string() })?)?,
        None if file.exists() => std::fs::remove_file(file)?,
        None => {}
    }
    Ok(())
}

pub(crate) fn dir_of(page_abs: &Path, page_id: &str) -> PathBuf {
    page_abs.parent().unwrap_or(Path::new("")).join(HISTORY_DIR).join(page_id)
}

/// `v-<ms>-<Gerät>.json` → (ms, Gerät).
fn parse_name<'a>(name: &'a str, kind: &str) -> Option<(i64, &'a str)> {
    let rest = name.strip_prefix(kind)?.strip_suffix(".json")?;
    let (ms, device) = rest.split_once('-')?;
    Some((ms.parse().ok()?, device))
}

/// Alle Dateien einer Art, älteste zuerst.
fn files(dir: &Path, kind: &str) -> Vec<(i64, String, String)> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let (ms, device) = parse_name(&name, kind)?;
            let device = device.to_string();
            Some((ms, device, name))
        })
        .collect();
    out.sort();
    out
}

fn stroke_key(s: &Stroke) -> String {
    let bytes = serde_json::to_vec(s).unwrap_or_default();
    hex::encode(&Sha256::digest(&bytes)[..12])
}

fn element_values(page: &Page) -> Vec<Value> {
    let mut v: Vec<Value> = page.elements.iter().filter_map(|e| serde_json::to_value(e).ok()).collect();
    v.extend(page.foreign.iter().cloned());
    v
}

/// Hält `current` (den Stand auf der Platte) als Version fest, falls die letzte alt genug ist
/// oder `force` gesetzt ist. `current` wird nur gelesen, wenn wirklich eine Version fällig ist.
pub fn record(page_abs: &Path, page_id: &str, device: &str, now_ms: i64, force: bool, current: impl FnOnce() -> Option<Page>) -> Result<bool> {
    if page_id.is_empty() {
        return Ok(false);
    }
    let dir = dir_of(page_abs, page_id);
    let own: Vec<_> = files(&dir, "v-").into_iter().filter(|(_, d, _)| d == device).collect();
    if !force && own.last().map(|(at, ..)| now_ms - at < INTERVAL_MS).unwrap_or(false) {
        return Ok(false);
    }
    let Some(page) = current() else { return Ok(false) };
    if page.elements.is_empty() && page.foreign.is_empty() && page.strokes.is_empty() {
        return Ok(false);
    }
    let keys: Vec<String> = page.strokes.iter().map(stroke_key).collect();
    let elements = element_values(&page);
    let previous: Vec<Version> = own.iter().filter_map(|(_, _, n)| read_json(&dir.join(n))).collect();
    if let Some(last) = previous.last() {
        if last.strokes == keys && last.elements == elements && last.background == page.background {
            return Ok(false);
        }
    }
    let known: HashSet<&str> = previous.iter().flat_map(|v| v.strokes.iter().map(String::as_str)).collect();
    let new: BTreeMap<&str, &Stroke> = keys.iter().zip(&page.strokes).filter(|(k, _)| !known.contains(k.as_str())).map(|(k, s)| (k.as_str(), s)).collect();
    std::fs::create_dir_all(&dir)?;
    // Zuerst die Striche: eine Version darf nie auf Striche verweisen, die noch fehlen.
    if !new.is_empty() {
        write_atomic(&dir.join(format!("s-{now_ms}-{device}.json")), &to_json(&new)?)?;
    }
    let version = Version { v: SCHEMA_VERSION, at: now_ms, background: page.background, elements, strokes: keys };
    write_atomic(&dir.join(format!("v-{now_ms}-{device}.json")), &to_json(&version)?)?;
    prune(&dir, device, now_ms);
    Ok(true)
}

/// Ausdünnen: die letzten 24 Stunden vollständig, dann eine pro Tag (30 Tage), dann eine pro Woche.
fn keep(times: &[i64], now_ms: i64) -> Vec<bool> {
    let mut seen = HashSet::new();
    let mut kept = 0;
    let mut out = vec![false; times.len()];
    for i in (0..times.len()).rev() {
        let age = now_ms - times[i];
        let slot = if age < DAY {
            (0, times[i])
        } else if age < 30 * DAY {
            (1, times[i] / DAY)
        } else {
            (2, times[i] / (7 * DAY))
        };
        if kept < MAX_VERSIONS && seen.insert(slot) {
            out[i] = true;
            kept += 1;
        }
    }
    out
}

fn prune(dir: &Path, device: &str, now_ms: i64) {
    let own: Vec<_> = files(dir, "v-").into_iter().filter(|(_, d, _)| d == device).collect();
    let mut keep = keep(&own.iter().map(|(at, ..)| *at).collect::<Vec<_>>(), now_ms);
    for (k, (_, _, name)) in keep.iter_mut().zip(&own) {
        *k |= dir.join(label_file(name)).exists();
    }
    if keep.iter().all(|k| *k) {
        return;
    }
    let mut used = HashSet::new();
    for ((_, _, name), keep) in own.iter().zip(&keep) {
        if *keep {
            match read_json::<Version>(&dir.join(name)) {
                Some(v) => used.extend(v.strokes),
                // Nicht lesbar (z. B. noch nicht heruntergeladen): lieber nichts löschen.
                None => return,
            }
        }
    }
    for ((_, _, name), keep) in own.iter().zip(&keep) {
        if !*keep {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
    for (_, d, name) in files(dir, "s-") {
        if d != device {
            continue;
        }
        if let Some(pool) = read_json::<HashMap<String, Value>>(&dir.join(&name)) {
            if !pool.keys().any(|k| used.contains(k)) {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }
}

fn snippet(elements: &[Value]) -> String {
    let html = elements.iter().filter_map(|e| e.get("html").and_then(Value::as_str)).next().unwrap_or("");
    let mut text = String::new();
    let mut tag = false;
    for c in html.chars() {
        match c {
            '<' => tag = true,
            '>' => {
                tag = false;
                text.push(' ');
            }
            c if !tag => text.push(c),
            _ => {}
        }
    }
    let text = text.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

/// Alle Versionen aller Geräte, neueste zuerst.
pub fn list(page_abs: &Path, page_id: &str) -> Vec<VersionInfo> {
    let dir = dir_of(page_abs, page_id);
    let mut out: Vec<VersionInfo> = files(&dir, "v-")
        .into_iter()
        .filter_map(|(at, device, file)| {
            let v: Version = read_json(&dir.join(&file))?;
            let name = read_json::<Label>(&dir.join(label_file(&file))).map(|l| l.name);
            Some(VersionInfo { file, at, device, elements: v.elements.len(), strokes: v.strokes.len(), snippet: snippet(&v.elements), name })
        })
        .collect();
    out.sort_by_key(|v| std::cmp::Reverse(v.at));
    out
}

/// Eine Version als Seite. `base` liefert alles, was nicht zum Inhalt gehört (ID, Erstelldatum …).
pub fn load(page_abs: &Path, page_id: &str, file: &str, base: &Page) -> Result<Page> {
    let dir = dir_of(page_abs, page_id);
    if parse_name(file, "v-").is_none() || file.contains(['/', '\\']) {
        return Err(anyhow!("Ungültige Version: {file}"));
    }
    let v: Version = read_json(&dir.join(file)).ok_or_else(|| anyhow!("Die Version lässt sich nicht lesen."))?;
    let mut pool: HashMap<String, Stroke> = HashMap::new();
    for (_, _, name) in files(&dir, "s-") {
        if let Some(p) = read_json::<HashMap<String, Stroke>>(&dir.join(name)) {
            pool.extend(p);
        }
    }
    let strokes: Option<Vec<Stroke>> = v.strokes.iter().map(|k| pool.get(k).cloned()).collect();
    let strokes = strokes.ok_or_else(|| anyhow!("Zu dieser Version fehlen noch Striche. Warte, bis alles synchronisiert ist."))?;
    let mut page = base.clone();
    page.background = v.background;
    page.elements = Vec::new();
    page.foreign = Vec::new();
    for e in v.elements {
        match serde_json::from_value::<PageElement>(e.clone()) {
            Ok(el) => page.elements.push(el),
            Err(_) => page.foreign.push(e),
        }
    }
    page.strokes = strokes;
    Ok(page)
}

/// Die Seite wurde verschoben: der Verlauf zieht mit (bei geteilter ID wird er kopiert).
pub fn carry(from_page: &Path, to_page: &Path, page_id: &str, share: bool) {
    let (from, to) = (dir_of(from_page, page_id), dir_of(to_page, page_id));
    if from != to && from.exists() {
        let _ = crate::fsutil::move_dir(&from, &to, share);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(id: &str, x: f64) -> Stroke {
        Stroke { id: id.into(), tool: InkTool::Pen, color: "#000".into(), size: 2.0, points: vec![x, 0.0, 0.5], bbox: [x, 0.0, x, 0.0], extra: Default::default() }
    }

    #[test]
    fn records_lists_loads_and_shares_strokes() {
        let root = std::env::temp_dir().join(format!("pn-hist-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("A.page.json");
        let mut page = Page::new("A");
        page.strokes = vec![stroke("1", 1.0)];
        let t = 1_000_000_000_000;
        assert!(record(&file, "P", "dev", t, false, || Some(page.clone())).unwrap());
        // Zu früh und unverändert: keine neue Version.
        assert!(!record(&file, "P", "dev", t + 1000, false, || Some(page.clone())).unwrap());
        assert!(!record(&file, "P", "dev", t + INTERVAL_MS, false, || Some(page.clone())).unwrap());
        let mut next = page.clone();
        next.strokes.push(stroke("2", 2.0));
        assert!(record(&file, "P", "dev", t + INTERVAL_MS + 1, false, || Some(next.clone())).unwrap());
        let versions = list(&file, "P");
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].strokes, 2);
        assert_eq!(load(&file, "P", &versions[1].file, &next).unwrap().strokes, page.strokes);
        assert_eq!(load(&file, "P", &versions[0].file, &next).unwrap().strokes, next.strokes);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn thins_out_old_versions() {
        let now = 1000 * DAY;
        // Zwei am selben alten Tag → eine; zwei von heute → beide.
        let times = [now - 3 * DAY, now - 3 * DAY + 1000, now - HOUR, now - 1000];
        assert_eq!(keep(&times, now), vec![false, true, true, true]);
        let many: Vec<i64> = (0..200).map(|i| now - 200_000 + i * 1000).collect();
        assert_eq!(keep(&many, now).iter().filter(|k| **k).count(), MAX_VERSIONS);
    }

    #[test]
    fn named_versions_survive_pruning() {
        let root = std::env::temp_dir().join(format!("pn-hist-name-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("A.page.json");
        let mut page: Page = crate::vault::parse_page(r#"{"v":1,"id":"P","title":"A","created":"","modified":"","background":"lines","elements":[],"strokes":[]}"#).unwrap();
        page.strokes = vec![stroke("a", 1.0)];
        let day = 40 * DAY;
        assert!(record(&file, "P", "d", day, true, || Some(page.clone())).unwrap());
        let first = list(&file, "P")[0].file.clone();
        set_name(&file, "P", &first, Some("Prüfung")).unwrap();
        // Am selben Tag folgt eine weitere Version; Monate später bliebe sonst nur eine pro Woche.
        page.strokes.push(stroke("b", 2.0));
        assert!(record(&file, "P", "d", day + 1000, true, || Some(page.clone())).unwrap());
        page.strokes.push(stroke("c", 3.0));
        assert!(record(&file, "P", "d", day + 90 * DAY, true, || Some(page.clone())).unwrap());
        let all = list(&file, "P");
        let named = all.iter().find(|v| v.file == first).expect("benannte Version bleibt");
        assert_eq!(named.name.as_deref(), Some("Prüfung"));
        assert_eq!(load(&file, "P", &first, &page).unwrap().strokes.len(), 1);
        set_name(&file, "P", &first, None).unwrap();
        assert!(list(&file, "P").iter().all(|v| v.name.is_none()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
