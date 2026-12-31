//! Datenmodell — Feld für Feld wie `src/shared/types.ts` der Electron-Fassung.
//!
//! Unbekannte Felder werden über `extra` mitgeführt und unverändert zurückgeschrieben. So geht
//! nichts verloren, wenn eine neuere (oder die alte Electron-)Fassung ein Feld ergänzt, das diese
//! Fassung nicht kennt.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Version des Dateiformats. 2: Striche liegen in Häppchen unter `.strokes/`.
pub const SCHEMA_VERSION: u32 = 2;
pub const PAGE_SUFFIX: &str = ".page.json";
pub const INK_SUFFIX: &str = ".ink.json";

pub type Extra = Map<String, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PageBackground {
    Blank,
    #[default]
    Lines,
    Grid,
    Dots,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub z: f64,
    pub html: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
    pub asset: String,
    pub natural_w: f64,
    pub natural_h: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PdfPageElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
    pub asset: String,
    pub page: u32,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub col_widths: Vec<f64>,
    pub rows: Vec<Vec<String>>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShapeKind {
    Rect,
    Rounded,
    Ellipse,
    Triangle,
    Diamond,
    Line,
    Arrow,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 7] = [
        ShapeKind::Rect,
        ShapeKind::Rounded,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::Diamond,
        ShapeKind::Line,
        ShapeKind::Arrow,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Rect => "Rechteck",
            ShapeKind::Rounded => "Abgerundet",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Triangle => "Dreieck",
            ShapeKind::Diamond => "Raute",
            ShapeKind::Line => "Linie",
            ShapeKind::Arrow => "Pfeil",
        }
    }
    pub fn is_linear(self) -> bool {
        matches!(self, ShapeKind::Line | ShapeKind::Arrow)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
    pub shape: ShapeKind,
    pub stroke: String,
    pub fill: Option<String>,
    pub stroke_width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_x: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip_y: Option<bool>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub asset: String,
    pub name: String,
    pub size: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub asset: String,
    pub duration: f64,
    pub created: String,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Ein Video auf der Seite. Fassungen, die es noch nicht kennen, behalten das Element unverändert
/// in der Datei (`Page::foreign`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoElement {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
    pub asset: String,
    /// Name der eingefügten Datei.
    pub name: String,
    /// Länge in Sekunden.
    pub duration: f64,
    pub natural_w: f64,
    pub natural_h: f64,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PageElement {
    Text(TextElement),
    Image(ImageElement),
    Pdf(PdfPageElement),
    Table(TableElement),
    Shape(ShapeElement),
    File(FileElement),
    Audio(AudioElement),
    Video(VideoElement),
}

macro_rules! each {
    ($s:expr, $e:ident => $body:expr) => {
        match $s {
            PageElement::Text($e) => $body,
            PageElement::Image($e) => $body,
            PageElement::Pdf($e) => $body,
            PageElement::Table($e) => $body,
            PageElement::Shape($e) => $body,
            PageElement::File($e) => $body,
            PageElement::Audio($e) => $body,
            PageElement::Video($e) => $body,
        }
    };
}

impl PageElement {
    pub fn id(&self) -> &str {
        each!(self, e => &e.id)
    }
    pub fn set_id(&mut self, id: String) {
        each!(self, e => e.id = id)
    }
    pub fn x(&self) -> f64 {
        each!(self, e => e.x)
    }
    pub fn y(&self) -> f64 {
        each!(self, e => e.y)
    }
    pub fn z(&self) -> f64 {
        each!(self, e => e.z)
    }
    pub fn set_z(&mut self, z: f64) {
        each!(self, e => e.z = z)
    }
    pub fn set_pos(&mut self, x: f64, y: f64) {
        each!(self, e => { e.x = x; e.y = y; })
    }
    pub fn asset(&self) -> Option<&str> {
        match self {
            PageElement::Image(e) => Some(&e.asset),
            PageElement::Pdf(e) => Some(&e.asset),
            PageElement::File(e) => Some(&e.asset),
            PageElement::Audio(e) => Some(&e.asset),
            PageElement::Video(e) => Some(&e.asset),
            _ => None,
        }
    }
    pub fn kind_name(&self) -> &'static str {
        match self {
            PageElement::Text(_) => "text",
            PageElement::Image(_) => "image",
            PageElement::Pdf(_) => "pdf",
            PageElement::Table(_) => "table",
            PageElement::Shape(_) => "shape",
            PageElement::File(_) => "file",
            PageElement::Audio(_) => "audio",
            PageElement::Video(_) => "video",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InkTool {
    Pen,
    Highlighter,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub id: String,
    pub tool: InkTool,
    pub color: String,
    pub size: f64,
    /// Flache Tripel [x, y, pressure, …].
    pub points: Vec<f64>,
    pub bbox: [f64; 4],
    #[serde(flatten)]
    pub extra: Extra,
}

impl Stroke {
    /// Gefüllte Fläche (Farbeimer) statt gezogener Linie.
    pub fn is_fill(&self) -> bool {
        self.extra.get("fill").and_then(serde_json::Value::as_bool).unwrap_or(false)
    }

    /// Linienart: `None` durchgezogen, sonst `"dashed"` oder `"dotted"`.
    pub fn dash(&self) -> Option<&str> {
        self.extra.get("dash").and_then(serde_json::Value::as_str)
    }

    pub fn point_count(&self) -> usize {
        self.points.len() / 3
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    #[serde(default)]
    pub v: u32,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub created: String,
    #[serde(default)]
    pub modified: String,
    #[serde(default)]
    pub background: PageBackground,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(default, deserialize_with = "lenient_elements")]
    pub elements: Vec<PageElement>,
    #[serde(default, deserialize_with = "lenient_strokes")]
    pub strokes: Vec<Stroke>,
    /// Elemente einer Art, die diese Fassung nicht kennt — werden unverändert mitgespeichert.
    #[serde(skip)]
    pub foreign: Vec<Value>,
}

/// Ein einzelnes kaputtes Element (aus einer fremden Fassung) soll nicht die ganze Seite unlesbar
/// machen — es wird übersprungen.
fn lenient_elements<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<PageElement>, D::Error> {
    let raw: Value = Deserialize::deserialize(d)?;
    Ok(match raw {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        _ => Vec::new(),
    })
}

pub fn lenient_strokes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Stroke>, D::Error> {
    let raw: Value = Deserialize::deserialize(d)?;
    Ok(match raw {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        _ => Vec::new(),
    })
}

impl Page {
    pub fn new(title: &str) -> Page {
        let now = now_iso();
        Page {
            v: SCHEMA_VERSION,
            id: String::new(),
            title: title.to_string(),
            created: now.clone(),
            modified: now,
            background: PageBackground::Lines,
            extra: Extra::new(),
            elements: Vec::new(),
            strokes: Vec::new(),
            foreign: Vec::new(),
        }
    }

    pub fn element(&self, id: &str) -> Option<&PageElement> {
        self.elements.iter().find(|e| e.id() == id)
    }
    pub fn element_mut(&mut self, id: &str) -> Option<&mut PageElement> {
        self.elements.iter_mut().find(|e| e.id() == id)
    }
    pub fn top_z(&self) -> f64 {
        self.elements.iter().map(|e| e.z()).fold(0.0, f64::max) + 1.0
    }
}

/// ISO-Zeitstempel wie `new Date().toISOString()` (Millisekunden, Z).
pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageRef {
    pub title: String,
    pub file: String,
    pub modified: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SectionNode {
    pub name: String,
    pub path: String,
    pub color: Option<String>,
    pub pages: Vec<PageRef>,
    pub sections: Vec<SectionNode>,
    /// Passwortgeschützt (ob gerade entsperrt, weiss nur `lock`).
    #[serde(default)]
    pub protected: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotebookNode {
    pub name: String,
    pub path: String,
    pub color: Option<String>,
    pub space_id: String,
    pub space_name: String,
    pub sections: Vec<SectionNode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpaceInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub available: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VaultTree {
    pub spaces: Vec<SpaceInfo>,
    pub notebooks: Vec<NotebookNode>,
}

impl VaultTree {
    /// Alle Abschnitte (auch verschachtelte) in Lesereihenfolge.
    pub fn for_each_section<'a>(&'a self, mut f: impl FnMut(&'a NotebookNode, &'a SectionNode)) {
        fn walk<'a>(
            nb: &'a NotebookNode,
            s: &'a SectionNode,
            f: &mut dyn FnMut(&'a NotebookNode, &'a SectionNode),
        ) {
            f(nb, s);
            for c in &s.sections {
                walk(nb, c, f);
            }
        }
        for nb in &self.notebooks {
            for s in &nb.sections {
                walk(nb, s, &mut f);
            }
        }
    }

    pub fn find_section(&self, path: &str) -> Option<&SectionNode> {
        let mut out = None;
        self.for_each_section(|_, s| {
            if s.path == path {
                out = Some(s);
            }
        });
        out
    }

    pub fn find_notebook(&self, path: &str) -> Option<&NotebookNode> {
        self.notebooks.iter().find(|n| n.path == path)
    }
}

#[derive(Clone, Debug)]
pub struct LoadedPage {
    pub page: Page,
    pub file: String,
    pub mtime_ms: f64,
}

#[derive(Clone, Debug, Default)]
pub struct SaveResult {
    pub mtime_ms: f64,
    pub conflict_file: Option<String>,
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InkTranscript {
    pub handle: String,
    pub hash: String,
    pub bbox: [f64; 4],
    pub kind: String,
    pub text: String,
    pub model: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InkCache {
    pub v: u32,
    pub blocks: Vec<InkTranscript>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub file: String,
    pub title: String,
    pub space: String,
    pub notebook: String,
    pub section: String,
    pub snippet: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_keeps_unknown_fields() {
        let src = r#"{"v":2,"id":"01ABC","title":"T","created":"a","modified":"b","background":"grid","zoomHint":3,"elements":[{"kind":"text","id":"t1","x":1,"y":2,"w":300,"z":1,"html":"<div>Hi</div>","foo":"bar"},{"kind":"weird","id":"x"}],"strokes":[]}"#;
        let p: Page = serde_json::from_str(src).unwrap();
        assert_eq!(p.elements.len(), 1);
        assert_eq!(p.extra.get("zoomHint"), Some(&Value::from(3)));
        let out = serde_json::to_string(&p).unwrap();
        assert!(out.contains("\"foo\":\"bar\""));
        assert!(out.contains("\"zoomHint\":3"));
        assert!(out.starts_with("{\"v\":2,\"id\":\"01ABC\""));
    }
}
