//! `settings.json` im selben Ordner wie bei Electron (`userData`). Unbekannte Schlüssel bleiben
//! erhalten, damit ein Wechsel zurück zur alten Fassung nichts verliert.

use crate::platform::user_data_dir;
use crate::vault::SpaceEntry;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProfile {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

impl AiProfile {
    pub fn default_local() -> AiProfile {
        AiProfile {
            id: "local".into(),
            label: "Ollama hier".into(),
            provider: "ollama".into(),
            base_url: "http://localhost:11434".into(),
            model: "gemma4".into(),
            vision_model: Some("gemma4".into()),
            api_key: None,
        }
    }
    pub fn vision(&self) -> &str {
        self.vision_model.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.model)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AiSettings {
    pub profiles: Vec<AiProfile>,
    pub active_id: String,
}

pub struct Settings {
    data: Map<String, Value>,
    file: PathBuf,
}

impl Settings {
    pub fn load() -> Settings {
        let file = user_data_dir().join("settings.json");
        let data = std::fs::read_to_string(&file)
            .ok()
            .and_then(|r| serde_json::from_str::<Value>(&r).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        Settings { data, file }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.data.get(key)
    }

    pub fn set(&mut self, key: &str, value: Option<Value>) {
        match value {
            Some(v) => {
                self.data.insert(key.into(), v);
            }
            None => {
                self.data.remove(key);
            }
        }
        self.save();
    }

    fn save(&self) {
        if let Some(dir) = self.file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = crate::fsutil::write_atomic(&self.file, &crate::fsutil::to_json_pretty(&Value::Object(self.data.clone())).unwrap_or_default());
    }

    /// Speicherorte; eine Datei aus der Zeit vor den Speicherorten hat genau `vaultPath`.
    pub fn space_entries(&mut self) -> Vec<SpaceEntry> {
        if let Some(v) = self.data.get("spaces") {
            if let Ok(s) = serde_json::from_value::<Vec<SpaceEntry>>(v.clone()) {
                return s;
            }
        }
        let Some(path) = self.data.get("vaultPath").and_then(|v| v.as_str()).map(String::from) else {
            return Vec::new();
        };
        let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let migrated = SpaceEntry { id: ulid::Ulid::generate().to_string(), name, path };
        self.data.remove("vaultPath");
        self.set("spaces", Some(serde_json::to_value(vec![migrated.clone()]).unwrap()));
        vec![migrated]
    }

    pub fn set_space_entries(&mut self, spaces: &[SpaceEntry]) {
        self.set("spaces", Some(serde_json::to_value(spaces).unwrap()));
    }

    pub fn device_tag(&mut self) -> String {
        if let Some(id) = self.data.get("deviceId").and_then(|v| v.as_str()) {
            return id.to_string();
        }
        let u = ulid::Ulid::generate().to_string();
        let id = u[u.len() - 8..].to_lowercase();
        self.set("deviceId", Some(Value::String(id.clone())));
        id
    }

    pub fn ai(&self) -> AiSettings {
        let default = AiSettings { profiles: vec![AiProfile::default_local()], active_id: "local".into() };
        let Some(stored) = self.data.get("ai").and_then(|v| v.as_object()) else { return default };
        if let Some(profiles) = stored.get("profiles").and_then(|p| serde_json::from_value::<Vec<AiProfile>>(p.clone()).ok()) {
            if !profiles.is_empty() {
                let active = stored.get("activeId").and_then(|v| v.as_str()).unwrap_or("");
                let active_id = if profiles.iter().any(|p| p.id == active) { active.to_string() } else { profiles[0].id.clone() };
                return AiSettings { profiles, active_id };
            }
        }
        let mut p = AiProfile::default_local();
        let s = |k: &str| stored.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
        if let Some(v) = s("provider") { p.provider = v; }
        if let Some(v) = s("baseUrl") { p.base_url = v; }
        if let Some(v) = s("apiKey") { p.api_key = Some(v); }
        if let Some(v) = s("model") { p.model = v; }
        if let Some(v) = s("visionModel") { p.vision_model = Some(v); }
        AiSettings { active_id: p.id.clone(), profiles: vec![p] }
    }

    pub fn set_ai(&mut self, ai: &AiSettings) {
        let mut m = Map::new();
        m.insert("profiles".into(), serde_json::to_value(&ai.profiles).unwrap());
        m.insert("activeId".into(), Value::String(ai.active_id.clone()));
        self.set("ai", Some(Value::Object(m)));
    }

    /// Kleine Oberflächen-Vorlieben (früher im localStorage des Fensters).
    pub fn ui(&self, key: &str) -> Option<&Value> {
        self.data.get("ui").and_then(|u| u.get(key))
    }

    pub fn set_ui(&mut self, key: &str, value: Value) {
        let mut ui = self.data.get("ui").and_then(|u| u.as_object().cloned()).unwrap_or_default();
        if ui.get(key) == Some(&value) {
            return;
        }
        ui.insert(key.into(), value);
        self.set("ui", Some(Value::Object(ui)));
    }

    /// Beim ersten Start nach dem Update: die Werte aus dem localStorage der Electron-Fassung
    /// (`<userData>/Local Storage/leveldb`) unter `ui` übernehmen. Was unter `ui` schon steht, bleibt.
    /// Läuft nur einmal (`ui.localStorageImported`). Gibt zurück, wie viele Werte übernommen wurden.
    pub fn import_electron_local_storage(&mut self) -> usize {
        let dir = user_data_dir().join("Local Storage").join("leveldb");
        if self.ui("localStorageImported").is_some() || !dir.is_dir() {
            return 0;
        }
        let entries = crate::localstorage::read_origin(&dir, "file://");
        let mut ui = self.data.get("ui").and_then(|u| u.as_object().cloned()).unwrap_or_default();
        let mut n = 0;
        for (k, v) in electron_ui_values(&entries) {
            if !ui.contains_key(&k) {
                ui.insert(k, v);
                n += 1;
            }
        }
        ui.insert("localStorageImported".into(), Value::Bool(true));
        self.set("ui", Some(Value::Object(ui)));
        n
    }
}

/// localStorage-Schlüssel der Electron-Fassung → Werte unter `ui` (gleiche JSON-Formen).
pub fn electron_ui_values(ls: &std::collections::HashMap<String, String>) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    let get = |k: &str| ls.get(k).map(String::as_str);
    if let Some(t @ ("light" | "dark")) = get("ui-theme") {
        out.push(("theme".into(), Value::from(t)));
    }
    if let Some(d) = get("ui-update-dismissed").filter(|d| !d.is_empty()) {
        out.push(("updateDismissed".into(), Value::from(d)));
    }
    for (from, to) in [("ui-nb-width", "nbWidth"), ("ui-pages-width", "pagesWidth"), ("ui-ai-width", "aiWidth")] {
        if let Some(w) = get(from).and_then(|v| v.trim().parse::<f64>().ok()).filter(|w| w.is_finite() && *w > 0.0) {
            out.push((to.into(), Value::from(w)));
        }
    }
    for (from, to) in [("ui-nb-collapsed", "nbCollapsed"), ("ui-pages-collapsed", "pagesCollapsed"), ("ui-ribbon-collapsed", "ribbonCollapsed")] {
        if let Some(v) = get(from) {
            out.push((to.into(), Value::Bool(v == "1")));
        }
    }
    if let Some(v) = get("ai-confirm-edits") {
        out.push(("aiConfirmEdits".into(), Value::Bool(v != "0")));
    }
    for (from, to, array) in [("ui-muted-notices", "mutedNotices", true), ("ui-prefs", "prefs", false), ("ui-last-open", "lastOpen", false), ("ui-viewports", "viewports", false)] {
        if let Some(v) = get(from).and_then(|raw| serde_json::from_str::<Value>(raw).ok()) {
            if (array && v.is_array()) || (!array && v.is_object()) {
                out.push((to.into(), v));
            }
        }
    }
    out
}

#[cfg(test)]
mod ls_tests {
    #[test]
    fn electron_werte_werden_umgesetzt() {
        let ls: std::collections::HashMap<String, String> = [
            ("ui-theme", "dark"),
            ("ui-nb-width", "250"),
            ("ui-ai-width", "0"),
            ("ui-pages-collapsed", "1"),
            ("ui-ribbon-collapsed", "0"),
            ("ai-confirm-edits", "0"),
            ("ui-muted-notices", "[\"ai-edit\"]"),
            ("ui-prefs", "{\"penColor\":\"#2563eb\"}"),
            ("ui-viewports", "kaputt"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let mut v = super::electron_ui_values(&ls);
        v.sort_by(|a, b| a.0.cmp(&b.0));
        let s = serde_json::to_string(&v).unwrap();
        assert_eq!(
            s,
            r##"[["aiConfirmEdits",false],["mutedNotices",["ai-edit"]],["nbWidth",250.0],["pagesCollapsed",true],["prefs",{"penColor":"#2563eb"}],["ribbonCollapsed",false],["theme","dark"]]"##
        );
    }
}
