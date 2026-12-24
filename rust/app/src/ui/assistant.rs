//! Der Assistent als rechte Spalte (components/AiPanel.tsx + aiStore.ts) und die Fensterseite der
//! Bridge (util/aiBridge.ts): rastern, die offene Seite ändern, nachfragen, Seiten öffnen.

use crate::ai::ops::{DiffKind, TextDiff};
use super::canvas::Canvas;
use super::chatmd::{blocks_of, inline, Block, Style};
use super::doc::{element_box, Doc};
use super::state::{State, Tool, Viewport};
use super::theme::{self, Palette};
use super::widgets::*;
use super::Env;
use crate::ai::agent::{self, AiEvent, AskJob, Conversation};
use crate::ai::bridge::{Bbox, Bridge, BridgeReq, EditorContext};
use crate::ai::journal::undo_turn;
use crate::ai::provider::Cancel;
use crate::shell::{FrameOutput, OffscreenReq};
use base64::Engine;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Sense, Ui};
use pn_core::ai::{diff_fingerprints, page_fingerprint, page_handles};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const HEADER_H: f32 = 44.0;
const PADDING: f64 = 24.0;
const MAX_EDGE: f64 = 1024.0;


fn quick_actions(has_selection: bool, has_ink: bool) -> Vec<(&'static str, String)> {
    use crate::i18n::{tr, tr_fmt, tr_static};
    let target = if has_selection { tr("die Auswahl") } else { tr("diese Seite") };
    let target = target.as_ref();
    let mut v = vec![
        (tr_static("Zusammenfassen"), tr_fmt("Fasse {} kurz zusammen.", &[target])),
        (tr_static("Lernkarten"), tr_fmt("Erstelle aus {} Lernkarten (Frage und Antwort) und schreibe sie als Tabelle unten auf die Seite.", &[target])),
        (tr_static("Aufgaben sammeln"), tr_fmt("Sammle aus {} alle Aufgaben und schreibe sie unten als Aufgabenliste mit Kästchen auf die Seite.", &[target])),
        (tr_static("Übersetzen"), tr_fmt("Übersetze {} ins Englische und schreibe die Übersetzung daneben.", &[target])),
    ];
    if has_ink {
        v.push((
            tr_static("Handschrift → Text"),
            tr(if has_selection { "Wandle die ausgewählte Handschrift in getippten Text um und platziere ihn daneben." } else { "Wandle die Handschrift auf dieser Seite in getippten Text um und platziere ihn daneben." }).into_owned(),
        ));
    }
    v.push((tr_static("Offene Aufgaben"), tr("Welche Aufgaben sind in meinen Notizen noch offen? Gruppiere sie nach Notizbuch.").into_owned()));
    v
}

struct ToolRun {
    id: String,
    name: String,
    label: String,
    detail: String,
    ok: Option<bool>,
    summary: String,
    result: Option<String>,
}

enum Part {
    Text(String),
    Tool(ToolRun),
}

struct Changes {
    count: usize,
    undone: bool,
    notes: Vec<String>,
}

struct Msg {
    user: bool,
    parts: Vec<Part>,
    changes: Option<Changes>,
}

struct Pending {
    title: String,
    items: Vec<String>,
    diffs: Vec<TextDiff>,
    reply: Sender<bool>,
}

enum RasterReply {
    One(Sender<Result<String, String>>),
    Tiles(Sender<Result<Vec<(Bbox, String)>, String>>),
}

/// Ein Rasterauftrag des Assistenten — wie der PDF-Export Bild für Bild über die Offscreen-Fläche.
struct RasterJob {
    file: String,
    region: Option<Bbox>,
    ink_only: bool,
    max_edge: f64,
    tiles: bool,
    reply: RasterReply,
    doc: Option<Option<Doc>>,
    section: String,
    /// (Seitenausschnitt fürs Ergebnis, Bildausschnitt mit Rand, Massstab, Pixel)
    shots: Vec<(Bbox, Bbox, f64, [u32; 2])>,
    next: usize,
    results: Vec<(Bbox, String)>,
    waiting: Option<u64>,
    retries: u32,
}

pub struct Assistant {
    messages: Vec<Msg>,
    busy: bool,
    error: Option<String>,
    pending: Option<Pending>,
    draft: String,
    focus_input: bool,
    was_open: bool,
    snapshot: Option<(String, BTreeMap<String, String>)>,
    conv: Arc<Mutex<Conversation>>,
    cancel: Option<Cancel>,
    events: Option<Receiver<AiEvent>>,
    undo_rx: Option<(usize, Receiver<Vec<String>>)>,
    reset_after: bool,
    bridge_tx: Sender<BridgeReq>,
    bridge_rx: Receiver<BridgeReq>,
    rasters: VecDeque<RasterJob>,
    canvas: Canvas,
    next_id: u64,
    open_tools: HashSet<String>,
    compose_h: f32,
    /// Markierter Eintrag im „/“-Befehlsmenü.
    cmd_sel: usize,
    stage: Rect,
}

impl Assistant {
    pub fn gpu_lost(&mut self) {
        self.canvas.gpu_lost();
    }

    pub fn new(_st: &State) -> Assistant {
        let (bridge_tx, bridge_rx) = channel();
        // Änderungen aus einer früheren Sitzung lassen sich weiter zurücknehmen.
        let journal = crate::ai::journal::Journal::load();
        let mut messages = Vec::new();
        if let Some(t) = journal.last() {
            let when = chrono::DateTime::parse_from_rfc3339(&t.at).map(|d| d.with_timezone(&chrono::Local).format("%d.%m. %H:%M").to_string()).unwrap_or_default();
            messages.push(Msg {
                user: false,
                parts: vec![Part::Text(format!("Frühere Sitzung ({when}): Der Assistent hat deine Notizen geändert."))],
                changes: Some(Changes { count: t.changes.len(), undone: false, notes: vec![] }),
            });
        }
        Assistant {
            messages,
            busy: false,
            error: None,
            pending: None,
            draft: String::new(),
            focus_input: false,
            was_open: false,
            snapshot: None,
            conv: Arc::new(Mutex::new(Conversation { journal, ..Default::default() })),
            cancel: None,
            events: None,
            undo_rx: None,
            reset_after: false,
            bridge_tx,
            bridge_rx,
            rasters: VecDeque::new(),
            canvas: Canvas::default(),
            next_id: 1 << 40,
            open_tools: HashSet::new(),
            compose_h: 150.0,
            cmd_sel: 0,
            stage: Rect::NOTHING,
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn bridge(&self, ctx: &egui::Context) -> Bridge {
        let ctx = ctx.clone();
        Bridge { tx: self.bridge_tx.clone(), wake: Arc::new(move || ctx.request_repaint()) }
    }

    /// Das Panel ist zu: beim nächsten Aufklappen kommt der Cursor wieder ins Eingabefeld.
    pub fn hidden(&mut self) {
        self.was_open = false;
    }

    /// Panel öffnen und Text ins Eingabefeld setzen (ohne abzuschicken).
    pub fn compose(&mut self, st: &mut State, text: &str) {
        st.ai_open = true;
        self.draft = text.to_string();
        self.focus_input = true;
    }

    /// Panel öffnen und gleich fragen.
    pub fn quick(&mut self, st: &mut State, ctx: &egui::Context, prompt: &str) {
        st.ai_open = true;
        self.send(st, ctx, prompt.to_string());
    }

    fn resolve_confirm(&mut self, ok: bool) {
        if let Some(p) = self.pending.take() {
            let _ = p.reply.send(ok);
        }
    }

    pub fn stop(&mut self) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
        self.resolve_confirm(false);
        self.busy = false;
    }

    /// Nach dem Schützen eines Abschnitts: Chat und Rücknahme-Protokoll verwerfen.
    pub fn forget(&mut self) {
        self.stop();
        self.clear();
        let conv = self.conv.clone();
        // Eine laufende Antwort hält das Gespräch noch: im Hintergrund warten.
        std::thread::spawn(move || {
            let mut c = conv.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            c.reset();
            c.journal.clear();
        });
    }

    fn clear(&mut self) {
        if self.busy {
            self.stop();
            self.reset_after = true;
        } else if let Ok(mut c) = self.conv.try_lock() {
            c.reset();
        } else {
            self.reset_after = true;
        }
        self.messages.clear();
        self.error = None;
        self.open_tools.clear();
    }

    fn send(&mut self, st: &mut State, ctx: &egui::Context, prompt: String) {
        let text = prompt.trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        if st.dirty {
            st.save();
        }
        if page_is_protected(st) {
            st.set_notice("Der Assistent sieht passwortgeschützte Seiten nicht.", None);
        }
        let mut ectx = editor_context(st, self.stage);
        let fingerprint = st.doc.as_ref().filter(|_| !page_is_protected(st)).map(|d| page_fingerprint(&d.to_page()));
        let previous = self.snapshot.take().filter(|(f, _)| Some(f) == ectx.file.as_ref()).map(|(_, s)| s);
        if let (Some(fp), Some(prev)) = (&fingerprint, &previous) {
            ectx.changes = Some(diff_fingerprints(prev, fp));
        }
        self.snapshot = match (fingerprint, &ectx.file) {
            (Some(fp), Some(f)) => Some((f.clone(), fp)),
            _ => None,
        };
        self.messages.push(Msg { user: true, parts: vec![Part::Text(text.clone())], changes: None });
        self.messages.push(Msg { user: false, parts: vec![], changes: None });
        self.busy = true;
        self.error = None;

        let ai = crate::secrets::load_ai(&st.settings);
        let profile = ai.profiles.iter().find(|p| p.id == ai.active_id).or(ai.profiles.first()).cloned().unwrap_or_else(pn_core::settings::AiProfile::default_local);
        let (tx, rx) = channel();
        self.events = Some(rx);
        let cancel: Cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        let job = AskJob { prompt: text, ctx: ectx, profile, vault: st.vault.shared().without_protected(), bridge: self.bridge(ctx), cancel, conv: self.conv.clone(), emit: tx };
        std::thread::spawn(move || agent::ask(job));
    }

    fn undo_last(&mut self, st: &State, ctx: &egui::Context) {
        if self.undo_rx.is_some() {
            return;
        }
        let Some(index) = self.messages.iter().rposition(|m| m.changes.as_ref().map(|c| !c.undone).unwrap_or(false)) else { return };
        let (tx, rx) = channel();
        self.undo_rx = Some((index, rx));
        let conv = self.conv.clone();
        let vault = st.vault.shared();
        let bridge = self.bridge(ctx);
        std::thread::spawn(move || {
            let turn = conv.lock().unwrap_or_else(std::sync::PoisonError::into_inner).journal.take_last();
            let notes = turn.map(|t| undo_turn(&vault, &bridge, t)).unwrap_or_default();
            let _ = tx.send(notes);
            (bridge.wake)();
        });
    }

    fn last_parts(&mut self) -> Option<&mut Vec<Part>> {
        self.messages.last_mut().filter(|m| !m.user).map(|m| &mut m.parts)
    }

    /// Jedes Bild: Ereignisse des Agenten, Anfragen an das Fenster, Rasteraufträge.
    pub fn poll(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, out: &mut FrameOutput, stage: Rect) {
        self.stage = stage;
        let ctx = ui.ctx().clone();
        // Ereignisse
        let mut finished = false;
        if let Some(rx) = &self.events {
            let evs: Vec<AiEvent> = rx.try_iter().collect();
            for ev in evs {
                match ev {
                    AiEvent::Delta(t) => {
                        if let Some(parts) = self.last_parts() {
                            match parts.last_mut() {
                                Some(Part::Text(s)) => s.push_str(&t),
                                _ => parts.push(Part::Text(t)),
                            }
                        }
                    }
                    AiEvent::Tool { id, name, label, detail } => {
                        if let Some(parts) = self.last_parts() {
                            parts.push(Part::Tool(ToolRun { id, name, label, detail, ok: None, summary: String::new(), result: None }));
                        }
                    }
                    AiEvent::ToolDone { id, ok, summary, detail } => {
                        if let Some(parts) = self.last_parts() {
                            for p in parts.iter_mut() {
                                if let Part::Tool(r) = p {
                                    if r.id == id {
                                        r.ok = Some(ok);
                                        r.summary = summary.clone();
                                        r.result = Some(detail.clone());
                                    }
                                }
                            }
                        }
                    }
                    AiEvent::Changed(count) => {
                        if let Some(m) = self.messages.last_mut().filter(|m| !m.user) {
                            m.changes = Some(Changes { count, undone: false, notes: vec![] });
                        }
                    }
                    AiEvent::Done => {
                        self.resolve_confirm(false);
                        self.busy = false;
                        finished = true;
                    }
                    AiEvent::Error(m) => {
                        self.resolve_confirm(false);
                        self.busy = false;
                        // Ein Abbruch über „Stopp“ ist keine Fehlermeldung wert, die Electron-Fassung zeigt sie aber.
                        self.error = Some(m);
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.events = None;
            self.cancel = None;
            if self.reset_after {
                self.reset_after = false;
                if let Ok(mut c) = self.conv.lock() {
                    c.reset();
                }
                self.messages.clear();
                self.error = None;
            }
        }
        if let Some((index, rx)) = &self.undo_rx {
            if let Ok(notes) = rx.try_recv() {
                if let Some(c) = self.messages.get_mut(*index).and_then(|m| m.changes.as_mut()) {
                    c.undone = true;
                    c.notes = notes;
                }
                self.undo_rx = None;
            }
        }

        // Anfragen an das Fenster
        let reqs: Vec<BridgeReq> = self.bridge_rx.try_iter().collect();
        for req in reqs {
            match req {
                BridgeReq::Context(tx) => {
                    let _ = tx.send(editor_context(st, self.stage));
                }
                BridgeReq::CurrentFile(tx) => {
                    let _ = tx.send(st.current_file.clone().filter(|_| !page_is_protected(st)));
                }
                BridgeReq::OpenPage { file, reply } => {
                    let ok = st.open_page(&file).is_ok();
                    let _ = reply.send(ok);
                }
                BridgeReq::EditOpenPage { file, ops, undo, reply } => {
                    if st.current_file.as_deref() != Some(file.as_str()) || st.doc.is_none() || ops.is_empty() {
                        let _ = reply.send(false);
                        continue;
                    }
                    let n = ops.len();
                    st.commit(ops);
                    st.save();
                    let what = if n == 1 { crate::i18n::tr("eine Änderung").into_owned() } else { crate::i18n::tr(&format!("{n} Änderungen")).into_owned() };
                    st.set_notice(
                        &if undo { format!("Zurückgenommen: {what} des Assistenten.") } else { format!("Der Assistent hat {what} vorgenommen. Mit Strg+Z lässt sich das zurücknehmen.") },
                        Some("ai-edit"),
                    );
                    let _ = reply.send(true);
                }
                BridgeReq::Confirm { file, title, items, diffs, ids, reply } => {
                    if !st.settings.ui("aiConfirmEdits").and_then(|v| v.as_bool()).unwrap_or(true) {
                        let _ = reply.send(true);
                        continue;
                    }
                    if st.current_file.as_deref() == Some(file.as_str()) && !ids.is_empty() {
                        if let Some(d) = &st.doc {
                            st.selection = ids.into_iter().filter(|id| d.element(id).is_some()).collect();
                        }
                    }
                    self.resolve_confirm(false);
                    st.ai_open = true;
                    self.pending = Some(Pending { title, items, diffs, reply });
                }
                BridgeReq::Raster { file, region, ink_only, max_edge, reply } => {
                    self.rasters.push_back(RasterJob::new(file, region, ink_only, max_edge.unwrap_or(MAX_EDGE), false, RasterReply::One(reply)));
                }
                BridgeReq::RasterTiles { file, reply } => {
                    self.rasters.push_back(RasterJob::new(file, None, false, MAX_EDGE, true, RasterReply::Tiles(reply)));
                }
            }
        }
        self.step_raster(ui, st, env, out);
        if self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }

    /// Ein gezeichnetes Bild ist zurück.
    pub fn deliver(&mut self, id: u64, image: Option<egui::ColorImage>) {
        let Some(job) = self.rasters.front_mut() else { return };
        if job.waiting != Some(id) {
            return;
        }
        job.waiting = None;
        let Some(png) = image.as_ref().and_then(encode_png) else {
            let job = self.rasters.pop_front().unwrap();
            job.fail(crate::i18n::tr("Die Seite konnte nicht als Bild erzeugt werden.").into_owned());
            return;
        };
        let region = job.shots[job.next].0;
        job.results.push((region, png));
        job.next += 1;
        if job.next >= job.shots.len() {
            let job = self.rasters.pop_front().unwrap();
            job.finish();
        }
    }

    fn step_raster(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, out: &mut FrameOutput) {
        let Some(job) = self.rasters.front_mut() else { return };
        if job.waiting.is_some() {
            return;
        }
        let ppp = ui.ctx().pixels_per_point() as f64;
        let layer = egui::LayerId::new(egui::Order::Background, egui::Id::unique("ai-raster"));
        if job.doc.is_none() {
            let doc = if st.current_file.as_deref() == Some(job.file.as_str()) && st.doc.is_some() {
                Ok(Doc::from_page(st.doc.as_ref().unwrap().to_page()))
            } else {
                st.vault.read_page(&job.file, true).map(|l| Doc::from_page(l.page)).map_err(|e| e.to_string())
            };
            let doc = match doc {
                Ok(d) => d,
                Err(e) => {
                    let job = self.rasters.pop_front().unwrap();
                    job.fail(e);
                    return;
                }
            };
            job.section = job.file.rsplit_once('/').map(|(s, _)| s.to_string()).unwrap_or_default();
            let mut slot = Some(doc);
            // Einmal ganz zeichnen, damit die Texthöhen für den belegten Bereich bekannt sind.
            let mut probe = Ui::new(ui.ctx().clone(), egui::Id::unique("ai-raster-probe"), egui::UiBuilder::new().layer_id(layer).max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(4000.0, 4000.0))));
            let pr = probe.max_rect();
            self.canvas.print_ink_only = false;
            self.canvas.paint_print(&mut probe, st, env, &mut slot, &job.section, pr, Viewport { tx: 0.0, ty: 0.0, zoom: 1.0 / ppp });
            ui.ctx().graphics_mut(|g| {
                if let Some(l) = g.get_mut(layer) {
                    *l = Default::default();
                }
            });
            let bounds = {
                let b = self.canvas.content_bounds(slot.as_ref().unwrap());
                if slot.as_ref().unwrap().page.elements.is_empty() && slot.as_ref().unwrap().strokes.is_empty() { [0.0, 0.0, 800.0, 600.0] } else { b }
            };
            job.shots = shots_for(job.region, bounds, job.tiles, job.max_edge);
            job.doc = Some(slot);
        }
        let (region, view, scale, px) = job.shots[job.next];
        let _ = region;
        let zoom = scale / ppp;
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(px[0] as f32 / ppp as f32, px[1] as f32 / ppp as f32));
        let v = Viewport { tx: -view[0] * zoom, ty: -view[1] * zoom, zoom };
        let mut shot_ui = Ui::new(ui.ctx().clone(), egui::Id::unique("ai-raster-shot"), egui::UiBuilder::new().layer_id(layer).max_rect(rect));
        self.canvas.print_ink_only = job.ink_only;
        let doc = job.doc.as_mut().unwrap();
        let busy = self.canvas.paint_print(&mut shot_ui, st, env, doc, &job.section, rect, v);
        self.canvas.print_ink_only = false;
        let shapes: Vec<egui::epaint::ClippedShape> = ui.ctx().graphics_mut(|g| g.get_mut(layer).map(|l| std::mem::take(l).all_entries().cloned().collect()).unwrap_or_default());
        if busy && job.retries < 600 {
            job.retries += 1;
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
            return;
        }
        job.retries = 0;
        let id = self.next_id;
        self.next_id += 1;
        job.waiting = Some(id);
        out.offscreen.push(OffscreenReq { id, size_px: px, shapes });
    }

    /* ---------- Anzeige ---------- */

    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, collapse: &mut bool) {
        let p = env.pal.clone();
        let ctx = ui.ctx().clone();
        if !self.was_open {
            // Aufgeklappt heisst: man will etwas fragen. Also gleich den Cursor ins Feld.
            self.focus_input = true;
        }
        self.was_open = true;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::list_bg(&p));

        // Kopf: ✦ Assistent … Schliessen
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        let page_title = st.doc.as_ref().map(|d| d.page.title.clone());
        env.icons.paint(&painter, "Spark", pos2(head.left() + 16.0 + 8.0, head.center().y), 16.0, p.text);
        text(ui, &painter, pos2(head.left() + 16.0 + 16.0 + 8.0, head.center().y), Align2::LEFT_CENTER, "Assistent", theme::semibold(13.5), p.text);
        let cb = Rect::from_center_size(pos2(head.right() - 24.0, head.center().y), vec2(26.0, 26.0));
        let cresp = hit(ui, cb, "ai-collapse").tip("Assistent schliessen");
        if cresp.hovered() {
            painter.rect_filled(cb, 6.0, p.hover_strong);
        }
        let (c, d) = (cb.center(), 4.5);
        let xs = egui::Stroke::new(1.5, if cresp.hovered() { p.text } else { p.dim });
        painter.line_segment([c + vec2(-d, -d), c + vec2(d, d)], xs);
        painter.line_segment([c + vec2(d, -d), c + vec2(-d, d)], xs);
        if cresp.clicked() {
            *collapse = true;
        }
        hline(&painter, rect.left(), rect.right(), head.bottom() - 1.0, 1.0, p.divider_soft);

        // Eingabe unten (Höhe vom letzten Bild)
        let compose = Rect::from_min_max(pos2(rect.left(), rect.bottom() - self.compose_h), rect.max);
        let log = Rect::from_min_max(pos2(rect.left(), head.bottom()), pos2(rect.right(), compose.top()));

        let mut actions: Vec<Action> = Vec::new();
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(log.shrink2(vec2(0.0, 0.0))));
        child.set_clip_rect(log);
        egui::ScrollArea::vertical().id_salt("ai-log").auto_shrink([false, false]).stick_to_bottom(true).show(&mut child, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 10, bottom: 10 }).show(ui, |ui| {
                ui.set_width(log.width() - 22.0 - 8.0);
                ui.spacing_mut().item_spacing = vec2(0.0, 12.0);
                if self.messages.is_empty() {
                    self.empty_state(ui, &p, page_title.as_deref());
                }
                let n = self.messages.len();
                for (i, m) in self.messages.iter().enumerate() {
                    msg_ui(ui, &p, m, &mut self.open_tools, &mut actions, i + 1 == n && self.busy);
                }
                if let Some(pending) = &self.pending {
                    confirm_card(ui, &p, pending, &mut actions);
                }
                if self.busy {
                    let t = ui.input(|i| i.time);
                    let a = 0.25 + 0.75 * ((t * std::f64::consts::PI / 1.4).cos().abs() as f32);
                    ui.label(egui::RichText::new(crate::i18n::tr("Denkt nach …").into_owned()).size(11.5).color(p.dim.gamma_multiply(a)));
                }
                if let Some(e) = &self.error {
                    egui::Frame::new().fill(p.accent_tint).inner_margin(egui::Margin { left: 9, right: 9, top: 7, bottom: 7 }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new(crate::i18n::tr(e).into_owned()).size(12.5).color(p.text));
                    });
                    let r = ui.min_rect();
                    let _ = r;
                }
            });
        });
        // Linker Rand an der Fehlermeldung wäre nett; der Rest ist wie im Original.

        // Eingabe
        // Abgerundete Eingabebox auf Papier, Akzentrand beim Tippen.
        let input_id = egui::Id::unique("ai-input");
        let focused = ui.memory(|m| m.has_focus(input_id));
        let boxr = compose.shrink2(vec2(12.0, 10.0));
        painter.rect_filled(boxr, 10.0, p.paper);
        painter.rect_stroke(boxr, 10.0, egui::Stroke::new(1.0, if focused { p.accent } else { p.divider }), egui::StrokeKind::Inside);
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(boxr.shrink2(vec2(6.0, 6.0))).layout(egui::Layout::top_down(egui::Align::Min)));
        cui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let has_page = st.doc.is_some();
        // „/“-Befehle: die Schnellaktionen, nur sichtbar, wenn man sie sucht.
        let has_sel = !st.selection.is_empty() || !st.selected_strokes.is_empty();
        let has_ink = st.doc.as_ref().map(|d| !d.strokes.is_empty()).unwrap_or(false);
        let commands: Vec<(&'static str, String)> = quick_actions(has_sel, has_ink).into_iter().filter(|(l, _)| has_page || *l == "Offene Aufgaben").collect();
        let matches: Vec<(&'static str, String)> = match self.draft.strip_prefix('/').filter(|f| !f.contains('\n') && !self.busy) {
            Some(f) => {
                let f = f.trim().to_lowercase();
                commands.into_iter().filter(|(l, _)| l.to_lowercase().contains(&f)).collect()
            }
            None => Vec::new(),
        };
        let menu_open = focused && !matches.is_empty();
        if menu_open {
            self.cmd_sel = self.cmd_sel.min(matches.len() - 1);
            if cui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                self.cmd_sel = (self.cmd_sel + 1) % matches.len();
            }
            if cui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                self.cmd_sel = (self.cmd_sel + matches.len() - 1) % matches.len();
            }
            if cui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.draft.clear();
            }
        } else {
            self.cmd_sel = 0;
        }
        if focused && cui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            if menu_open {
                actions.push(Action::Command(matches[self.cmd_sel].1.clone()));
            } else {
                actions.push(Action::Submit);
            }
        }
        if menu_open {
            if let Some(i) = command_menu(ui, &p, &matches, self.cmd_sel, pos2(boxr.left(), boxr.top() - 4.0), boxr.width()) {
                actions.push(Action::Command(matches[i].1.clone()));
            }
        }
        let te = egui::TextEdit::multiline(&mut self.draft)
            .id(input_id)
            .desired_rows(3)
            .desired_width(f32::INFINITY)
            .hint_text(crate::i18n::tr("Frage etwas … oder tippe / für Befehle").into_owned())
            .font(theme::body(13.0))
            .margin(egui::Margin::symmetric(4, 2))
            .frame(egui::Frame::NONE);
        let tresp = cui.add(te);
        if self.focus_input {
            tresp.request_focus();
            self.focus_input = false;
        }
        // Modell, neuer Chat, Fragen/Stopp
        let ai = st.settings.ai(); // ohne Schlüssel (pro Frame)
        let bar = cui.allocate_exact_size(vec2(cui.available_width(), 26.0), Sense::hover()).0;
        let mut bui = cui.new_child(egui::UiBuilder::new().max_rect(bar).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut bui;
            ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
            if self.busy {
                if small_btn(ui, &p, "Stopp", false, true) {
                    actions.push(Action::Stop);
                }
            } else if small_btn(ui, &p, "Fragen", true, !self.draft.trim().is_empty()) {
                actions.push(Action::Submit);
            }
            let (nr, nresp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
            let enabled = !self.messages.is_empty();
            let nresp = nresp.tip("Neuer Chat (der bisherige Verlauf wird gelöscht)");
            ui.painter().rect_filled(nr, 6.0, if enabled && nresp.hovered() { p.hover } else { p.paper });
            ui.painter().rect_stroke(nr, 6.0, egui::Stroke::new(1.0, p.control()), egui::StrokeKind::Inside);
            let pc = if !enabled { p.dim.gamma_multiply(0.4) } else if nresp.hovered() { p.text } else { p.dim };
            let c = nr.center();
            ui.painter().line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], egui::Stroke::new(1.5, pc));
            ui.painter().line_segment([c - vec2(0.0, 5.0), c + vec2(0.0, 5.0)], egui::Stroke::new(1.5, pc));
            if enabled && nresp.clicked() {
                actions.push(Action::Clear);
            }
            let pick_w = (ui.available_width() - ui.spacing().icon_width - 12.0).max(40.0);
            let active = ai.profiles.iter().find(|x| x.id == ai.active_id);
            let shown = match active {
                Some(a) => format!("{} · {}", a.label, a.model),
                None if ai.profiles.is_empty() => crate::i18n::tr("kein Modell eingerichtet").into_owned(),
                None => crate::i18n::tr("Modell wählen").into_owned(),
            };
            let mut chosen = None;
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!ai.profiles.is_empty(), |ui| {
                    // `.ai-model-pick:hover`: nur Rand und dunklere Schrift, keine Fläche.
                    let rect_id = egui::Id::unique("ai-model-pick-rect");
                    let hovered = ui.data(|d| d.get_temp::<egui::Rect>(rect_id)).is_some_and(|r| ui.rect_contains_pointer(r));
                    {
                        let v = ui.visuals_mut();
                        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                            w.bg_fill = Color32::TRANSPARENT;
                            w.weak_bg_fill = Color32::TRANSPARENT;
                            w.expansion = 0.0;
                        }
                        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::TRANSPARENT);
                        v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, p.divider);
                        v.widgets.active.bg_stroke = egui::Stroke::new(1.0, p.divider);
                        v.widgets.open.bg_stroke = egui::Stroke::new(1.0, p.divider);
                    }
                    let resp = egui::ComboBox::from_id_salt("ai-model-pick")
                        .width(pick_w)
                        .truncate()
                        .selected_text(egui::RichText::new(&shown).size(11.5).color(if hovered { p.text } else { p.dim }))
                        .show_ui(ui, |ui| {
                            for prof in &ai.profiles {
                                if ui.selectable_label(prof.id == ai.active_id, format!("{} · {}", prof.label, prof.model)).clicked() {
                                    chosen = Some(prof.id.clone());
                                }
                            }
                        });
                    ui.data_mut(|d| d.insert_temp(rect_id, resp.response.rect));
                    if let Some(a) = active {
                        resp.response.tip(format!("{} · {}", a.model, a.base_url));
                    }
                });
            });
            if let Some(id) = chosen {
                actions.push(Action::SetActive(id));
            }
        }
        let used = cui.min_rect().height() + 32.0;
        if (used - self.compose_h).abs() > 0.5 {
            self.compose_h = compose_height(used, rect.height());
            ctx.request_repaint();
        }

        for a in actions {
            match a {
                Action::Submit => {
                    if !self.draft.trim().is_empty() && !self.busy {
                        let d = std::mem::take(&mut self.draft);
                        self.send(st, &ctx, d);
                    }
                }
                Action::Command(prompt) => {
                    self.draft.clear();
                    self.cmd_sel = 0;
                    if !self.busy {
                        self.send(st, &ctx, prompt);
                    }
                }
                Action::ToggleTool(id) => {
                    if !self.open_tools.remove(&id) {
                        self.open_tools.insert(id);
                    }
                }
                Action::Undo => self.undo_last(st, &ctx),
                Action::Confirm(ok) => self.resolve_confirm(ok),
                Action::Stop => self.stop(),
                Action::Clear => self.clear(),
                Action::SetActive(id) => {
                    let mut ai = crate::secrets::load_ai(&st.settings);
                    ai.active_id = id;
                    crate::secrets::save_ai(&mut st.settings, &ai);
                }
            }
        }
    }

    fn empty_state(&self, ui: &mut Ui, p: &Palette, page_title: Option<&str>) {
        let mut job = egui::text::LayoutJob::default();
        let f = |font: FontId, color: Color32| egui::TextFormat { font_id: font, color, line_height: Some(19.4), ..Default::default() };
        match page_title {
            Some(t) => {
                let pre = crate::i18n::tr("Frage etwas zu ");
                let post = crate::i18n::tr(" oder zu all deinen Notizen.");
                job.append(&pre, 0.0, f(theme::body(12.5), p.dim));
                job.append(t, 0.0, f(theme::bold(12.5), p.dim));
                job.append(&post, 0.0, f(theme::body(12.5), p.dim));
            }
            None => {
                let all = crate::i18n::tr("Frage etwas zu deinen Notizen.");
                job.append(&all, 0.0, f(theme::body(12.5), p.dim));
            }
        }
        job.wrap.max_width = ui.available_width();
        ui.label(job);
    }
}

enum Action {
    Submit,
    Command(String),
    ToggleTool(String),
    Undo,
    Confirm(bool),
    Stop,
    Clear,
    SetActive(String),
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn small_btn(ui: &mut Ui, p: &Palette, label: &str, primary: bool, enabled: bool) -> bool {
    let label = crate::i18n::tr(label);
    let font = if primary { theme::semibold(12.5) } else { theme::body(12.5) };
    let g = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font, if primary { p.on_btn() } else { p.text }));
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 26.0), if enabled { Sense::click() } else { Sense::hover() });
    let hov = enabled && resp.hovered();
    if primary {
        let fill = if !enabled { p.btn_fill(false).gamma_multiply(0.45) } else { p.btn_fill(hov) };
        ui.painter().rect_filled(r, theme::R_MD, fill);
    } else {
        ui.painter().rect_filled(r, theme::R_MD, if hov { p.hover } else { Color32::TRANSPARENT });
        ui.painter().rect_stroke(r, theme::R_MD, egui::Stroke::new(1.0, p.control()), egui::StrokeKind::Inside);
    }
    let gs = g.size();
    ui.painter().galley(r.center() - gs / 2.0, g, Color32::PLACEHOLDER);
    super::widgets::focus_ring(ui, &resp, r, theme::R_MD, p);
    enabled && resp.clicked()
}

fn fmt(font: FontId, color: Color32) -> egui::TextFormat {
    egui::TextFormat { font_id: font, color, line_height: Some(20.0), ..Default::default() }
}

fn append_inline(job: &mut egui::text::LayoutJob, p: &Palette, raw: &str, size: f32, color: Color32, base_bold: bool) {
    for (style, t) in inline(raw) {
        let f = match style {
            Style::Plain => fmt(if base_bold { theme::bold(size) } else { theme::body(size) }, color),
            Style::Bold => fmt(theme::bold(size), color),
            Style::Italic => fmt(FontId::new(size, FontFamily::Name(theme::ITALIC.into())), color),
            Style::Code => egui::TextFormat { background: p.accent_tint, ..fmt(mono(size - 1.0), color) },
        };
        job.append(&t, 0.0, f);
    }
}

fn prose(ui: &mut Ui, p: &Palette, text_: &str) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let w = ui.available_width();
        for b in blocks_of(text_) {
            match b {
                Block::P(lines) => {
                    let mut job = egui::text::LayoutJob::default();
                    for (i, l) in lines.iter().enumerate() {
                        if i > 0 {
                            job.append("\n", 0.0, fmt(theme::body(13.0), p.text));
                        }
                        append_inline(&mut job, p, l, 13.0, p.text, false);
                    }
                    job.wrap.max_width = w;
                    ui.label(job);
                }
                Block::H(level, t) => {
                    ui.add_space(4.0);
                    let mut job = egui::text::LayoutJob::default();
                    if level == 1 {
                        append_inline(&mut job, p, &t, 13.0, p.text, true);
                    } else {
                        append_inline(&mut job, p, &t, 12.5, p.dim, true);
                    }
                    job.wrap.max_width = w;
                    ui.label(job);
                }
                Block::Ul(items) => list(ui, p, &items, None, w),
                Block::Ol(items) => list(ui, p, &items, Some(1), w),
                Block::Code(lines) => {
                    egui::Frame::new().fill(p.bg).stroke(egui::Stroke::new(1.0, p.divider)).inner_margin(egui::Margin::symmetric(9, 7)).show(ui, |ui| {
                        ui.set_width(w - 18.0);
                        ui.label(egui::RichText::new(lines.join("\n")).font(mono(12.0)).color(p.text));
                    });
                }
                Block::Math(tex) => {
                    if !super::mathlayout::show(ui, p.text, &tex, 15.0, w) {
                        // Nicht setzbar (z. B. Matrix): wie bisher als Unicode.
                        let mut job = egui::text::LayoutJob::default();
                        append_inline(&mut job, p, &format!("$${tex}$$"), 13.0, p.text, false);
                        job.wrap.max_width = w;
                        ui.label(job);
                    }
                }
                Block::Hr => {
                    let (r, _) = ui.allocate_exact_size(vec2(w, 4.0), Sense::hover());
                    hline(ui.painter(), r.left(), r.right(), r.center().y, 1.0, p.divider);
                }
            }
        }
    });
}

fn list(ui: &mut Ui, p: &Palette, items: &[String], numbered: Option<usize>, w: f32) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        for (i, it) in items.iter().enumerate() {
            let mut job = egui::text::LayoutJob::default();
            append_inline(&mut job, p, it, 13.0, p.text, false);
            job.wrap.max_width = w - 18.0;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
            let mark = match numbered {
                Some(start) => format!("{}.", start + i),
                None => "•".into(),
            };
            text(ui, ui.painter(), pos2(r.left() + 4.0, r.top() + 10.0), Align2::LEFT_CENTER, &mark, theme::body(13.0), p.text);
            ui.painter().galley(pos2(r.left() + 18.0, r.top()), g, p.text);
        }
    });
}

fn msg_ui(ui: &mut Ui, p: &Palette, m: &Msg, open: &mut HashSet<String>, actions: &mut Vec<Action>, _running: bool) {
    if m.user {
        let t = m.parts.iter().map(|x| if let Part::Text(t) = x { t.as_str() } else { "" }).collect::<String>();
        let w = ui.available_width();
        let g = ui.fonts_mut(|f| f.layout(t, theme::semibold(13.0), p.text, w - 18.0 - 2.0));
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y + 12.0), Sense::hover());
        ui.painter().rect_filled(r, theme::R_SM, p.accent_tint);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, p.accent);
        ui.painter().galley(pos2(r.left() + 11.0, r.top() + 6.0), g, p.text);
        return;
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for part in &m.parts {
            match part {
                Part::Text(t) => prose(ui, p, t),
                Part::Tool(run) => tool_row(ui, p, run, open.contains(&run.id), actions),
            }
        }
        if let Some(c) = &m.changes {
            let w = ui.available_width();
            ui.add_space(2.0);
            use crate::i18n::{tr, tr_fmt};
            let msg = if c.undone {
                let extra = if c.notes.is_empty() { String::new() } else { format!(" {}.", c.notes.join("; ")) };
                tr_fmt("Zurückgenommen.{}", &[&extra])
            } else if c.count == 1 {
                tr("1 Änderung an deinen Notizen.").into_owned()
            } else {
                tr_fmt("{} Änderungen an deinen Notizen.", &[&c.count.to_string()])
            };
            let btn_w = if c.undone { 0.0 } else { 92.0 };
            let g = ui.fonts_mut(|f| f.layout(msg, theme::body(11.5), p.dim, w - 18.0 - btn_w));
            let (r, _) = ui.allocate_exact_size(vec2(w, (g.size().y + 10.0).max(26.0)), Sense::hover());
            if !c.undone {
                ui.painter().rect_filled(r, theme::R_SM, p.accent_tint);
            }
            ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(2.0, r.height())), 0.0, if c.undone { p.divider } else { p.accent });
            ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, p.dim);
            if !c.undone {
                let br = Rect::from_min_size(pos2(r.right() - 8.0 - 84.0, r.center().y - 10.0), vec2(84.0, 20.0));
                let resp = ui.interact(br, ui.scope_id().with(("ai-undo", r.min.y as i32)), Sense::click());
                ui.painter().rect_filled(br, 0.0, p.paper);
                rect_stroke_inside(ui.painter(), br, 1.0, if resp.hovered() { p.accent } else { p.divider });
                text(ui, ui.painter(), br.center(), Align2::CENTER_CENTER, "zurücknehmen", theme::body(11.5), p.text);
                if resp.clicked() {
                    actions.push(Action::Undo);
                }
            }
        }
    });
}

fn tool_row(ui: &mut Ui, p: &Palette, run: &ToolRun, is_open: bool, actions: &mut Vec<Action>) {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
    let border = if run.ok == Some(false) { p.accent700 } else { p.divider };
    let fg = if resp.hovered() { p.text } else { p.dim };
    let dot = match run.ok {
        None => {
            let t = ui.input(|i| i.time);
            p.accent.gamma_multiply(0.25 + 0.75 * ((t * std::f64::consts::PI).cos().abs() as f32))
        }
        Some(true) => theme::mix_t(p.accent, 0.55),
        Some(false) => p.accent700,
    };
    ui.painter().circle_filled(pos2(r.left() + 2.0 + 6.0 + 3.0, r.center().y), 3.0, dot);
    let chev = if is_open { "▾" } else { "▸" };
    let cw = 12.0;
    let ng = ui.fonts_mut(|f| f.layout_no_wrap(run.name.clone(), mono(10.5), p.dim.gamma_multiply(0.7)));
    let nx = r.right() - 6.0 - cw - 6.0 - ng.size().x;
    let lg = galley_elided(ui, &run.label, theme::body(11.5), fg, (nx - 6.0 - (r.left() + 20.0)).max(10.0));
    put(ui.painter(), lg, pos2(r.left() + 20.0, r.center().y), Align2::LEFT_CENTER);
    let ngs = ng.size();
    ui.painter().galley(pos2(nx, r.center().y - ngs.y / 2.0), ng, p.dim);
    text(ui, ui.painter(), pos2(r.right() - 6.0 - cw / 2.0, r.center().y), Align2::CENTER_CENTER, chev, theme::body(11.0), fg);
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        actions.push(Action::ToggleTool(run.id.clone()));
    }
    let mut bottom = r.bottom();
    if is_open {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(w - 14.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let cap = |ui: &mut Ui, t: &str| {
                        ui.add_space(4.0);
                        let t = crate::i18n::tr(t).to_uppercase();
                        ui.label(egui::RichText::new(t).size(10.0).color(p.dim).extra_letter_spacing(0.6));
                    };
                    let pre = |ui: &mut Ui, t: &str| {
                        egui::Frame::new().fill(p.bg).stroke(egui::Stroke::new(1.0, p.divider)).inner_margin(egui::Margin::symmetric(7, 5)).show(ui, |ui| {
                            ui.set_width(w - 14.0 - 16.0);
                            egui::ScrollArea::vertical().id_salt(("ai-pre", t.len(), ui.next_auto_id())).max_height(180.0).show(ui, |ui| {
                                ui.label(egui::RichText::new(t).font(mono(11.0)).color(p.text));
                            });
                        });
                    };
                    if !run.detail.is_empty() {
                        cap(ui, "Anfrage");
                        pre(ui, &run.detail);
                    }
                    cap(ui, if run.ok == Some(false) { "Fehler" } else { "Ergebnis" });
                    let body = run.result.clone().unwrap_or_else(|| if run.ok.is_none() { crate::i18n::tr("Läuft …").into_owned() } else { crate::i18n::tr(&run.summary).into_owned() });
                    pre(ui, &body);
                    ui.add_space(4.0);
                });
            });
            bottom = ui.min_rect().bottom();
        });
    }
    ui.painter().rect_filled(Rect::from_min_max(pos2(r.left(), r.top()), pos2(r.left() + 2.0, bottom)), 0.0, border);
}

fn confirm_card(ui: &mut Ui, p: &Palette, pending: &Pending, actions: &mut Vec<Action>) {
    let w = ui.available_width();
    let shadow = egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(if p.dark_mode() { 90 } else { 36 }) };
    egui::Frame::new().fill(p.paper).stroke(egui::Stroke::new(1.0, p.accent)).shadow(shadow).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(w - 26.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(egui::RichText::new(crate::i18n::tr(&format!("Der Assistent möchte „{}“ ändern:", pending.title)).into_owned()).font(theme::semibold(13.0)).color(p.text));
        ui.add_space(3.0);
        for item in pending.items.iter().take(12) {
            let color = match item.chars().next() {
                Some('−') => Color32::from_rgb(0xb4, 0x23, 0x18),
                Some('+') => Color32::from_rgb(0x15, 0x80, 0x3d),
                _ => p.text,
            };
            ui.label(egui::RichText::new(item).size(13.0).color(color));
        }
        if pending.items.len() > 12 {
            let more = crate::i18n::tr_fmt("… und {} weitere", &[&(pending.items.len() - 12).to_string()]);
            ui.label(egui::RichText::new(more).size(13.0).color(p.text));
        }
        if !pending.diffs.is_empty() {
            let id = ui.make_persistent_id("ai-diff");
            let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
            let label = if open { "Vorher/Nachher ausblenden" } else { "Vorher/Nachher anzeigen" };
            ui.add_space(3.0);
            if small_btn(ui, p, label, false, true) {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            if open {
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for diff in &pending.diffs {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(&diff.handle).size(11.0).color(p.dim));
                        ui.add(egui::Label::new(diff_job(p, &diff.parts)).wrap());
                    }
                });
            }
        }
        ui.add_space(5.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 26.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if small_btn(ui, p, "Übernehmen", true, true) {
                actions.push(Action::Confirm(true));
            }
            if small_btn(ui, p, "Verwerfen", false, true) {
                actions.push(Action::Confirm(false));
            }
        });
    });
}

/// Gestrichenes rot und durchgestrichen, Neues grün hinterlegt.
pub(super) fn diff_job(p: &Palette, parts: &[(DiffKind, String)]) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let font = theme::body(13.0);
    for (kind, text) in parts {
        let mut format = egui::TextFormat { font_id: font.clone(), color: p.text, ..Default::default() };
        match kind {
            DiffKind::Same => {}
            DiffKind::Removed => {
                format.color = Color32::from_rgb(0xb4, 0x23, 0x18);
                format.strikethrough = egui::Stroke::new(1.0, format.color);
            }
            DiffKind::Added => {
                format.color = Color32::from_rgb(0x15, 0x80, 0x3d);
                format.background = Color32::from_rgba_unmultiplied(0x15, 0x80, 0x3d, 36);
            }
        }
        job.append(text, 0.0, format);
        // Ohne Leerraum am Ende würden altes und neues Wort zusammenkleben.
        if !text.ends_with(char::is_whitespace) {
            job.append(" ", 0.0, egui::TextFormat { font_id: font.clone(), color: p.text, ..Default::default() });
        }
    }
    job
}

/* ---------- Was der Benutzer vor sich hat (util/editorContext.ts) ---------- */

fn tool_name(t: Tool) -> &'static str {
    match t {
        Tool::Select => "select",
        Tool::Pen => "pen",
        Tool::Highlighter => "highlighter",
        Tool::Eraser => "eraser",
        Tool::Lasso => "lasso",
        Tool::Fill => "fill",
        Tool::Shape => "shape",
    }
}

/// Liegt die offene Seite in einem geschützten Abschnitt? Dann geht nichts davon an den Assistenten.
fn page_is_protected(st: &State) -> bool {
    st.current_file.as_deref().is_some_and(|f| st.lock_root(f).is_some())
}

pub fn editor_context(st: &State, stage: Rect) -> EditorContext {
    let v = st.viewport;
    let visible = if stage.is_positive() {
        let w = stage.width() as f64;
        let h = stage.height() as f64;
        Some([(-v.tx / v.zoom).round() as i64, (-v.ty / v.zoom).round() as i64, ((-v.tx + w) / v.zoom).round() as i64, ((-v.ty + h) / v.zoom).round() as i64])
    } else {
        None
    };
    let hidden_page = page_is_protected(st);
    let page = st.doc.as_ref().filter(|_| !hidden_page).map(|d| d.to_page());
    let handles = page.as_ref().map(page_handles).unwrap_or_default();
    let overlaps = |b: [f64; 4]| visible.map(|[x0, y0, x1, y1]| b[0] < x1 as f64 && b[2] > x0 as f64 && b[1] < y1 as f64 && b[3] > y0 as f64).unwrap_or(true);
    let mut visible_handles = Vec::new();
    let mut hidden = 0;
    for (h, el) in &handles.elements {
        let (w, hh) = element_box(el);
        if overlaps([el.x(), el.y(), el.x() + w, el.y() + hh]) {
            visible_handles.push(h.clone());
        } else {
            hidden += 1;
        }
    }
    for b in &handles.ink {
        if overlaps(b.bbox) {
            visible_handles.push(b.handle.clone());
        } else {
            hidden += 1;
        }
    }
    EditorContext {
        file: st.current_file.clone().filter(|_| !hidden_page),
        title: page.as_ref().map(|p| p.title.clone()),
        tool: tool_name(st.tool).into(),
        zoom: v.zoom,
        visible,
        visible_handles,
        hidden,
        selection: st.selection.iter().filter(|_| !hidden_page).map(|id| handles.handle_of.get(id).cloned().unwrap_or_else(|| id.clone())).collect(),
        selected_strokes: if hidden_page { 0 } else { st.selected_strokes.len() },
        selected_ink: handles.ink.iter().filter(|b| b.stroke_ids.iter().any(|id| st.selected_strokes.contains(id))).map(|b| b.handle.clone()).collect(),
        editing: st.editing_id.as_ref().and_then(|id| handles.handle_of.get(id).cloned()),
        changes: None,
    }
}

/* ---------- Rastern (canvas/rasterize.tsx) ---------- */

/// Ausschnitte für rasterizePage bzw. rasterizeTiles.
fn shots_for(region: Option<Bbox>, bounds: Bbox, tiles: bool, max_edge: f64) -> Vec<(Bbox, Bbox, f64, [u32; 2])> {
    let one = |region: Bbox| {
        let x0 = region[0] - PADDING;
        let y0 = region[1] - PADDING;
        let w = (region[2] - region[0] + PADDING * 2.0).max(1.0);
        let h = (region[3] - region[1] + PADDING * 2.0).max(1.0);
        let scale = (max_edge / w.max(h)).min(1.5);
        let px = [((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1)];
        (region, [x0, y0, x0 + w, y0 + h], scale, px)
    };
    if !tiles {
        return vec![one(region.unwrap_or(bounds))];
    }
    let [x0, y0, x1, y1] = bounds;
    let w = (x1 - x0).max(1.0);
    let h = (y1 - y0).max(1.0);
    let count = ((h / (w * 1.3)).ceil().max(1.0) as usize).min(4);
    let band = h / count as f64;
    (0..count)
        .map(|i| {
            let r = [x0.round(), (y0 + i as f64 * band).round(), x1.round(), (y0 + (i + 1) as f64 * band).round()];
            one(r)
        })
        .collect()
}

fn encode_png(img: &egui::ColorImage) -> Option<String> {
    let [w, h] = img.resolution();
    let mut rgb = Vec::with_capacity(w * h * 3);
    for c in img.pixels().iter() {
        rgb.extend_from_slice(&[c.r(), c.g(), c.b()]);
    }
    let buf = image::RgbImage::from_raw(w as u32, h as u32, rgb)?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(out.into_inner()))
}

impl RasterJob {
    fn new(file: String, region: Option<Bbox>, ink_only: bool, max_edge: f64, tiles: bool, reply: RasterReply) -> RasterJob {
        RasterJob { file, region, ink_only, max_edge, tiles, reply, doc: None, section: String::new(), shots: vec![], next: 0, results: vec![], waiting: None, retries: 0 }
    }
    fn fail(self, e: String) {
        match self.reply {
            RasterReply::One(tx) => {
                let _ = tx.send(Err(e));
            }
            RasterReply::Tiles(tx) => {
                let _ = tx.send(Err(e));
            }
        }
    }
    fn finish(self) {
        match self.reply {
            RasterReply::One(tx) => {
                let _ = tx.send(Ok(self.results.into_iter().next().map(|(_, png)| png).unwrap_or_default()));
            }
            RasterReply::Tiles(tx) => {
                let _ = tx.send(Ok(self.results));
            }
        }
    }
}

/// Höhe der Eingabe unten: mindestens 80, höchstens 60 % des Panels.
fn compose_height(used: f32, panel: f32) -> f32 {
    used.min(panel * 0.6).max(80.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_height_survives_a_tiny_window() {
        // `clamp` bräche ab, sobald 60 % der Höhe unter dem Mindestmass liegen.
        for h in [-20.0, 0.0, 100.0, 133.0] {
            assert_eq!(compose_height(150.0, h), 80.0);
        }
        assert_eq!(compose_height(150.0, 800.0), 150.0);
        assert!((compose_height(900.0, 800.0) - 480.0).abs() < 0.01);
    }

    #[test]
    fn shots() {
        let s = shots_for(None, [0.0, 0.0, 400.0, 300.0], false, MAX_EDGE);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].3, [672, 522]);
        let t = shots_for(None, [0.0, 0.0, 500.0, 3000.0], true, MAX_EDGE);
        assert_eq!(t.len(), 4);
        assert_eq!(t[3].0[3], 3000.0);
    }
}

/// Das „/“-Menü über dem Eingabefeld. Gibt den angeklickten Eintrag zurück.
fn command_menu(ui: &mut Ui, p: &Palette, items: &[(&'static str, String)], sel: usize, bottom_left: egui::Pos2, w: f32) -> Option<usize> {
    let mut clicked = None;
    egui::Area::new(egui::Id::unique("ai-commands"))
        .order(egui::Order::Foreground)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(bottom_left)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            egui::Frame::new().fill(p.paper).stroke(egui::Stroke::new(1.0, p.divider)).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                ui.set_width(w - 8.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (label, prompt)) in items.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(w - 8.0, 40.0), Sense::click());
                    let active = i == sel || resp.hovered();
                    if active {
                        ui.painter().rect_filled(r, theme::R_SM, p.accent_tint);
                    }
                    text(ui, ui.painter(), pos2(r.left() + 10.0, r.top() + 12.0), Align2::LEFT_CENTER, &format!("/{}", label.to_lowercase()), theme::semibold(12.5), if active { p.accent700 } else { p.text });
                    let g = galley_elided_raw(ui, prompt, theme::body(11.0), p.dim, r.width() - 20.0);
                    put(ui.painter(), g, pos2(r.left() + 10.0, r.top() + 28.0), Align2::LEFT_CENTER);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        clicked = Some(i);
                    }
                }
            });
        });
    clicked
}
