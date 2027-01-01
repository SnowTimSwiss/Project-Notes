//! Zustand der App — Port von `renderer/src/store.ts`.

use super::doc::{new_id, translate_stroke, Doc, Op};
use pn_core::settings::Settings;
use pn_core::types::*;
use pn_core::vault::{SpaceEntry, Vault};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Pen,
    Highlighter,
    Eraser,
    Lasso,
    Shape,
    /// Farbeimer: geschlossene Flächen füllen.
    Fill,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RibbonTab {
    Start,
    Draw,
    Insert,
    View,
}

impl RibbonTab {
    fn key(self) -> &'static str {
        match self {
            RibbonTab::Start => "start",
            RibbonTab::Draw => "draw",
            RibbonTab::Insert => "insert",
            RibbonTab::View => "view",
        }
    }
    fn from_key(k: &str) -> RibbonTab {
        match k {
            "draw" => RibbonTab::Draw,
            "insert" => RibbonTab::Insert,
            "view" => RibbonTab::View,
            _ => RibbonTab::Start,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub tx: f64,
    pub ty: f64,
    pub zoom: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Viewport { tx: 0.0, ty: 0.0, zoom: 1.0 }
    }
}

impl Viewport {
    pub fn to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.zoom + self.tx, y * self.zoom + self.ty)
    }
    pub fn to_page(&self, sx: f64, sy: f64) -> (f64, f64) {
        ((sx - self.tx) / self.zoom, (sy - self.ty) / self.zoom)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backstage {
    Info,
    Spaces,
    Assistant,
    Pen,
    Shortcuts,
}

pub struct Notice {
    pub text: String,
    pub key: Option<String>,
}

/// Wo eine laufende Aufnahme hingehört (store.ts `recording`).
#[derive(Clone, Debug)]
pub struct RecordingInfo {
    pub file: String,
    pub section: String,
    pub page_title: String,
    pub started: std::time::Instant,
}

/// Was beim Start im Hintergrund vom (vielleicht langsamen) Laufwerk kommt.
/// So viele Seiten bleiben im Speicher.
const PAGE_CACHE: usize = 32;
use pn_core::types::LoadedPage;

pub const MAX_CUSTOM_COLORS: usize = 4;

fn color_list(v: Option<&serde_json::Value>) -> Vec<String> {
    let all = v.and_then(|v| v.as_array()).into_iter().flatten();
    all.filter_map(|c| c.as_str()).filter(|c| super::theme::parse_css_color(c).is_some()).map(String::from).take(MAX_CUSTOM_COLORS).collect()
}

enum StartupMsg {
    Tree(VaultTree),
    Page(Box<anyhow::Result<pn_core::types::LoadedPage>>),
}

struct Startup {
    rx: std::sync::mpsc::Receiver<StartupMsg>,
    /// Inzwischen wurde der Baum direkt neu gelesen: das Ergebnis vom Start ist veraltet.
    tree_stale: bool,
    tree_done: bool,
    page_done: bool,
}

/// Zuletzt gelesener Baum, damit die Spalten beim Start sofort gefüllt sind.
fn tree_cache_file() -> std::path::PathBuf {
    pn_core::platform::user_data_dir().join("tree-cache.json")
}

fn load_tree_cache(entries: &[SpaceEntry]) -> VaultTree {
    let mut tree: VaultTree = pn_core::fsutil::read_json(&tree_cache_file()).unwrap_or_default();
    // Nur Speicherorte, die noch eingerichtet sind, mit dem heutigen Namen.
    tree.spaces = entries
        .iter()
        .map(|e| SpaceInfo { id: e.id.clone(), name: e.name.clone(), path: e.path.clone(), available: true })
        .collect();
    tree.notebooks.retain(|n| entries.iter().any(|e| e.id == n.space_id && n.path.starts_with(&format!("{}/", e.id))));
    tree
}

const SAVE_IDLE: Duration = Duration::from_millis(800);
const SAVE_LATEST: Duration = Duration::from_secs(5);

pub struct State {
    pub settings: Settings,
    pub vault: Vault,
    pub spaces: Vec<SpaceInfo>,
    pub tree: VaultTree,
    /// Zählt jedes Sperren, Entsperren, Schützen: die Oberfläche verwirft dann Gemerktes.
    pub locks_changed: u64,
    /// Ein Abschnitt wurde geschützt: der Assistent soll vergessen, was er davon festhielt.
    pub forget_assistant: bool,

    pub current_file: Option<String>,
    pub doc: Option<Doc>,
    pub mtime_ms: Option<f64>,
    pub dirty: bool,
    pub rev: u64,
    pub saved_at: Option<chrono::DateTime<chrono::Local>>,
    pub notice: Option<Notice>,

    pub active_notebook: Option<String>,
    pub active_section: Option<String>,
    pub just_created_page: Option<String>,
    pub collapsed_spaces: HashSet<String>,

    pub tool: Tool,
    pub ribbon_tab: RibbonTab,
    pub backstage: Option<Backstage>,
    pub ribbon_collapsed: bool,
    pub link_picker: Option<bool>,
    /// Laufende Tonaufnahme (die Aufnahme selbst hält die App).
    pub recording: Option<RecordingInfo>,
    /// Fenster schliessen (nach Rückfrage, z. B. bei laufender Aufnahme).
    pub close_now: bool,
    pub tags_open: bool,
    pub dark: bool,

    pub pen_color: String,
    pub pen_size: f64,
    pub highlighter_color: String,
    /// Selbst gewählte Farben, neueste zuletzt.
    pub custom_pens: Vec<String>,
    pub custom_highlighters: Vec<String>,
    pub shape_kind: ShapeKind,
    pub shape_stroke: String,
    pub shape_fill: Option<String>,
    /// Farbe des Farbeimers; `None` entfernt Füllungen.
    pub fill_color: Option<String>,
    /// Linienart des Stifts: leer (durchgezogen), `dashed` oder `dotted`.
    pub pen_dash: String,
    pub shape_width: f64,
    /// Radierer löscht nur den berührten Teil eines Strichs (sonst ganze Striche).
    pub eraser_partial: bool,
    /// Grob gezeichnete Linien, Kreise und Rechtecke beim Absetzen begradigen.
    pub shape_recognition: bool,

    pub selection: Vec<String>,
    pub selected_strokes: Vec<String>,
    pub editing_id: Option<String>,
    pub viewport: Viewport,
    /// Höhe des Seitenkopfs in Seiteneinheiten: der Titel liegt über y = 0 auf der Seite.
    pub head_h: f64,

    pub undo_stack: Vec<Vec<Op>>,
    pub redo_stack: Vec<Vec<Op>>,

    startup: Option<Startup>,
    /// Hell/Dunkel des Systems, beim Start im Hintergrund erfragt.
    system_dark: Option<std::sync::mpsc::Receiver<bool>>,
    /// Zuletzt offene Seite, solange sie noch geladen wird.
    pending_page: Option<String>,
    save_due: Option<Instant>,
    /// Seit wann die älteste noch nicht gespeicherte Änderung wartet.
    save_since: Option<Instant>,
    /// Striche, wie sie zuletzt auf der Platte standen (für das Delta beim Speichern).
    saved_ink: Option<(String, Vec<Arc<Stroke>>)>,
    viewports: HashMap<String, Viewport>,
    viewport_save_due: Option<Instant>,
    /// Laufendes Neulesen des Baums mit der Nummer des Stands, von dem es ausging.
    tree_job: Option<(std::sync::mpsc::Receiver<VaultTree>, u64)>,
    tree_again: bool,
    tree_generation: u64,
    /// Zuletzt gesehene und vorausgeladene Seiten: damit ein Klick sofort etwas zeigt.
    page_cache: std::collections::VecDeque<LoadedPage>,
    /// Laufendes Lesen der angeklickten Seite.
    page_job: Option<std::sync::mpsc::Receiver<(String, anyhow::Result<LoadedPage>)>>,
    prefetch_job: Option<std::sync::mpsc::Receiver<LoadedPage>>,
    prefetched: Option<(String, u64)>,
    pub pending_since: Instant,
    /// Weckt das Fenster, wenn ein Hintergrund-Thread fertig ist.
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Eigene Schreibvorgänge (für den Dateiwächter).
    pub own_writes: Vec<(std::path::PathBuf, Instant)>,

    pub nb_width: f32,
    pub nb_collapsed: bool,
    pub pages_width: f32,
    pub pages_collapsed: bool,
    pub ai_width: f32,
    pub ai_open: bool,
    /// Tablet-Modus: Vollbild, nur Zeichenfläche und schwebende Leiste.
    pub focus: bool,
    /// Umschalten angefordert (vom Menüband oder per Taste).
    pub focus_toggle: bool,
}

fn s(v: Option<&Value>, fallback: &str) -> String {
    v.and_then(|v| v.as_str()).filter(|s| !s.is_empty()).unwrap_or(fallback).to_string()
}
fn n(v: Option<&Value>, min: f64, max: f64, fallback: f64) -> f64 {
    v.and_then(|v| v.as_f64()).filter(|f| f.is_finite()).map(|f| f.clamp(min, max)).unwrap_or(fallback)
}

impl State {
    pub fn new() -> State {
        let mut settings = Settings::load();
        // Erster Start nach dem Wechsel von Electron: Vorlieben aus dessen localStorage übernehmen.
        settings.import_electron_local_storage();
        let device = settings.device_tag();
        let entries = settings.space_entries();
        let mut vault = Vault::new(&device);
        vault.configure_spaces_lazy(&entries);
        let prefs = settings.ui("prefs").cloned().unwrap_or(json!({}));
        let last = settings.ui("lastOpen").cloned().unwrap_or(json!({}));
        let viewports: HashMap<String, Viewport> = settings
            .ui("viewports")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| {
                        let tx = v.get("tx")?.as_f64()?;
                        let ty = v.get("ty")?.as_f64()?;
                        let zoom = v.get("zoom")?.as_f64().filter(|z| *z > 0.0)?;
                        Some((k.clone(), Viewport { tx, ty, zoom }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let shape_kind = prefs
            .get("shapeKind")
            .and_then(|v| serde_json::from_value::<ShapeKind>(v.clone()).ok())
            .unwrap_or(ShapeKind::Rect);
        let dark = settings.ui("theme").and_then(|v| v.as_str()).map(|t| t == "dark").unwrap_or_else(|| {
            // Unter Linux kostet die Frage einen eigenen Prozess: den letzten Stand nehmen und im
            // Hintergrund nachsehen (start_loading).
            let known = if cfg!(windows) { None } else { settings.ui("systemDark").and_then(|v| v.as_bool()) };
            known.unwrap_or_else(system_prefers_dark)
        });
        let uif = |settings: &Settings, k: &str, d: f32| settings.ui(k).and_then(|v| v.as_f64()).map(|f| f as f32).unwrap_or(d);
        let uib = |settings: &Settings, k: &str| settings.ui(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let mut st = State {
            spaces: Vec::new(),
            tree: VaultTree::default(),
            current_file: None,
            doc: None,
            mtime_ms: None,
            dirty: false,
            rev: 0,
            saved_at: None,
            notice: None,
            active_notebook: last.get("notebook").and_then(|v| v.as_str()).map(String::from),
            active_section: last.get("section").and_then(|v| v.as_str()).map(String::from),
            just_created_page: None,
            collapsed_spaces: HashSet::new(),
            tool: Tool::Select,
            ribbon_tab: RibbonTab::from_key(&s(prefs.get("ribbonTab"), "start")),
            backstage: None,
            ribbon_collapsed: uib(&settings, "ribbonCollapsed"),
            link_picker: None,
            recording: None,
            close_now: false,
            tags_open: false,
            dark,
            pen_color: s(prefs.get("penColor"), "#1b1d22"),
            pen_size: n(prefs.get("penSize"), 1.0, 12.0, 3.2),
            highlighter_color: s(prefs.get("highlighterColor"), "#ffe066"),
            custom_pens: color_list(prefs.get("customPens")),
            custom_highlighters: color_list(prefs.get("customHighlighters")),
            shape_kind,
            shape_stroke: s(prefs.get("shapeStroke"), "#1b1d22"),
            shape_fill: prefs.get("shapeFill").and_then(|v| v.as_str()).map(String::from),
            shape_width: n(prefs.get("shapeWidth"), 0.5, 40.0, 2.0),
            fill_color: match prefs.get("fillColor") {
                Some(v) => v.as_str().map(String::from),
                None => Some("#bfdbfe".into()),
            },
            pen_dash: s(prefs.get("penDash"), ""),
            eraser_partial: prefs.get("eraserPartial").and_then(|v| v.as_bool()).unwrap_or(false),
            shape_recognition: prefs.get("shapeRecognition").and_then(|v| v.as_bool()).unwrap_or(false),
            selection: Vec::new(),
            selected_strokes: Vec::new(),
            editing_id: None,
            viewport: Viewport::default(),
            head_h: 0.0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            startup: None,
            system_dark: None,
            pending_page: None,
            save_due: None,
            save_since: None,
            saved_ink: None,
            viewports,
            viewport_save_due: None,
            page_cache: Default::default(),
            page_job: None,
            prefetch_job: None,
            prefetched: None,
            locks_changed: 0,
            forget_assistant: false,
            pending_since: Instant::now(),
            wake: Arc::new(|| {}),
            tree_job: None,
            tree_again: false,
            tree_generation: 0,
            own_writes: Vec::new(),
            nb_width: uif(&settings, "nbWidth", 216.0),
            nb_collapsed: uib(&settings, "nbCollapsed"),
            pages_width: uif(&settings, "pagesWidth", 240.0),
            pages_collapsed: uib(&settings, "pagesCollapsed"),
            ai_width: uif(&settings, "aiWidth", 340.0),
            ai_open: uib(&settings, "aiOpen"),
            focus: false,
            focus_toggle: false,
            settings,
            vault,
        };
        st.tree = load_tree_cache(&entries);
        st.spaces = st.tree.spaces.clone();
        st.pending_page = last.get("file").and_then(|v| v.as_str()).map(String::from);
        st
    }

    /// Baum und zuletzt offene Seite im Hintergrund lesen. `wake` weckt die Oberfläche.
    pub fn start_loading(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        let wake = Arc::new(wake);
        self.wake = wake.clone();
        let entries = self.space_entries();
        let mut vault = self.vault.shared();
        let (tx2, wake2) = (tx.clone(), wake.clone());
        let _ = std::thread::Builder::new().name("start-baum".into()).spawn(move || {
            for e in &entries {
                let _ = Vault::init_space(std::path::Path::new(&e.path));
            }
            let _ = tx2.send(StartupMsg::Tree(vault.read_tree()));
            wake2();
        });
        if cfg!(all(unix, not(test))) && self.settings.ui("theme").is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let wake = wake.clone();
            self.system_dark = Some(rx);
            let _ = std::thread::Builder::new().name("start-farben".into()).spawn(move || {
                let _ = tx.send(system_prefers_dark());
                wake();
            });
        }
        let page = self.pending_page.clone();
        if let Some(file) = page.clone() {
            let vault = self.vault.shared();
            let _ = std::thread::Builder::new().name("start-seite".into()).spawn(move || {
                let _ = tx.send(StartupMsg::Page(Box::new(vault.read_page(&file, true))));
                wake();
            });
        }
        self.startup = Some(Startup { rx, tree_stale: false, tree_done: false, page_done: page.is_none() });
        // Tests erwarten den geladenen Stand sofort.
        if cfg!(test) {
            while self.startup.is_some() {
                std::thread::sleep(Duration::from_millis(5));
                self.poll_loading();
            }
        }
    }

    /// Läuft das Einlesen beim Start noch?
    pub fn loading(&self) -> bool {
        self.startup.as_ref().map(|s| !s.tree_done).unwrap_or(false)
    }

    /// Auf Baum und zuletzt offene Seite warten, bis `hurry` gesetzt ist (höchstens 100 ms).
    pub fn wait_loading(&mut self, hurry: &std::sync::atomic::AtomicBool) {
        let end = Instant::now() + Duration::from_millis(100);
        self.poll_loading();
        while self.startup.is_some() && !hurry.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_micros(500));
            self.poll_loading();
        }
    }

    /// Ergebnisse vom Start übernehmen (jedes Bild aufrufen).
    pub fn poll_loading(&mut self) {
        if let Some(dark) = self.system_dark.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.system_dark = None;
            self.settings.set_ui("systemDark", json!(dark));
            if self.settings.ui("theme").is_none() {
                self.dark = dark;
            }
        }
        let Some(mut startup) = self.startup.take() else { return };
        loop {
            match startup.rx.try_recv() {
                Ok(StartupMsg::Tree(tree)) => {
                    startup.tree_done = true;
                    crate::mark("Baum gelesen");
                    if !startup.tree_stale {
                        self.tree = tree;
                        self.spaces = self.tree.spaces.clone();
                        self.save_tree_cache();
                    }
                }
                Ok(StartupMsg::Page(res)) => {
                    startup.page_done = true;
                    crate::mark("Seite gelesen");
                    // Nicht übernehmen, wenn inzwischen selbst eine Seite geöffnet wurde.
                    // Nur, solange noch auf genau diese Seite gewartet wird.
                    if self.current_file.is_none() {
                        match *res {
                            Ok(loaded) if self.pending_page.as_deref() == Some(loaded.file.as_str()) => {
                                self.pending_page = None;
                                self.show_loaded(loaded);
                            }
                            Err(_) if self.page_job.is_none() => {
                                self.pending_page = None;
                                self.remember_last();
                            }
                            _ => {}
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if !(startup.tree_done && startup.page_done) {
            self.startup = Some(startup);
        }
    }

    pub fn save_tree_cache(&self) {
        if let Ok(json) = serde_json::to_string(&self.tree) {
            let _ = pn_core::fsutil::write_atomic(&tree_cache_file(), &json);
        }
    }

    /* ---------- Einstellungen ---------- */

    pub fn save_prefs(&mut self) {
        let prefs = json!({
            "penColor": self.pen_color,
            "penSize": self.pen_size,
            "highlighterColor": self.highlighter_color,
            "customPens": self.custom_pens,
            "customHighlighters": self.custom_highlighters,
            "shapeKind": self.shape_kind,
            "shapeStroke": self.shape_stroke,
            "shapeFill": self.shape_fill,
            "shapeWidth": self.shape_width,
            "fillColor": self.fill_color,
            "penDash": self.pen_dash,
            "eraserPartial": self.eraser_partial,
            "shapeRecognition": self.shape_recognition,
            "ribbonTab": self.ribbon_tab.key(),
        });
        self.settings.set_ui("prefs", prefs);
    }

    /// Eigene Farbe merken und gleich verwenden.
    pub fn add_color(&mut self, highlighter: bool, color: String) {
        let (list, current) = if highlighter { (&mut self.custom_highlighters, &mut self.highlighter_color) } else { (&mut self.custom_pens, &mut self.pen_color) };
        list.retain(|c| *c != color);
        list.push(color.clone());
        if list.len() > MAX_CUSTOM_COLORS {
            list.remove(0);
        }
        *current = color;
        self.save_prefs();
    }

    pub fn remove_color(&mut self, highlighter: bool, color: &str) {
        let list = if highlighter { &mut self.custom_highlighters } else { &mut self.custom_pens };
        list.retain(|c| c != color);
        self.save_prefs();
    }

    pub fn save_layout(&mut self) {
        self.settings.set_ui("nbWidth", json!(self.nb_width));
        self.settings.set_ui("nbCollapsed", json!(self.nb_collapsed));
        self.settings.set_ui("pagesWidth", json!(self.pages_width));
        self.settings.set_ui("pagesCollapsed", json!(self.pages_collapsed));
        self.settings.set_ui("aiWidth", json!(self.ai_width));
        self.settings.set_ui("aiOpen", json!(self.ai_open));
        self.settings.set_ui("ribbonCollapsed", json!(self.ribbon_collapsed));
    }

    fn remember_last(&mut self) {
        let file = self.current_file.as_ref().or(self.pending_page.as_ref());
        let v = json!({"file": file, "notebook": self.active_notebook, "section": self.active_section});
        self.settings.set_ui("lastOpen", v);
    }

    pub fn set_theme(&mut self, dark: bool) {
        self.dark = dark;
        self.settings.set_ui("theme", json!(if dark { "dark" } else { "light" }));
    }

    /* ---------- Speicherorte und Baum ---------- */

    /// Baum im Hintergrund neu lesen (Meldungen des Dateiwächters): auf einem Netzlaufwerk dauert
    /// das, und Klicks sollen solange nicht hängen.
    pub fn refresh_tree_background(&mut self, wake: impl Fn() + Send + 'static) {
        if self.tree_job.is_some() {
            self.tree_again = true;
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut vault = self.vault.shared();
        let generation = self.tree_generation;
        let ok = std::thread::Builder::new().name("baum".into()).spawn(move || {
            let _ = tx.send(vault.read_tree());
            wake();
        });
        if ok.is_ok() {
            self.tree_job = Some((rx, generation));
        }
    }

    /// Ergebnis von [`Self::refresh_tree_background`] übernehmen. `true`, wenn inzwischen neue
    /// Änderungen gemeldet wurden und noch einmal gelesen werden muss.
    pub fn poll_tree(&mut self) -> bool {
        let Some((rx, generation)) = &self.tree_job else { return false };
        match rx.try_recv() {
            Ok(tree) => {
                // Wurde seither direkt gelesen, ist dieses Ergebnis veraltet.
                if *generation == self.tree_generation {
                    self.tree = tree;
                    self.spaces = self.tree.spaces.clone();
                    self.page_cache.clear();
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
        self.tree_job = None;
        std::mem::take(&mut self.tree_again)
    }

    pub fn refresh_tree(&mut self) {
        self.tree_generation += 1;
        self.page_cache.clear();
        if let Some(s) = &mut self.startup {
            s.tree_stale = true;
        }
        self.tree = self.vault.read_tree();
        self.spaces = self.tree.spaces.clone();
    }

    pub fn space_entries(&self) -> Vec<SpaceEntry> {
        self.spaces.iter().map(|s| SpaceEntry { id: s.id.clone(), name: s.name.clone(), path: s.path.clone() }).collect()
    }

    pub fn add_space(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Speicherort".into());
        let mut entries = self.space_entries();
        let p = path.to_string_lossy().to_string();
        if entries.iter().any(|e| e.path == p) {
            self.set_notice("Dieser Ordner ist bereits als Speicherort eingerichtet.", None);
            return Ok(());
        }
        if !path.is_dir() {
            return Err("Der ausgewählte Pfad ist kein Ordner.".into());
        }
        Vault::init_space(&path).map_err(|e| e.to_string())?;
        entries.push(SpaceEntry { id: new_id(), name, path: p });
        self.settings.set_space_entries(&entries);
        self.vault.configure_spaces(&entries);
        self.refresh_tree();
        Ok(())
    }

    pub fn rename_space(&mut self, id: &str, name: &str) {
        let mut entries = self.space_entries();
        if let Some(e) = entries.iter_mut().find(|e| e.id == id) {
            e.name = name.trim().to_string();
        }
        self.settings.set_space_entries(&entries);
        self.vault.configure_spaces(&entries);
        self.refresh_tree();
    }

    pub fn remove_space(&mut self, id: &str) {
        let belongs = |f: &Option<String>| f.as_deref().map(|f| f.starts_with(&format!("{id}/"))).unwrap_or(false);
        if self.dirty && belongs(&self.current_file) {
            self.save();
        }
        let entries: Vec<SpaceEntry> = self.space_entries().into_iter().filter(|e| e.id != id).collect();
        self.settings.set_space_entries(&entries);
        self.vault.configure_spaces(&entries);
        if belongs(&self.current_file) {
            self.close_page();
        }
        if belongs(&self.active_notebook) {
            self.active_notebook = None;
            self.active_section = None;
        }
        self.refresh_tree();
    }

    /* ---------- Seiten ---------- */

    pub fn close_page(&mut self) {
        self.current_file = None;
        self.doc = None;
        self.mtime_ms = None;
        self.dirty = false;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.selection.clear();
        self.selected_strokes.clear();
        self.editing_id = None;
    }

    pub fn open_page(&mut self, file: &str) -> anyhow::Result<()> {
        self.drop_empty_editing();
        if self.dirty {
            self.save();
        }
        let loaded = self.vault.read_page(file, true)?;
        self.pending_page = None;
        self.show_loaded(loaded);
        Ok(())
    }

    /// Die Seite, die gerade angezeigt wird oder gleich erscheint.
    pub fn shown_file(&self) -> Option<&str> {
        self.current_file.as_deref().or(self.pending_page.as_deref())
    }

    /// Wie [`Self::open_page`], aber ohne zu warten: eine schon bekannte Seite erscheint sofort
    /// und wird im Hintergrund mit der Datei abgeglichen, eine unbekannte folgt, sobald sie
    /// gelesen ist. Auf Netzlaufwerken dauert das Lesen spürbar.
    pub fn open_page_fast(&mut self, file: &str) {
        if self.current_file.as_deref() == Some(file) {
            return;
        }
        self.drop_empty_editing();
        if self.dirty {
            self.save();
        }
        self.remember_current();
        if let Some(loaded) = self.page_cache.iter().find(|p| p.file == file).cloned() {
            self.pending_page = None;
            self.show_loaded(loaded);
        } else {
            self.close_page();
            self.pending_page = Some(file.to_string());
            self.pending_since = Instant::now();
            self.remember_last();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let (vault, wake, file) = (self.vault.shared(), self.wake.clone(), file.to_string());
        std::thread::spawn(move || {
            let res = vault.read_page(&file, true);
            let _ = tx.send((file, res));
            wake();
        });
        self.page_job = Some(rx);
    }

    /// Den jetzigen Stand der offenen Seite merken (nur wenn er gespeichert ist).
    fn remember_current(&mut self) {
        let (Some(doc), Some(file), Some(mtime_ms)) = (self.doc.as_ref(), self.current_file.clone(), self.mtime_ms) else { return };
        if !self.dirty {
            let page = LoadedPage { page: doc.to_page(), file, mtime_ms };
            self.cache_page(page, true);
        }
    }

    fn cache_page(&mut self, page: LoadedPage, replace: bool) {
        if let Some(i) = self.page_cache.iter().position(|p| p.file == page.file) {
            if !replace {
                return;
            }
            self.page_cache.remove(i);
        }
        self.page_cache.push_front(page);
        self.page_cache.truncate(PAGE_CACHE);
    }

    /// Die Seiten des offenen Abschnitts im Hintergrund lesen, eine nach der anderen.
    pub fn prefetch(&mut self, section: &str, files: impl Iterator<Item = String>) {
        let key = (section.to_string(), self.tree_generation);
        if self.prefetched.as_ref() == Some(&key) || self.loading() {
            return;
        }
        self.prefetched = Some(key);
        let files: Vec<String> = files.filter(|f| !self.page_cache.iter().any(|p| p.file == *f)).take(PAGE_CACHE / 2).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let (vault, wake) = (self.vault.shared(), self.wake.clone());
        std::thread::spawn(move || {
            for f in files {
                let Ok(page) = vault.read_page(&f, true) else { continue };
                // Niemand wartet mehr: ein anderer Abschnitt ist offen.
                if tx.send(page).is_err() {
                    return;
                }
                wake();
            }
        });
        self.prefetch_job = Some(rx);
    }

    /// Ergebnisse von [`Self::open_page_fast`] und [`Self::prefetch`] übernehmen.
    pub fn poll_pages(&mut self) {
        let ready: Vec<LoadedPage> = self.prefetch_job.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for p in ready {
            self.cache_page(p, false);
        }
        let Some((file, res)) = self.page_job.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.page_job = None;
        let waiting = self.pending_page.as_deref() == Some(file.as_str());
        match res {
            Ok(loaded) if waiting => {
                self.pending_page = None;
                self.show_loaded(loaded);
            }
            Ok(loaded) if self.current_file.as_deref() == Some(file.as_str()) => {
                // Aus dem Zwischenspeicher gezeigt: nur ersetzen, wenn sich die Datei geändert
                // hat und hier noch nichts bearbeitet wurde.
                let Some(doc) = self.doc.as_ref() else { return };
                let ids = |s: &[Arc<Stroke>]| s.iter().map(|s| s.id.clone()).collect::<HashSet<_>>();
                let fresh: HashSet<String> = loaded.page.strokes.iter().map(|s| s.id.clone()).collect();
                let same = self.mtime_ms == Some(loaded.mtime_ms) && ids(&doc.strokes) == fresh;
                if !same && !self.dirty && self.editing_id.is_none() {
                    let viewport = self.viewport;
                    self.show_loaded(loaded);
                    self.viewport = viewport;
                }
            }
            Err(e) if waiting || self.current_file.as_deref() == Some(file.as_str()) => {
                self.page_cache.retain(|p| p.file != file);
                if !self.dirty {
                    self.pending_page = None;
                    self.close_page();
                    self.set_notice(&format!("Seite konnte nicht geöffnet werden: {e}"), None);
                }
            }
            _ => {}
        }
    }

    fn show_loaded(&mut self, loaded: pn_core::types::LoadedPage) {
        let parts: Vec<&str> = loaded.file.split('/').collect();
        let doc = Doc::from_page(loaded.page);
        self.saved_ink = if doc.page.id.is_empty() { None } else { Some((doc.page.id.clone(), doc.strokes.clone())) };
        let newer = doc.page.v > SCHEMA_VERSION;
        self.current_file = Some(loaded.file.clone());
        self.doc = Some(doc);
        self.mtime_ms = Some(loaded.mtime_ms);
        self.dirty = false;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.selection.clear();
        self.selected_strokes.clear();
        self.editing_id = None;
        self.viewport = self.viewports.get(&loaded.file).copied().unwrap_or_default();
        // Ganz oben (oder ältere Ansicht ohne Seitenkopf): mit sichtbarem Kopf öffnen.
        if self.viewport.ty >= 0.0 {
            self.viewport.ty = self.head_h * self.viewport.zoom;
        }
        self.active_notebook = if parts.len() >= 2 { Some(parts[..2].join("/")) } else { None };
        self.active_section = if parts.len() >= 2 { Some(parts[..parts.len() - 1].join("/")) } else { None };
        self.saved_at = None;
        if newer {
            self.set_notice("Diese Seite wurde mit einer neueren Version von Project Notes gespeichert. Bitte aktualisiere die App, damit nichts verloren geht.", None);
        }
        self.remember_last();
    }

    /// Ein leerer Textblock, der gerade bearbeitet wird, verschwindet beim Verlassen der Seite
    /// (in Electron über onBlur).
    fn drop_empty_editing(&mut self) {
        let Some(id) = self.editing_id.take() else { return };
        let Some(doc) = self.doc.as_mut() else { return };
        if let Some(PageElement::Text(t)) = doc.element(&id) {
            if super::richtext::plain_text(&t.html).trim().is_empty() {
                let el = PageElement::Text(t.clone());
                doc.apply(&[Op::DelEl(el)]);
                self.dirty = true;
            }
        }
    }

    pub fn reload_page(&mut self) {
        let Some(file) = self.current_file.clone() else { return };
        if let Ok(loaded) = self.vault.read_page(&file, true) {
            let doc = Doc::from_page(loaded.page);
            self.saved_ink = if doc.page.id.is_empty() { None } else { Some((doc.page.id.clone(), doc.strokes.clone())) };
            self.doc = Some(doc);
            self.mtime_ms = Some(loaded.mtime_ms);
            self.dirty = false;
            self.undo_stack.clear();
            self.redo_stack.clear();
        }
    }

    /// Eine frühere Version in die Seite übernehmen. Der jetzige Stand kommt vorher in den
    /// Verlauf, und Strg+Z macht das Wiederherstellen rückgängig.
    pub fn restore_version(&mut self, file: &str, version: &str) {
        if self.current_file.as_deref() != Some(file) {
            if let Err(e) = self.open_page(file) {
                self.set_notice(&format!("Seite konnte nicht geöffnet werden: {e}"), None);
                return;
            }
        }
        self.editing_id = None;
        self.save();
        let loaded = self.vault.snapshot_now(file).and_then(|_| self.vault.load_version(file, version));
        let page = match loaded {
            Ok(p) => p,
            Err(e) => {
                self.set_notice(&format!("Wiederherstellen fehlgeschlagen: {e}"), None);
                return;
            }
        };
        let Some(doc) = self.doc.as_mut() else { return };
        doc.page.background = page.background;
        doc.page.foreign = page.foreign;
        let mut ops: Vec<Op> = doc.page.elements.iter().cloned().map(Op::DelEl).collect();
        ops.extend(doc.strokes.iter().cloned().map(Op::DelStroke));
        ops.extend(page.elements.into_iter().map(Op::AddEl));
        ops.extend(page.strokes.into_iter().map(|s| Op::AddStroke(Arc::new(s))));
        self.selection.clear();
        self.selected_strokes.clear();
        if ops.is_empty() {
            self.touch();
        } else {
            self.commit(ops);
        }
        self.save();
        self.set_notice("Version wiederhergestellt. Mit Strg+Z machst du das rückgängig.", None);
    }

    pub fn copy_version(&mut self, file: &str, version: &str, title: &str) {
        match self.vault.copy_version(file, version, title) {
            Ok(next) => {
                self.refresh_tree();
                let _ = self.open_page(&next);
            }
            Err(e) => self.set_notice(&format!("Kopie konnte nicht angelegt werden: {e}"), None),
        }
    }

    /// Ob `path` (Datei oder Abschnitt) in einem gerade gesperrten Abschnitt liegt. Fragt die
    /// Platte nur bei Ordnern, die laut Baum geschützt sind.
    pub fn is_locked(&self, path: &str) -> bool {
        self.lock_root(path).is_some_and(|root| self.vault.lock_state(&root) == pn_core::lock::State::Locked)
    }

    /// Der geschützte Abschnitt, in dem `path` liegt (oder der es ist).
    pub fn lock_root(&self, path: &str) -> Option<String> {
        let mut end = 0;
        for part in path.split('/') {
            end += part.len();
            if self.tree.find_section(&path[..end]).is_some_and(|s| s.protected) {
                return Some(path[..end].to_string());
            }
            end += 1;
        }
        None
    }

    /// Nichts aus dem Abschnitt mehr offen oder im Speicher halten.
    pub fn leave_section(&mut self, section: &str) {
        let inside = |f: &str| f.strip_prefix(section).is_some_and(|rest| rest.starts_with('/'));
        if self.shown_file().is_some_and(inside) {
            if self.dirty {
                self.save();
            }
            self.pending_page = None;
            self.page_job = None;
            self.close_page();
        }
        self.page_cache.retain(|p| !inside(&p.file));
        self.prefetch_job = None;
        self.prefetched = None;
    }

    /// Sperrt den Abschnitt, in dem `path` liegt.
    pub fn lock_section(&mut self, path: &str) {
        let Some(root) = self.lock_root(path) else { return };
        self.leave_section(&root);
        self.vault.lock_section(&root);
        self.locks_changed += 1;
    }

    /// Nach dem Passwortdialog.
    pub fn lock_changed(&mut self, mode: super::lockdialog::Mode) {
        self.locks_changed += 1;
        // Frühere Änderungen des Assistenten halten Seiteninhalte im Klartext fest.
        if mode == super::lockdialog::Mode::Protect {
            self.forget_assistant = true;
        }
        // Vor dem Umschlüsseln Vorausgelesenes hat einen veralteten Stand.
        self.prefetched = None;
        self.prefetch_job = None;
        self.refresh_tree();
    }

    /// Eine Seite frisch öffnen, deren Datei die App gerade selbst neu geschrieben hat: die
    /// Meldung des Dateiwächters dazu ist keine fremde Änderung.
    pub fn reopen_rewritten(&mut self, file: &str) {
        if let Ok(abs) = self.vault.abs(file) {
            self.own_writes.push((abs, Instant::now()));
        }
        if let Err(e) = self.open_page(file) {
            self.set_notice(&format!("{e:#}"), None);
        }
    }

    pub fn section_path(&self) -> Option<String> {
        let f = self.current_file.as_ref()?;
        let mut parts: Vec<&str> = f.split('/').collect();
        parts.pop();
        Some(parts.join("/"))
    }

    pub fn save(&mut self) {
        let (Some(doc), Some(file)) = (self.doc.as_ref(), self.current_file.clone()) else { return };
        if !self.dirty {
            return;
        }
        self.save_due = None;
        self.save_since = None;
        let rev = self.rev;
        let mut written = Vec::new();
        let res = match &self.saved_ink {
            Some((id, saved)) if !doc.page.id.is_empty() && *id == doc.page.id => {
                let before: HashSet<*const Stroke> = saved.iter().map(Arc::as_ptr).collect();
                let after: HashSet<*const Stroke> = doc.strokes.iter().map(Arc::as_ptr).collect();
                let upserts: Vec<Stroke> = doc.strokes.iter().filter(|s| !before.contains(&Arc::as_ptr(s))).map(|s| (**s).clone()).collect();
                let changed: HashSet<&str> = upserts.iter().map(|s| s.id.as_str()).collect();
                let removes: Vec<String> = saved
                    .iter()
                    .filter(|s| !after.contains(&Arc::as_ptr(s)) && !changed.contains(s.id.as_str()))
                    .map(|s| s.id.clone())
                    .collect();
                self.vault.write_page_delta(&file, &doc.page, upserts, removes, self.mtime_ms, &mut written)
            }
            _ => self.vault.write_page(&file, &doc.to_page(), self.mtime_ms, &mut written),
        };
        let now = Instant::now();
        self.own_writes.extend(written.into_iter().map(|p| (p, now)));
        match res {
            Ok(r) => {
                let doc = self.doc.as_mut().unwrap();
                if let Some(id) = &r.id {
                    if doc.page.id.is_empty() {
                        doc.page.id = id.clone();
                    }
                }
                self.saved_ink = Some((doc.page.id.clone(), doc.strokes.clone()));
                self.mtime_ms = Some(r.mtime_ms);
                self.dirty = self.rev != rev;
                self.saved_at = Some(chrono::Local::now());
                if let Some(c) = r.conflict_file {
                    self.set_notice(&format!("Die andere Fassung wurde als „{c}“ gesichert. Deine Änderungen sind erhalten."), None);
                }
            }
            Err(e) => self.set_notice(&format!("Speichern fehlgeschlagen: {e}"), None),
        }
    }

    /// Kurz nach der letzten Änderung speichern, bei pausenlosem Schreiben trotzdem regelmässig.
    fn schedule_save(&mut self) {
        let now = Instant::now();
        let since = *self.save_since.get_or_insert(now);
        self.save_due = Some((now + SAVE_IDLE).min(since + SAVE_LATEST));
    }

    /// Regelmässig aufrufen: speichert, wenn die Wartezeit nach der letzten Änderung um ist.
    pub fn tick(&mut self) -> Option<Duration> {
        let now = Instant::now();
        if let Some(t) = self.save_due {
            if t <= now {
                self.save();
            }
        }
        if let Some(t) = self.viewport_save_due {
            if t <= now {
                self.viewport_save_due = None;
                self.persist_viewports();
            }
        }
        self.own_writes.retain(|(_, t)| t.elapsed() < Duration::from_secs(3));
        [self.save_due, self.viewport_save_due].into_iter().flatten().map(|t| t.saturating_duration_since(now)).min()
    }

    fn persist_viewports(&mut self) {
        let mut m = serde_json::Map::new();
        for (k, v) in &self.viewports {
            m.insert(k.clone(), json!({"tx": v.tx, "ty": v.ty, "zoom": v.zoom}));
        }
        self.settings.set_ui("viewports", Value::Object(m));
    }

    /* ---------- Änderungen ---------- */

    pub fn commit(&mut self, ops: Vec<Op>) {
        let Some(doc) = self.doc.as_mut() else { return };
        if ops.is_empty() {
            return;
        }
        let before = super::doc::loses_much(&ops).then(|| doc.to_page());
        doc.apply(&ops);
        self.undo_stack.push(ops);
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.touch();
        if let Some(page) = before {
            self.keep_version(&page);
        }
    }

    /// Einen Stand der offenen Seite in den Verlauf legen (vor grossem Löschen).
    pub fn keep_version(&mut self, page: &pn_core::types::Page) {
        let Some(file) = self.current_file.as_deref() else { return };
        if let Err(e) = self.vault.keep_version(file, page) {
            self.set_notice(&format!("Version konnte nicht gesichert werden: {e}"), None);
        }
    }

    /// Änderung ohne Undo-Eintrag (laufendes Ziehen, Radieren); die Geste committet am Ende.
    pub fn apply_silently(&mut self, ops: &[Op]) {
        let Some(doc) = self.doc.as_mut() else { return };
        doc.apply(ops);
        self.touch();
    }

    /// Ein Undo-Eintrag für Änderungen, die schon angewendet sind (z. B. nach einem Ziehen).
    pub fn push_undo(&mut self, ops: Vec<Op>) {
        if ops.is_empty() {
            return;
        }
        self.undo_stack.push(ops);
        self.redo_stack.clear();
        self.touch();
    }

    pub fn touch(&mut self) {
        self.dirty = true;
        self.rev += 1;
        self.schedule_save();
    }

    pub fn undo(&mut self) {
        let Some(ops) = self.undo_stack.pop() else { return };
        let inverse: Vec<Op> = ops.iter().rev().map(Op::invert).collect();
        if let Some(doc) = self.doc.as_mut() {
            doc.apply(&inverse);
        }
        self.redo_stack.push(ops);
        self.prune_selection();
        self.touch();
    }

    pub fn redo(&mut self) {
        let Some(ops) = self.redo_stack.pop() else { return };
        if let Some(doc) = self.doc.as_mut() {
            doc.apply(&ops);
        }
        self.undo_stack.push(ops);
        self.prune_selection();
        self.touch();
    }

    fn prune_selection(&mut self) {
        if let Some(doc) = &self.doc {
            self.selection.retain(|id| doc.element(id).is_some());
            self.selected_strokes.retain(|id| doc.stroke(id).is_some());
            if let Some(e) = &self.editing_id {
                if doc.element(e).is_none() {
                    self.editing_id = None;
                }
            }
        }
    }

    pub fn add_text_at(&mut self, x: f64, y: f64) -> String {
        let id = new_id();
        let Some(doc) = &self.doc else { return id };
        let z = doc.top_z();
        let el = PageElement::Text(TextElement { id: id.clone(), x, y, w: 380.0, z, html: String::new(), extra: Default::default() });
        self.commit(vec![Op::AddEl(el)]);
        self.selection = vec![id.clone()];
        self.selected_strokes.clear();
        self.editing_id = Some(id.clone());
        id
    }

    pub fn add_elements(&mut self, els: Vec<PageElement>) {
        if els.is_empty() {
            return;
        }
        self.selection = els.iter().map(|e| e.id().to_string()).collect();
        self.commit(els.into_iter().map(Op::AddEl).collect());
        self.editing_id = None;
    }

    pub fn top_z(&self) -> f64 {
        self.doc.as_ref().map(|d| d.top_z()).unwrap_or(1.0)
    }

    pub fn remove_selected(&mut self) {
        let Some(doc) = &self.doc else { return };
        if self.selection.is_empty() && self.selected_strokes.is_empty() {
            return;
        }
        let mut ops: Vec<Op> = doc.page.elements.iter().filter(|e| self.selection.iter().any(|s| s == e.id())).cloned().map(Op::DelEl).collect();
        ops.extend(doc.strokes.iter().filter(|s| self.selected_strokes.contains(&s.id)).cloned().map(Op::DelStroke));
        self.commit(ops);
        self.selection.clear();
        self.selected_strokes.clear();
        self.editing_id = None;
    }

    pub fn select_all(&mut self) {
        let Some(doc) = &self.doc else { return };
        self.selection = doc.page.elements.iter().map(|e| e.id().to_string()).collect();
        self.selected_strokes = doc.strokes.iter().map(|s| s.id.clone()).collect();
        self.editing_id = None;
    }

    pub fn duplicate_selected(&mut self) {
        let Some(doc) = &self.doc else { return };
        let els: Vec<PageElement> = doc.page.elements.iter().filter(|e| self.selection.iter().any(|s| s == e.id())).cloned().collect();
        let strokes: Vec<Arc<Stroke>> = doc.strokes.iter().filter(|s| self.selected_strokes.contains(&s.id)).cloned().collect();
        if els.is_empty() && strokes.is_empty() {
            return;
        }
        let off = 24.0;
        let mut z = doc.top_z();
        let copies: Vec<PageElement> = els
            .into_iter()
            .map(|mut e| {
                e.set_id(new_id());
                let (x, y) = (e.x() + off, e.y() + off);
                e.set_pos(x, y);
                e.set_z(z);
                z += 1.0;
                e
            })
            .collect();
        let stroke_copies: Vec<Arc<Stroke>> = strokes
            .iter()
            .map(|s| {
                let mut c = translate_stroke(s, off, off);
                c.id = new_id();
                Arc::new(c)
            })
            .collect();
        let sel: Vec<String> = copies.iter().map(|e| e.id().to_string()).collect();
        let ssel: Vec<String> = stroke_copies.iter().map(|s| s.id.clone()).collect();
        let mut ops: Vec<Op> = copies.into_iter().map(Op::AddEl).collect();
        ops.extend(stroke_copies.into_iter().map(Op::AddStroke));
        self.commit(ops);
        self.selection = sel;
        self.selected_strokes = ssel;
        self.editing_id = None;
    }

    pub fn raise_selected(&mut self, to_front: bool) {
        let Some(doc) = &self.doc else { return };
        if self.selection.is_empty() {
            return;
        }
        let zs: Vec<f64> = doc.page.elements.iter().map(|e| e.z()).collect();
        let base = if to_front {
            zs.iter().cloned().fold(0.0, f64::max) + 1.0
        } else {
            zs.iter().cloned().fold(0.0, f64::min) - self.selection.len() as f64
        };
        let mut ops = Vec::new();
        for (i, e) in doc.page.elements.iter().filter(|e| self.selection.iter().any(|s| s == e.id())).enumerate() {
            let mut after = e.clone();
            after.set_z(base + i as f64);
            ops.push(Op::UpdEl { before: e.clone(), after });
        }
        self.commit(ops);
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        if tool != Tool::Select {
            self.editing_id = None;
        }
    }

    pub fn set_ribbon_tab(&mut self, tab: RibbonTab) {
        self.ribbon_tab = tab;
        self.backstage = None;
        self.save_prefs();
    }

    pub fn set_viewport(&mut self, v: Viewport) {
        let v = Viewport { tx: v.tx.min(0.0), ty: v.ty.min(self.head_h * v.zoom), zoom: v.zoom };
        self.viewport = v;
        if let Some(f) = &self.current_file {
            self.viewports.insert(f.clone(), v);
            if self.viewports.len() > 300 {
                if let Some(k) = self.viewports.keys().next().cloned() {
                    self.viewports.remove(&k);
                }
            }
            self.viewport_save_due = Some(Instant::now() + Duration::from_millis(500));
        }
    }

    pub fn set_notice(&mut self, text: &str, key: Option<&str>) {
        if let Some(k) = key {
            let muted = self.settings.ui("mutedNotices").and_then(|v| v.as_array().cloned()).unwrap_or_default();
            if muted.iter().any(|m| m.as_str() == Some(k)) {
                return;
            }
        }
        self.notice = Some(Notice { text: text.to_string(), key: key.map(String::from) });
    }

    pub fn mute_notice(&mut self, key: &str) {
        let mut muted = self.settings.ui("mutedNotices").and_then(|v| v.as_array().cloned()).unwrap_or_default();
        if !muted.iter().any(|m| m.as_str() == Some(key)) {
            muted.push(json!(key));
        }
        self.settings.set_ui("mutedNotices", Value::Array(muted));
        self.notice = None;
    }

    pub fn set_background(&mut self, bg: PageBackground) {
        if let Some(doc) = self.doc.as_mut() {
            doc.page.background = bg;
            self.touch();
        }
    }

    pub fn set_active_notebook(&mut self, path: Option<String>) {
        self.active_notebook = path;
        self.active_section = None;
        self.remember_last();
    }

    /// `note://page|section|notebook/<pfad>` öffnen (notelink.ts).
    pub fn follow_note_link(&mut self, href: &str) {
        let Some(rest) = href.strip_prefix("note://") else { return };
        let Some((kind, path)) = rest.split_once('/') else { return };
        let path: String = path.split('/').map(|p| percent_decode(p)).collect::<Vec<_>>().join("/");
        match kind.to_ascii_lowercase().as_str() {
            "page" => {
                if self.open_page(&path).is_err() {
                    let name = path.trim_end_matches(pn_core::types::PAGE_SUFFIX).to_string();
                    self.set_notice(&format!("Die verknüpfte Seite „{name}“ gibt es nicht mehr."), None);
                }
            }
            kind => {
                // Notizbuch = Bereich/Notizbuch (die ersten zwei Segmente).
                let parts: Vec<&str> = path.split('/').collect();
                let nb = if parts.len() >= 2 { parts[..2].join("/") } else { path.clone() };
                self.set_active_notebook(Some(nb));
                if kind == "section" {
                    self.set_active_section(Some(path));
                }
            }
        }
    }

    pub fn set_active_section(&mut self, path: Option<String>) {
        self.active_section = path;
        self.remember_last();
    }

    /* ---------- Vault-Aktionen mit Rückmeldung ---------- */

    pub fn create_notebook(&mut self, space_id: &str) -> Option<String> {
        match self.vault.create_notebook("Neues Notizbuch", space_id) {
            Ok(p) => {
                self.refresh_tree();
                self.set_active_notebook(Some(p.clone()));
                Some(p)
            }
            Err(e) => {
                self.set_notice(&format!("Notizbuch konnte nicht angelegt werden: {e}"), None);
                None
            }
        }
    }

    pub fn create_section(&mut self, parent: &str) -> Option<String> {
        // Der Abschnitt dieser Ebene, in dem man gerade ist (auch wenn man in einem seiner
        // Unterabschnitte steht): der neue kommt direkt darunter statt ans Ende.
        let anchor = self.active_section.as_deref().and_then(|a| {
            let rest = a.strip_prefix(parent)?.strip_prefix('/')?;
            let first = rest.split('/').next()?;
            Some(format!("{parent}/{first}"))
        });
        match self.vault.create_section(parent, "Neuer Abschnitt") {
            Ok(p) => {
                self.refresh_tree();
                if let Some(anchor) = anchor {
                    let sibs: Vec<String> = match self.tree.find_notebook(parent) {
                        Some(nb) => nb.sections.iter().map(|s| s.path.clone()).collect(),
                        None => self.tree.find_section(parent).map(|s| s.sections.iter().map(|c| c.path.clone()).collect()).unwrap_or_default(),
                    };
                    if let Some(order) = insert_after(&sibs, &p, &anchor) {
                        self.set_order(parent, order);
                    }
                }
                self.set_active_section(Some(p.clone()));
                Some(p)
            }
            Err(e) => {
                self.set_notice(&format!("Abschnitt konnte nicht angelegt werden: {e}"), None);
                None
            }
        }
    }

    pub fn create_page(&mut self, section: &str) -> Option<String> {
        match self.vault.create_page(section, "Neue Seite") {
            Ok(p) => {
                self.refresh_tree();
                let _ = self.open_page(&p);
                self.just_created_page = Some(p.clone());
                Some(p)
            }
            Err(e) => {
                self.set_notice(&format!("Seite konnte nicht angelegt werden: {e}"), None);
                None
            }
        }
    }

    pub fn rename(&mut self, path: &str, name: &str) {
        if self.dirty && self.current_file.as_deref() == Some(path) {
            self.save();
        }
        match self.vault.rename_entry(path, name) {
            Ok(next) => self.remap_paths(path, &next),
            Err(e) => self.set_notice(&format!("Umbenennen fehlgeschlagen: {e}"), None),
        }
        self.refresh_tree();
    }

    /// Nach Umbenennen/Verschieben: offene Seite und aktive Auswahl auf den neuen Pfad ziehen.
    pub fn remap_paths(&mut self, from: &str, to: &str) {
        let remap = |p: &Option<String>| -> Option<String> {
            p.as_ref().map(|p| {
                if p == from {
                    to.to_string()
                } else if let Some(rest) = p.strip_prefix(&format!("{from}/")) {
                    format!("{to}/{rest}")
                } else {
                    p.clone()
                }
            })
        };
        self.active_notebook = remap(&self.active_notebook);
        self.active_section = remap(&self.active_section);
        let cur = remap(&self.current_file);
        if cur != self.current_file {
            if let Some(v) = self.current_file.as_ref().and_then(|f| self.viewports.remove(f)) {
                if let Some(c) = &cur {
                    self.viewports.insert(c.clone(), v);
                }
            }
            self.current_file = cur;
            // Titel und mtime neu lesen, die Datei hat sich bewegt.
            if let Some(f) = self.current_file.clone() {
                if let Ok(lp) = self.vault.read_page(&f, false) {
                    if let Some(doc) = self.doc.as_mut() {
                        doc.page.title = lp.page.title;
                    }
                    self.mtime_ms = Some(lp.mtime_ms);
                }
            }
        }
        self.remember_last();
    }

    pub fn trash(&mut self, path: &str) {
        let inside = |p: &Option<String>| p.as_deref().map(|p| p == path || p.starts_with(&format!("{path}/"))).unwrap_or(false);
        if inside(&self.current_file) {
            if self.dirty {
                self.save();
            }
            self.close_page();
        }
        if let Err(e) = self.vault.trash_entry(path) {
            self.set_notice(&format!("Löschen fehlgeschlagen: {e}"), None);
        }
        if inside(&self.active_section) {
            self.active_section = None;
        }
        if inside(&self.active_notebook) {
            self.active_notebook = None;
            self.active_section = None;
        }
        self.remember_last();
        self.refresh_tree();
    }

    pub fn move_page(&mut self, file: &str, target_section: &str) {
        if self.dirty && self.current_file.as_deref() == Some(file) {
            self.save();
        }
        match self.vault.move_page(file, target_section) {
            Ok(next) => {
                self.refresh_tree();
                if self.current_file.as_deref() == Some(file) {
                    let _ = self.open_page(&next);
                }
            }
            Err(e) => self.set_notice(&format!("Verschieben fehlgeschlagen: {e}"), None),
        }
    }

    pub fn move_notebook(&mut self, path: &str, space_id: &str) {
        let inside = self.current_file.as_deref().map(|f| f.starts_with(&format!("{path}/"))).unwrap_or(false);
        if self.dirty && inside {
            self.save();
        }
        match self.vault.move_notebook(path, space_id) {
            Ok(next) if next != path => {
                self.remap_paths(path, &next);
                self.refresh_tree();
                let name = self.spaces.iter().find(|s| s.id == space_id).map(|s| s.name.clone()).unwrap_or_default();
                self.set_notice(&format!("Notizbuch verschoben nach „{name}“."), None);
            }
            Ok(_) => {}
            Err(e) => self.set_notice(&format!("Verschieben fehlgeschlagen: {e}"), None),
        }
    }

    pub fn set_order(&mut self, container: &str, order: Vec<String>) {
        if let Err(e) = self.vault.set_order(container, &order) {
            self.set_notice(&format!("Reihenfolge konnte nicht gespeichert werden: {e}"), None);
        }
        self.refresh_tree();
    }

    pub fn set_color(&mut self, path: &str, color: Option<&str>) {
        let _ = self.vault.set_color(path, color);
        self.refresh_tree();
    }
}

fn system_prefers_dark() -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(o) = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "color-scheme"]).output() {
            return String::from_utf8_lossy(&o.stdout).contains("dark");
        }
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let name = wide("AppsUseLightTheme");
        let (mut light, mut len) = (1u32, 4u32);
        // SAFETY: nullterminierte Namen, Puffer von genau `len` Bytes.
        let r = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut light as *mut u32).cast(), &mut len)
        };
        return r == 0 && light == 0;
    }
    #[cfg(not(target_os = "windows"))]
    false
}

/// %XX-Folgen auflösen (decodeURIComponent).
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Reihenfolge (Namen) mit `new` direkt hinter `anchor`; `None`, wenn eines fehlt oder es schon
/// so steht.
pub fn insert_after(siblings: &[String], new: &str, anchor: &str) -> Option<Vec<String>> {
    let mut v: Vec<String> = siblings.iter().filter(|s| s.as_str() != new).cloned().collect();
    let at = v.iter().position(|s| s == anchor)? + 1;
    siblings.iter().position(|s| s == new)?;
    if siblings.get(at).map(|s| s == new).unwrap_or(false) {
        return None;
    }
    v.insert(at, new.to_string());
    Some(v.into_iter().map(|p| p.rsplit('/').next().unwrap_or(&p).to_string()).collect())
}

#[cfg(test)]
mod insert_tests {
    #[test]
    fn new_section_goes_below_the_current_one() {
        let s = |v: &[&str]| v.iter().map(|x| format!("S/nb/{x}")).collect::<Vec<_>>();
        let sibs = s(&["A", "B", "C", "Neu"]);
        assert_eq!(super::insert_after(&sibs, "S/nb/Neu", "S/nb/A").unwrap(), vec!["A", "Neu", "B", "C"]);
        assert!(super::insert_after(&s(&["A", "Neu"]), "S/nb/Neu", "S/nb/A").is_none());
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;

    fn wait(st: &mut State, mut done: impl FnMut(&State) -> bool) {
        for _ in 0..400 {
            st.poll_pages();
            if done(st) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("Seite kam nicht an");
    }

    #[test]
    fn fast_open_waits_for_new_pages_and_shows_known_ones_at_once() {
        let dir = std::env::temp_dir().join(format!("pn-fast-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault/NB/S")).unwrap();
        // Nie die echten Einstellungen anfassen.
        std::env::set_var("PROJECT_NOTES_USER_DATA", dir.join("daten"));
        let mut st = State::new();
        st.vault.configure_spaces(&[pn_core::vault::SpaceEntry { id: "S".into(), name: "S".into(), path: dir.join("vault").to_string_lossy().to_string() }]);
        let section = "S/NB/S".to_string();
        let a = st.vault.create_page(&section, "A").unwrap();
        let b = st.vault.create_page(&section, "B").unwrap();

        st.open_page_fast(&a);
        assert_eq!(st.shown_file(), Some(a.as_str()));
        wait(&mut st, |s| s.current_file.as_deref() == Some(a.as_str()));
        st.open_page_fast(&b);
        wait(&mut st, |s| s.current_file.as_deref() == Some(b.as_str()));
        // Zurück zu A: ohne Warten da.
        st.open_page_fast(&a);
        assert_eq!(st.current_file.as_deref(), Some(a.as_str()));

        // Gelöschte Datei: wird aus dem Speicher gezeigt, dann geschlossen.
        st.open_page_fast(&b);
        std::fs::remove_file(st.vault.abs(&a).unwrap()).unwrap();
        st.open_page_fast(&a);
        wait(&mut st, |s| s.current_file.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod crash_tests {
    use super::*;

    fn text(html: &str) -> PageElement {
        serde_json::from_value(json!({"kind": "text", "id": "t", "x": 0, "y": 0, "w": 100, "z": 1, "html": html})).unwrap()
    }

    /// State mit einer offenen Seite in einem eigenen Ordner.
    fn open_page(name: &str) -> (State, String, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("pn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vault/NB/S")).unwrap();
        // Nie die echten Einstellungen anfassen.
        std::env::set_var("PROJECT_NOTES_USER_DATA", dir.join("daten"));
        let mut st = State::new();
        st.vault.configure_spaces(&[pn_core::vault::SpaceEntry { id: "S".into(), name: "S".into(), path: dir.join("vault").to_string_lossy().to_string() }]);
        let file = st.vault.create_page("S/NB/S", "A").unwrap();
        st.open_page_fast(&file);
        for _ in 0..400 {
            st.poll_pages();
            if st.current_file.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (st, file, dir)
    }

    #[test]
    fn locking_saves_what_was_typed_and_closes_the_page() {
        let (mut st, file, dir) = open_page("lock");
        st.vault.protect_section("S/NB/S", "pw").unwrap();
        st.refresh_tree();
        st.reopen_rewritten(&file);
        assert_eq!(st.lock_root(&file).as_deref(), Some("S/NB/S"));
        assert!(!st.is_locked(&file));
        st.add_elements(vec![text("eben getippt")]);

        st.lock_section(&file);
        assert!(st.doc.is_none() && st.shown_file().is_none() && st.is_locked(&file));
        assert!(st.open_page(&file).is_err());
        assert!(st.vault.unlock_section("S/NB/S", "pw").unwrap());
        let page = st.vault.read_page(&file, true).unwrap().page;
        assert!(serde_json::to_string(&page).unwrap().contains("eben getippt"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_crashing_frame_still_saves_what_was_typed() {
        let (mut st, file, dir) = open_page("crash");
        let ran = crate::shell::guard_frame(
            &mut st,
            |st| {
                st.add_elements(vec![text("kurz vor dem Absturz")]);
                panic!("Testabsturz");
            },
            |st| st.save(),
        );
        assert_eq!(ran, None::<()>);
        let page = st.vault.read_page(&file, true).unwrap().page;
        assert!(serde_json::to_string(&page).unwrap().contains("kurz vor dem Absturz"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn steady_typing_cannot_postpone_saving_forever() {
        let (mut st, _, dir) = open_page("steady");
        st.add_elements(vec![text("a")]);
        // Als würde seit zehn Sekunden ohne Pause geschrieben.
        st.save_since = Some(Instant::now() - Duration::from_secs(10));
        st.touch();
        assert!(st.save_due.is_some_and(|t| t <= Instant::now()));
        st.tick();
        assert!(!st.dirty && st.save_since.is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
