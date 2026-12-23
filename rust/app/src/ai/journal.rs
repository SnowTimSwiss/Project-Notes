//! Fahrtenbuch über alles, was der Assistent verändert hat, und der Weg zurück (main/ai/journal.ts).

use super::bridge::Bridge;
use super::ops::apply_ops;
use crate::ui::doc::Op;
use pn_core::vault::Vault;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Change {
    Ops { file: String, ops: Vec<Op>, label: String },
    Created { path: String, label: String },
    Renamed { from: String, to: String, label: String },
    Moved { from_section: String, to: String, label: String },
    Trashed { trashed: String, original: String, label: String },
}

impl Change {
    fn label(&self) -> &str {
        match self {
            Change::Ops { label, .. } | Change::Created { label, .. } | Change::Renamed { label, .. } | Change::Moved { label, .. } | Change::Trashed { label, .. } => label,
        }
    }
}

const MAX_TURNS: usize = 20;

/// Eine Antwort des Assistenten mit allen ihren Änderungen.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Turn {
    /// Zeitpunkt (ISO), für den Hinweis nach einem Neustart.
    pub at: String,
    pub changes: Vec<Change>,
}

/// Bleibt über Neustarts erhalten (`ai-journal.json` im Datenordner), damit „zurücknehmen“
/// auch nach dem Schliessen noch geht.
#[derive(Default)]
pub struct Journal {
    turns: Vec<Turn>,
    current: Option<Vec<Change>>,
}

fn store_path() -> std::path::PathBuf {
    pn_core::platform::user_data_dir().join("ai-journal.json")
}

impl Journal {
    pub fn load() -> Journal {
        let turns = std::fs::read(store_path()).ok().and_then(|b| serde_json::from_slice::<Vec<Turn>>(&b).ok()).unwrap_or_default();
        Journal { turns, current: None }
    }

    /// Schreibt die Antworten atomar (temporäre Datei, dann umbenennen).
    pub fn save(&self) {
        let path = store_path();
        if self.turns.is_empty() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let Ok(json) = serde_json::to_vec(&self.turns) else { return };
        let _ = pn_core::fsutil::write_atomic_bytes(&path, &json);
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.current = None;
        self.save();
    }

    /// Die letzte Antwort mit Änderungen, ohne sie zu entnehmen.
    pub fn last(&self) -> Option<&Turn> {
        self.turns.last()
    }

    pub fn begin(&mut self) {
        self.current = Some(Vec::new());
    }
    pub fn end(&mut self) -> usize {
        let cur = self.current.take().unwrap_or_default();
        let n = cur.len();
        if n > 0 {
            self.turns.push(Turn { at: pn_core::types::now_iso(), changes: cur });
            while self.turns.len() > MAX_TURNS {
                self.turns.remove(0);
            }
        }
        n
    }
    pub fn record(&mut self, c: Change) {
        if let Some(cur) = &mut self.current {
            cur.push(c);
        }
    }

    pub fn take_last(&mut self) -> Option<Vec<Change>> {
        let t = self.turns.pop().map(|t| t.changes);
        self.save();
        t
    }
}

fn revert_ops(vault: &Vault, bridge: &Bridge, file: &str, ops: &[Op]) -> Result<(), String> {
    let back: Vec<Op> = ops.iter().rev().map(|o| o.invert()).collect();
    if bridge.edit_open_page(file, back.clone(), true)? {
        return Ok(());
    }
    let loaded = vault.read_page(file, true).map_err(|e| e.to_string())?;
    let mut w = Vec::new();
    vault.write_page(file, &apply_ops(&loaded.page, &back), Some(loaded.mtime_ms), &mut w).map_err(|e| e.to_string())?;
    Ok(())
}

/// Nimmt eine Antwort zurück, rückwärts durch ihre Einträge.
pub fn undo_turn(vault: &Vault, bridge: &Bridge, turn: Vec<Change>) -> Vec<String> {
    let mut notes = Vec::new();
    for change in turn.iter().rev() {
        let res: Result<String, String> = (|| match change {
            Change::Ops { file, ops, label } => {
                revert_ops(vault, bridge, file, ops)?;
                Ok(format!("{label} zurückgenommen"))
            }
            Change::Created { path, label } => {
                let where_ = vault.trash_entry(path).map_err(|e| e.to_string())?;
                Ok(format!("{label} entfernt (liegt im Papierkorb: {where_})"))
            }
            Change::Renamed { from, to, .. } => {
                let base = from.rsplit('/').next().unwrap_or(from);
                let back = base.strip_suffix(".page.json").unwrap_or(base).to_string();
                vault.rename_entry(to, &back).map_err(|e| e.to_string())?;
                Ok(format!("Name „{back}“ wiederhergestellt"))
            }
            Change::Moved { from_section, to, .. } => {
                vault.move_page(to, from_section).map_err(|e| e.to_string())?;
                Ok(format!("zurück nach {from_section} verschoben"))
            }
            Change::Trashed { trashed, original, .. } => {
                let back = vault.restore_entry(trashed, original).map_err(|e| e.to_string())?;
                Ok(format!("aus dem Papierkorb geholt: {back}"))
            }
        })();
        notes.push(res.unwrap_or_else(|e| format!("NICHT zurückgenommen: {} ({e})", change.label())));
    }
    notes
}
