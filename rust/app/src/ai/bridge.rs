//! Was der Assistent im Fenster erledigen lassen muss (util/aiBridge.ts): rastern, die offene
//! Seite ändern, nachfragen, eine Seite öffnen. Der Agent läuft in einem eigenen Thread und
//! wartet auf die Antwort; die App beantwortet die Anfragen in ihrem Bild-Takt.

use super::ops::TextDiff;
use crate::ui::doc::Op;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

pub type Bbox = [f64; 4];

/// Was der Benutzer gerade vor sich hat (util/editorContext.ts).
#[derive(Clone, Debug, Default)]
pub struct EditorContext {
    pub file: Option<String>,
    pub title: Option<String>,
    pub tool: String,
    pub zoom: f64,
    pub visible: Option<[i64; 4]>,
    pub visible_handles: Vec<String>,
    pub hidden: usize,
    pub selection: Vec<String>,
    pub selected_strokes: usize,
    pub selected_ink: Vec<String>,
    pub editing: Option<String>,
    /// Was sich seit der vorigen Frage auf dieser Seite getan hat.
    pub changes: Option<pn_core::ai::PageChanges>,
}

pub enum BridgeReq {
    Context(Sender<EditorContext>),
    Raster { file: String, region: Option<Bbox>, ink_only: bool, max_edge: Option<f64>, reply: Sender<Result<String, String>> },
    RasterTiles { file: String, reply: Sender<Result<Vec<(Bbox, String)>, String>> },
    Confirm { file: String, title: String, items: Vec<String>, diffs: Vec<TextDiff>, ids: Vec<String>, reply: Sender<bool> },
    EditOpenPage { file: String, ops: Vec<Op>, undo: bool, reply: Sender<bool> },
    OpenPage { file: String, reply: Sender<bool> },
    CurrentFile(Sender<Option<String>>),
}

#[derive(Clone)]
pub struct Bridge {
    pub tx: Sender<BridgeReq>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

const GONE: &str = "Das Fenster antwortet nicht mehr.";

impl Bridge {
    fn ask<T>(&self, make: impl FnOnce(Sender<T>) -> BridgeReq) -> Result<T, String> {
        let (tx, rx) = channel();
        self.tx.send(make(tx)).map_err(|_| GONE.to_string())?;
        (self.wake)();
        rx.recv().map_err(|_| GONE.to_string())
    }

    pub fn context(&self) -> Result<EditorContext, String> {
        self.ask(BridgeReq::Context)
    }
    pub fn raster(&self, file: &str, region: Option<Bbox>, ink_only: bool, max_edge: Option<f64>) -> Result<String, String> {
        self.ask(|reply| BridgeReq::Raster { file: file.into(), region, ink_only, max_edge, reply })?
    }
    pub fn raster_tiles(&self, file: &str) -> Result<Vec<(Bbox, String)>, String> {
        self.ask(|reply| BridgeReq::RasterTiles { file: file.into(), reply })?
    }
    pub fn confirm(&self, file: &str, title: &str, items: Vec<String>, diffs: Vec<TextDiff>, ids: Vec<String>) -> Result<bool, String> {
        self.ask(|reply| BridgeReq::Confirm { file: file.into(), title: title.into(), items, diffs, ids, reply })
    }
    pub fn edit_open_page(&self, file: &str, ops: Vec<Op>, undo: bool) -> Result<bool, String> {
        self.ask(|reply| BridgeReq::EditOpenPage { file: file.into(), ops, undo, reply })
    }
    pub fn open_page(&self, file: &str) -> Result<bool, String> {
        self.ask(|reply| BridgeReq::OpenPage { file: file.into(), reply })
    }
    pub fn current_file(&self) -> Result<Option<String>, String> {
        self.ask(BridgeReq::CurrentFile)
    }
}
