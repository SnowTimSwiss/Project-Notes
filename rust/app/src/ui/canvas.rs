//! Die Seite (`PageCanvas.tsx`): unendliche Fläche mit Hintergrundmuster, Elementen, Tinte (GPU)
//! und allen Gesten — Stift, Maus, Finger, Radierer, Lasso, Formen, Marquee, Pan und Zoom.

use super::doc::{bbox_of, element_box, point_in_polygon, round2, stroke_hits_point, translate_stroke, Op};
use super::editor::{Clip, Editor, EditorOut, Geo, Target};
use super::richtext::{self, LayoutOpts, RichDoc};
use super::shapes::paint_shape;
use super::state::{State, Tool, Viewport};
use super::widgets::*;
use super::rail::PnMenu;
use super::{theme, Env};
use crate::ink::render::{mesh_for_stroke, InkRenderer, MeshCache};
use crate::shell::{PenButton, PenEvent, PenKind, PenPhase};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke as EStroke, Ui};
use pn_core::types::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const MIN_ZOOM: f64 = 0.15;
const MAX_ZOOM: f64 = 6.0;
const PALM_GRACE: f64 = 0.7;
const MARQUEE_THRESHOLD: f32 = 4.0;
const STROKE_PICK_RADIUS: f64 = 10.0;
const BG_TILE: f64 = 28.0;
const MIN_SHAPE: f64 = 12.0;
const DEFAULT_COL: f64 = 120.0;
const MIN_COL: f64 = 60.0;
/// Platz der Tabellenknöpfe unter der Tabelle (margin-top 3 + Knopf 30).
const TABLE_CTL_H: f64 = 33.0;

pub fn new_table(x: f64, y: f64, z: f64) -> PageElement {
    PageElement::Table(TableElement {
        id: super::doc::new_id(),
        x,
        y,
        z,
        col_widths: vec![DEFAULT_COL; 3],
        rows: vec![vec![String::new(); 3]; 3],
        extra: Default::default(),
    })
}

/// Formstil setzen — für die nächste Form und sofort für ausgewählte Formen.
pub fn style_shapes(st: &mut State, stroke: Option<String>, fill: Option<Option<String>>, width: Option<f64>) {
    if let Some(s) = &stroke {
        st.shape_stroke = s.clone();
    }
    if let Some(f) = &fill {
        st.shape_fill = f.clone();
    }
    if let Some(w) = width {
        st.shape_width = w;
    }
    st.save_prefs();
    let Some(doc) = &st.doc else { return };
    let ops: Vec<Op> = doc
        .page
        .elements
        .iter()
        .filter(|e| st.selection.iter().any(|s| s == e.id()))
        .filter_map(|e| match e {
            PageElement::Shape(sh) => {
                let mut n = sh.clone();
                if let Some(s) = &stroke {
                    n.stroke = s.clone();
                }
                if let Some(f) = &fill {
                    n.fill = f.clone();
                }
                if let Some(w) = width {
                    n.stroke_width = w;
                }
                Some(Op::UpdEl { before: e.clone(), after: PageElement::Shape(n) })
            }
            _ => None,
        })
        .collect();
    st.commit(ops);
}

/// Zusatzfelder eines neuen Strichs: die gewählte Linienart (nur beim Stift).
fn dash_extra(st: &State, tool: InkTool) -> pn_core::types::Extra {
    let mut extra = pn_core::types::Extra::default();
    if tool == InkTool::Pen && !st.pen_dash.is_empty() {
        extra.insert("dash".into(), st.pen_dash.clone().into());
    }
    extra
}

#[derive(Clone)]
enum Gesture {
    Ink {
        points: Vec<[f64; 3]>,
        tool: InkTool,
        color: String,
        size: f64,
        /// Seit wann (Zeit) und wo der Stift ruhig steht – für die Formerkennung.
        still: (f64, [f64; 2]),
        /// Erkannte Form beim Halten (`Some(leer)` = geprüft, keine Form).
        snap: Option<Vec<f64>>,
        /// Nach dem Erkennen: Grundform, Drehpunkt und Haltepunkt. Weiterziehen
        /// skaliert und dreht die Form, statt weiterzuzeichnen.
        fit: Option<Fit>,
    },
    Erase,
    Lasso(Vec<[f64; 2]>),
    Shape { start: (f64, f64), cur: (f64, f64) },
    Pan { last: Pos2 },
    Pinch { start_dist: f32, start_zoom: f64, start_mid: Pos2, start_tx: f64, start_ty: f64 },
    ClickOrMarquee { start: Pos2, moved: bool, cur: Pos2 },
    /// Elemente und Striche verschieben.
    Move { origin: Pos2, els: Vec<PageElement>, strokes: Vec<Arc<Stroke>>, dx: f64, dy: f64, click_edit: Option<String> },
    /// Auswahl skalieren (Griff unten rechts).
    Scale { origin: Pos2, ox: f64, oy: f64, w: f64, h: f64, els: Vec<PageElement>, strokes: Vec<Arc<Stroke>>, k: f64 },
    /// Einzelnes Element in der Grösse ändern.
    Resize { origin: Pos2, before: PageElement },
    /// Einzelnes Element drehen (Griff über der Oberkante).
    Rotate { center: Pos2, start_ang: f64, start_rot: f64, before: PageElement },
    /// Ein Ende einer Linie oder eines Pfeils ziehen.
    Endpoint { which: usize, before: PageElement },
    /// Ausgewählte Handschrift um die Mitte der Auswahl drehen.
    RotateInk { center: Pos2, page_center: (f64, f64), start_ang: f64, strokes: Vec<Arc<Stroke>> },
    /// Text markieren (im Editor).
    TextSelect { origin: Pos2, moved: bool },
    /// Spaltenbreite einer Tabelle.
    ColResize { origin: Pos2, before: PageElement, col: usize },
    /// Breite eines Textblocks.
    TextWidth { origin: Pos2, before: PageElement },
    /// Ziehen auf der Zeitleiste eines Videos.
    VideoSeek { id: String, r: Rect, z: f32 },
    ScrollThumb { vertical: bool, origin: Pos2, start: f64, total: f64, track: f32 },
}

struct TextCache {
    key: u64,
    doc: Arc<richtext::RichDoc>,
}

#[derive(Clone)]
struct Fit {
    base: Vec<f64>,
    anchor: [f64; 2],
    hold: [f64; 2],
}

impl Fit {
    /// Form so drehen und skalieren, dass der Haltepunkt unter dem Zeiger liegt.
    fn apply(&self, x: f64, y: f64) -> Vec<f64> {
        let (ax, ay) = (self.anchor[0], self.anchor[1]);
        let (v0x, v0y) = (self.hold[0] - ax, self.hold[1] - ay);
        let (v1x, v1y) = (x - ax, y - ay);
        let l0 = v0x.hypot(v0y);
        if l0 < 1e-6 {
            return self.base.clone();
        }
        let k = (v1x.hypot(v1y) / l0).clamp(0.05, 50.0);
        let a = v1y.atan2(v1x) - v0y.atan2(v0x);
        let (sn, cs) = a.sin_cos();
        self.base
            .chunks_exact(3)
            .flat_map(|q| {
                let (dx, dy) = (q[0] - ax, q[1] - ay);
                [round2(ax + k * (dx * cs - dy * sn)), round2(ay + k * (dx * sn + dy * cs)), q[2]]
            })
            .collect()
    }
}

/// So lange muss der Stift am Strichende ruhig stehen, bis die Formerkennung greift.
const SHAPE_HOLD: f64 = 0.5;

/// Erkannte Form eines Rohstrichs als Tintenpunkte (Druck = Mittel des Strichs).
fn recognized_ink(points: &[[f64; 3]]) -> Option<Vec<f64>> {
    let (shape, outline) = crate::ink::recognize::recognize(points)?;
    let pressure = points.iter().map(|p| p[2]).sum::<f64>() / points.len() as f64;
    Some(crate::ink::recognize::to_ink(shape, &outline, pressure))
}

#[derive(Default)]
pub struct Canvas {
    /// Bildschirmbereich, der Klicks nicht an die Seite gibt (Seitenkopf).
    pub blocked: Option<Rect>,
    gesture: Option<Gesture>,
    /// Welches Zeigergerät die laufende Geste führt (Touch-ID, Stift oder Maus).
    gesture_device: Option<PenKind>,
    erased: Vec<Arc<Stroke>>,
    /// Teilradierer: in dieser Geste entstandene Reststücke (noch vorhanden).
    erase_added: Vec<Arc<Stroke>>,
    /// Letzte Radierposition, um schnelle Bewegungen lückenlos abzufahren.
    erase_last: Option<(f64, f64)>,
    touches: HashMap<u64, Pos2>,
    pen_active_until: f64,
    pen_hover: bool,
    space_down: bool,
    texts: HashMap<String, TextCache>,
    /// Zoom des letzten Bilds und seit wann er sich nicht mehr geändert hat.
    zoom_seen: f32,
    zoom_since: f64,
    zoom_settled: bool,
    images: HashMap<String, Option<egui::TextureHandle>>,
    images_loading: HashMap<String, std::sync::mpsc::Receiver<Option<egui::ColorImage>>>,
    image_section: String,
    /// Höhe jedes Elements in Seitenpixeln, wie zuletzt gezeichnet (Textblöcke wachsen mit dem Inhalt).
    heights: HashMap<String, f64>,
    menu_at: Option<(Pos2, bool, (f64, f64))>,
    ink_rev: u64,
    ink_page: String,
    meshes: MeshCache,
    pub renderer: Option<InkRenderer>,
    /// Der Texteditor, solange ein Textblock oder eine Zelle bearbeitet wird.
    pub editor: Option<Editor>,
    /// `paint_print` zeichnet nur die Tinte (Transkription einzelner Handschriftblöcke).
    pub print_ink_only: bool,
    /// PDF-Export: Tinte nicht zeichnen (sie kommt als Vektor ins PDF).
    pub print_skip_ink: bool,
    pub clip: Clip,
    /// Lage aller gezeichneten Texte (Schlüssel: Element-ID bzw. „ID:Zeile:Spalte“) — nur für
    /// Trefferprüfungen, gezeichnet wird jedes Bild neu.
    geos: HashMap<String, Geo>,
    /// Zellen jeder Tabelle in Seitenkoordinaten.
    cells: HashMap<String, Vec<(usize, usize, [f64; 4])>>,
    /// Für Doppel- und Dreifachklick.
    last_click: (f64, Pos2, u32),
    /// Touch: Beginn des laufenden Fingers und das letzte kurze Tippen (für Doppeltippen).
    touch_start: (f64, Pos2),
    last_tap: (f64, Pos2),
    /// Angeklickter Link (öffnet die App).
    pub follow_link: Option<String>,
    /// Knöpfe unter Tabellen (Bildschirm, Tabellen-ID, Aktion 0–3), vom letzten Bild.
    table_ctl: Vec<(Rect, String, u8)>,
    /// Gerasterte PDF-Seiten (erst beim ersten PDF angelegt).
    pdf: Option<super::pdf::PdfPages>,
    /// Bildschirmfläche der Seite im letzten Bild (für Drag & Drop).
    pub rect: Option<Rect>,
    /// Doppelt angeklickte Anlage (Asset, Name) — öffnet die App.
    pub open_file: Option<(String, String)>,
    /// Anlage in der geteilten Ansicht zeigen (Asset, Name).
    pub open_split: Option<(String, String)>,
    /// Die laufende oder zuletzt benutzte Wiedergabe.
    pub audio: Option<crate::audio::Player>,
    /// Lautstärke, stumm und Geschwindigkeit des Players (gilt für jede Aufnahme, bis zum Beenden).
    audio_prefs: AudioPrefs,
    /// Lautstärkeregler über dem Lautsprecher (Mitte des Symbols, Zoom, sichtbar bis).
    audio_volume_popup: Option<(Pos2, f32, f64)>,
    /// Wellenformen der Aufnahmen (Schlüssel wie beim Player; `None` = wird berechnet).
    waves: HashMap<String, Option<Arc<Vec<f32>>>>,
    waves_rx: Option<(std::sync::mpsc::Sender<(String, Vec<f32>)>, std::sync::mpsc::Receiver<(String, Vec<f32>)>)>,
    /// Offenes ⋮-Menü eines Players.
    audio_menu: Option<AudioMenu>,
    pub videos: super::videoblock::VideoBlocks,
    /// Gerade wird für den PDF-Export gezeichnet: ohne Bedienelemente.
    printing: bool,
}

pub struct AudioPrefs {
    pub volume: f32,
    pub muted: bool,
    pub speed: f64,
}

impl Default for AudioPrefs {
    fn default() -> Self {
        AudioPrefs { volume: 1.0, muted: false, speed: 1.0 }
    }
}

struct AudioMenu {
    anchor: Pos2,
    section: String,
    asset: String,
    /// Vorgeschlagener Dateiname beim Herunterladen.
    file_name: String,
    /// Die Liste der Geschwindigkeiten ist aufgeklappt.
    speeds: bool,
    opened_at: f64,
}

/// Die Geschwindigkeiten aus Chromiums Player-Menü.
const AUDIO_SPEEDS: [(f64, &str); 8] = [(0.25, "0,25"), (0.5, "0,5"), (0.75, "0,75"), (1.0, "Normal"), (1.25, "1,25"), (1.5, "1,5"), (1.75, "1,75"), (2.0, "2")];

/// Schlüssel eines Editor-Ziels in `geos`.
fn geo_key(t: &Target) -> String {
    match t.cell {
        Some((r, c)) => format!("{}:{r}:{c}", t.el_id),
        None => t.el_id.clone(),
    }
}

/// Zoom für das Textlayout. Während gezoomt wird in 5-%-Stufen (sonst füllt jeder Zoomschritt
/// den Schriftatlas); ruht der Zoom, genau — ein nachträglich gestrecktes Schriftbild ist unscharf.
fn text_scale(z: f32, settled: bool) -> f32 {
    if settled {
        z.max(0.1)
    } else {
        ((z * 20.0).round() / 20.0).max(0.1)
    }
}

fn hash_of<T: std::hash::Hash>(t: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

fn map_content_color(c: Color32, dark: bool) -> Color32 {
    if dark {
        theme::invert_hue(c)
    } else {
        c
    }
}

impl Canvas {
    fn el_height(&self, el: &PageElement) -> f64 {
        match el {
            PageElement::Text(_) => self.heights.get(el.id()).copied().unwrap_or(60.0),
            _ => element_box(el).1,
        }
    }

    fn el_rect(&self, el: &PageElement) -> [f64; 4] {
        let (w, _) = element_box(el);
        let h = self.el_height(el);
        [el.x(), el.y(), el.x() + w, el.y() + h]
    }

    /// Oberstes Element unter einem Seitenpunkt.
    fn hit_element(&self, doc: &super::doc::Doc, x: f64, y: f64) -> Option<PageElement> {
        let mut best: Option<&PageElement> = None;
        for el in &doc.page.elements {
            let r = self.el_rect(el);
            // Gedrehte Elemente: den Punkt in den ungedrehten Rahmen zurückrechnen.
            let rot = rotation_deg(el) as f32;
            let (x, y) = if rot != 0.0 {
                let c = pos2(((r[0] + r[2]) / 2.0) as f32, ((r[1] + r[3]) / 2.0) as f32);
                let q = rot_about(pos2(x as f32, y as f32), c, -rot);
                (q.x as f64, q.y as f64)
            } else {
                (x, y)
            };
            // Textblöcke und Tabellen haben oben einen Griff (9 px).
            let top = match el {
                PageElement::Text(_) | PageElement::Table(_) => r[1] - 10.0,
                _ => r[1],
            };
            // Die Knöpfe unter einer Tabelle gehören dazu (auch unsichtbar, wie im DOM).
            let bottom = if matches!(el, PageElement::Table(_)) { r[3] + TABLE_CTL_H } else { r[3] };
            let inside = x >= r[0] && x <= r[2] && y >= top && y <= bottom;
            let inside = inside
                && match el {
                    // Linien und Pfeile: nur nah an der Linie.
                    PageElement::Shape(s) if s.shape.is_linear() => {
                        let (a, b) = super::shapes::line_points(s.w as f32, s.h as f32, (s.stroke_width / 2.0) as f32, s.flip_x.unwrap_or(false), s.flip_y.unwrap_or(false));
                        let (ax, ay, bx, by) = (s.x + a[0] as f64, s.y + a[1] as f64, s.x + b[0] as f64, s.y + b[1] as f64);
                        dist_to_segment(x, y, ax, ay, bx, by) <= 7.0 + s.stroke_width / 2.0
                    }
                    PageElement::Shape(s) if s.fill.is_none() => {
                        let edge = 7.0 + s.stroke_width / 2.0;
                        x - r[0] <= edge || r[2] - x <= edge || y - r[1] <= edge || r[3] - y <= edge
                    }
                    _ => true,
                };
            if inside && best.map(|b| el.z() >= b.z()).unwrap_or(true) {
                best = Some(el);
            }
        }
        best.cloned()
    }

    /// Nach einem GPU-Reset: alles, was auf der Grafikkarte lag, wird beim nächsten Zeichnen neu
    /// erzeugt (Bilder, PDF-Seiten, Tinte).
    pub fn gpu_lost(&mut self) {
        self.images.clear();
        self.images_loading.clear();
        self.pdf = None;
        self.videos.gpu_lost();
        if let Some(r) = &self.renderer {
            r.gpu_lost();
        }
    }

    /// `view`: sichtbarer Ausschnitt in Seitenkoordinaten.
    fn sync_ink(&mut self, st: &State, view: [f64; 4], ctx: &egui::Context) {
        let Some(doc) = &st.doc else { return };
        let r = self.renderer.get_or_insert_with(InkRenderer::new);
        if self.ink_page != doc.page.id {
            self.meshes.cancel();
        }
        let more = self.meshes.poll();
        if !more && self.ink_rev == doc.ink_rev && self.ink_page == doc.page.id {
            return;
        }
        self.ink_rev = doc.ink_rev;
        self.ink_page = doc.page.id.clone();
        let strokes = {
            let ctx = ctx.clone();
            self.meshes.meshes(&doc.strokes, view, move || ctx.request_repaint())
        };
        let ids: HashSet<&str> = doc.strokes.iter().map(|s| s.id.as_str()).collect();
        self.meshes.retain(&ids);
        let mut scene = r.scene.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        scene.strokes = strokes;
        scene.version += 1;
    }

    /* ---------- Texteditor ---------- */

    fn target_html(st: &State, t: &Target) -> Option<String> {
        let el = st.doc.as_ref()?.element(&t.el_id)?;
        match (el, t.cell) {
            (PageElement::Text(x), None) => Some(x.html.clone()),
            (PageElement::Table(x), Some((r, c))) => x.rows.get(r).and_then(|row| row.get(c)).cloned(),
            _ => None,
        }
    }

    /// Element mit neuem HTML für das Ziel.
    fn with_html(st: &State, t: &Target, html: &str) -> Option<(PageElement, PageElement)> {
        let before = st.doc.as_ref()?.element(&t.el_id)?.clone();
        let mut after = before.clone();
        match (&mut after, t.cell) {
            (PageElement::Text(x), None) => x.html = html.to_string(),
            (PageElement::Table(x), Some((r, c))) => *x.rows.get_mut(r)?.get_mut(c)? = html.to_string(),
            _ => return None,
        }
        Some((before, after))
    }

    pub fn begin_edit(&mut self, st: &mut State, target: Target) {
        if self.editor.as_ref().map(|e| e.target == target).unwrap_or(false) {
            return;
        }
        self.end_edit(st);
        let Some(html) = Self::target_html(st, &target) else { return };
        let base = if target.cell.is_some() { 14.0 } else { 16.0 };
        let mut ed = Editor::new(target.clone(), &html, base);
        ed.geo = self.geos.get(&geo_key(&target)).cloned();
        ed.blink_epoch = -1.0;
        st.editing_id = Some(target.el_id.clone());
        self.editor = Some(ed);
    }

    /// Änderungen des Editors ins Element schreiben (ohne Undo-Eintrag — der kommt beim Verlassen).
    fn sync_editor(&mut self, st: &mut State) {
        let Some(ed) = &mut self.editor else { return };
        if !ed.changed {
            return;
        }
        ed.changed = false;
        let html = ed.html();
        if html == ed.synced_html {
            return;
        }
        if let Some((before, after)) = Self::with_html(st, &ed.target, &html) {
            st.apply_silently(&[Op::UpdEl { before, after }]);
            ed.synced_html = html;
        }
    }

    /// Bearbeiten beenden: ein Undo-Eintrag für alles; ein leerer Textblock verschwindet.
    pub fn end_edit(&mut self, st: &mut State) {
        self.sync_editor(st);
        let Some(ed) = self.editor.take() else { return };
        if st.editing_id.as_deref() == Some(ed.target.el_id.as_str()) {
            st.editing_id = None;
        }
        let Some(cur) = st.doc.as_ref().and_then(|d| d.element(&ed.target.el_id)).cloned() else { return };
        if ed.target.cell.is_none() && ed.is_empty() {
            // Frisch angelegt und leer geblieben: das Anlegen zählt dann auch nicht.
            let fresh = matches!(st.undo_stack.last().map(|o| o.as_slice()), Some([Op::AddEl(a)]) if a.id() == ed.target.el_id);
            if fresh {
                st.undo_stack.pop();
                st.apply_silently(&[Op::DelEl(cur)]);
            } else {
                let mut before = cur.clone();
                if let PageElement::Text(t) = &mut before {
                    t.html = ed.start_html.clone();
                }
                st.apply_silently(&[Op::DelEl(cur)]);
                st.push_undo(vec![Op::DelEl(before)]);
            }
            st.selection.retain(|s| s != &ed.target.el_id);
            return;
        }
        if ed.synced_html != ed.start_html {
            if let Some((_, start)) = Self::with_html(st, &ed.target, &ed.start_html) {
                st.push_undo(vec![Op::UpdEl { before: start, after: cur }]);
            }
        }
    }

    /// Editor und `st.editing_id` in Einklang halten.
    fn reconcile_editor(&mut self, st: &mut State) {
        if let Some(ed) = &self.editor {
            let alive = st.editing_id.as_deref() == Some(ed.target.el_id.as_str()) && Self::target_html(st, &ed.target).is_some();
            if !alive {
                let keep = st.editing_id.clone();
                if Self::target_html(st, &ed.target).is_some() {
                    self.end_edit(st);
                } else {
                    // Element weg (Seitenwechsel, Undo): nichts mehr zu schreiben.
                    self.editor = None;
                }
                st.editing_id = keep;
            }
        }
        if self.editor.is_none() {
            if let Some(id) = st.editing_id.clone() {
                match st.doc.as_ref().and_then(|d| d.element(&id)) {
                    Some(PageElement::Text(_)) => self.begin_edit(st, Target { el_id: id, cell: None }),
                    Some(PageElement::Table(_)) => {}
                    _ => st.editing_id = None,
                }
            }
        }
    }

    /// Tastatur, Zwischenablage und IME an den Editor.
    fn editor_keys(&mut self, ui: &Ui, st: &mut State) {
        let Some(ed) = &mut self.editor else { return };
        if ui.ctx().egui_wants_keyboard_input() || st.backstage.is_some() {
            return;
        }
        ed.geo = self.geos.get(&geo_key(&ed.target)).cloned();
        let events = ui.input(|i| i.events.clone());
        let outs = ed.handle_events(&events, &mut self.clip);
        if let Some(t) = self.clip.out_text.take() {
            ui.ctx().copy_text(t);
        }
        for o in outs {
            match o {
                EditorOut::Leave => st.editing_id = None,
                EditorOut::LinkPicker => st.link_picker = Some(true),
                EditorOut::None => {}
            }
        }
    }

    /// Klick in einen Text (Textblock oder Zelle). `true`, wenn er verbraucht ist.
    fn text_down(&mut self, ui: &Ui, st: &mut State, e: &PenEvent, el: &PageElement, px: f64, py: f64) -> bool {
        let target = match el {
            PageElement::Text(t) => Target { el_id: t.id.clone(), cell: None },
            PageElement::Table(t) => {
                let Some(cells) = self.cells.get(&t.id) else { return false };
                let Some(&(r, c, _)) = cells.iter().find(|(_, _, b)| px >= b[0] && px <= b[2] && py >= b[1] && py <= b[3]) else { return false };
                Target { el_id: t.id.clone(), cell: Some((r, c)) }
            }
            _ => return false,
        };
        let key = geo_key(&target);
        let Some(geo) = self.geos.get(&key).cloned() else { return false };
        let hit = geo.hit(e.pos);
        let z = st.viewport.zoom as f32;
        // Häkchen einer Aufgabe: umschalten, ohne in den Text zu gehen.
        if let Some((off, _)) = geo.blocks.get(hit.b) {
            let left = geo.origin.x + off.x * geo.k;
            let top = geo.origin.y + off.y * geo.k;
            if e.pos.x >= left - 26.0 * z && e.pos.x <= left - 2.0 * z && e.pos.y >= top && e.pos.y <= top + 28.0 * z {
                let editing_here = self.editor.as_ref().map(|ed| ed.target == target).unwrap_or(false);
                if editing_here {
                    if self.editor.as_mut().unwrap().toggle_todo(hit.b) {
                        self.sync_editor(st);
                        return true;
                    }
                } else if let Some(html) = Self::target_html(st, &target) {
                    let mut d = richtext::parse_html(&html);
                    if let Some(b) = d.blocks.get_mut(hit.b) {
                        let next = match b.tag.as_deref() {
                            Some("todo") => Some("done"),
                            Some("done") => Some("todo"),
                            _ => None,
                        };
                        if let Some(n) = next {
                            b.tag = Some(n.into());
                            if let Some((before, after)) = Self::with_html(st, &target, &richtext::to_html(&d)) {
                                st.commit(vec![Op::UpdEl { before, after }]);
                            }
                            return true;
                        }
                    }
                }
            }
        }
        if !st.selection.contains(&target.el_id) || st.selection.len() > 1 {
            st.selection = vec![target.el_id.clone()];
            st.selected_strokes.clear();
        }
        self.begin_edit(st, target);
        let now = e.time;
        let count = if now - self.last_click.0 < 0.5 && self.last_click.1.distance(e.pos) < 5.0 { self.last_click.2 % 3 + 1 } else { 1 };
        self.last_click = (now, e.pos, count);
        let shift = ui.input(|i| i.modifiers.shift);
        if let Some(ed) = &mut self.editor {
            ed.geo = Some(geo);
            match count {
                2 => ed.select_word_at(hit),
                3 => ed.select_block(hit.b),
                _ => ed.set_caret(hit, shift),
            }
            ed.blink_epoch = -1.0;
        }
        self.gesture = Some(Gesture::TextSelect { origin: e.pos, moved: false });
        self.gesture_device = Some(e.kind);
        true
    }

    /// Link unter dem Punkt im bearbeiteten Text.
    fn link_at(&self, pos: Pos2) -> Option<String> {
        let ed = self.editor.as_ref()?;
        let geo = self.geos.get(&geo_key(&ed.target))?;
        let hit = geo.hit(pos);
        let blk = ed.doc.blocks.get(hit.b)?;
        // Zeichen rechts und links der Trefferstelle prüfen.
        let mut acc = 0;
        for r in &blk.runs {
            let n = r.text.chars().count();
            if hit.c >= acc && hit.c <= acc + n && r.style.link.is_some() && (hit.c < acc + n || hit.c > acc) {
                let inside = hit.c > acc && hit.c < acc + n;
                if inside {
                    return r.style.link.clone();
                }
            }
            acc += n;
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, pen: &[PenEvent]) {
        let p = env.pal.clone();
        let dark = st.dark;
        self.rect = Some(rect);
        let Some(page_bg) = st.doc.as_ref().map(|d| d.page.background) else { return };
        let (zoom, now) = (st.viewport.zoom as f32, ui.input(|i| i.time));
        if zoom != self.zoom_seen {
            // Der erste Zoom überhaupt (Seite geöffnet) gilt sofort.
            self.zoom_since = if self.zoom_seen == 0.0 { f64::NEG_INFINITY } else { now };
            self.zoom_seen = zoom;
        }
        self.zoom_settled = now - self.zoom_since > 0.15;
        if !self.zoom_settled {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(160));
        }
        let section = st.section_path().unwrap_or_default();
        if section != self.image_section {
            self.images.clear();
            self.images_loading.clear();
            self.image_section = section.clone();
        }

        // Eingaben zuerst, damit das Bild den neuesten Stand zeigt.
        let resp = ui.interact(rect, ui.scope_id().with("stage"), Sense::click_and_drag());
        self.reconcile_editor(st);
        self.handle_input(ui, st, env, rect, pen);
        self.reconcile_editor(st);
        self.editor_keys(ui, st);
        self.reconcile_editor(st);
        self.sync_editor(st);
        self.handle_keys_wheel(ui, st, rect);

        let v = st.viewport;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.paper);
        self.paint_background(&painter, rect, v, page_bg, p.divider_soft);

        // Elemente nach z sortiert
        let mut order: Vec<usize> = (0..st.doc.as_ref().unwrap().page.elements.len()).collect();
        {
            let els = &st.doc.as_ref().unwrap().page.elements;
            order.sort_by(|a, b| els[*a].z().partial_cmp(&els[*b].z()).unwrap_or(std::cmp::Ordering::Equal));
        }
        let hover_pos = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p) && ui.ctx().layer_id_at(*p) == Some(ui.layer_id()));
        let hovered_el = hover_pos.and_then(|hp| {
            let (px, py) = v.to_page((hp.x - rect.left()) as f64, (hp.y - rect.top()) as f64);
            self.hit_element(st.doc.as_ref().unwrap(), px, py).map(|e| e.id().to_string())
        });
        self.table_ctl.clear();
        self.videos.tick(ui.ctx(), st, &section, &self.audio_prefs);
        if let Some(pdf) = &mut self.pdf {
            pdf.begin_frame(ui.ctx());
        }
        for i in order {
            let el = st.doc.as_ref().unwrap().page.elements[i].clone();
            let selected = st.selection.iter().any(|s| s == el.id());
            let hovered = hovered_el.as_deref() == Some(el.id());
            self.paint_element(ui, &painter, st, env, rect, v, &el, selected, hovered, &section);
        }
        if let Some(pdf) = &mut self.pdf {
            pdf.end_frame();
        }

        // Formerkennung: Stift am Strichende ruhig gehalten → saubere Form als Vorschau.
        if st.shape_recognition {
            let now = ui.input(|i| i.time);
            if let Some(Gesture::Ink { points, still, snap, fit, .. }) = &mut self.gesture {
                let held = now - still.0;
                if held >= SHAPE_HOLD {
                    if snap.is_none() {
                        let found = crate::ink::recognize::recognize(points).map(|(shape, outline)| {
                            let pressure = points.iter().map(|p| p[2]).sum::<f64>() / points.len() as f64;
                            let base = crate::ink::recognize::to_ink(shape, &outline, pressure);
                            // Linie: um den Anfang; geschlossene Formen: um die Mitte.
                            let anchor = if matches!(shape, crate::ink::recognize::Shape::Line) {
                                [base[0], base[1]]
                            } else {
                                let b = bbox_of(&base);
                                [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
                            };
                            *fit = Some(Fit { base: base.clone(), anchor, hold: still.1 });
                            base
                        });
                        *snap = Some(found.unwrap_or_default());
                    }
                } else {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SHAPE_HOLD - held + 0.01));
                }
            }
        }

        // Tinte über den Elementen
        let (w, h) = (rect.width() as f64, rect.height() as f64);
        // Ringsum ein Bildschirm Rand: so bleibt auch ein erster Scrollschritt gefüllt.
        let view = [(-v.tx - w) / v.zoom, (-v.ty - h) / v.zoom, (2.0 * w - v.tx) / v.zoom, (2.0 * h - v.ty) / v.zoom];
        self.sync_ink(st, view, ui.ctx());
        if let Some(r) = &self.renderer {
            {
                let mut scene = r.scene.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                scene.tx = (v.tx as f32) + 0.0;
                scene.ty = v.ty as f32;
                scene.zoom = v.zoom as f32;
                scene.invert = dark;
                match &self.gesture {
                    Some(Gesture::Ink { points, tool, color, size, snap, .. }) if points.len() >= 2 => {
                        let flat: Vec<f64> = match snap {
                            Some(s) if !s.is_empty() => s.clone(),
                            _ => points.iter().flat_map(|p| [round2(p[0]), round2(p[1]), (p[2] * 1000.0).round() / 1000.0]).collect(),
                        };
                        let s = Stroke { id: "live".into(), tool: *tool, color: color.clone(), size: *size, points: flat, bbox: [0.0; 4], extra: dash_extra(st, *tool) };
                        let mut m = mesh_for_stroke(&s, false);
                        // Die Vorschau in Seitenkoordinaten wie die festen Striche.
                        m.verts.shrink_to_fit();
                        scene.live = Some(m);
                        scene.live_version += 1;
                    }
                    _ => {
                        if scene.live.is_some() {
                            scene.live = None;
                            scene.live_version += 1;
                        }
                    }
                }
            }
            r.paint(&painter, rect);
        }

        self.paint_overlays(ui, &painter, st, env, rect, v);
        self.paint_scrollbars(ui, &painter, st, rect, v, &p);
        self.context_menu(&resp, ui, st, env, rect);
        self.audio_popups(ui, st, env);

        // Mauszeiger je nach Werkzeug
        if hover_pos.is_some() && ui.ctx().layer_id_at(hover_pos.unwrap()) == Some(ui.layer_id()) {
            let icon = if self.pen_hover {
                egui::CursorIcon::Crosshair
            } else {
                match st.tool {
                    Tool::Pen | Tool::Highlighter => egui::CursorIcon::Crosshair,
                    Tool::Lasso | Tool::Shape | Tool::Fill => egui::CursorIcon::Crosshair,
                    Tool::Eraser => egui::CursorIcon::Cell,
                    Tool::Select => {
                        if hovered_el.is_some() {
                            egui::CursorIcon::Default
                        } else {
                            egui::CursorIcon::Text
                        }
                    }
                }
            };
            let icon = self.drag_cursor(st, rect, hover_pos.unwrap()).unwrap_or(icon);
            ui.ctx().set_cursor_icon(icon);
        }
    }

    /// Zeichnet eine Seite für den Druck (PDF-Export): immer hell, ohne Auswahl, Hover und
    /// Linienpapier, die Tinte als gewöhnliches Netz statt über den eigenen GPU-Renderer.
    /// `rect` ist die Zielfläche in Punkten, `v` bildet Seiten- auf diese Fläche ab.
    /// Liefert true, solange noch etwas nachgeladen wird (dann später noch einmal zeichnen).
    pub fn paint_print(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, doc: &mut Option<super::doc::Doc>, section: &str, rect: Rect, v: Viewport) -> bool {
        std::mem::swap(&mut st.doc, doc);
        let dark = std::mem::replace(&mut st.dark, false);
        let selection = std::mem::take(&mut st.selection);
        let strokes_sel = std::mem::take(&mut st.selected_strokes);
        let editing = st.editing_id.take();
        let pal = std::mem::replace(&mut env.pal, theme::Palette::light());

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        if let Some(pdf) = &mut self.pdf {
            pdf.begin_frame(ui.ctx());
        }
        let mut els = st.doc.as_ref().map(|d| d.page.elements.clone()).unwrap_or_default();
        els.sort_by(|a, b| a.z().partial_cmp(&b.z()).unwrap_or(std::cmp::Ordering::Equal));
        if self.print_ink_only {
            els.clear();
        }
        self.printing = true;
        for el in &els {
            self.paint_element(ui, &painter, st, env, rect, v, el, false, false, section);
        }
        self.printing = false;
        // Auf die Vorschaubilder der Videos warten.
        let mut busy = els.iter().any(|e| matches!(e, PageElement::Video(v) if self.videos.loading(section, &v.asset)));
        if let Some(pdf) = &mut self.pdf {
            pdf.end_frame();
            busy |= pdf.busy();
        }
        // Tinte zuoberst, wie auf dem Bildschirm.
        if let Some(d) = st.doc.as_ref().filter(|_| !self.print_skip_ink) {
            for s in d.strokes.iter().filter(|s| s.is_fill()).chain(d.strokes.iter().filter(|s| !s.is_fill())) {
                let m = mesh_for_stroke(s, true);
                if m.indices.is_empty() {
                    continue;
                }
                let mut mesh = egui::Mesh::default();
                mesh.indices = m.indices.clone();
                mesh.vertices = m
                    .verts
                    .iter()
                    .map(|vx| {
                        let (sx, sy) = v.to_screen(vx.x as f64, vx.y as f64);
                        egui::epaint::Vertex {
                            pos: pos2(rect.left() + sx as f32, rect.top() + sy as f32),
                            uv: egui::epaint::WHITE_UV,
                            color: Color32::from_rgba_unmultiplied(vx.rgba[0], vx.rgba[1], vx.rgba[2], vx.rgba[3]),
                        }
                    })
                    .collect();
                painter.add(egui::Shape::mesh(mesh));
            }
        }

        std::mem::swap(&mut st.doc, doc);
        st.dark = dark;
        st.selection = selection;
        st.selected_strokes = strokes_sel;
        st.editing_id = editing;
        env.pal = pal;
        busy
    }

    /// Belegter Bereich einer Seite (rasterize.ts: contentBounds), mit den zuletzt gezeichneten
    /// Texthöhen. Vorher einmal `paint_print` aufrufen, damit die Höhen stimmen.
    pub fn content_bounds(&self, doc: &super::doc::Doc) -> [f64; 4] {
        let mut b: Option<[f64; 4]> = None;
        let mut add = |r: [f64; 4]| {
            b = Some(match b {
                Some(o) => [o[0].min(r[0]), o[1].min(r[1]), o[2].max(r[2]), o[3].max(r[3])],
                None => r,
            });
        };
        for el in &doc.page.elements {
            add(self.el_rect(el));
        }
        for s in &doc.strokes {
            add(s.bbox);
        }
        b.unwrap_or([0.0, 0.0, 800.0, 600.0])
    }

    fn paint_background(&self, painter: &egui::Painter, rect: Rect, v: Viewport, bg: PageBackground, color: Color32) {
        if bg == PageBackground::Blank {
            return;
        }
        let z = v.zoom;
        let step = BG_TILE * z;
        // Erste Linie: Seiten-y = k*28 + 27 (1px-Linie am Ende jeder Kachel).
        let page_y0 = (-v.ty) / z;
        let page_y1 = page_y0 + rect.height() as f64 / z;
        let lw = (z as f32).max(0.6).min(1.0 * z as f32);
        match bg {
            PageBackground::Lines | PageBackground::Grid => {
                let k0 = ((page_y0 - 27.0) / BG_TILE).floor() as i64;
                let k1 = ((page_y1) / BG_TILE).ceil() as i64;
                for k in k0..=k1 {
                    let y = rect.top() + (v.ty + (k as f64 * BG_TILE + 27.0) * z) as f32;
                    painter.rect_filled(Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + lw)), 0.0, color);
                }
                if bg == PageBackground::Grid {
                    let page_x0 = (-v.tx) / z;
                    let page_x1 = page_x0 + rect.width() as f64 / z;
                    let k0 = ((page_x0 - 27.0) / BG_TILE).floor() as i64;
                    let k1 = (page_x1 / BG_TILE).ceil() as i64;
                    for k in k0..=k1 {
                        let x = rect.left() + (v.tx + (k as f64 * BG_TILE + 27.0) * z) as f32;
                        painter.rect_filled(Rect::from_min_max(pos2(x, rect.top()), pos2(x + lw, rect.bottom())), 0.0, color);
                    }
                }
            }
            PageBackground::Dots => {
                if step < 4.0 {
                    return;
                }
                let page_x0 = (-v.tx) / z;
                let page_x1 = page_x0 + rect.width() as f64 / z;
                let (kx0, kx1) = ((page_x0 / BG_TILE).floor() as i64, (page_x1 / BG_TILE).ceil() as i64);
                let (ky0, ky1) = ((page_y0 / BG_TILE).floor() as i64, (page_y1 / BG_TILE).ceil() as i64);
                let r = (1.25 * z as f32).max(0.5);
                for ky in ky0..=ky1 {
                    for kx in kx0..=kx1 {
                        let x = rect.left() + (v.tx + (kx as f64 * BG_TILE + 14.0) * z) as f32;
                        let y = rect.top() + (v.ty + (ky as f64 * BG_TILE + 14.0) * z) as f32;
                        painter.circle_filled(pos2(x, y), r, color);
                    }
                }
            }
            PageBackground::Blank => {}
        }
    }

    /// Geparstes Dokument eines Textes (nur bei Änderung neu geparst).
    fn rich_doc(&mut self, html: &str, id: &str) -> Arc<RichDoc> {
        let key = hash_of(&html);
        match self.texts.get(id) {
            Some(c) if c.key == key => c.doc.clone(),
            _ => {
                let d = Arc::new(richtext::parse_html(html));
                self.texts.insert(id.to_string(), TextCache { key, doc: d.clone() });
                d
            }
        }
    }

    /// Text setzen — mit der Schrift in Zoomgrösse (scharf), jedes Bild neu über den
    /// Galerie-Cache von egui. Eigene Galerien über Bilder hinweg aufzuheben ginge schief, sobald
    /// egui den Schriftatlas neu aufbaut (die Texturkoordinaten wären dann veraltet).
    #[allow(clippy::too_many_arguments)]
    fn lay(ui: &Ui, doc: &RichDoc, width: f32, dark: bool, base: f32, lh: f32, s: f32, text_color: Color32, link: Color32) -> richtext::Laid {
        let o = LayoutOpts { base: base * s, line_height: lh * s, width: width * s, text: text_color, link, map_color: map_content_color, dark, scale: s };
        ui.fonts_mut(|f| richtext::layout(f, doc, &o))
    }

    /// Text eines Blocks an `origin` (Bildschirm) zeichnen. Gesetzt ist er in Stufe `s`,
    /// `k` = Zoom / s gleicht den Rest aus.
    #[allow(clippy::too_many_arguments)]
    fn paint_laid(ui: &Ui, painter: &egui::Painter, laid: &richtext::Laid, origin: Pos2, zoom: f32, k: f32, base: f32, text_color: Color32, dark: bool) {
        for b in &laid.blocks {
            let pos = origin + vec2(b.x, b.y) * k;
            if let Some(tag) = &b.tag {
                if let Some(t) = super::ribbon::TAGS.iter().find(|t| t.id == tag) {
                    // ::before { left: 4px; top: 6px; 15×15 } relativ zum Block (vor dem Einzug von 26 px)
                    let c = pos + vec2(-26.0 + 4.0 + 7.5, 6.0 + 7.5) * zoom;
                    let tt = super::ribbon::TagDef { id: t.id, label: t.label, glyph: t.glyph, color: map_content_color(t.color, dark), key: None };
                    super::ribbon::tag_chip(ui, painter, c, 15.0 * zoom, &tt);
                }
            }
            if let Some(m) = &b.marker {
                let g = ui.fonts_mut(|f| f.layout_no_wrap(m.clone(), theme::body(base * zoom), text_color));
                let first_row_h = b.galley.rows.first().map(|r| r.size.y).unwrap_or(28.0) * k;
                let x = pos.x - 8.0 * zoom - g.size().x;
                painter.galley(pos2(x, pos.y + (first_row_h - g.size().y) / 2.0), g, text_color);
            }
            if (k - 1.0).abs() < 0.001 {
                painter.galley(pos, b.galley.clone(), text_color);
            } else {
                let mut shape = egui::Shape::Text(egui::epaint::TextShape::new(pos, b.galley.clone(), text_color));
                shape.scale(k);
                // `scale` skaliert auch die Position — wieder auf den Ursprung setzen.
                if let egui::Shape::Text(t) = &mut shape {
                    t.pos = pos;
                }
                painter.add(shape);
            }
        }
    }

    fn geo_of(laid: &richtext::Laid, origin: Pos2, k: f32) -> Geo {
        Geo { origin, k, blocks: laid.blocks.iter().map(|b| (vec2(b.x, b.y), b.galley.clone())).collect() }
    }

    /// Auswahl hinter dem Text, für das bearbeitete Ziel.
    fn paint_selection(&self, painter: &egui::Painter, key: &str, dark: bool) {
        let Some(ed) = &self.editor else { return };
        if geo_key(&ed.target) != key || !ed.has_selection() {
            return;
        }
        let Some(geo) = self.geos.get(key) else { return };
        let c = map_content_color(Color32::from_rgb(0xb4, 0xd5, 0xfe), dark);
        for r in geo.selection_rects(ed.anchor, ed.head) {
            painter.rect_filled(r, 0.0, c);
        }
    }

    /// Schreibmarke (blinkt wie in Chromium: 500 ms an, 500 ms aus) und laufende IME-Eingabe.
    fn paint_caret(&mut self, ui: &Ui, painter: &egui::Painter, key: &str, zoom: f32, text_color: Color32) {
        let now = ui.input(|i| i.time);
        let Some(ed) = &mut self.editor else { return };
        if geo_key(&ed.target) != key {
            return;
        }
        let Some(geo) = self.geos.get(key) else { return };
        let Some(r) = geo.caret_rect(ed.head) else { return };
        if ed.blink_epoch < 0.0 {
            ed.blink_epoch = now;
        }
        if let Some(pre) = &ed.preedit {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(pre.clone(), theme::body(ed.base * zoom), text_color));
            let at = pos2(r.left(), r.center().y - g.size().y / 2.0);
            let w = g.size().x;
            painter.rect_filled(Rect::from_min_size(at, g.size()), 0.0, ui.visuals().extreme_bg_color);
            painter.galley(at, g, text_color);
            painter.hline(at.x..=at.x + w, at.y + r.height().min(28.0 * zoom) - 2.0, EStroke::new(1.0, text_color));
        }
        let phase = (now - ed.blink_epoch) % 1.0;
        // Bildschirmposition für das Eingabefenster der IME
        ui.ctx().output_mut(|o| o.ime = Some(egui::output::IMEOutput { rect: r, cursor_rect: r, purpose: Default::default(), should_interrupt_composition: false }));
        if phase < 0.5 && !ed.has_selection() {
            let x = r.left().round() + 0.5;
            painter.vline(x, r.y_range(), EStroke::new(zoom.max(1.0), text_color));
        }
        if !ed.has_selection() {
            let wait = if phase < 0.5 { 0.5 - phase } else { 1.0 - phase };
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.01)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_element(&mut self, ui: &mut Ui, painter: &egui::Painter, st: &State, env: &mut Env, rect: Rect, v: Viewport, el: &PageElement, selected: bool, hovered: bool, section: &str) {
        let p = &env.pal;
        let dark = st.dark;
        let z = v.zoom as f32;
        let sx = |x: f64| rect.left() + (x * v.zoom + v.tx) as f32;
        let sy = |y: f64| rect.top() + (y * v.zoom + v.ty) as f32;
        let ink = |c: Color32| map_content_color(c, dark);
        let text_c = ink(Color32::from_rgb(0x20, 0x1e, 0x1d));
        match el {
            PageElement::Text(t) => {
                let ts = text_scale(z, self.zoom_settled);
                let k = z / ts;
                let doc = match self.editor.as_ref().filter(|e| e.target.el_id == t.id && e.target.cell.is_none()) {
                    Some(e) => Arc::new(e.doc.clone()),
                    None => self.rich_doc(&t.html, &t.id),
                };
                let laid = Self::lay(ui, &doc, (t.w - 10.0 - 2.0) as f32, dark, 16.0, 28.0, ts, text_c, ink(Color32::from_rgb(0xa3, 0x22, 0x0c)));
                let h = (laid.height / ts + 4.0 + 2.0).max(24.0 + 4.0 + 2.0) as f64;
                self.heights.insert(t.id.clone(), h);
                let r = Rect::from_min_size(pos2(sx(t.x), sy(t.y)), vec2((t.w * v.zoom) as f32, h as f32 * z));
                if !r.intersects(rect) {
                    return;
                }
                let editing = st.editing_id.as_deref() == Some(t.id.as_str());
                if selected || editing {
                    painter.rect_filled(r, 0.0, if dark { theme::mix_t(p.accent, 0.09) } else { Color32::from_rgba_unmultiplied(255, 255, 255, 153) });
                    rect_stroke_inside(painter, r, 1.0, p.accent);
                } else if hovered {
                    rect_stroke_inside(painter, r, 1.0, p.divider);
                }
                if hovered || editing {
                    // Griff oben (.text-block-handle)
                    let hr = Rect::from_min_max(pos2(r.left(), r.top() - 9.0 * z), pos2(r.right() - 14.0 * z, r.top()));
                    painter.rect_filled(hr, 0.0, p.accent.gamma_multiply(0.85));
                }
                let origin = r.min + vec2(6.0, 3.0) * z;
                self.geos.insert(t.id.clone(), Self::geo_of(&laid, origin, k));
                self.paint_selection(painter, &t.id, dark);
                Self::paint_laid(ui, painter, &laid, origin, z, k, 16.0, text_c, dark);
                if editing {
                    self.paint_caret(ui, painter, &t.id, z, text_c);
                }
            }
            PageElement::Shape(s) => {
                let o = pos2(sx(s.x), sy(s.y));
                let stroke = ink(theme::parse_css_color(&s.stroke).unwrap_or(Color32::BLACK));
                let fill = s.fill.as_deref().and_then(theme::parse_css_color).map(ink);
                let a = rot_of(&s.extra);
                paint_shape(painter, s.shape, o, s.w as f32, s.h as f32, z, stroke, fill, s.stroke_width as f32, s.flip_x.unwrap_or(false), s.flip_y.unwrap_or(false), a);
                if selected && st.selection.len() + st.selected_strokes.len() == 1 && s.shape.is_linear() {
                    for (x, y) in super::shapes::endpoints(s) {
                        let c = pos2(sx(x), sy(y));
                        painter.circle_filled(c, 7.0, Color32::WHITE);
                        painter.circle_stroke(c, 7.0, egui::Stroke::new(2.0, p.accent));
                    }
                } else if selected && st.selection.len() + st.selected_strokes.len() == 1 {
                    let r = Rect::from_min_size(o, vec2((s.w * v.zoom) as f32, (s.h * v.zoom) as f32));
                    if a == 0.0 {
                        dashed_rect(painter, r.expand(3.0), p.accent);
                    } else {
                        outline_rot(painter, r.expand(2.0), a, p.accent);
                    }
                    let hr = Rect::from_center_size(rot_about(r.right_bottom() + vec2(1.0, 1.0), r.center(), a), vec2(14.0, 14.0));
                    painter.rect_filled(hr.expand(2.0), 3.0, Color32::WHITE);
                    painter.rect_filled(hr, 2.0, p.accent);
                    paint_rotate_handle(painter, r, a, p.accent);
                }
            }
            PageElement::Table(t) => {
                let total_w: f64 = t.col_widths.iter().sum();
                let x0 = sx(t.x);
                let y0 = sy(t.y);
                if hovered || selected {
                    let hr = Rect::from_min_max(pos2(x0, y0 - 10.0 * z), pos2(x0 + (total_w * v.zoom) as f32, y0 - 1.0 * z));
                    painter.rect_filled(hr, 0.0, p.accent.gamma_multiply(0.85));
                }
                // Zeilenhöhe je nach Inhalt (mindestens 26 + 2*4 + 1)
                let mut y = y0;
                let border = theme::mix(Color32::from_rgb(0x20, 0x1e, 0x1d), 0.35, Color32::WHITE);
                let border = ink(border);
                let mut total_h = 0.0f64;
                let mut rows_laid = Vec::new();
                let ts = text_scale(z, self.zoom_settled);
                let k = z / ts;
                for (ri, row) in t.rows.iter().enumerate() {
                    let mut row_h: f64 = 26.0 + 8.0;
                    let mut cells = Vec::new();
                    for (ci, cell) in row.iter().enumerate() {
                        let w = t.col_widths.get(ci).copied().unwrap_or(DEFAULT_COL);
                        let key = format!("{}:{ri}:{ci}", t.id);
                        let doc = match self.editor.as_ref().filter(|e| e.target.el_id == t.id && e.target.cell == Some((ri, ci))) {
                            Some(e) => Arc::new(e.doc.clone()),
                            None => self.rich_doc(cell, &key),
                        };
                        let laid = Self::lay(ui, &doc, (w - 12.0 - 1.0) as f32, dark, 14.0, 20.0, ts, text_c, ink(Color32::from_rgb(0xa3, 0x22, 0x0c)));
                        row_h = row_h.max((laid.height / ts) as f64 + 8.0);
                        cells.push((key, laid));
                    }
                    total_h += row_h + 1.0;
                    rows_laid.push((row_h, cells));
                }
                self.heights.insert(t.id.clone(), total_h);
                let tr = Rect::from_min_size(pos2(x0, y0), vec2((total_w * v.zoom) as f32, (total_h * v.zoom) as f32));
                painter.rect_filled(tr.translate(vec2(0.0, 1.0)), 0.0, Color32::from_black_alpha(14));
                painter.rect_filled(tr, 0.0, p.paper);
                let mut cell_rects = Vec::new();
                let mut py = t.y;
                for (ri, (row_h, cells)) in rows_laid.into_iter().enumerate() {
                    let mut x = x0;
                    let mut px = t.x;
                    for (ci, (key, laid)) in cells.iter().enumerate() {
                        let w = t.col_widths.get(ci).copied().unwrap_or(DEFAULT_COL);
                        let cr = Rect::from_min_size(pos2(x, y), vec2((w * v.zoom) as f32, ((row_h + 1.0) * v.zoom) as f32));
                        painter.rect_stroke(cr, 0.0, EStroke::new(1.0, border), egui::StrokeKind::Middle);
                        let origin = cr.min + vec2(6.5, 4.5) * z;
                        self.geos.insert(key.clone(), Self::geo_of(laid, origin, k));
                        self.paint_selection(painter, key, dark);
                        Self::paint_laid(ui, painter, laid, origin, z, k, 14.0, text_c, dark);
                        self.paint_caret(ui, painter, key, z, text_c);
                        cell_rects.push((ri, ci, [px, py, px + w, py + row_h + 1.0]));
                        x = cr.right();
                        px += w;
                    }
                    y += ((row_h + 1.0) * v.zoom) as f32;
                    py += row_h + 1.0;
                }
                self.cells.insert(t.id.clone(), cell_rects);
                if selected {
                    rect_stroke_inside(painter, tr.expand(2.0), 1.0, p.accent);
                }
                if hovered || selected {
                    // .table-block-controls: „+ Zeile“ „− Zeile“ „+ Spalte“ „− Spalte“
                    let mut bx = x0;
                    let by = tr.bottom() + 3.0 * z;
                    let hp = ui.input(|i| i.pointer.hover_pos());
                    for (i, (label, tip)) in [("+ Zeile", "Zeile hinzufügen"), ("− Zeile", "Letzte Zeile entfernen"), ("+ Spalte", "Spalte hinzufügen"), ("− Spalte", "Letzte Spalte entfernen")].into_iter().enumerate() {
                        let tw = text_width(ui, label, theme::body(12.0 * z));
                        let br = Rect::from_min_size(pos2(bx, by), vec2(tw + 18.0 * z, 30.0 * z));
                        let hov = hp.map(|h| br.contains(h)).unwrap_or(false);
                        painter.rect_filled(br, 0.0, if hov { theme::mix(p.paper, 0.94, p.text) } else { p.paper });
                        rect_stroke_inside(painter, br, 1.0, if hov { p.text } else { p.divider });
                        text(ui, painter, br.center(), Align2::CENTER_CENTER, label, theme::body(12.0 * z), p.text);
                        if hov {
                            ui.interact(br, egui::Id::unique(("tblctl", &t.id, i)), Sense::hover()).tip(tip);
                        }
                        self.table_ctl.push((br, t.id.clone(), i as u8));
                        bx = br.right() + 4.0 * z;
                    }
                }
            }
            PageElement::Image(im) => {
                let r = Rect::from_min_size(pos2(sx(im.x), sy(im.y)), vec2((im.w * v.zoom) as f32, (im.h * v.zoom) as f32));
                let a = rot_of(&im.extra);
                let cull = if a != 0.0 { r.expand(r.width().max(r.height())) } else { r };
                if !cull.intersects(rect) {
                    return;
                }
                let single = st.selection.len() + st.selected_strokes.len() == 1;
                let tex = self.image_texture(ui, st, section, &im.asset);
                if a == 0.0 {
                    painter.rect_filled(r.translate(vec2(0.0, 1.0)), 0.0, Color32::from_black_alpha(14));
                }
                match tex {
                    Some(Some(t)) => paint_tex(painter, t.id(), r, a),
                    None => {
                        painter.rect_filled(r, 0.0, p.surface2);
                    }
                    Some(None) => {
                        painter.rect_filled(r, 0.0, p.surface2);
                        text(ui, painter, r.center(), Align2::CENTER_CENTER, "Bild nicht gefunden", theme::body(12.0), p.dim);
                    }
                }
                if selected {
                    outline_rot(painter, r, a, p.accent);
                } else if hovered {
                    outline_rot(painter, r, a, p.divider);
                }
                if hovered || selected {
                    let hr = Rect::from_center_size(rot_about(r.right_bottom(), r.center(), a), vec2(14.0, 14.0));
                    painter.rect_filled(hr.expand(2.0), 0.0, Color32::WHITE);
                    painter.rect_filled(hr, 0.0, p.accent);
                }
                if selected && single {
                    paint_rotate_handle(painter, r, a, p.accent);
                }
            }
            PageElement::Video(vd) => {
                let r = Rect::from_min_size(pos2(sx(vd.x), sy(vd.y)), vec2((vd.w * v.zoom) as f32, (vd.h * v.zoom) as f32));
                if !r.intersects(rect) {
                    return;
                }
                if let Some((icon, k)) = self.videos.paint(ui, painter, st, env, section, vd, r, z, hovered, self.printing, &self.audio_prefs) {
                    self.audio_volume_popup = Some((icon, k, ui.input(|i| i.time) + 0.5));
                }
                let accent = env.pal.accent;
                if selected {
                    outline_rot(painter, r, 0.0, accent);
                    let hr = Rect::from_center_size(r.right_bottom(), vec2(14.0, 14.0));
                    painter.rect_filled(hr.expand(2.0), 0.0, Color32::WHITE);
                    painter.rect_filled(hr, 0.0, accent);
                }
            }
            PageElement::Pdf(pd) => {
                let r = Rect::from_min_size(pos2(sx(pd.x), sy(pd.y)), vec2((pd.w * v.zoom) as f32, (pd.h * v.zoom) as f32));
                let a = rot_of(&pd.extra);
                let cull = if a != 0.0 { r.expand(r.width().max(r.height())) } else { r };
                let single = st.selection.len() + st.selected_strokes.len() == 1;
                // Gerastert wird nur in der Nähe des Sichtbaren (rootMargin 900px).
                if !cull.intersects(rect.expand2(vec2(0.0, 900.0))) {
                    return;
                }
                let pdf = self.pdf.get_or_insert_with(|| super::pdf::PdfPages::new(ui.ctx()));
                let key = super::pdf::Key { asset: format!("{section}\u{0}{}", pd.asset), page: pd.page };
                let (step, target) = super::pdf::target_px(pd.w, v.zoom, ui.ctx().pixels_per_point() as f64);
                let tex = pdf.texture(&key, || st.vault.asset_file(section, &pd.asset).ok(), step, target, st.dark);
                let failed = pdf.failed.contains(&key);
                if pdf.is_pending(&key) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                }
                if !cull.intersects(rect) {
                    return;
                }
                match (tex, failed) {
                    (Some(t), _) => paint_tex(painter, t.id(), r, a),
                    (None, true) => {
                        super::widgets::shadow_sm(painter, r, st.dark);
                        painter.rect_filled(r, 0.0, p.paper);
                        let msg = format!("PDF-Seite {} konnte nicht geladen werden.", pd.page);
                        let g = galley_wrapped(ui, &msg, theme::body(12.0 * z), p.dim, (r.width() - 16.0 * z).max(10.0));
                        // Zentriert umbrochen: die Galerie liegt schon um x = 0 herum.
                        let at = pos2(r.center().x, r.center().y - g.size().y / 2.0);
                        painter.galley(at, g, Color32::PLACEHOLDER);
                    }
                    (None, false) => {}
                }
                if selected {
                    outline_rot(painter, r, a, p.accent);
                } else if hovered {
                    outline_rot(painter, r, a, p.divider);
                }
                if hovered || selected {
                    let hr = Rect::from_center_size(rot_about(r.right_bottom(), r.center(), a), vec2(14.0, 14.0));
                    painter.rect_filled(hr.expand(2.0), 0.0, Color32::WHITE);
                    painter.rect_filled(hr, 0.0, p.accent);
                }
                if selected && single {
                    paint_rotate_handle(painter, r, a, p.accent);
                }
            }
            PageElement::File(f) => {
                let r = Rect::from_min_size(pos2(sx(f.x), sy(f.y)), vec2((250.0 * v.zoom) as f32, (52.0 * v.zoom) as f32));
                painter.rect_filled(r.translate(vec2(0.0, 1.0)), 0.0, Color32::from_black_alpha(14));
                painter.rect_filled(r, 0.0, p.paper);
                rect_stroke_inside(painter, r, 1.0, if selected { p.accent } else if hovered { p.text } else { p.divider });
                env.icons.paint(painter, "Paperclip", pos2(r.left() + 12.0 * z + 10.0 * z, r.center().y), 20.0 * z, p.accent);
                let g = galley_elided_raw(ui, &f.name, theme::semibold(13.0 * z), p.text, r.width() - 54.0 * z);
                put(painter, g, pos2(r.left() + 42.0 * z, r.center().y - 8.0 * z), Align2::LEFT_CENTER);
                text(ui, painter, pos2(r.left() + 42.0 * z, r.center().y + 9.0 * z), Align2::LEFT_CENTER, &format!("{} · {}", file_ext_label(&f.name), human_size(f.size)), theme::body(11.0 * z), p.dim);
            }
            PageElement::Audio(a) => {
                let r = Rect::from_min_size(pos2(sx(a.x), sy(a.y)), vec2((320.0 * v.zoom) as f32, (88.0 * v.zoom) as f32));
                if !r.intersects(rect) {
                    return;
                }
                super::widgets::shadow_sm(painter, r, st.dark);
                painter.rect_filled(r, 0.0, p.paper);
                rect_stroke_inside(painter, r, 1.0, if selected { p.accent } else if hovered { p.text } else { p.divider });
                env.icons.paint(painter, "Mic", pos2(r.left() + 21.0 * z, r.top() + 19.0 * z), 16.0 * z, p.accent);
                let date_format = if crate::i18n::lang() == crate::i18n::Lang::En { "%m/%d/%Y, %I:%M %p" } else { "%d.%m.%Y, %H:%M" };
                let created = chrono::DateTime::parse_from_rfc3339(&a.created).map(|d| d.with_timezone(&chrono::Local).format(date_format).to_string()).unwrap_or_default();
                let head = format!("{} · {} · {created}", crate::i18n::tr("Aufnahme"), fmt_duration(a.duration));
                let g = galley_elided_raw(ui, &head, theme::body(12.0 * z), p.dim, r.width() - 47.0 * z);
                put(painter, g, pos2(r.left() + 35.0 * z, r.top() + 19.0 * z), Align2::LEFT_CENTER);

                // Der Player (nachgebaut nach Chromiums <audio controls>).
                let l = audio_layout(r, z);
                let (pill_bg, track_c, fg) = if st.dark { (theme::hex(0x363637), theme::hex(0x5e5e5f), Color32::from_gray(235)) } else { (theme::hex(0xf1f3f4), theme::hex(0xc0c2c3), Color32::from_gray(20)) };
                painter.rect_filled(l.pill, l.pill.height() / 2.0, pill_bg);
                let key = format!("{section}/{}", a.asset);
                let (playing, pos, dur) = match &self.audio {
                    Some(pl) if pl.key == key => (pl.is_playing(), pl.position(), pl.duration),
                    _ => (false, 0.0, a.duration),
                };
                if playing {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    let w = 3.5 * z;
                    for dx in [-3.5 * z, 3.5 * z] {
                        painter.rect_filled(Rect::from_center_size(l.play + vec2(dx, 0.0), vec2(w, 12.0 * z)), 0.0, fg);
                    }
                } else {
                    let c = l.play;
                    painter.add(egui::Shape::convex_polygon(vec![c + vec2(-4.5 * z, -6.5 * z), c + vec2(-4.5 * z, 6.5 * z), c + vec2(6.0 * z, 0.0)], fg, EStroke::NONE));
                }
                // Dauer gerundet; die Position springt am Ende auf die Dauer.
                let shown = if pos >= dur - 0.5 { dur.round() } else { pos.floor() };
                text(ui, painter, l.time, Align2::LEFT_CENTER, &format!("{} / {}", clock(shown), clock(dur.round())), theme::body(13.0 * z), fg);
                let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
                if let Some(wave) = self.wave(ui, st, section, &a.asset, &key) {
                    // Wellenform statt Balken: gespielter Teil in Textfarbe.
                    let n = wave.len().max(1);
                    let step = l.track.width() / n as f32;
                    let h = 18.0 * z;
                    for (i, v) in wave.iter().enumerate() {
                        let x = l.track.left() + (i as f32 + 0.5) * step;
                        let bh = (v * h).max(2.0 * z);
                        let played = (i as f32 + 0.5) / n as f32 <= frac && pos > 0.0;
                        painter.rect_filled(Rect::from_center_size(pos2(x, l.track.center().y), vec2((step * 0.6).max(1.0), bh)), 1.0 * z, if played { fg } else { track_c });
                    }
                    if pos > 0.0 {
                        let x = l.track.left() + l.track.width() * frac;
                        painter.rect_filled(Rect::from_center_size(pos2(x, l.track.center().y), vec2(1.5 * z, h + 2.0 * z)), 0.0, fg);
                    }
                } else {
                    painter.rect_filled(l.track, 2.0 * z, track_c);
                    if dur > 0.0 && pos > 0.0 {
                        let x = l.track.left() + l.track.width() * frac;
                        painter.rect_filled(Rect::from_min_max(l.track.min, pos2(x, l.track.bottom())), 2.0 * z, fg);
                        painter.circle_filled(pos2(x, l.track.center().y), 5.0 * z, fg);
                    }
                }
                // Lautsprecher (Klick: stumm; darüber fahren: Regler) und Menü wie bei Chromium.
                let silent = self.audio_prefs.muted || self.audio_prefs.volume <= 0.0;
                env.icons.paint(painter, if silent { "VolumeX" } else { "Volume2" }, l.volume, 18.0 * z, fg);
                if let Some(h) = ui.input(|i| i.pointer.hover_pos()) {
                    if Rect::from_center_size(l.volume, vec2(28.0 * z, 28.0 * z)).contains(h) && ui.ctx().layer_id_at(h) == Some(ui.layer_id()) {
                        self.audio_volume_popup = Some((l.volume, z, ui.input(|i| i.time) + 0.5));
                    }
                }
                for dy in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(l.menu + vec2(0.0, dy * z), 1.8 * z, fg);
                }
            }
        }
    }

    /// Wellenform einer Aufnahme; beim ersten Mal im Hintergrund berechnet.
    fn wave(&mut self, ui: &Ui, st: &State, section: &str, asset: &str, key: &str) -> Option<Arc<Vec<f32>>> {
        let (tx, rx) = self.waves_rx.get_or_insert_with(std::sync::mpsc::channel);
        for (k, w) in rx.try_iter() {
            self.waves.insert(k, if w.is_empty() { None } else { Some(Arc::new(w)) });
        }
        if let Some(w) = self.waves.get(key) {
            return w.clone();
        }
        self.waves.insert(key.to_string(), None);
        if let Ok(path) = st.vault.asset_file(section, asset) {
            let (tx, key, ctx) = (tx.clone(), key.to_string(), ui.ctx().clone());
            std::thread::spawn(move || {
                let w = crate::audio::load_clip(&path).map(|c| crate::audio::waveform(c, 26)).unwrap_or_default();
                let _ = tx.send((key, w));
                ctx.request_repaint();
            });
        }
        None
    }

    /// Bilder werden im Hintergrund gelesen und dekodiert. `None` = noch unterwegs,
    /// `Some(None)` = nicht vorhanden oder unlesbar.
    fn image_texture(&mut self, ui: &Ui, st: &State, section: &str, asset: &str) -> Option<Option<egui::TextureHandle>> {
        if let Some(t) = self.images.get(asset) {
            return Some(t.clone());
        }
        if let Some(rx) = self.images_loading.get(asset) {
            let image = rx.try_recv().ok()?;
            self.images_loading.remove(asset);
            let tex = image.map(|ci| ui.ctx().load_texture(format!("asset-{asset}"), ci, egui::TextureOptions::LINEAR));
            self.images.insert(asset.to_string(), tex.clone());
            return Some(tex);
        }
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.images_loading.insert(asset.to_string(), rx);
            let (ctx, vault) = (ui.ctx().clone(), st.vault.shared());
            let (section, asset) = (section.to_string(), asset.to_string());
            std::thread::spawn(move || {
                let image = vault.read_asset(&section, &asset).ok().and_then(|bytes| {
                    let img = crate::assets::decode_image(&bytes, 2400)?;
                    // Grosse Bilder für die Anzeige verkleinern: spart Grafikspeicher.
                    let img = if img.width() > 2400 || img.height() > 2400 { img.thumbnail(2400, 2400) } else { img };
                    let rgba = img.to_rgba8();
                    let size = [rgba.width() as usize, rgba.height() as usize];
                    Some(egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
                });
                let _ = tx.send(image);
                ctx.request_repaint();
            });
        }
        None
    }

    /// Auswahlrahmen über mehreren Zielen oder Strichen (SelectionOverlay).
    fn selection_box(&self, st: &State) -> Option<[f64; 4]> {
        let doc = st.doc.as_ref()?;
        let multi = st.selection.len() + st.selected_strokes.len() > 1;
        if !multi && st.selected_strokes.is_empty() {
            return None;
        }
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut any = false;
        for el in doc.page.elements.iter().filter(|e| st.selection.iter().any(|s| s == e.id())) {
            let r = self.el_rect(el);
            b = [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])];
            any = true;
        }
        for s in doc.strokes.iter().filter(|s| st.selected_strokes.contains(&s.id)) {
            b = [b[0].min(s.bbox[0]), b[1].min(s.bbox[1]), b[2].max(s.bbox[2]), b[3].max(s.bbox[3])];
            any = true;
        }
        if !any {
            return None;
        }
        Some([b[0] - 8.0, b[1] - 8.0, b[2] + 8.0, b[3] + 8.0])
    }

    fn paint_overlays(&self, ui: &Ui, painter: &egui::Painter, st: &State, env: &Env, rect: Rect, v: Viewport) {
        let p = &env.pal;
        let to_s = |x: f64, y: f64| pos2(rect.left() + (x * v.zoom + v.tx) as f32, rect.top() + (y * v.zoom + v.ty) as f32);
        if let Some(b) = self.selection_box(st) {
            let r = Rect::from_two_pos(to_s(b[0], b[1]), to_s(b[2], b[3]));
            let st_ = EStroke::new(1.5, p.accent);
            let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            for w in pts.windows(2) {
                painter.extend(egui::Shape::dashed_line(&[w[0], w[1]], st_, 4.0, 3.0));
            }
            let hr = Rect::from_center_size(r.right_bottom(), vec2(16.0, 16.0));
            painter.rect_filled(hr, 3.0, Color32::WHITE);
            painter.rect_filled(hr.shrink(2.0), 2.0, p.accent);
            if st.selection.is_empty() {
                paint_rotate_handle(painter, r, 0.0, p.accent);
            }
        }
        match &self.gesture {
            Some(Gesture::ClickOrMarquee { start, moved: true, cur }) => {
                let r = Rect::from_two_pos(*start, *cur);
                painter.rect_filled(r, 0.0, theme::mix_t(p.accent, 0.10));
                rect_stroke_inside(painter, r, 1.0, p.accent);
            }
            Some(Gesture::Lasso(pts)) if pts.len() > 1 => {
                let sp: Vec<Pos2> = pts.iter().map(|q| to_s(q[0], q[1])).collect();
                // Füllung: als Fächer (Lasso ist meist grob konvex genug für die Vorschau).
                let st_ = EStroke::new(1.5, p.accent);
                painter.extend(egui::Shape::dashed_line(&sp, st_, 5.0, 4.0));
            }
            Some(Gesture::Shape { start, cur }) => {
                let (x0, y0) = (start.0.min(cur.0), start.1.min(cur.1));
                let (w, h) = ((cur.0 - start.0).abs(), (cur.1 - start.1).abs());
                let stroke = map_content_color(theme::parse_css_color(&st.shape_stroke).unwrap_or(Color32::BLACK), st.dark);
                let fill = st.shape_fill.as_deref().and_then(theme::parse_css_color).map(|c| map_content_color(c, st.dark));
                paint_shape(painter, st.shape_kind, to_s(x0, y0), w as f32, h as f32, v.zoom as f32, stroke, fill, st.shape_width as f32, cur.0 < start.0, cur.1 > start.1, 0.0);
            }
            _ => {}
        }
        let _ = ui;
    }

    fn bounds(&self, st: &State) -> (f64, f64) {
        let Some(doc) = &st.doc else { return (1400.0, 2000.0) };
        let mut w: f64 = 1400.0;
        let mut h: f64 = 2000.0;
        for el in &doc.page.elements {
            let r = self.el_rect(el);
            w = w.max(r[2] + 600.0);
            h = h.max(r[3] + 600.0);
        }
        for s in &doc.strokes {
            w = w.max(s.bbox[2] + 600.0);
            h = h.max(s.bbox[3] + 600.0);
        }
        (w, h)
    }

    fn scroll_geom(&self, st: &State, rect: Rect, v: Viewport) -> (Option<Rect>, Option<Rect>, f64, f64) {
        let (bw, bh) = self.bounds(st);
        let view_w = rect.width() as f64 / v.zoom;
        let view_h = rect.height() as f64 / v.zoom;
        let scroll_x = -v.tx / v.zoom;
        let scroll_y = -v.ty / v.zoom;
        let total_w = bw.max(view_w);
        let total_h = bh.max(view_h);
        let vt = Rect::from_min_max(pos2(rect.right() - 12.0, rect.top() + 4.0), pos2(rect.right() - 3.0, rect.bottom() - 4.0));
        let ht = Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - 12.0), pos2(rect.right() - 4.0, rect.bottom() - 3.0));
        let vthumb = (total_h > view_h + 1.0).then(|| {
            let frac = (view_h / total_h).clamp(0.04, 1.0) as f32;
            let pos = if total_h > view_h { (scroll_y / (total_h - view_h)).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let h = vt.height() * frac;
            Rect::from_min_size(pos2(vt.left(), vt.top() + pos * (vt.height() - h)), vec2(vt.width(), h))
        });
        let hthumb = (total_w > view_w + 1.0).then(|| {
            let frac = (view_w / total_w).clamp(0.04, 1.0) as f32;
            let pos = if total_w > view_w { (scroll_x / (total_w - view_w)).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let w = ht.width() * frac;
            Rect::from_min_size(pos2(ht.left() + pos * (ht.width() - w), ht.top()), vec2(w, ht.height()))
        });
        (vthumb, hthumb, total_w, total_h)
    }

    /// Schmale Leisten, die nur beim Blättern (oder mit dem Zeiger am Rand) sichtbar sind.
    fn paint_scrollbars(&self, ui: &Ui, painter: &egui::Painter, st: &State, rect: Rect, v: Viewport, p: &theme::Palette) {
        let (vt, ht, _, _) = self.scroll_geom(st, rect, v);
        let hover = ui.input(|i| i.pointer.hover_pos());
        let now = ui.input(|i| i.time);
        let id = egui::Id::unique("scrollbars-moved");
        let pos = (v.tx, v.ty, v.zoom);
        let moved = match ui.ctx().data(|d| d.get_temp::<((f64, f64, f64), f64)>(id)) {
            Some((last, at)) if last == pos => at,
            _ => {
                ui.ctx().data_mut(|d| d.insert_temp(id, (pos, now)));
                now
            }
        };
        let dragging = matches!(self.gesture, Some(Gesture::ScrollThumb { .. }));
        let idle = (now - moved) as f32;
        let recent = (1.0 - (idle - 0.9) / 0.4).clamp(0.0, 1.0);
        for (t, vertical) in [(vt, true), (ht, false)] {
            let Some(t) = t else { continue };
            let near = hover.is_some_and(|h| rect.contains(h) && if vertical { h.x > rect.right() - 24.0 } else { h.y > rect.bottom() - 24.0 });
            let alpha = if near || dragging { 1.0 } else { recent };
            if alpha <= 0.0 {
                continue;
            }
            let over = hover.is_some_and(|h| t.expand(2.0).contains(h));
            let w = if near || dragging { 8.0 } else { 4.0 };
            let bar = if vertical { Rect::from_min_max(pos2(t.right() - w, t.top()), t.max) } else { Rect::from_min_max(pos2(t.left(), t.bottom() - w), t.max) };
            painter.rect_filled(bar, 999.0, theme::mix_t(p.text, if over || dragging { 0.42 } else { 0.24 } * alpha));
        }
        if idle < 1.3 && (vt.is_some() || ht.is_some()) {
            // Erst zum Beginn des Ausblendens wieder zeichnen, dann laufend.
            if idle < 0.9 {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32(0.9 - idle));
            } else {
                ui.ctx().request_repaint();
            }
        }
    }

    fn zoom_at(st: &mut State, factor: f64, lx: f64, ly: f64) {
        let v = st.viewport;
        let zoom = (v.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let k = zoom / v.zoom;
        st.set_viewport(Viewport { zoom, tx: lx - (lx - v.tx) * k, ty: ly - (ly - v.ty) * k });
    }

    fn handle_keys_wheel(&mut self, ui: &Ui, st: &mut State, rect: Rect) {
        let (space, hover, scroll, zoom_delta, ctrl) = ui.input(|i| {
            (i.key_down(egui::Key::Space), i.pointer.hover_pos(), i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.ctrl || i.modifiers.command)
        });
        self.space_down = space && st.editing_id.is_none() && !ui.ctx().egui_wants_keyboard_input();
        if self.space_down && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Space, pressed: true, repeat: false, .. }))) {
            self.toggle_selected_video(ui, st);
        }
        let Some(h) = hover else { return };
        if !rect.contains(h) || ui.ctx().layer_id_at(h) != Some(ui.layer_id()) {
            return;
        }
        let (lx, ly) = ((h.x - rect.left()) as f64, (h.y - rect.top()) as f64);
        let pen_busy = self.gesture.is_some() && !matches!(self.gesture_device, Some(PenKind::Touch(_)));
        if zoom_delta != 1.0 && !pen_busy {
            Self::zoom_at(st, zoom_delta as f64, lx, ly);
            return;
        }
        if ctrl && scroll.y != 0.0 {
            Self::zoom_at(st, (scroll.y as f64 * 0.0016).exp(), lx, ly);
            return;
        }
        if scroll != egui::Vec2::ZERO {
            let v = st.viewport;
            st.set_viewport(Viewport { tx: v.tx + scroll.x as f64, ty: v.ty + scroll.y as f64, ..v });
        }
    }

    fn handle_input(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, pen: &[PenEvent]) {
        let layer = ui.layer_id();
        for e in pen {
            let local = e.pos - rect.min;
            let (px, py) = st.viewport.to_page(local.x as f64, local.y as f64);
            match e.phase {
                PenPhase::Hover => {
                    if !matches!(e.kind, PenKind::Touch(_)) {
                        self.pen_hover = matches!(e.kind, PenKind::Pen | PenKind::Eraser);
                    }
                    continue;
                }
                PenPhase::Down => {
                    let on_canvas = rect.contains(e.pos) && !self.blocked.is_some_and(|b| b.contains(e.pos)) && ui.ctx().layer_id_at(e.pos) == Some(layer) && env.popup_closed_this_frame == false;
                    if !on_canvas {
                        continue;
                    }
                    let touch = matches!(e.kind, PenKind::Touch(_));
                    let touch_gesture = matches!(self.gesture_device, Some(PenKind::Touch(_)));
                    if !touch && self.gesture.is_some() {
                        if !touch_gesture {
                            continue;
                        }
                        // Der Stift setzt auf, während ein Finger/Handballen schiebt oder zoomt: Der
                        // Stift gewinnt, die Berührungen sind Handballen.
                        self.cancel(st);
                        self.touches.clear();
                    }
                    if touch {
                        // Läuft ein Strich/Radierer/Lasso/Form, ist jede Berührung ein Handballen und
                        // darf die Geste nicht ersetzen (sonst wischt/zoomt die Seite mitten im Schreiben).
                        if self.gesture.is_some() && !touch_gesture {
                            continue;
                        }
                        // Ohne Touch-Geste kann kein Finger gültig aufliegen: Reste sind Geister.
                        if self.gesture.is_none() {
                            self.touches.clear();
                        }
                    }
                    self.down(ui, st, env, rect, e, px, py);
                }
                PenPhase::Move => {
                    if let PenKind::Touch(id) = e.kind {
                        if self.touches.contains_key(&id) {
                            self.touches.insert(id, e.pos);
                        }
                    }
                    if self.gesture.is_some() && self.device_matches(e.kind) {
                        self.moved(st, rect, e, px, py);
                    } else if let (Some(Gesture::Pinch { .. }), PenKind::Touch(_)) = (&self.gesture, e.kind) {
                        self.moved(st, rect, e, px, py);
                    }
                }
                PenPhase::Up | PenPhase::Cancel => {
                    if let PenKind::Touch(id) = e.kind {
                        self.touches.remove(&id);
                    }
                    if matches!(e.kind, PenKind::Pen | PenKind::Eraser) {
                        self.pen_active_until = e.time + PALM_GRACE;
                    }
                    if self.device_matches(e.kind) || matches!(self.gesture, Some(Gesture::Pinch { .. })) {
                        if e.phase == PenPhase::Cancel {
                            self.cancel(st);
                        } else {
                            self.finish(ui.ctx(), st, rect, e, px, py);
                        }
                    }
                }
            }
        }
    }

    fn device_matches(&self, k: PenKind) -> bool {
        match (self.gesture_device, k) {
            (Some(PenKind::Touch(_)), PenKind::Touch(_)) => true,
            (Some(PenKind::Pen), PenKind::Pen | PenKind::Eraser) | (Some(PenKind::Eraser), PenKind::Pen | PenKind::Eraser) => true,
            (Some(a), b) => a == b,
            (None, _) => false,
        }
    }

    fn start_ink(&mut self, st: &State, px: f64, py: f64, pressure: f64, time: f64) {
        let hl = st.tool == Tool::Highlighter;
        self.gesture = Some(Gesture::Ink {
            points: vec![[px, py, pressure]],
            tool: if hl { InkTool::Highlighter } else { InkTool::Pen },
            color: if hl { st.highlighter_color.clone() } else { st.pen_color.clone() },
            size: if hl { st.pen_size * 5.5 } else { st.pen_size },
            still: (time, [px, py]),
            snap: None,
            fit: None,
        });
    }

    fn begin_erase(&mut self, st: &mut State, px: f64, py: f64) {
        self.gesture = Some(Gesture::Erase);
        self.erase_last = None;
        self.erase_added.clear();
        self.erase_at(st, px, py);
    }

    fn erase_at(&mut self, st: &mut State, px: f64, py: f64) {
        let radius = 11.0 / st.viewport.zoom;
        if st.eraser_partial {
            // Den Weg seit der letzten Position in kleinen Schritten abfahren.
            let (lx, ly) = self.erase_last.unwrap_or((px, py));
            let dist = ((px - lx).powi(2) + (py - ly).powi(2)).sqrt();
            let steps = ((dist / (radius * 0.5)).ceil() as usize).clamp(1, 200);
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                self.cut_at(st, lx + (px - lx) * t, ly + (py - ly) * t, radius);
            }
            self.erase_last = Some((px, py));
            return;
        }
        let Some(doc) = &st.doc else { return };
        let hits: Vec<Arc<Stroke>> = doc.strokes.iter().filter(|s| !s.is_fill() && stroke_hits_point(s, px, py, radius)).cloned().collect();
        if hits.is_empty() {
            return;
        }
        self.erased.extend(hits.iter().cloned());
        st.apply_silently(&hits.into_iter().map(Op::DelStroke).collect::<Vec<_>>());
    }

    /// Teilradierer an einer Stelle: getroffene Striche durch ihre Reststücke ersetzen.
    fn cut_at(&mut self, st: &mut State, px: f64, py: f64, radius: f64) {
        let Some(doc) = &st.doc else { return };
        let mut ops = Vec::new();
        // Grobe Vorauswahl über den Rahmen; cut_stroke prüft genau (auch zwischen weit
        // auseinanderliegenden Punkten).
        let near = |s: &&Arc<Stroke>| {
            let pad = radius + s.size;
            let [x0, y0, x1, y1] = s.bbox;
            px >= x0 - pad && px <= x1 + pad && py >= y0 - pad && py <= y1 + pad
        };
        for s in doc.strokes.iter().filter(near).filter(|s| !s.is_fill()) {
            let Some(pieces) = super::doc::cut_stroke(s, px, py, radius) else { continue };
            ops.push(Op::DelStroke(s.clone()));
            // Ein Stück aus dieser Geste verschwindet wieder; sonst ist es ein ursprünglicher Strich.
            if let Some(i) = self.erase_added.iter().position(|a| Arc::ptr_eq(a, s)) {
                self.erase_added.remove(i);
            } else {
                self.erased.push(s.clone());
            }
            for flat in pieces {
                let bbox = super::doc::bbox_of(&flat);
                let piece = Arc::new(Stroke { id: super::doc::new_id(), tool: s.tool, color: s.color.clone(), size: s.size, points: flat, bbox, extra: s.extra.clone() });
                self.erase_added.push(piece.clone());
                ops.push(Op::AddStroke(piece));
            }
        }
        if !ops.is_empty() {
            st.apply_silently(&ops);
        }
    }

    /// Farbeimer: vorhandene Füllung umfärben oder entfernen, sonst die umschlossene Fläche füllen,
    /// sonst die angetippte Form.
    fn fill_at(&mut self, st: &mut State, rect: Rect, px: f64, py: f64) {
        let color = st.fill_color.clone();
        let Some(doc) = &st.doc else { return };
        let old = doc.strokes.iter().rev().find(|s| s.is_fill() && crate::ink::fill::contains(&s.points, px, py)).cloned();
        if let Some(old) = old {
            match color {
                None => st.commit(vec![Op::DelStroke(old)]),
                Some(c) if c != old.color => {
                    let new = Arc::new(Stroke { id: super::doc::new_id(), color: c, ..(*old).clone() });
                    st.commit(vec![Op::DelStroke(old), Op::AddStroke(new)]);
                }
                Some(_) => {}
            }
            return;
        }
        let v = st.viewport;
        let (x0, y0) = v.to_page(0.0, 0.0);
        let (x1, y1) = v.to_page(rect.width() as f64, rect.height() as f64);
        let shape = doc
            .page
            .elements
            .iter()
            .filter(|e| matches!(e, PageElement::Shape(s) if !s.shape.is_linear() && px >= s.x && px <= s.x + s.w && py >= s.y && py <= s.y + s.h))
            .max_by(|a, b| a.z().total_cmp(&b.z()))
            .cloned();
        let flooded = color.as_ref().map(|_| crate::ink::fill::flood(&doc.strokes, [x0, y0, x1, y1], (px, py), 1.0 / v.zoom));
        match flooded {
            Some(Ok(points)) if !points.is_empty() => {
                let bbox = bbox_of(&points);
                let mut extra = pn_core::types::Extra::default();
                extra.insert("fill".into(), true.into());
                let fill = Stroke { id: super::doc::new_id(), tool: InkTool::Pen, color: color.unwrap_or_default(), size: 0.1, points, bbox, extra };
                st.commit(vec![Op::AddStroke(Arc::new(fill))]);
            }
            _ => {
                if let Some(before @ PageElement::Shape(_)) = shape {
                    let mut after = before.clone();
                    if let PageElement::Shape(s) = &mut after {
                        s.fill = color;
                    }
                    st.commit(vec![Op::UpdEl { before, after }]);
                } else if matches!(flooded, Some(Err(crate::ink::fill::FillError::Open))) {
                    st.set_notice("Die Fläche ist nicht geschlossen oder nicht ganz zu sehen.", None);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn down(&mut self, ui: &Ui, st: &mut State, env: &mut Env, rect: Rect, e: &PenEvent, px: f64, py: f64) {
        let pressure = e.pressure as f64;
        // Auswahlrahmen und Griffe gehen allen Werkzeugen vor (auch dem Stift).
        if e.button == PenButton::Primary && !matches!(e.kind, PenKind::Touch(_)) {
            if self.overlay_down(st, rect, e, px, py) {
                self.gesture_device = Some(e.kind);
                return;
            }
        }
        match e.kind {
            PenKind::Pen | PenKind::Eraser => {
                self.pen_active_until = e.time + PALM_GRACE;
                self.gesture_device = Some(e.kind);
                st.editing_id = None;
                if st.tool == Tool::Eraser || e.kind == PenKind::Eraser {
                    self.begin_erase(st, px, py);
                } else if st.tool == Tool::Shape {
                    self.gesture = Some(Gesture::Shape { start: (px, py), cur: (px, py) });
                } else if st.tool == Tool::Fill {
                    self.fill_at(st, rect, px, py);
                } else if st.tool == Tool::Lasso {
                    self.gesture = Some(Gesture::Lasso(vec![[px, py]]));
                } else {
                    self.start_ink(st, px, py, pressure, e.time);
                }
            }
            PenKind::Touch(id) => {
                if e.time < self.pen_active_until {
                    return;
                }
                self.touches.insert(id, e.pos);
                if self.touches.len() == 1 {
                    self.touch_start = (e.time, e.pos);
                    self.gesture = Some(Gesture::Pan { last: e.pos });
                    self.gesture_device = Some(e.kind);
                } else if self.touches.len() == 2 {
                    let pts: Vec<Pos2> = self.touches.values().copied().collect();
                    let v = st.viewport;
                    self.gesture = Some(Gesture::Pinch {
                        start_dist: pts[0].distance(pts[1]).max(1.0),
                        start_zoom: v.zoom,
                        start_mid: pos2((pts[0].x + pts[1].x) / 2.0 - rect.left(), (pts[0].y + pts[1].y) / 2.0 - rect.top()),
                        start_tx: v.tx,
                        start_ty: v.ty,
                    });
                    self.gesture_device = Some(e.kind);
                }
            }
            PenKind::Mouse => {
                if e.button == PenButton::Middle || (e.button == PenButton::Primary && self.space_down) {
                    self.gesture = Some(Gesture::Pan { last: e.pos });
                    self.gesture_device = Some(e.kind);
                    return;
                }
                if e.button != PenButton::Primary {
                    return;
                }
                self.gesture_device = Some(e.kind);
                match st.tool {
                    Tool::Pen | Tool::Highlighter => {
                        st.editing_id = None;
                        self.start_ink(st, px, py, 0.5, e.time);
                    }
                    Tool::Eraser => {
                        self.begin_erase(st, px, py);
                    }
                    Tool::Fill => self.fill_at(st, rect, px, py),
                    Tool::Lasso => self.gesture = Some(Gesture::Lasso(vec![[px, py]])),
                    Tool::Shape => self.gesture = Some(Gesture::Shape { start: (px, py), cur: (px, py) }),
                    Tool::Select => self.select_down(ui, st, env, e, px, py),
                }
            }
        }
    }

    /// Mauszeiger für Verschieben und Grösse ändern: während einer Geste und über Griffen.
    fn drag_cursor(&self, st: &State, rect: Rect, pos: Pos2) -> Option<egui::CursorIcon> {
        use egui::CursorIcon as C;
        match &self.gesture {
            Some(Gesture::Move { .. }) | Some(Gesture::Pan { .. }) | Some(Gesture::Rotate { .. }) | Some(Gesture::RotateInk { .. }) | Some(Gesture::Endpoint { .. }) => return Some(C::Grabbing),
            Some(Gesture::Scale { .. }) | Some(Gesture::Resize { .. }) => return Some(C::ResizeNwSe),
            Some(Gesture::ColResize { .. }) | Some(Gesture::TextWidth { .. }) => return Some(C::ResizeHorizontal),
            Some(Gesture::ScrollThumb { .. }) => return Some(C::Default),
            Some(_) => return None,
            None => {}
        }
        if self.space_down {
            return Some(C::Grab);
        }
        let v = st.viewport;
        let to_s = |x: f64, y: f64| pos2(rect.left() + (x * v.zoom + v.tx) as f32, rect.top() + (y * v.zoom + v.ty) as f32);
        let (vt, ht, ..) = self.scroll_geom(st, rect, v);
        if vt.into_iter().chain(ht).any(|t| t.expand(2.0).contains(pos)) {
            return Some(C::Default);
        }
        let doc = st.doc.as_ref()?;
        if let Some(b) = self.selection_box(st) {
            let r = Rect::from_two_pos(to_s(b[0], b[1]), to_s(b[2], b[3]));
            if Rect::from_center_size(r.right_bottom(), vec2(24.0, 24.0)).contains(pos) {
                return Some(C::ResizeNwSe);
            }
            if st.selection.is_empty() && rot_handle_pos(r, 0.0).distance(pos) <= 12.0 {
                return Some(C::Grab);
            }
            if r.contains(pos) {
                return Some(C::Move);
            }
        }
        if st.selection.len() == 1 && st.selected_strokes.is_empty() {
            if let Some(el) = doc.element(&st.selection[0]) {
                let r = self.el_rect(el);
                if let PageElement::Shape(s) = el {
                    if s.shape.is_linear() && super::shapes::endpoints(s).iter().any(|&(x, y)| to_s(x, y).distance(pos) <= 12.0) {
                        return Some(C::Grab);
                    }
                }
                if matches!(el, PageElement::Image(_) | PageElement::Pdf(_) | PageElement::Video(_)) || matches!(el, PageElement::Shape(s) if !s.shape.is_linear()) {
                    let rs = Rect::from_two_pos(to_s(r[0], r[1]), to_s(r[2], r[3]));
                    let a = rotation_deg(el) as f32;
                    if Rect::from_center_size(rot_about(rs.right_bottom(), rs.center(), a), vec2(24.0, 24.0)).contains(pos) {
                        return Some(C::ResizeNwSe);
                    }
                    if can_rotate(el) && rot_handle_pos(rs, a).distance(pos) <= 12.0 {
                        return Some(C::Grab);
                    }
                }
            }
        }
        if st.tool != Tool::Select {
            return None;
        }
        for el in &doc.page.elements {
            match el {
                PageElement::Table(t) => {
                    let Some(cells) = self.cells.get(&t.id) else { continue };
                    for &(_, _, b) in cells.iter().filter(|c| c.0 == 0) {
                        let (a, bb) = (to_s(b[2], b[1]), to_s(b[2], b[3]));
                        if Rect::from_min_max(pos2(a.x - 3.0, a.y), pos2(a.x + 3.0, bb.y)).contains(pos) {
                            return Some(C::ResizeHorizontal);
                        }
                    }
                }
                PageElement::Text(_) => {
                    let r = self.el_rect(el);
                    let (a, b) = (to_s(r[2], r[1]), to_s(r[2], r[3]));
                    if Rect::from_min_max(pos2(a.x - 4.0, a.y), pos2(a.x + 5.0, b.y)).contains(pos) {
                        return Some(C::ResizeHorizontal);
                    }
                }
                _ => {}
            }
        }
        let (px, py) = v.to_page((pos.x - rect.left()) as f64, (pos.y - rect.top()) as f64);
        if let Some(el) = self.hit_element(doc, px, py) {
            let r = self.el_rect(&el);
            return match el {
                PageElement::Text(_) | PageElement::Table(_) => (py < r[1]).then_some(C::Grab),
                PageElement::Audio(_) => None,
                PageElement::Video(_) => Some(C::PointingHand),
                _ => Some(C::Grab),
            };
        }
        let radius = STROKE_PICK_RADIUS / v.zoom;
        if doc.strokes.iter().any(|s| stroke_hits_point(s, px, py, radius)) {
            return Some(C::Grab);
        }
        None
    }

    /// Griff der Auswahl oder eines einzelnen Elements getroffen?
    fn overlay_down(&mut self, st: &mut State, rect: Rect, e: &PenEvent, px: f64, py: f64) -> bool {
        let v = st.viewport;
        let to_s = |x: f64, y: f64| pos2(rect.left() + (x * v.zoom + v.tx) as f32, rect.top() + (y * v.zoom + v.ty) as f32);
        // Bildlaufleisten
        if e.kind == PenKind::Mouse {
            let (vt, ht, tw, th) = self.scroll_geom(st, rect, v);
            if let Some(t) = vt.filter(|t| t.expand(2.0).contains(e.pos)) {
                let _ = t;
                self.gesture = Some(Gesture::ScrollThumb { vertical: true, origin: e.pos, start: v.ty, total: th, track: rect.height() - 8.0 });
                return true;
            }
            if let Some(t) = ht.filter(|t| t.expand(2.0).contains(e.pos)) {
                let _ = t;
                self.gesture = Some(Gesture::ScrollThumb { vertical: false, origin: e.pos, start: v.tx, total: tw, track: rect.width() - 8.0 });
                return true;
            }
        }
        let Some(doc) = &st.doc else { return false };
        if let Some(b) = self.selection_box(st) {
            let r = Rect::from_two_pos(to_s(b[0], b[1]), to_s(b[2], b[3]));
            let els: Vec<PageElement> = doc.page.elements.iter().filter(|el| st.selection.iter().any(|s| s == el.id())).cloned().collect();
            let strokes: Vec<Arc<Stroke>> = doc.strokes.iter().filter(|s| st.selected_strokes.contains(&s.id)).cloned().collect();
            if Rect::from_center_size(r.right_bottom(), vec2(24.0, 24.0)).contains(e.pos) {
                let (ox, oy) = (b[0] + 8.0, b[1] + 8.0);
                self.gesture = Some(Gesture::Scale { origin: e.pos, ox, oy, w: (b[2] - b[0] - 16.0).max(1.0), h: (b[3] - b[1] - 16.0).max(1.0), els, strokes, k: 1.0 });
                return true;
            }
            if st.selection.is_empty() && rot_handle_pos(r, 0.0).distance(e.pos) <= 12.0 {
                let c = r.center();
                let start_ang = ((e.pos.y - c.y) as f64).atan2((e.pos.x - c.x) as f64);
                self.gesture = Some(Gesture::RotateInk { center: c, page_center: ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0), start_ang, strokes });
                return true;
            }
            if r.contains(e.pos) && e.kind == PenKind::Mouse {
                self.gesture = Some(Gesture::Move { origin: e.pos, els, strokes, dx: 0.0, dy: 0.0, click_edit: None });
                return true;
            }
        }
        if st.selection.len() == 1 && st.selected_strokes.is_empty() {
            if let Some(before @ PageElement::Shape(s)) = doc.element(&st.selection[0]) {
                if s.shape.is_linear() {
                    let ends = super::shapes::endpoints(s);
                    if let Some(which) = (0..2).find(|&i| to_s(ends[i].0, ends[i].1).distance(e.pos) <= 12.0) {
                        self.gesture = Some(Gesture::Endpoint { which, before: before.clone() });
                        return true;
                    }
                }
            }
        }
        // Einzelnes Element: Griffe
        if st.selection.len() == 1 && st.selected_strokes.is_empty() && e.kind == PenKind::Mouse {
            if let Some(el) = doc.element(&st.selection[0]).cloned() {
                let r = self.el_rect(&el);
                let rs = Rect::from_two_pos(to_s(r[0], r[1]), to_s(r[2], r[3]));
                let a = rotation_deg(&el) as f32;
                let br = rot_about(rs.right_bottom(), rs.center(), a);
                let resizable = match &el {
                    PageElement::Shape(s) => !s.shape.is_linear(),
                    PageElement::Image(_) | PageElement::Pdf(_) | PageElement::Video(_) => true,
                    _ => false,
                };
                if resizable && Rect::from_center_size(br, vec2(24.0, 24.0)).contains(e.pos) {
                    self.gesture = Some(Gesture::Resize { origin: e.pos, before: el });
                    return true;
                }
                if resizable && can_rotate(&el) && rot_handle_pos(rs, a).distance(e.pos) <= 12.0 {
                    let c = rs.center();
                    let ang = ((e.pos.y - c.y) as f64).atan2((e.pos.x - c.x) as f64);
                    self.gesture = Some(Gesture::Rotate { center: c, start_ang: ang, start_rot: a as f64, before: el });
                    return true;
                }
            }
        }
        // Tabelle: Spaltengrenzen in der ersten Zeile
        if e.kind == PenKind::Mouse && st.tool == Tool::Select {
            for el in &doc.page.elements {
                if let PageElement::Table(t) = el {
                    let Some(cells) = self.cells.get(&t.id) else { continue };
                    for &(r, c, b) in cells.iter().filter(|c| c.0 == 0) {
                        let _ = r;
                        let a = to_s(b[2], b[1]);
                        let bb = to_s(b[2], b[3]);
                        if Rect::from_min_max(pos2(a.x - 3.0, a.y), pos2(a.x + 3.0, bb.y)).contains(e.pos) {
                            st.selection = vec![t.id.clone()];
                            st.selected_strokes.clear();
                            self.gesture = Some(Gesture::ColResize { origin: e.pos, before: el.clone(), col: c });
                            return true;
                        }
                    }
                }
            }
        }
        // Textblock: rechter Rand ändert die Breite (bei Hover sichtbar)
        if e.kind == PenKind::Mouse && st.tool == Tool::Select {
            for el in &doc.page.elements {
                if let PageElement::Text(_) = el {
                    let r = self.el_rect(el);
                    let a = to_s(r[2], r[1]);
                    let b = to_s(r[2], r[3]);
                    if Rect::from_min_max(pos2(a.x - 4.0, a.y), pos2(a.x + 5.0, b.y)).contains(e.pos) {
                        st.selection = vec![el.id().to_string()];
                        st.selected_strokes.clear();
                        self.gesture = Some(Gesture::TextWidth { origin: e.pos, before: el.clone() });
                        return true;
                    }
                }
            }
        }
        let _ = (px, py);
        false
    }

    /// Klick in den Player eines Tonblocks: Abspielen/Pause oder Springen. true = erledigt.
    fn audio_click(&mut self, st: &mut State, a: &pn_core::types::AudioElement, at: Pos2) -> bool {
        let v = st.viewport;
        let z = v.zoom as f32;
        let Some(rect) = self.rect else { return false };
        let r = Rect::from_min_size(pos2(rect.left() + (a.x * v.zoom + v.tx) as f32, rect.top() + (a.y * v.zoom + v.ty) as f32), vec2(320.0 * z, 88.0 * z));
        let l = audio_layout(r, z);
        if !l.pill.contains(at) {
            return false;
        }
        let Some(section) = st.section_path() else { return true };
        if Rect::from_center_size(l.volume, vec2(28.0 * z, 28.0 * z)).contains(at) {
            self.audio_prefs.muted = !self.audio_prefs.muted;
            if !self.audio_prefs.muted && self.audio_prefs.volume <= 0.0 {
                self.audio_prefs.volume = 1.0;
            }
            self.apply_audio_prefs();
            return true;
        }
        if Rect::from_center_size(l.menu, vec2(28.0 * z, 28.0 * z)).contains(at) {
            let now = self.audio_menu.as_ref().map(|m| m.asset == a.asset).unwrap_or(false);
            self.audio_menu = if now {
                None
            } else {
                Some(AudioMenu { anchor: l.menu + vec2(14.0 * z, 16.0 * z), section: section.clone(), asset: a.asset.clone(), file_name: recording_name(a), speeds: false, opened_at: f64::NAN })
            };
            return true;
        }
        let key = format!("{section}/{}", a.asset);
        if self.audio.as_ref().map(|p| p.key != key).unwrap_or(true) {
            if let Some(old) = &mut self.audio {
                old.pause();
            }
            let path = match st.vault.asset_file(&section, &a.asset) {
                Ok(p) => p,
                Err(_) => return true,
            };
            match crate::audio::Player::open(key, &path) {
                Ok(p) => {
                    self.videos.pause();
                    self.audio = Some(p);
                    self.apply_audio_prefs();
                }
                Err(e) => {
                    st.set_notice(&format!("Die Aufnahme konnte nicht abgespielt werden: {e}"), None);
                    return true;
                }
            }
        }
        let pl = self.audio.as_mut().unwrap();
        let on_play = at.x < l.time.x;
        if at.x > l.track.right() + 6.0 * z {
            return true;
        }
        let on_track = at.x >= l.track.left() - 6.0 * z && at.x <= l.track.right() + 6.0 * z;
        if on_track {
            let f = ((at.x - l.track.left()) / l.track.width()).clamp(0.0, 1.0) as f64;
            pl.seek(f * pl.duration);
            if !pl.is_playing() {
                let _ = pl.play();
            }
        } else if on_play {
            if pl.is_playing() {
                pl.pause();
            } else if let Err(e) = pl.play() {
                st.set_notice(&format!("Die Aufnahme konnte nicht abgespielt werden: {e}"), None);
            }
        }
        true
    }

    /// Bildschirmfläche eines Videos.
    fn video_rect(&self, st: &State, v: &pn_core::types::VideoElement) -> Option<Rect> {
        let (rect, vp) = (self.rect?, st.viewport);
        Some(Rect::from_min_size(
            pos2(rect.left() + (v.x * vp.zoom + vp.tx) as f32, rect.top() + (v.y * vp.zoom + vp.ty) as f32),
            vec2((v.w * vp.zoom) as f32, (v.h * vp.zoom) as f32),
        ))
    }

    /// Klick in die Steuerleiste eines Videos. false = er galt dem Bild (abspielen, verschieben).
    fn video_click(&mut self, ctx: &egui::Context, st: &mut State, v: &pn_core::types::VideoElement, at: Pos2) -> bool {
        use super::videoblock::Hit;
        let Some(r) = self.video_rect(st, v) else { return false };
        let z = st.viewport.zoom as f32;
        match self.videos.hit(r, z, at) {
            Hit::Picture => return false,
            Hit::Toggle => self.video_toggle(ctx, st, v),
            Hit::Track => {
                if !self.videos.is_open(&v.id) {
                    self.video_toggle(ctx, st, v);
                } else {
                    self.videos.seek_at(&v.id, r, z, at);
                    self.gesture = Some(Gesture::VideoSeek { id: v.id.clone(), r, z });
                }
            }
            Hit::Volume => {
                self.audio_prefs.muted = !self.audio_prefs.muted;
                if !self.audio_prefs.muted && self.audio_prefs.volume <= 0.0 {
                    self.audio_prefs.volume = 1.0;
                }
                self.apply_audio_prefs();
            }
            Hit::Menu(anchor) => {
                let open = self.audio_menu.as_ref().is_some_and(|m| m.asset == v.asset);
                self.audio_menu = match st.section_path() {
                    Some(section) if !open => Some(AudioMenu { anchor, section, asset: v.asset.clone(), file_name: v.name.clone(), speeds: false, opened_at: f64::NAN }),
                    _ => None,
                };
            }
        }
        true
    }

    /// Abspielen oder anhalten; was die App nicht kann, öffnet das Programm des Systems.
    fn video_toggle(&mut self, ctx: &egui::Context, st: &State, v: &pn_core::types::VideoElement) {
        let Some(section) = st.section_path() else { return };
        if self.videos.toggle(ctx, st, &section, v) {
            if let Some(a) = &mut self.audio {
                a.pause();
            }
        } else {
            self.open_file = Some((v.asset.clone(), v.name.clone()));
        }
    }

    /// Leertaste: das einzelne ausgewählte Video abspielen oder anhalten.
    fn toggle_selected_video(&mut self, ui: &Ui, st: &State) {
        let [id] = st.selection.as_slice() else { return };
        if let Some(PageElement::Video(v)) = st.doc.as_ref().and_then(|d| d.element(id)).cloned() {
            self.video_toggle(ui.ctx(), st, &v);
        }
    }

    fn select_down(&mut self, ui: &Ui, st: &mut State, env: &mut Env, e: &PenEvent, px: f64, py: f64) {
        let _ = (ui, env);
        if let Some((_, id, action)) = self.table_ctl.iter().find(|c| c.0.contains(e.pos)).cloned() {
            self.table_action(st, &id, action);
            return;
        }
        let Some(doc) = &st.doc else { return };
        if let Some(el) = self.hit_element(doc, px, py) {
            // Der Player braucht seine eigenen Klicks (wählt den Block nicht aus).
            if let PageElement::Audio(a) = &el {
                if self.audio_click(st, a, e.pos) {
                    return;
                }
            }
            if let PageElement::Video(v) = &el {
                if self.video_click(ui.ctx(), st, v, e.pos) {
                    return;
                }
            }
            let Some(doc) = &st.doc else { return };
            let _ = doc;
            let id = el.id().to_string();
            // Textblock: Klick in den Text = schreiben; nur der Griff oben verschiebt.
            let r = self.el_rect(&el);
            let on_handle = matches!(el, PageElement::Text(_) | PageElement::Table(_)) && py < r[1];
            let is_text_body = matches!(el, PageElement::Text(_) | PageElement::Table(_)) && !on_handle;
            if !st.selection.contains(&id) {
                st.selection = vec![id.clone()];
                st.selected_strokes.clear();
            }
            if st.editing_id.as_deref() != Some(id.as_str()) {
                st.editing_id = None;
            }
            let ids: Vec<String> = if st.selection.len() > 1 && st.selection.contains(&id) { st.selection.clone() } else { vec![id.clone()] };
            let els: Vec<PageElement> = doc.page.elements.iter().filter(|x| ids.iter().any(|i| i == x.id())).cloned().collect();
            if is_text_body && self.text_down(ui, st, e, &el, px, py) {
                return;
            }
            // Doppelklick auf ein Bild, eine PDF-Seite oder eine Form: Textblock direkt darauf
            // setzen (Folien beschriften, Bilder kommentieren). Der neue Block liegt obenauf und
            // nimmt ab dann die Klicks an, das Bild darunter bleibt unberührt.
            if takes_overlay_text(&el) && e.kind == PenKind::Mouse {
                let now = ui.input(|i| i.time);
                let double = now - self.last_click.0 < 0.5 && self.last_click.1.distance(e.pos) < 5.0;
                if double {
                    self.last_click = (now, e.pos, 2);
                    st.selected_strokes.clear();
                    st.add_text_at(px, py - 14.0);
                    return;
                }
                self.last_click = (now, e.pos, 1);
            }
            if let PageElement::File(f) = &el {
                // Doppelklick öffnet die Anlage im Programm des Systems.
                let now = ui.input(|i| i.time);
                let double = now - self.last_click.0 < 0.5 && self.last_click.1.distance(e.pos) < 5.0;
                self.last_click = (now, e.pos, if double { 2 } else { 1 });
                if double {
                    // PDFs und Bilder öffnen neben der Seite, alles andere im Programm des Systems.
                    if super::splitview::previewable(&f.name) {
                        self.open_split = Some((f.asset.clone(), f.name.clone()));
                    } else {
                        self.open_file = Some((f.asset.clone(), f.name.clone()));
                    }
                    return;
                }
            }
            self.gesture = Some(Gesture::Move { origin: e.pos, els, strokes: vec![], dx: 0.0, dy: 0.0, click_edit: if is_text_body { Some(id) } else { None } });
            return;
        }
        // Strich direkt anklicken
        let radius = STROKE_PICK_RADIUS / st.viewport.zoom;
        if let Some(hit) = doc.strokes.iter().rev().find(|s| stroke_hits_point(s, px, py, radius)).cloned() {
            if !st.selected_strokes.contains(&hit.id) {
                st.selection.clear();
                st.selected_strokes = vec![hit.id.clone()];
            }
            let group = st.selected_strokes.contains(&hit.id) && st.selection.len() + st.selected_strokes.len() > 1;
            let els: Vec<PageElement> = if group { doc.page.elements.iter().filter(|x| st.selection.iter().any(|i| i == x.id())).cloned().collect() } else { vec![] };
            let strokes: Vec<Arc<Stroke>> = if group { doc.strokes.iter().filter(|s| st.selected_strokes.contains(&s.id)).cloned().collect() } else { vec![hit] };
            st.editing_id = None;
            self.gesture = Some(Gesture::Move { origin: e.pos, els, strokes, dx: 0.0, dy: 0.0, click_edit: None });
            return;
        }
        self.gesture = Some(Gesture::ClickOrMarquee { start: e.pos, moved: false, cur: e.pos });
    }

    fn moved(&mut self, st: &mut State, rect: Rect, e: &PenEvent, px: f64, py: f64) {
        let zoom = st.viewport.zoom;
        let mut erase = None;
        let mut marquee: Option<Rect> = None;
        match self.gesture.as_mut() {
            Some(Gesture::Ink { snap, fit: Some(f), .. }) => *snap = Some(f.apply(px, py)),
            Some(Gesture::Ink { points, still, snap, .. }) => {
                points.push([px, py, e.pressure as f64]);
                // Kleines Zittern zählt noch als Halten.
                if (px - still.1[0]).hypot(py - still.1[1]) > 3.0 / zoom {
                    *still = (e.time, [px, py]);
                    *snap = None;
                }
            }
            Some(Gesture::Erase) => erase = Some((px, py)),
            Some(Gesture::Lasso(pts)) => pts.push([px, py]),
            Some(Gesture::Shape { cur, .. }) => *cur = (px, py),
            Some(Gesture::VideoSeek { id, r, z }) => self.videos.seek_at(id, *r, *z, e.pos),
            Some(Gesture::Pan { last }) => {
                let d = e.pos - *last;
                *last = e.pos;
                let v = st.viewport;
                st.set_viewport(Viewport { tx: v.tx + d.x as f64, ty: v.ty + d.y as f64, ..v });
            }
            Some(Gesture::Pinch { start_dist, start_zoom, start_mid, start_tx, start_ty }) => {
                if self.touches.len() < 2 {
                    return;
                }
                let pts: Vec<Pos2> = self.touches.values().copied().collect();
                let dist = pts[0].distance(pts[1]).max(1.0);
                let mid = pos2((pts[0].x + pts[1].x) / 2.0 - rect.left(), (pts[0].y + pts[1].y) / 2.0 - rect.top());
                let z = ((dist / *start_dist) as f64 * *start_zoom).clamp(MIN_ZOOM, MAX_ZOOM);
                let ax = (start_mid.x as f64 - *start_tx) / *start_zoom;
                let ay = (start_mid.y as f64 - *start_ty) / *start_zoom;
                st.set_viewport(Viewport { zoom: z, tx: mid.x as f64 - ax * z, ty: mid.y as f64 - ay * z });
            }
            Some(Gesture::ClickOrMarquee { start, moved, cur }) => {
                *cur = e.pos;
                if !*moved && start.distance(e.pos) < MARQUEE_THRESHOLD {
                    return;
                }
                *moved = true;
                marquee = Some(Rect::from_two_pos(*start, e.pos));
            }
            Some(Gesture::Move { origin, els, strokes, dx, dy, click_edit }) => {
                let ndx = ((e.pos.x - origin.x) as f64) / zoom;
                let ndy = ((e.pos.y - origin.y) as f64) / zoom;
                if click_edit.is_some() && (e.pos - *origin).length() < 3.0 {
                    return;
                }
                *click_edit = None;
                *dx = ndx;
                *dy = ndy;
                let Some(doc) = st.doc.as_mut() else { return };
                for b in els.iter() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == b.id()) {
                        x.set_pos(b.x() + ndx, b.y() + ndy);
                    }
                }
                if !strokes.is_empty() {
                    for s in strokes.iter() {
                        if let Some(x) = doc.strokes.iter_mut().find(|x| x.id == s.id) {
                            *x = Arc::new(translate_stroke(s, ndx, ndy));
                        }
                    }
                    doc.ink_rev += 1;
                }
                st.touch();
            }
            Some(Gesture::Scale { origin, ox, oy, w, h, els, strokes, k }) => {
                let dx = ((e.pos.x - origin.x) as f64) / zoom;
                let dy = ((e.pos.y - origin.y) as f64) / zoom;
                *k = (1.0 + (dx * *w + dy * *h) / (*w * *w + *h * *h)).max(0.1);
                let Some(doc) = st.doc.as_mut() else { return };
                for b in els.iter() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == b.id()) {
                        *x = scaled_element(b, *ox, *oy, *k);
                    }
                }
                if !strokes.is_empty() {
                    for s in strokes.iter() {
                        if let Some(x) = doc.strokes.iter_mut().find(|x| x.id == s.id) {
                            *x = Arc::new(scaled_stroke(s, *ox, *oy, *k));
                        }
                    }
                    doc.ink_rev += 1;
                }
                st.touch();
            }
            Some(Gesture::Endpoint { which, before }) => {
                let PageElement::Shape(sh) = before else { return };
                let mut ends = super::shapes::endpoints(sh);
                let other = ends[1 - *which];
                let (mut x, mut y) = (px, py);
                // Fast waagrecht oder senkrecht rastet ein.
                let (dx, dy) = (x - other.0, y - other.1);
                if dy.abs() < dx.abs() * 0.05 {
                    y = other.1;
                } else if dx.abs() < dy.abs() * 0.05 {
                    x = other.0;
                }
                ends[*which] = (x, y);
                let after = PageElement::Shape(super::shapes::with_endpoints(sh, ends));
                if let Some(doc) = st.doc.as_mut() {
                    if let Some(el) = doc.page.elements.iter_mut().find(|el| el.id() == after.id()) {
                        *el = after;
                    }
                }
                st.touch();
            }
            Some(Gesture::RotateInk { center, page_center, start_ang, strokes }) => {
                let ang = ((e.pos.y - center.y) as f64).atan2((e.pos.x - center.x) as f64);
                let mut deg = (ang - *start_ang).to_degrees();
                let snap = (deg / 15.0).round() * 15.0;
                if (deg - snap).abs() < 3.0 {
                    deg = snap;
                }
                let Some(doc) = st.doc.as_mut() else { return };
                for s in strokes.iter() {
                    if let Some(x) = doc.strokes.iter_mut().find(|x| x.id == s.id) {
                        *x = Arc::new(super::doc::rotate_stroke(s, *page_center, deg));
                    }
                }
                doc.ink_rev += 1;
                st.touch();
            }
            Some(Gesture::Rotate { center, start_ang, start_rot, before }) => {
                let ang = ((e.pos.y - center.y) as f64).atan2((e.pos.x - center.x) as f64);
                let mut deg = *start_rot + (ang - *start_ang).to_degrees();
                deg = (deg + 180.0).rem_euclid(360.0) - 180.0;
                // Rastet bei Vielfachen von 15° ein (0°, 90° …).
                let snap = (deg / 15.0).round() * 15.0;
                if (deg - snap).abs() < 3.0 {
                    deg = snap;
                }
                let mut after = before.clone();
                set_rotation(&mut after, (deg * 10.0).round() / 10.0);
                if let Some(doc) = st.doc.as_mut() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == after.id()) {
                        *x = after;
                    }
                }
                st.touch();
            }
            Some(Gesture::Resize { origin, before }) => {
                let (dx0, dy0) = (((e.pos.x - origin.x) as f64) / zoom, ((e.pos.y - origin.y) as f64) / zoom);
                // Gedrehtes Element: die Mausbewegung in den Rahmen des Elements zurückrechnen.
                let ra = rotation_deg(before).to_radians();
                let (dx, dy) = (dx0 * ra.cos() + dy0 * ra.sin(), -dx0 * ra.sin() + dy0 * ra.cos());
                let mut after = before.clone();
                match &mut after {
                    PageElement::Shape(s) => {
                        s.w = (s.w + dx).round().max(MIN_SHAPE);
                        s.h = (s.h + dy).round().max(MIN_SHAPE);
                    }
                    PageElement::Image(im) => {
                        // Seitenverhältnis bleibt
                        let ratio = im.h / im.w.max(1.0);
                        im.w = (im.w + dx).max(40.0).round();
                        im.h = (im.w * ratio).round();
                    }
                    PageElement::Video(vd) => {
                        let ratio = vd.h / vd.w.max(1.0);
                        vd.w = (vd.w + dx).max(80.0).round();
                        vd.h = (vd.w * ratio).round();
                    }
                    PageElement::Pdf(pd) => {
                        let ratio = pd.h / pd.w.max(1.0);
                        pd.w = (pd.w + dx).max(80.0).round();
                        pd.h = (pd.w * ratio).round();
                    }
                    _ => {}
                }
                // Gedreht: die obere linke Ecke bleibt auf dem Bildschirm stehen.
                if ra != 0.0 {
                    if let (Some((bx, by, bw, bh)), Some((_, _, nw, nh))) = (el_xywh(before), el_xywh(&after)) {
                        let rot = |vx: f64, vy: f64| (vx * ra.cos() - vy * ra.sin(), vx * ra.sin() + vy * ra.cos());
                        let (ox, oy) = rot(-bw / 2.0, -bh / 2.0);
                        let (p0x, p0y) = (bx + bw / 2.0 + ox, by + bh / 2.0 + oy);
                        let (cx, cy) = rot(nw / 2.0, nh / 2.0);
                        set_el_xy(&mut after, p0x + cx - nw / 2.0, p0y + cy - nh / 2.0);
                    }
                }
                if let Some(doc) = st.doc.as_mut() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == after.id()) {
                        *x = after;
                    }
                }
                st.touch();
            }
            Some(Gesture::TextWidth { origin, before }) => {
                let dx = ((e.pos.x - origin.x) as f64) / zoom;
                let mut after = before.clone();
                if let PageElement::Text(t) = &mut after {
                    t.w = (t.w + dx).round().max(80.0);
                }
                if let Some(doc) = st.doc.as_mut() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == after.id()) {
                        *x = after;
                    }
                }
                st.touch();
            }
            Some(Gesture::ColResize { origin, before, col }) => {
                let dx = ((e.pos.x - origin.x) as f64) / zoom;
                let mut after = before.clone();
                if let PageElement::Table(t) = &mut after {
                    if let Some(w) = t.col_widths.get_mut(*col) {
                        *w = (*w + dx).max(MIN_COL).round();
                    }
                }
                if let Some(doc) = st.doc.as_mut() {
                    if let Some(x) = doc.page.elements.iter_mut().find(|x| x.id() == after.id()) {
                        *x = after;
                    }
                }
                st.touch();
            }
            Some(Gesture::TextSelect { origin, moved }) => {
                if !*moved && origin.distance(e.pos) < 3.0 {
                    return;
                }
                *moved = true;
                if let Some(ed) = &mut self.editor {
                    if let Some(geo) = self.geos.get(&geo_key(&ed.target)) {
                        let p = geo.hit(e.pos);
                        ed.head = p;
                        ed.typing = None;
                    }
                }
            }
            Some(Gesture::ScrollThumb { vertical, origin, start, total, track }) => {
                let v = st.viewport;
                if *vertical {
                    let delta_page = ((e.pos.y - origin.y) / *track) as f64 * *total;
                    st.set_viewport(Viewport { ty: *start - delta_page * v.zoom, ..v });
                } else {
                    let delta_page = ((e.pos.x - origin.x) / *track) as f64 * *total;
                    st.set_viewport(Viewport { tx: *start - delta_page * v.zoom, ..v });
                }
            }
            None => {}
        }
        if let Some((x, y)) = erase {
            self.erase_at(st, x, y);
        }
        if let Some(r) = marquee {
            let v = st.viewport;
            let (x0, y0) = v.to_page((r.left() - rect.left()) as f64, (r.top() - rect.top()) as f64);
            let (x1, y1) = v.to_page((r.right() - rect.left()) as f64, (r.bottom() - rect.top()) as f64);
            if let Some(doc) = &st.doc {
                let contains = |b: [f64; 4]| b[0] >= x0 && b[1] >= y0 && b[2] <= x1 && b[3] <= y1;
                st.selection = doc.page.elements.iter().filter(|el| contains(self.el_rect(el))).map(|el| el.id().to_string()).collect();
                st.selected_strokes = doc.strokes.iter().filter(|s| contains(s.bbox)).map(|s| s.id.clone()).collect();
            }
        }
    }

    fn cancel(&mut self, st: &mut State) {
        // Laufendes Verschieben zurücknehmen
        if let Some(Gesture::Move { els, strokes, .. }) = &self.gesture {
            let ops: Vec<Op> = els.iter().map(|b| Op::UpdEl { before: b.clone(), after: b.clone() }).chain(strokes.iter().map(|s| Op::UpdStroke { before: s.clone(), after: s.clone() })).collect();
            st.apply_silently(&ops);
        }
        if let Some(Gesture::RotateInk { strokes, .. }) = &self.gesture {
            let ops: Vec<Op> = strokes.iter().map(|s| Op::UpdStroke { before: s.clone(), after: s.clone() }).collect();
            st.apply_silently(&ops);
        }
        if !self.erased.is_empty() || !self.erase_added.is_empty() {
            let back: Vec<Op> = self.erase_added.drain(..).map(Op::DelStroke).chain(self.erased.drain(..).map(Op::AddStroke)).collect();
            st.apply_silently(&back);
        }
        self.gesture = None;
        self.gesture_device = None;
    }

    fn finish(&mut self, ctx: &egui::Context, st: &mut State, rect: Rect, e: &PenEvent, px: f64, py: f64) {
        let g = self.gesture.take();
        self.gesture_device = None;
        let _ = rect;
        match g {
            Some(Gesture::Ink { points, tool, color, size, still, snap, fit }) => {
                if points.len() < 2 {
                    return;
                }
                let flat: Vec<f64> = points.iter().flat_map(|p| [round2(p[0]), round2(p[1]), (p[2] * 1000.0).round() / 1000.0]).collect();
                let bbox = bbox_of(&flat);
                let extra = dash_extra(st, tool);
                let rough = Arc::new(Stroke { id: super::doc::new_id(), tool, color: color.clone(), size, points: flat, bbox, extra: extra.clone() });
                st.commit(vec![Op::AddStroke(rough.clone())]);
                // Gehalten und als Form erkannt: als eigener Schritt ersetzen, damit Strg+Z
                // zum Rohstrich zurückführt.
                if st.shape_recognition && (fit.is_some() || e.time - still.0 >= SHAPE_HOLD) {
                    let shape = snap.filter(|s| !s.is_empty()).or_else(|| recognized_ink(&points));
                    if let Some(flat) = shape {
                        let bbox = bbox_of(&flat);
                        let clean = Arc::new(Stroke { id: super::doc::new_id(), tool, color, size, points: flat, bbox, extra });
                        st.commit(vec![Op::DelStroke(rough), Op::AddStroke(clean)]);
                    }
                }
            }
            Some(Gesture::Erase) => {
                if !self.erased.is_empty() || !self.erase_added.is_empty() {
                    let ops: Vec<Op> = self.erased.drain(..).map(Op::DelStroke).chain(self.erase_added.drain(..).map(Op::AddStroke)).collect();
                    // Vor grossem Radieren den Stand davor in den Verlauf legen.
                    let before = st.doc.as_ref().filter(|_| super::doc::loses_much(&ops)).map(|d| {
                        let mut d = d.clone();
                        d.apply(&ops.iter().rev().map(super::doc::Op::invert).collect::<Vec<_>>());
                        d.to_page()
                    });
                    // Schon entfernt: nur den Undo-Eintrag anlegen.
                    st.push_undo(ops);
                    if let Some(page) = before {
                        st.keep_version(&page);
                    }
                }
            }
            Some(Gesture::TextSelect { moved, .. }) => {
                if !moved {
                    if let Some(l) = self.link_at(e.pos) {
                        self.follow_link = Some(l);
                    }
                }
            }
            Some(Gesture::ClickOrMarquee { moved, .. }) => {
                if !moved {
                    st.selection.clear();
                    st.selected_strokes.clear();
                    st.add_text_at(px, py - 14.0);
                }
            }
            Some(Gesture::Shape { start, .. }) => {
                let (sx, sy) = start;
                let (x, y, w, h) = if (px - sx).abs() < MIN_SHAPE && (py - sy).abs() < MIN_SHAPE {
                    (sx, sy, 220.0, 140.0)
                } else {
                    (sx.min(px), sy.min(py), (px - sx).abs(), (py - sy).abs())
                };
                let el = PageElement::Shape(ShapeElement {
                    id: super::doc::new_id(),
                    x: x.round(),
                    y: y.round(),
                    w: w.round().max(1.0),
                    h: h.round().max(1.0),
                    z: st.top_z(),
                    shape: st.shape_kind,
                    stroke: st.shape_stroke.clone(),
                    fill: st.shape_fill.clone(),
                    stroke_width: st.shape_width,
                    flip_x: if st.shape_kind.is_linear() { Some(px < sx) } else { None },
                    flip_y: if st.shape_kind.is_linear() { Some(py > sy) } else { None },
                    extra: Default::default(),
                });
                st.add_elements(vec![el]);
                st.set_tool(Tool::Select);
            }
            Some(Gesture::Lasso(pts)) => {
                if pts.len() > 2 {
                    if let Some(doc) = &st.doc {
                        st.selected_strokes = doc.strokes.iter().filter(|s| s.points.chunks_exact(3).any(|c| point_in_polygon(c[0], c[1], &pts))).map(|s| s.id.clone()).collect();
                        st.selection = doc
                            .page
                            .elements
                            .iter()
                            .filter(|el| {
                                let r = self.el_rect(el);
                                point_in_polygon((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0, &pts)
                            })
                            .map(|el| el.id().to_string())
                            .collect();
                    }
                }
            }
            Some(Gesture::Move { els, strokes, dx, dy, click_edit, .. }) => {
                if let Some(id) = click_edit {
                    // Reiner Klick auf einen Textblock: hinein und schreiben.
                    st.editing_id = Some(id);
                    return;
                }
                if dx == 0.0 && dy == 0.0 {
                    // Klick auf ein Video, ohne zu ziehen: abspielen oder anhalten.
                    let hit = st.doc.as_ref().and_then(|d| self.hit_element(d, px, py)).filter(|el| els.iter().any(|b| b.id() == el.id()));
                    if let Some(PageElement::Video(v)) = hit {
                        if !self.video_click(ctx, st, &v, e.pos) {
                            self.video_toggle(ctx, st, &v);
                        }
                        self.gesture = None;
                    }
                    return;
                }
                let Some(doc) = &st.doc else { return };
                let mut ops = Vec::new();
                for b in &els {
                    if let Some(a) = doc.element(b.id()) {
                        ops.push(Op::UpdEl { before: b.clone(), after: a.clone() });
                    }
                }
                for s in &strokes {
                    if let Some(a) = doc.stroke(&s.id) {
                        ops.push(Op::UpdStroke { before: s.clone(), after: a.clone() });
                    }
                }
                st.push_undo(ops);
            }
            Some(Gesture::Scale { els, strokes, k, .. }) => {
                if k == 1.0 {
                    return;
                }
                let Some(doc) = &st.doc else { return };
                let mut ops = Vec::new();
                for b in &els {
                    if let Some(a) = doc.element(b.id()) {
                        ops.push(Op::UpdEl { before: b.clone(), after: a.clone() });
                    }
                }
                for s in &strokes {
                    if let Some(a) = doc.stroke(&s.id) {
                        ops.push(Op::UpdStroke { before: s.clone(), after: a.clone() });
                    }
                }
                st.push_undo(ops);
            }
            Some(Gesture::RotateInk { strokes, .. }) => {
                let Some(doc) = &st.doc else { return };
                let ops: Vec<Op> = strokes.iter().filter_map(|s| doc.stroke(&s.id).filter(|a| a.points != s.points).map(|a| Op::UpdStroke { before: s.clone(), after: a.clone() })).collect();
                st.push_undo(ops);
            }
            Some(Gesture::Endpoint { before, .. }) | Some(Gesture::Resize { before, .. }) | Some(Gesture::Rotate { before, .. }) | Some(Gesture::TextWidth { before, .. }) | Some(Gesture::ColResize { before, .. }) => {
                let Some(doc) = &st.doc else { return };
                if let Some(a) = doc.element(before.id()).cloned() {
                    if a != before {
                        st.push_undo(vec![Op::UpdEl { before, after: a }]);
                    }
                }
            }
            Some(Gesture::Pan { .. }) => {
                // Kurzes Tippen mit dem Finger; zweimal kurz hintereinander auf einem Bild, einer
                // PDF-Seite oder einer Form setzt dort einen Textblock (wie der Doppelklick).
                let tap = matches!(e.kind, PenKind::Touch(_)) && e.time - self.touch_start.0 < 0.35 && e.pos.distance(self.touch_start.1) < 12.0;
                if tap && st.tool == Tool::Fill {
                    self.fill_at(st, rect, px, py);
                }
                let video = if tap && st.tool != Tool::Fill {
                    st.doc.as_ref().and_then(|d| self.hit_element(d, px, py)).and_then(|el| if let PageElement::Video(v) = el { Some(v) } else { None })
                } else {
                    None
                };
                if let Some(v) = video {
                    if !self.video_click(ctx, st, &v, e.pos) {
                        self.video_toggle(ctx, st, &v);
                    }
                    // Der Finger ist schon weg: kein Ziehen auf der Zeitleiste.
                    self.gesture = None;
                } else if tap {
                    let double = e.time - self.last_tap.0 < 0.5 && e.pos.distance(self.last_tap.1) < 30.0;
                    if double {
                        self.last_tap = (0.0, Pos2::ZERO);
                        let hit = st.doc.as_ref().and_then(|d| self.hit_element(d, px, py));
                        if hit.map(|el| takes_overlay_text(&el)).unwrap_or(false) {
                            st.selected_strokes.clear();
                            st.add_text_at(px, py - 14.0);
                        }
                    } else {
                        self.last_tap = (e.time, e.pos);
                    }
                }
            }
            Some(Gesture::Pinch { .. }) | Some(Gesture::ScrollThumb { .. }) | Some(Gesture::VideoSeek { .. }) | None => {}
        }
        let _ = e;
    }

    /// Knöpfe unter einer Tabelle: 0 + Zeile, 1 − Zeile, 2 + Spalte, 3 − Spalte.
    fn table_action(&mut self, st: &mut State, id: &str, action: u8) {
        // Eine offene Zelle erst abschliessen, sonst schriebe der Editor die alte Tabelle zurück.
        if self.editor.as_ref().map(|e| e.target.el_id == id).unwrap_or(false) {
            self.end_edit(st);
        }
        let Some(PageElement::Table(t)) = st.doc.as_ref().and_then(|d| d.element(id)).cloned() else { return };
        let mut n = t.clone();
        let cols = t.col_widths.len();
        match action {
            0 => n.rows.push(vec![String::new(); cols]),
            1 if t.rows.len() > 1 => {
                n.rows.pop();
            }
            2 => {
                for r in &mut n.rows {
                    r.push(String::new());
                }
                n.col_widths.push(DEFAULT_COL);
            }
            3 if cols > 1 => {
                for r in &mut n.rows {
                    r.pop();
                }
                n.col_widths.pop();
            }
            _ => return,
        }
        st.selection = vec![id.to_string()];
        st.commit(vec![Op::UpdEl { before: PageElement::Table(t), after: PageElement::Table(n) }]);
    }

    fn apply_audio_prefs(&mut self) {
        let p = &self.audio_prefs;
        if let Some(pl) = &mut self.audio {
            pl.set_volume(p.volume, p.muted);
            pl.set_speed(p.speed);
        }
        self.videos.apply(&self.audio_prefs);
    }

    /// Lautstärkeregler und ⋮-Menü des Players (über der Seite).
    fn audio_popups(&mut self, ui: &Ui, st: &mut State, env: &mut Env) {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let p = env.pal.clone();
        let (bg, fg, track) = if st.dark { (theme::hex(0x363637), Color32::from_gray(235), theme::hex(0x5e5e5f)) } else { (Color32::WHITE, Color32::from_gray(20), theme::hex(0xc0c2c3)) };

        if let Some((icon, z, until)) = self.audio_volume_popup {
            // Senkrechter Regler über dem Lautsprecher, solange die Maus auf Symbol oder Regler ist
            // (oder ihn gerade zieht). Die Fläche reicht bis zum Symbol, damit es keine Lücke gibt.
            let r = Rect::from_min_size(pos2(icon.x - 15.0 * z, icon.y - 118.0 * z), vec2(30.0 * z, 104.0 * z));
            let hit = r.with_max_y(icon.y);
            let (over, dragging) = ui.input(|i| (i.pointer.hover_pos().is_some_and(|h| hit.contains(h)), i.pointer.primary_down() && i.pointer.press_origin().is_some_and(|o| hit.contains(o))));
            let until = if over || dragging { until.max(now + 0.3) } else { until };
            if now >= until {
                self.audio_volume_popup = None;
                ctx.request_repaint();
            } else {
                self.audio_volume_popup = Some((icon, z, until));
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                let mut set = None;
                egui::Area::new(egui::Id::unique("audio-volume")).order(egui::Order::Foreground).fixed_pos(r.min).show(&ctx, |ui| {
                    let (_, resp) = ui.allocate_exact_size(hit.size(), Sense::click_and_drag());
                    let painter = ui.painter();
                    super::widgets::shadow_sm(painter, r, st.dark);
                    painter.rect_filled(r, 15.0 * z, bg);
                    let t = Rect::from_center_size(r.center(), vec2(4.0 * z, r.height() - 24.0 * z));
                    painter.rect_filled(t, 2.0 * z, track);
                    let vol = if self.audio_prefs.muted { 0.0 } else { self.audio_prefs.volume };
                    let y = t.bottom() - t.height() * vol;
                    painter.rect_filled(Rect::from_min_max(pos2(t.left(), y), t.right_bottom()), 2.0 * z, fg);
                    painter.circle_filled(pos2(t.center().x, y), 6.0 * z, fg);
                    if let Some(pp) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.clicked()) {
                        set = Some(((t.bottom() - pp.y) / t.height()).clamp(0.0, 1.0));
                    }
                });
                if let Some(v) = set {
                    self.audio_prefs.volume = v;
                    self.audio_prefs.muted = v <= 0.0;
                    self.apply_audio_prefs();
                }
            }
        }

        let Some(menu) = &mut self.audio_menu else { return };
        if menu.opened_at.is_nan() {
            menu.opened_at = now;
        }
        let mut close = false;
        let mut download = false;
        let mut speed = None;
        let area = egui::Area::new(egui::Id::unique("audio-menu")).order(egui::Order::Foreground).pivot(Align2::RIGHT_TOP).fixed_pos(menu.anchor).show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).fill(p.paper).show(ui, |ui| {
                ui.set_min_width(190.0);
                use super::rail::menu_item;
                if menu.speeds {
                    if menu_item(ui, "‹  Wiedergabegeschwindigkeit", false, &p) {
                        menu.speeds = false;
                    }
                    ui.separator();
                    for (v, label) in AUDIO_SPEEDS {
                        let on = (self.audio_prefs.speed - v).abs() < 1e-9;
                        if menu_item(ui, &format!("{}  {label}", if on { "✓" } else { "    " }), false, &p) {
                            speed = Some(v);
                        }
                    }
                } else {
                    if menu_item(ui, "Herunterladen", false, &p) {
                        download = true;
                    }
                    let cur = AUDIO_SPEEDS.iter().find(|(v, _)| (self.audio_prefs.speed - v).abs() < 1e-9).map(|(_, l)| *l).unwrap_or("Normal");
                    if menu_item(ui, &format!("Wiedergabegeschwindigkeit  ({cur})  ›"), false, &p) {
                        menu.speeds = true;
                    }
                }
            });
        });
        let clicked_outside = ui.input(|i| i.pointer.any_pressed()) && now > menu.opened_at && ui.input(|i| i.pointer.interact_pos()).map(|pp| !area.response.rect.contains(pp)).unwrap_or(false);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || clicked_outside {
            close = true;
        }
        if let Some(v) = speed {
            self.audio_prefs.speed = v;
            close = true;
        }
        if download {
            let name = menu.file_name.clone();
            if let Ok(src) = st.vault.asset_file(&menu.section, &menu.asset) {
                std::thread::spawn(move || {
                    let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    // Der Filter braucht eine feste Endung.
                    let known = ["ogg", "webm"].into_iter().chain(crate::video::EXTENSIONS).find(|e| *e == ext);
                    let title = crate::i18n::tr("Datei speichern");
                    if let Some(dest) = crate::dialogs::save_file(&title, &name, known.map(|e| ("Audio/Video", e))) {
                        if let Err(e) = export_asset(&src, &dest) {
                            eprintln!("Datei speichern: {e}");
                        }
                    }
                });
            }
            close = true;
        }
        if close {
            self.audio_menu = None;
            env.popup_closed_this_frame = true;
        }
        if speed.is_some() {
            self.apply_audio_prefs();
        }
    }

    fn context_menu(&mut self, resp: &egui::Response, ui: &Ui, st: &mut State, env: &mut Env, rect: Rect) {
        if resp.secondary_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let v = st.viewport;
                let (px, py) = v.to_page((pos.x - rect.left()) as f64, (pos.y - rect.top()) as f64);
                let hit = st.doc.as_ref().and_then(|d| self.hit_element(d, px, py));
                let on_box = self.selection_box(st).map(|b| px >= b[0] && px <= b[2] && py >= b[1] && py <= b[3]).unwrap_or(false);
                if let Some(h) = &hit {
                    if !st.selection.iter().any(|s| s == h.id()) {
                        st.selection = vec![h.id().to_string()];
                        st.selected_strokes.clear();
                    }
                }
                let has_target = hit.is_some() || on_box;
                if !has_target {
                    st.selection.clear();
                    st.selected_strokes.clear();
                }
                self.menu_at = Some((pos, has_target, (px, py)));
            }
        }
        let p = env.pal.clone();
        let Some((_, has_target, (px, py))) = self.menu_at else { return };
        // Eine einzelne markierte Anlage: im Programm oder neben der Seite öffnen.
        let file_target = st.doc.as_ref().filter(|_| st.selection.len() == 1).and_then(|d| match d.element(&st.selection[0]) {
            Some(PageElement::File(f)) => Some((f.asset.clone(), f.name.clone())),
            Some(PageElement::Video(v)) => Some((v.asset.clone(), v.name.clone())),
            _ => None,
        });
        let mut pick: Option<(bool, (String, String))> = None;
        resp.pn_menu(&p, None, |ui| {
            use super::rail::{menu_item, menu_sep};
            if let Some(t) = &file_target {
                if super::splitview::previewable(&t.1) && menu_item(ui, "Neben der Seite öffnen", false, &p) {
                    pick = Some((true, t.clone()));
                    ui.close();
                }
                if menu_item(ui, "Im Programm öffnen", false, &p) {
                    pick = Some((false, t.clone()));
                    ui.close();
                }
                menu_sep(ui, &p);
            }
            if has_target {
                if menu_item(ui, "Assistent fragen …", false, &p) {
                    env.ai_compose = Some("Zur Auswahl: ".into());
                    ui.close();
                }
                if !st.selected_strokes.is_empty() && menu_item(ui, "Handschrift in Text umwandeln", false, &p) {
                    env.ai_quick = Some("Wandle die ausgewählte Handschrift in getippten Text um und platziere ihn daneben.".into());
                    ui.close();
                }
                menu_sep(ui, &p);
                if menu_item(ui, "Duplizieren (Strg+D)", false, &p) {
                    st.duplicate_selected();
                    ui.close();
                }
                if menu_item(ui, "In den Vordergrund", false, &p) {
                    st.raise_selected(true);
                    ui.close();
                }
                if menu_item(ui, "In den Hintergrund", false, &p) {
                    st.raise_selected(false);
                    ui.close();
                }
                menu_sep(ui, &p);
                if menu_item(ui, "Löschen", true, &p) {
                    st.remove_selected();
                    ui.close();
                }
            } else {
                if menu_item(ui, "Hier schreiben", false, &p) {
                    st.add_text_at(px, py - 14.0);
                    ui.close();
                }
                if menu_item(ui, "Alles auswählen", false, &p) {
                    st.select_all();
                    ui.close();
                }
            }
        });
        match pick {
            Some((true, t)) => self.open_split = Some(t),
            Some((false, t)) => self.open_file = Some(t),
            None => {}
        }
        let _ = ui;
    }
}

/// Drehung eines Elements in Grad (im Uhrzeigersinn); fehlt der Eintrag, ist es 0.
fn rot_of(extra: &pn_core::types::Extra) -> f32 {
    extra.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32
}

fn rotation_deg(el: &PageElement) -> f64 {
    match el {
        PageElement::Image(i) => rot_of(&i.extra) as f64,
        PageElement::Pdf(i) => rot_of(&i.extra) as f64,
        PageElement::Shape(i) => rot_of(&i.extra) as f64,
        _ => 0.0,
    }
}

fn can_rotate(el: &PageElement) -> bool {
    !matches!(el, PageElement::Video(_))
}

fn set_rotation(el: &mut PageElement, deg: f64) {
    let extra = match el {
        PageElement::Image(i) => &mut i.extra,
        PageElement::Pdf(i) => &mut i.extra,
        PageElement::Shape(i) => &mut i.extra,
        _ => return,
    };
    if deg == 0.0 {
        extra.remove("rotation");
    } else {
        extra.insert("rotation".into(), serde_json::json!(deg));
    }
}

fn el_xywh(el: &PageElement) -> Option<(f64, f64, f64, f64)> {
    match el {
        PageElement::Image(i) => Some((i.x, i.y, i.w, i.h)),
        PageElement::Pdf(i) => Some((i.x, i.y, i.w, i.h)),
        PageElement::Shape(i) => Some((i.x, i.y, i.w, i.h)),
        PageElement::Video(i) => Some((i.x, i.y, i.w, i.h)),
        _ => None,
    }
}

fn set_el_xy(el: &mut PageElement, x: f64, y: f64) {
    match el {
        PageElement::Image(i) => (i.x, i.y) = (x.round(), y.round()),
        PageElement::Pdf(i) => (i.x, i.y) = (x.round(), y.round()),
        PageElement::Shape(i) => (i.x, i.y) = (x.round(), y.round()),
        PageElement::Video(i) => (i.x, i.y) = (x.round(), y.round()),
        _ => {}
    }
}

fn rot_about(p: Pos2, c: Pos2, deg: f32) -> Pos2 {
    let (sn, cs) = deg.to_radians().sin_cos();
    let d = p - c;
    pos2(c.x + d.x * cs - d.y * sn, c.y + d.x * sn + d.y * cs)
}

/// Griff zum Drehen: 26 px über der Mitte der Oberkante (im gedrehten Rahmen).
fn rot_handle_pos(rs: Rect, deg: f32) -> Pos2 {
    let c = rs.center();
    rot_about(pos2(c.x, rs.top() - 26.0), c, deg)
}

fn paint_tex(painter: &egui::Painter, id: egui::TextureId, r: Rect, deg: f32) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if deg == 0.0 {
        painter.image(id, r, uv, Color32::WHITE);
        return;
    }
    let mut mesh = egui::Mesh::with_texture(id);
    mesh.add_rect_with_uv(r, uv, Color32::WHITE);
    mesh.rotate(egui::emath::Rot2::from_angle(deg.to_radians()), r.center());
    painter.add(egui::Shape::mesh(mesh));
}

fn outline_rot(painter: &egui::Painter, r: Rect, deg: f32, color: Color32) {
    if deg == 0.0 {
        rect_stroke_inside(painter, r.expand(1.0), 1.0, color);
        return;
    }
    let e = r.expand(1.0);
    let pts: Vec<Pos2> = [e.left_top(), e.right_top(), e.right_bottom(), e.left_bottom()].into_iter().map(|p| rot_about(p, e.center(), deg)).collect();
    painter.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.0, color)));
}

fn paint_rotate_handle(painter: &egui::Painter, r: Rect, deg: f32, accent: Color32) {
    let c = r.center();
    let top = rot_about(pos2(c.x, r.top()), c, deg);
    let h = rot_handle_pos(r, deg);
    painter.line_segment([top, h], egui::Stroke::new(1.0, accent));
    painter.circle_filled(h, 8.0, Color32::WHITE);
    painter.circle_stroke(h, 8.0, egui::Stroke::new(2.0, accent));
    painter.circle_filled(h, 2.5, accent);
}

/// Elemente, auf die man per Doppelklick/Doppeltippen einen Textblock setzen kann.
fn takes_overlay_text(el: &PageElement) -> bool {
    match el {
        PageElement::Image(_) | PageElement::Pdf(_) => true,
        PageElement::Shape(sh) => !sh.shape.is_linear(),
        _ => false,
    }
}

fn dist_to_segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0) };
    ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt()
}

/// AudioBlock.tsx `formatDuration` (Sekunden gerundet).
pub fn fmt_duration(secs: f64) -> String {
    let m = (secs / 60.0).floor() as i64;
    let s = (secs % 60.0).round() as i64;
    format!("{m}:{s:02}")
}

/// Dateiname, unter dem eine Aufnahme gespeichert wird.
fn recording_name(a: &pn_core::types::AudioElement) -> String {
    let ext = a.asset.rsplit_once('.').map_or("webm", |(_, e)| e);
    let when = chrono::DateTime::parse_from_rfc3339(&a.created).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H-%M").to_string()).unwrap_or_default();
    format!("Aufnahme {when}.{ext}").replace("  ", " ")
}

/// Kopie einer Anlage nach draussen; aus geschützten Abschnitten entschlüsselt.
fn export_asset(src: &std::path::Path, dest: &std::path::Path) -> std::io::Result<()> {
    match crate::video::Source::from_path(src)? {
        crate::video::Source::File(p) => std::fs::copy(p, dest).map(|_| ()),
        crate::video::Source::Mem(bytes) => std::fs::write(dest, &bytes),
    }
}

/// Zeitanzeige des Players (m:ss, abgeschnitten wie in Chromium).
pub fn clock(secs: f64) -> String {
    let t = secs.max(0.0).floor() as i64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

/// Lage der Teile des Players in einem Tonblock (aus Chromium abgemessen).
pub struct AudioLayout {
    pub pill: Rect,
    pub play: Pos2,
    pub time: Pos2,
    pub track: Rect,
    pub volume: Pos2,
    pub menu: Pos2,
}

pub fn audio_layout(r: Rect, z: f32) -> AudioLayout {
    let pill = Rect::from_min_size(pos2(r.left() + 13.0 * z, r.top() + 37.0 * z), vec2(r.width() - 26.0 * z, 32.0 * z));
    let cy = pill.center().y;
    AudioLayout {
        pill,
        play: pos2(pill.left() + 27.0 * z, cy),
        time: pos2(pill.left() + 47.0 * z, cy),
        track: Rect::from_min_max(pos2(pill.left() + 129.0 * z, cy - 2.0 * z), pos2(pill.left() + 204.0 * z, cy + 2.0 * z)),
        volume: pos2(pill.left() + 236.0 * z, cy),
        menu: pos2(pill.left() + 268.0 * z, cy),
    }
}

/// FileBlock.tsx `formatSize`.
pub fn human_size(n: f64) -> String {
    if n < 1024.0 {
        return format!("{} B", n as u64);
    }
    let units = ["KB", "MB", "GB"];
    let mut v = n / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    format!("{} {}", s.replace('.', ","), units[u])
}

/// FileBlock.tsx `extensionOf`: Endung gross, höchstens 5 Zeichen, sonst „DATEI“.
pub fn file_ext_label(name: &str) -> String {
    match name.rfind('.') {
        Some(d) if d > 0 => name[d + 1..].to_uppercase().chars().take(5).collect(),
        _ => "DATEI".into(),
    }
}

fn scaled_stroke(s: &Stroke, ox: f64, oy: f64, k: f64) -> Stroke {
    let mut n = s.clone();
    for c in n.points.chunks_exact_mut(3) {
        c[0] = ox + (c[0] - ox) * k;
        c[1] = oy + (c[1] - oy) * k;
    }
    let [x0, y0, x1, y1] = s.bbox;
    n.bbox = [ox + (x0 - ox) * k, oy + (y0 - oy) * k, ox + (x1 - ox) * k, oy + (y1 - oy) * k];
    n.size = (s.size * k).max(0.5);
    n
}

fn scaled_element(el: &PageElement, ox: f64, oy: f64, k: f64) -> PageElement {
    let mut n = el.clone();
    let (x, y) = (ox + (el.x() - ox) * k, oy + (el.y() - oy) * k);
    n.set_pos(x, y);
    match &mut n {
        PageElement::Image(i) => {
            i.w = (i.w * k).max(20.0);
            i.h = (i.h * k).max(20.0);
        }
        PageElement::Pdf(i) => {
            i.w = (i.w * k).max(20.0);
            i.h = (i.h * k).max(20.0);
        }
        PageElement::Video(i) => {
            i.w = (i.w * k).max(20.0);
            i.h = (i.h * k).max(20.0);
        }
        PageElement::Shape(s) => {
            s.w = (s.w * k).max(10.0);
            s.h = (s.h * k).max(10.0);
            s.stroke_width = (s.stroke_width * k).max(0.5);
        }
        PageElement::Text(t) => t.w = (t.w * k).max(40.0),
        PageElement::Table(t) => t.col_widths = t.col_widths.iter().map(|c| (c * k).max(20.0)).collect(),
        _ => {}
    }
    n
}

#[cfg(test)]
mod rotation_tests {
    use super::*;

    #[test]
    fn rot_about_dreht_im_uhrzeigersinn() {
        let p = rot_about(pos2(10.0, 0.0), pos2(0.0, 0.0), 90.0);
        assert!((p.x - 0.0).abs() < 1e-4 && (p.y - 10.0).abs() < 1e-4);
        let back = rot_about(p, pos2(0.0, 0.0), -90.0);
        assert!((back.x - 10.0).abs() < 1e-4 && back.y.abs() < 1e-4);
    }

    #[test]
    fn drehung_wird_gespeichert_und_bei_null_entfernt() {
        let mut el = PageElement::Shape(pn_core::types::ShapeElement {
            id: "a".into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            z: 1.0,
            shape: pn_core::types::ShapeKind::Rect,
            stroke: "#000".into(),
            fill: None,
            stroke_width: 2.0,
            flip_x: None,
            flip_y: None,
            extra: Default::default(),
        });
        assert_eq!(rotation_deg(&el), 0.0);
        set_rotation(&mut el, 37.5);
        assert_eq!(rotation_deg(&el), 37.5);
        set_rotation(&mut el, 0.0);
        if let PageElement::Shape(s) = &el {
            assert!(!s.extra.contains_key("rotation"));
        }
    }
}
