//! Striche einer Seite in Häppchen-Dateien statt in der Seitendatei — Port von `main/inkstore.ts`.
//!
//! ```text
//! Abschnitt/Seite.page.json                              Text, Bilder, Formen … (klein)
//! Abschnitt/.strokes/<Seiten-ID>/<ULID>-<Gerät>.json     je bis zu CHUNK_LIMIT Striche
//! Abschnitt/.strokes/<Seiten-ID>/<Gerät>.deleted         Lösch-Markierungen dieses Geräts
//! ```
//!
//! Jedes Gerät schreibt neue Striche nur in eigene Häppchen. Radieren/Verschieben ändert auch
//! fremde Häppchen; hat sich eines seit dem Laden auf der Platte geändert, wird es neu gelesen und
//! nur die eigenen Änderungen darauf angewendet.
//!
//! Legt der Sync-Dienst eine Konfliktkopie eines Häppchens an, steht derselbe Strich in zwei
//! Dateien. Er wird nur einmal gezeigt, und Radieren/Verschieben trifft beide.
//!
//! Radiertes wird zusätzlich vermerkt, damit es nicht wiederkommt, wenn der Sync-Dienst später
//! einen alten Stand des Häppchens bringt (offline auf zwei Geräten radiert). Jedes Gerät hängt nur
//! an seine eigene Datei an: `- <Strich-ID> <Millisekunden>`, beim Wiederherstellen `+`. Je Strich
//! gilt der neuste Eintrag. Ältere Fassungen der App kennen die Dateien nicht und ignorieren sie.

use crate::fsutil::{mtime_ms, write_atomic};
use crate::types::Stroke;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const STROKES_DIR: &str = ".strokes";
const CHUNK_LIMIT: usize = 250;
const DELETED_EXT: &str = ".deleted";
const CHUNK_VERSION: u32 = 1;
const MAX_STATES: usize = 24;

#[derive(Serialize, Deserialize)]
struct ChunkFile {
    v: u32,
    #[serde(deserialize_with = "crate::types::lenient_strokes")]
    strokes: Vec<Stroke>,
}

#[derive(Clone)]
struct Chunk {
    strokes: Vec<Stroke>,
    mtime_ms: Option<f64>,
}

/// Strich-ID → (Zeitpunkt, gelöscht?) des neusten Eintrags.
type Marks = HashMap<String, (i64, bool)>;

fn read_marks(path: &Path, into: &mut Marks) {
    crate::placeholders::ensure_local(path, 10_000).ok();
    let Ok(raw) = crate::lock::read_to_string(path) else { return };
    for line in raw.lines() {
        let mut it = line.split(' ');
        let (Some(op @ ("-" | "+")), Some(id), Some(at)) = (it.next(), it.next(), it.next().and_then(|t| t.parse::<i64>().ok())) else { continue };
        let mark = (at, op == "-");
        let entry = into.entry(id.to_string()).or_insert(mark);
        *entry = (*entry).max(mark);
    }
}

/// Hängt Einträge an die eigene Datei an. Sie sind neuer als alles bisher Bekannte, auch wenn die
/// Uhr eines anderen Geräts vorgeht.
fn add_marks(dir: &Path, device: &str, marks: &mut Marks, ids: &[String], deleted: bool) -> anyhow::Result<PathBuf> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
    let path = dir.join(format!("{device}{DELETED_EXT}"));
    let mut text = crate::lock::read_to_string(&path).unwrap_or_default();
    for id in ids {
        let at = marks.get(id).map_or(now, |(t, _)| now.max(t + 1));
        marks.insert(id.clone(), (at, deleted));
        text.push_str(&format!("{} {id} {at}\n", if deleted { '-' } else { '+' }));
    }
    write_atomic(&path, &text)?;
    Ok(path)
}

struct InkState {
    page: PathBuf,
    marks: Marks,
    /// Nach Name sortiert — die Namen (ULIDs) bestimmen die Reihenfolge der Striche.
    chunks: BTreeMap<String, Chunk>,
    owner: HashMap<String, String>,
    open: Option<String>,
    legacy: Vec<Stroke>,
}

pub struct InkStore {
    device: String,
    inner: Mutex<Inner>,
}

struct Inner {
    states: HashMap<PathBuf, InkState>,
    lru: Vec<PathBuf>,
    page_of_dir: HashMap<PathBuf, PathBuf>,
    gen: ulid::Generator,
}

fn safe_id(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(64)
        .collect();
    if s.is_empty() { "page".into() } else { s }
}

pub fn strokes_dir(page_abs: &Path, page_id: &str) -> PathBuf {
    page_abs.parent().unwrap_or(Path::new(".")).join(STROKES_DIR).join(safe_id(page_id))
}

/// Dasselbe wie [`ChunkFile`], aber ohne Umweg über `serde_json::Value`: etwa dreimal so schnell.
/// Klappt es nicht (ein kaputter Strich), liest `ChunkFile` tolerant und lässt nur diesen weg.
#[derive(Deserialize)]
struct StrictChunkFile {
    #[allow(dead_code)]
    v: u32,
    strokes: Vec<Stroke>,
}

fn read_chunk(path: &Path) -> Option<Chunk> {
    crate::placeholders::ensure_local(path, 10_000).ok();
    let raw = crate::lock::read_to_string(path).ok()?;
    let strokes = match serde_json::from_str::<StrictChunkFile>(&raw) {
        Ok(data) => data.strokes,
        Err(_) => serde_json::from_str::<ChunkFile>(&raw).ok()?.strokes,
    };
    Some(Chunk { strokes, mtime_ms: mtime_ms(path) })
}

fn is_chunk_name(n: &str) -> bool {
    n.ends_with(".json") && !n.contains(".tmp-")
}

fn same_stroke(a: &Stroke, b: &Stroke) -> bool {
    a.tool == b.tool && a.color == b.color && a.size == b.size && a.points == b.points
}

#[derive(Default)]
struct ChunkOps {
    remove: HashSet<String>,
    replace: Vec<Stroke>,
    append: Vec<Stroke>,
}

fn apply_ops(base: &[Stroke], ops: &ChunkOps) -> Vec<Stroke> {
    let replace: HashMap<&str, &Stroke> = ops.replace.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut present = HashSet::new();
    let mut out = Vec::with_capacity(base.len() + ops.append.len());
    for s in base {
        if ops.remove.contains(&s.id) {
            continue;
        }
        out.push(replace.get(s.id.as_str()).map(|r| (*r).clone()).unwrap_or_else(|| s.clone()));
        present.insert(s.id.clone());
    }
    for s in ops.replace.iter().chain(ops.append.iter()) {
        if present.contains(&s.id) || ops.remove.contains(&s.id) {
            continue;
        }
        present.insert(s.id.clone());
        out.push(s.clone());
    }
    out
}

impl InkStore {
    pub fn new(device: &str) -> InkStore {
        let mut d: String = device.chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect();
        if d.is_empty() {
            d = "dev".into();
        }
        InkStore {
            device: d,
            inner: Mutex::new(Inner {
                states: HashMap::new(),
                lru: Vec::new(),
                page_of_dir: HashMap::new(),
                gen: ulid::Generator::new(),
            }),
        }
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    fn load(&self, inner: &mut Inner, dir: &Path, page: &Path, inline: Vec<Stroke>) {
        let mut wanted: Vec<String> = Vec::new();
        let mut marks = Marks::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                let plain = n.strip_suffix(".nextcloud").unwrap_or(&n);
                if plain.ends_with(DELETED_EXT) {
                    read_marks(&dir.join(plain), &mut marks);
                } else if is_chunk_name(&n) {
                    wanted.push(n);
                } else if let Some(stem) = n.strip_suffix(".nextcloud") {
                    if stem.ends_with(".json") {
                        wanted.push(stem.to_string());
                    }
                }
            }
        }
        wanted.sort();
        wanted.dedup();
        let mut state = InkState {
            page: page.to_path_buf(),
            marks,
            chunks: BTreeMap::new(),
            owner: HashMap::new(),
            open: None,
            legacy: Vec::new(),
        };
        // Gleichzeitig lesen: eine voll beschriebene Seite hat Dutzende Häppchen.
        let read = crate::vault::par_map(&wanted, |n| read_chunk(&dir.join(n)));
        for (n, c) in wanted.into_iter().zip(read) {
            if let Some(c) = c {
                for s in &c.strokes {
                    state.owner.insert(s.id.clone(), n.clone());
                }
                state.chunks.insert(n, c);
            }
        }
        let suffix = format!("-{}.json", self.device);
        for (name, c) in &state.chunks {
            if name.ends_with(&suffix) && c.strokes.len() < CHUNK_LIMIT {
                state.open = Some(name.clone());
            }
        }
        state.legacy = inline.into_iter().filter(|s| !state.owner.contains_key(&s.id)).collect();
        self.remember(inner, dir.to_path_buf(), state);
    }

    fn remember(&self, inner: &mut Inner, dir: PathBuf, state: InkState) {
        inner.page_of_dir.insert(dir.clone(), state.page.clone());
        inner.states.insert(dir.clone(), state);
        inner.lru.retain(|d| d != &dir);
        inner.lru.push(dir);
        while inner.lru.len() > MAX_STATES {
            let old = inner.lru.remove(0);
            inner.states.remove(&old);
        }
    }

    fn all(state: &InkState) -> Vec<Stroke> {
        let mut out = state.legacy.clone();
        let mut seen = HashSet::new();
        for c in state.chunks.values() {
            out.extend(c.strokes.iter().filter(|s| seen.insert(s.id.as_str())).cloned());
        }
        out.retain(|s| !state.marks.get(&s.id).is_some_and(|m| m.1));
        out
    }

    /// Alle Striche einer Seite: die alten aus der Seitendatei und die aus den Häppchen.
    pub fn read_strokes(&self, page_abs: &Path, page_id: &str, inline: Vec<Stroke>) -> Vec<Stroke> {
        let dir = strokes_dir(page_abs, page_id);
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.load(&mut inner, &dir, page_abs, inline);
        Self::all(&inner.states[&dir])
    }

    /// Unterschied zwischen dem bekannten Stand und einer vollständigen Strichliste.
    pub fn diff_strokes(
        &self,
        page_abs: &Path,
        page_id: &str,
        inline: impl FnOnce() -> Vec<Stroke>,
        next: &[Stroke],
    ) -> (Vec<Stroke>, Vec<String>) {
        let dir = strokes_dir(page_abs, page_id);
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !inner.states.contains_key(&dir) {
            self.load(&mut inner, &dir, page_abs, inline());
        }
        let known: HashMap<String, Stroke> =
            Self::all(&inner.states[&dir]).into_iter().map(|s| (s.id.clone(), s)).collect();
        let upserts = next
            .iter()
            .filter(|s| known.get(&s.id).map(|p| !same_stroke(p, s)).unwrap_or(true))
            .cloned()
            .collect();
        let ids: HashSet<&str> = next.iter().map(|s| s.id.as_str()).collect();
        let removes = known.keys().filter(|id| !ids.contains(id.as_str())).cloned().collect();
        (upserts, removes)
    }

    /// Schreibt neue/geänderte und gelöschte Striche. Liefert die geschriebenen Dateien.
    pub fn write_strokes(
        &self,
        page_abs: &Path,
        page_id: &str,
        upserts: Vec<Stroke>,
        removes: Vec<String>,
        inline: impl FnOnce() -> Vec<Stroke>,
    ) -> anyhow::Result<Vec<PathBuf>> {
        let dir = strokes_dir(page_abs, page_id);
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !inner.states.contains_key(&dir) {
            self.load(&mut inner, &dir, page_abs, inline());
        }
        inner.page_of_dir.insert(dir.clone(), page_abs.to_path_buf());
        let Inner { states, gen, .. } = &mut *inner;
        let state = states.get_mut(&dir).unwrap();
        state.page = page_abs.to_path_buf();

        let mut ops: BTreeMap<String, ChunkOps> = BTreeMap::new();
        let device = self.device.clone();
        let mut append = |state: &mut InkState, ops: &mut BTreeMap<String, ChunkOps>, s: Stroke| {
            let size_of = |state: &InkState, ops: &BTreeMap<String, ChunkOps>, name: &str| {
                state.chunks.get(name).map(|c| c.strokes.len()).unwrap_or(0)
                    + ops.get(name).map(|o| o.append.len()).unwrap_or(0)
            };
            let need_new = match &state.open {
                None => true,
                Some(o) => size_of(state, ops, o) >= CHUNK_LIMIT,
            };
            if need_new {
                let id = gen.generate().map(|u| u.to_string()).unwrap_or_else(|_| ulid::Ulid::generate().to_string());
                let name = format!("{id}-{device}.json");
                state.chunks.insert(name.clone(), Chunk { strokes: Vec::new(), mtime_ms: None });
                state.open = Some(name);
            }
            let open = state.open.clone().unwrap();
            state.owner.insert(s.id.clone(), open.clone());
            ops.entry(open).or_default().append.push(s);
        };

        let removed: HashSet<String> = removes.into_iter().collect();
        let mut upserted: Vec<Stroke> = upserts;
        let legacy = std::mem::take(&mut state.legacy);
        for s in legacy {
            if removed.contains(&s.id) {
                continue;
            }
            let s = if let Some(pos) = upserted.iter().position(|u| u.id == s.id) {
                upserted.remove(pos)
            } else {
                s
            };
            append(state, &mut ops, s);
        }
        // Alle Häppchen, die den Strich enthalten — mit Konfliktkopien sind es mehrere.
        let holders = |state: &InkState, id: &str| -> Vec<String> {
            state.chunks.iter().filter(|(_, c)| c.strokes.iter().any(|s| s.id == id)).map(|(n, _)| n.clone()).collect()
        };
        for id in &removed {
            for name in holders(state, id) {
                ops.entry(name).or_default().remove.insert(id.clone());
            }
            state.owner.remove(id);
        }
        for s in upserted {
            if removed.contains(&s.id) {
                continue;
            }
            if state.owner.contains_key(&s.id) {
                let mut names = holders(state, &s.id);
                if names.is_empty() {
                    // Eben erst angehängt (alte Striche aus der Seitendatei).
                    names.extend(state.owner.get(&s.id).cloned());
                }
                for name in names {
                    ops.entry(name).or_default().replace.push(s.clone());
                }
            } else {
                append(state, &mut ops, s);
            }
        }
        // Was wieder auftaucht (Rückgängig, alte Fassung), verliert seine Markierung.
        let restored: Vec<String> = ops
            .values()
            .flat_map(|o| o.append.iter().chain(&o.replace))
            .filter(|s| state.marks.get(&s.id).is_some_and(|m| m.1))
            .map(|s| s.id.clone())
            .collect();
        let mut erased: Vec<String> = removed.iter().filter(|id| !state.marks.get(*id).is_some_and(|m| m.1)).cloned().collect();
        erased.sort();
        if ops.is_empty() && erased.is_empty() {
            return Ok(Vec::new());
        }
        std::fs::create_dir_all(&dir)?;
        let mut written = Vec::new();
        for (ids, deleted) in [(erased, true), (restored, false)] {
            if !ids.is_empty() {
                written.push(add_marks(&dir, &self.device, &mut state.marks, &ids, deleted)?);
            }
        }
        for (name, o) in ops {
            let path = dir.join(&name);
            let chunk = state.chunks.get(&name).cloned().unwrap_or(Chunk { strokes: vec![], mtime_ms: None });
            let mut base = chunk.strokes;
            let on_disk = mtime_ms(&path);
            if on_disk.is_some() && on_disk != chunk.mtime_ms {
                if let Some(fresh) = read_chunk(&path) {
                    base = fresh.strokes;
                }
            }
            let strokes = apply_ops(&base, &o);
            let json = crate::fsutil::to_json(&ChunkFile { v: CHUNK_VERSION, strokes })?;
            write_atomic(&path, &json)?;
            let strokes = serde_json::from_str::<ChunkFile>(&json)?.strokes;
            for s in &strokes {
                state.owner.insert(s.id.clone(), name.clone());
            }
            state.chunks.insert(name, Chunk { strokes, mtime_ms: mtime_ms(&path) });
            written.push(path);
        }
        Ok(written)
    }

    pub fn page_for_chunk(&self, abs: &Path) -> Option<PathBuf> {
        let dir = abs.parent()?;
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).page_of_dir.get(dir).cloned()
    }

    pub fn forget(&self, page_abs: &Path, page_id: &str) {
        let dir = strokes_dir(page_abs, page_id);
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.states.remove(&dir);
        inner.lru.retain(|d| d != &dir);
    }

    /// Häppchen mitnehmen, wenn die Seite in einen anderen Ordner zieht.
    pub fn move_strokes(&self, from_page: &Path, to_page: &Path, page_id: &str, share: bool) -> anyhow::Result<()> {
        let from = strokes_dir(from_page, page_id);
        let to = strokes_dir(to_page, page_id);
        if from == to || !from.exists() {
            return Ok(());
        }
        crate::fsutil::move_dir(&from, &to, share)?;
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.states.remove(&from);
        inner.states.remove(&to);
        inner.page_of_dir.remove(&from);
        Ok(())
    }
}

pub fn is_in_strokes_dir(p: &Path) -> bool {
    p.components().any(|c| c.as_os_str() == STROKES_DIR)
}

/// Die Seiten-ID aus dem Anfang einer Seitendatei.
pub fn peek_page_id(page_abs: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(page_abs).ok()?;
    let mut buf = vec![0u8; 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    // Verschlüsselt steht die ID nicht lesbar am Anfang: ganz entschlüsseln.
    if buf.starts_with(b"PNENC1") {
        buf = crate::lock::read(page_abs).ok()?;
        buf.truncate(1024);
    }
    let s = String::from_utf8_lossy(&buf);
    let re = regex::Regex::new(r#""id"\s*:\s*"([^"]+)""#).unwrap();
    re.captures(&s).map(|c| c[1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_copy_of_a_chunk_neither_doubles_nor_revives_strokes() {
        let root = std::env::temp_dir().join(format!("pn-conflict-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&root).unwrap();
        let page = root.join("P.page.json");
        let stroke = |id: &str, x: f64| Stroke {
            id: id.into(),
            tool: crate::types::InkTool::Pen,
            color: "#000".into(),
            size: 2.0,
            points: vec![x, 0.0, 0.5],
            bbox: [x, 0.0, x, 0.0],
            extra: Default::default(),
        };
        let store = InkStore::new("devA");
        let written = store.write_strokes(&page, "p", vec![stroke("a", 1.0), stroke("b", 2.0)], vec![], Vec::new).unwrap();
        let copy = written[0].to_string_lossy().replace(".json", " (conflicted copy).json");
        std::fs::copy(&written[0], copy).unwrap();

        let ids = |s: &InkStore| s.read_strokes(&page, "p", vec![]).iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let other = InkStore::new("devB");
        assert_eq!(ids(&other), ["a", "b"]);
        other.write_strokes(&page, "p", vec![stroke("b", 9.0)], vec!["a".into()], Vec::new).unwrap();
        let again = InkStore::new("devC");
        let strokes = again.read_strokes(&page, "p", vec![]);
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].points[0], 9.0);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn erased_stays_erased_when_an_old_chunk_returns_but_undo_brings_it_back() {
        let root = std::env::temp_dir().join(format!("pn-marks-{}", ulid::Ulid::generate()));
        std::fs::create_dir_all(&root).unwrap();
        let page = root.join("P.page.json");
        let stroke: Stroke = serde_json::from_value(serde_json::json!({"id":"a","tool":"pen","color":"#000","size":2,"points":[1,2,0.5],"bbox":[1,2,1,2]})).unwrap();
        let count = |dev: &str| InkStore::new(dev).read_strokes(&page, "p", vec![]).len();

        let store = InkStore::new("devA");
        let chunk = store.write_strokes(&page, "p", vec![stroke.clone()], vec![], Vec::new).unwrap().remove(0);
        let old = std::fs::read(&chunk).unwrap();
        store.write_strokes(&page, "p", vec![], vec!["a".into()], Vec::new).unwrap();
        // Ein anderes Gerät bringt den Stand von vor dem Radieren zurück.
        std::fs::write(&chunk, old).unwrap();
        assert_eq!(count("devB"), 0);

        store.write_strokes(&page, "p", vec![stroke], vec![], Vec::new).unwrap();
        assert_eq!(count("devC"), 1);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn read_chunk_fast_and_tolerant() {
        let dir = std::env::temp_dir().join(format!("pn-chunk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = r##"{"id":"a","tool":"pen","color":"#000","size":2,"points":[1,2,0.5,3,4,0.5],"bbox":[1,2,3,4],"device":"x"}"##;
        let bad = r##"{"id":"b","tool":"pen","color":"#000","size":2,"points":"kaputt","bbox":[0,0,0,0]}"##;
        let p = dir.join("1.json");
        std::fs::write(&p, format!(r#"{{"v":1,"strokes":[{ok},{ok}]}}"#)).unwrap();
        let c = read_chunk(&p).unwrap();
        assert_eq!(c.strokes.len(), 2);
        assert_eq!(c.strokes[0].points, vec![1.0, 2.0, 0.5, 3.0, 4.0, 0.5]);
        assert_eq!(c.strokes[0].extra.get("device").and_then(|v| v.as_str()), Some("x"));
        std::fs::write(&p, format!(r#"{{"v":1,"strokes":[{ok},{bad}]}}"#)).unwrap();
        let c = read_chunk(&p).unwrap();
        assert_eq!(c.strokes.len(), 1);
        std::fs::write(&p, r#"{"strokes":[]}"#).unwrap();
        assert!(read_chunk(&p).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
