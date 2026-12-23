//! Linke Spalte: Speicherorte, Notizbücher und Abschnitte (`NotebookRail.tsx`).

use super::widgets::*;
use super::{theme, Env};
use super::state::State;
use egui::{pos2, Align2, Color32, Rect, Sense, Ui};
use pn_core::types::{NotebookNode, SectionNode};
use std::collections::HashSet;

pub const INDENT_PER_LEVEL: f32 = 16.0;
fn nb_h() -> f32 {
    if super::compact::touch() { 46.0 } else { 36.0 }
}
fn sec_h() -> f32 {
    if super::compact::touch() { 42.0 } else { 30.0 }
}
/// Text eines Abschnitts der obersten Ebene (ab linkem Rand).
const SEC_X: f32 = 60.0;
const OPEN_TIME: f32 = 0.16;
const RAIL_X0: f32 = 12.0;
const RAIL_X1: f32 = 32.0;
pub const HEADER_H: f32 = 44.0;
pub const FOOTER_H: f32 = 55.0;

pub const COLORS: [&str; 16] = [
    "#e11d48", "#f59e0b", "#16a34a", "#0891b2", "#2563eb", "#7c3aed", "#db2777", "#64748b", "#ea580c", "#65a30d", "#0d9488", "#0284c7",
    "#4f46e5", "#c026d3", "#92400e", "#1e293b",
];

#[derive(Default)]
pub struct Rail {
    expanded: HashSet<String>,
    pub renaming: Option<(String, String)>,
    renaming_space: Option<(String, String)>,
    scroll: f32,
    last_active_nb: Option<String>,
    last_active_sec: Option<String>,
    drag_nb: Option<String>,
    drag_sec: Option<(String, Vec<String>)>,
    dnd: super::dnd::Dnd,
    /// Auf- und Zugeklapptes aus den Einstellungen geladen (einmal beim Start).
    restored: bool,
    /// Zuletzt gespeicherter Stand (aufgeklappte Pfade, zugeklappte Speicherorte).
    saved: Option<(Vec<String>, Vec<String>)>,
    /// Wo die Markierung in diesem Bild hingehört (Zeile und ihre Farbe).
    selected: Option<(Rect, Color32)>,
}

fn ancestors(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').collect();
    (1..parts.len()).map(|i| parts[..i].join("/")).collect()
}

fn flatten(secs: &[SectionNode], out: &mut Vec<String>) {
    for s in secs {
        out.push(s.path.clone());
        flatten(&s.sections, out);
    }
}

pub enum Action {
    SelectNotebook(String),
    SelectSection(String, String),
    ToggleExpand(String),
    ToggleSpace(String),
    AddNotebook(Option<String>),
    AddSection(String, String),
    AddPage(String),
    Rename(String),
    RenameSpace(String, String),
    Trash(String, String),
    Color(String, Option<String>),
    RemoveSpace(String, String, String),
    MovePage(String, String),
    ReorderNb(String, String),
    MoveNbToSpace(String, String),
    ReorderSec(String, Vec<String>, String, String),
    ExportPdf(String),
    ExportArchive(String),
    ImportArchive(String),
    Protect(String),
    Unlock(String),
    Lock(String),
    Unprotect(String),
}

/// Kleines Schloss: gesperrt mit gefülltem, entsperrt mit hohlem Körper. Beide spiegelgleich,
/// und die Mitte liegt auf einer Pixelgrenze, damit es auch gerastert symmetrisch bleibt.
pub fn padlock(painter: &egui::Painter, c: egui::Pos2, locked: bool, color: egui::Color32) {
    let ppp = painter.ctx().pixels_per_point();
    let c = pos2((c.x * ppp).round() / ppp, (c.y * ppp).round() / ppp);
    let bow = (0..=12).map(|i| {
        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
        pos2(c.x + 3.0 * a.cos(), c.y - 2.0 + 3.0 * a.sin())
    });
    let shackle = std::iter::once(pos2(c.x - 3.0, c.y - 1.0)).chain(bow).chain(std::iter::once(pos2(c.x + 3.0, c.y - 1.0))).collect();
    painter.add(egui::Shape::line(shackle, egui::Stroke::new(1.5, color)));
    let body = Rect::from_min_max(pos2(c.x - 5.0, c.y - 1.0), pos2(c.x + 5.0, c.y + 6.0));
    if locked {
        painter.rect_filled(body, 1.5, color);
    } else {
        painter.rect_stroke(body, 1.5, egui::Stroke::new(1.5, color), egui::StrokeKind::Inside);
    }
}

/// Breite, die die Einträge des gerade offenen Kontextmenüs brauchen (wächst pro Bild, aus der
/// das Menü im nächsten Bild seine Breite nimmt).
fn menu_need_id() -> egui::Id {
    egui::Id::unique("pn-menu-need")
}
fn menu_need(ui: &Ui, w: f32) {
    let id = menu_need_id();
    ui.ctx().data_mut(|d| {
        let cur = d.get_temp::<f32>(id).unwrap_or(0.0);
        d.insert_temp(id, cur.max(w));
    });
}
const MENU_MIN_W: f32 = 168.0;
const MENU_ROW_H: f32 = 26.0;

/// Eintrag eines Kontextmenüs (`.context-menu-item`): beim Überfahren Akzent-Tönung mit dunklem
/// Akzent als Schrift, bei „gefährlichen“ Einträgen voller Akzent mit weisser Schrift.
/// Gefährliche Einträge (Löschen, Papierkorb) lösen auch mit Entf oder Rücktaste aus, solange
/// das Menü offen ist: Rechtsklick, ⌫, Enter.
pub fn menu_item(ui: &mut Ui, label: &str, danger: bool, p: &theme::Palette) -> bool {
    let label = crate::i18n::tr(label);
    let label = &*label;
    let font = theme::body(13.0);
    let g = ui.fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), p.text));
    let key_w = if danger { 22.0 } else { 0.0 };
    menu_need(ui, g.size().x + 24.0 + key_w + 8.0);
    let w = ui.available_width().max(MENU_MIN_W);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, MENU_ROW_H), Sense::click());
    let hovered = resp.hovered();
    let fg = match (hovered, danger) {
        (true, true) => {
            ui.painter().rect_filled(r, 6.0, p.btn_fill(false));
            p.on_btn()
        }
        (true, false) => {
            ui.painter().rect_filled(r, 6.0, p.hover_strong);
            p.text
        }
        _ => p.text,
    };
    ui.painter().text(egui::pos2(r.left() + 12.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, fg);
    let mut key = false;
    if danger {
        ui.painter().text(
            egui::pos2(r.right() - 12.0, r.center().y),
            egui::Align2::RIGHT_CENTER,
            "⌫",
            theme::body(12.0),
            if hovered { Color32::from_white_alpha(200) } else { p.dim },
        );
        key = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace) || i.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
    }
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked() || key
}

/// Trennlinie im Kontextmenü (`.context-menu-sep`).
pub fn menu_sep(ui: &mut Ui, p: &theme::Palette) {
    let w = ui.available_width().max(MENU_MIN_W);
    let (r, _) = ui.allocate_exact_size(egui::vec2(w, 9.0), Sense::hover());
    ui.painter().rect_filled(Rect::from_min_max(egui::pos2(r.left(), r.center().y - 0.5), egui::pos2(r.right(), r.center().y + 0.5)), 0.0, p.divider_soft);
}

/// Kontextmenü wie `ContextMenu.tsx`: Papier, Rand, weicher Schatten, optional eine Titelzeile.
/// So breit wie der längste Eintrag (mindestens `MENU_MIN_W`), nicht wie das Fenster.
pub trait PnMenu {
    fn pn_menu(&self, p: &theme::Palette, title: Option<&str>, add: impl FnOnce(&mut Ui));
}

impl PnMenu for egui::Response {
    fn pn_menu(&self, p: &theme::Palette, title: Option<&str>, add: impl FnOnce(&mut Ui)) {
        let frame = egui::Frame::new()
            .fill(p.paper)
            .corner_radius(9)
            .stroke(egui::Stroke::new(1.0, p.divider_soft))
            .inner_margin(egui::Margin::same(4))
            .shadow(egui::Shadow { offset: [0, 10], blur: 26, spread: 0, color: Color32::from_black_alpha(if p.dark_mode() { 110 } else { 34 }) });
        let width_id = self.id.with("pn-menu-w");
        egui::Popup::context_menu(self).frame(frame).show(|ui| {
            let w = ui.ctx().data(|d| d.get_temp::<f32>(width_id)).unwrap_or(MENU_MIN_W).clamp(MENU_MIN_W, 340.0);
            ui.ctx().data_mut(|d| d.insert_temp(menu_need_id(), 0.0f32));
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(t) = title {
                let t = crate::i18n::tr(t);
                let t = &*t;
                let (r, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), Sense::hover());
                let g = ui.fonts_mut(|f| {
                    let mut job = egui::text::LayoutJob::simple_singleline(t.to_string(), theme::bold(11.5), p.dim);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(w - 24.0);
                    f.layout_job(job)
                });
                ui.painter().galley(egui::pos2(r.left() + 12.0, r.center().y - g.size().y / 2.0), g, p.dim);
                ui.painter().rect_filled(Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 1.0), r.right_bottom()), 0.0, p.divider_soft);
                ui.add_space(4.0);
            }
            add(ui);
            let need = ui.ctx().data(|d| d.get_temp::<f32>(menu_need_id())).unwrap_or(0.0);
            let want = need.max(MENU_MIN_W).min(340.0);
            if (want - w).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(width_id, want));
                ui.ctx().request_repaint();
            }
        });
    }
}

pub fn color_menu(ui: &mut Ui, current: Option<&str>, p: &theme::Palette) -> Option<Option<String>> {
    let mut picked = None;
    const SW: f32 = 14.0;
    const GAP: f32 = 4.0;
    let per_row = 8usize;
    let rows = COLORS.len().div_ceil(per_row);
    menu_need(ui, 12.0 * 2.0 + per_row as f32 * SW + (per_row - 1) as f32 * GAP);
    let w = ui.available_width().max(MENU_MIN_W);
    let (head, _) = ui.allocate_exact_size(egui::vec2(w, 20.0), Sense::hover());
    ui.painter().text(egui::pos2(head.left() + 12.0, head.bottom() - 4.0), egui::Align2::LEFT_BOTTOM, &*crate::i18n::tr("Farbe"), theme::body(11.0), p.dim);
    let (area, _) = ui.allocate_exact_size(egui::vec2(w, rows as f32 * (SW + GAP) + 4.0), Sense::hover());
    for (i, c) in COLORS.iter().enumerate() {
        let col = theme::parse_css_color(c).unwrap_or(Color32::GRAY);
        let (row, colm) = (i / per_row, i % per_row);
        let r = Rect::from_min_size(egui::pos2(area.left() + 12.0 + colm as f32 * (SW + GAP), area.top() + 2.0 + row as f32 * (SW + GAP)), egui::vec2(SW, SW));
        let resp = ui.interact(r, ui.scope_id().with(("color", i)), Sense::click());
        ui.painter().rect_filled(r, 2.0, col);
        if current == Some(*c) {
            ui.painter().rect_stroke(r.expand(2.0), 3.0, egui::Stroke::new(1.5, p.text), egui::StrokeKind::Inside);
        } else if resp.hovered() {
            ui.painter().rect_stroke(r.expand(1.5), 3.0, egui::Stroke::new(1.0, p.dim), egui::StrokeKind::Inside);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            picked = Some(Some(c.to_string()));
        }
    }
    if current.is_some() && menu_item(ui, "Keine Farbe", false, p) {
        picked = Some(None);
    }
    picked
}

/// Inline-Umbenennen: Enter übernimmt, Escape bricht ab, Fokusverlust übernimmt.
/// Ergebnis: None = läuft noch, Some(None) = abgebrochen, Some(Some(name)) = übernommen.
pub fn inline_rename(ui: &mut Ui, rect: Rect, buf: &mut String, id: &str, font: egui::FontId) -> Option<Option<String>> {
    let id = ui.scope_id().with(("rename", id));
    let resp = ui.put(
        rect,
        egui::TextEdit::singleline(buf).id(id).font(font).margin(egui::Margin::symmetric(4, 2)),
    );
    if !resp.has_focus() && !resp.lost_focus() && ui.memory(|m| m.data.get_temp::<bool>(id.with("init")).is_none()) {
        resp.request_focus();
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
            let ccursor = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()));
            state.cursor.set_char_range(Some(ccursor));
            state.store(ui.ctx(), id);
        }
        ui.memory_mut(|m| m.data.insert_temp(id.with("init"), true));
        return None;
    }
    if resp.lost_focus() {
        ui.memory_mut(|m| m.data.remove::<bool>(id.with("init")));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return Some(None);
        }
        let t = buf.trim().to_string();
        return Some(if t.is_empty() { None } else { Some(t) });
    }
    None
}

impl Rail {
    /// Was in React die useEffects erledigten: Vorauswahl und Aufklappen.
    fn sync(&mut self, st: &mut State) {
        if st.tree.notebooks.is_empty() {
            return;
        }
        if !st.tree.notebooks.iter().any(|nb| Some(&nb.path) == st.active_notebook.as_ref()) {
            let first = st.tree.notebooks[0].path.clone();
            let keep_section = st.active_section.clone();
            st.set_active_notebook(Some(first));
            if keep_section.is_some() {
                st.active_section = keep_section;
            }
        }
        if st.active_notebook != self.last_active_nb {
            if let Some(nb) = &st.active_notebook {
                self.expanded.insert(nb.clone());
                if let Some(space) = nb.split('/').next() {
                    st.collapsed_spaces.remove(space);
                }
            }
            self.last_active_nb = st.active_notebook.clone();
        }
        if let Some(nb) = st.active_notebook.as_ref().and_then(|p| st.tree.find_notebook(p)) {
            let mut flat = Vec::new();
            flatten(&nb.sections, &mut flat);
            let ok = st.active_section.as_ref().map(|s| flat.contains(s)).unwrap_or(false);
            if !ok {
                // Lieber ein Abschnitt mit Seiten als ein leerer Ordner.
                let next = flat.iter().find(|p| st.tree.find_section(p).is_some_and(|s| !s.pages.is_empty())).or(flat.first()).cloned();
                if next != st.active_section {
                    st.set_active_section(next);
                }
            }
        }
        if st.active_section != self.last_active_sec {
            if let Some(s) = &st.active_section {
                for a in ancestors(s) {
                    self.expanded.insert(a);
                }
            }
            self.last_active_sec = st.active_section.clone();
        }
    }

    /// Auf- und Zugeklapptes über einen Neustart hinweg behalten.
    fn persist_folding(&mut self, st: &mut State) {
        let strings = |v: Option<&serde_json::Value>| -> Option<HashSet<String>> {
            v.and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        };
        if !self.restored {
            self.restored = true;
            if let Some(open) = strings(st.settings.ui("railExpanded")) {
                self.expanded = open;
                // Die zuletzt offene Stelle nicht wieder aufklappen: der gespeicherte Stand gilt.
                self.last_active_nb = st.active_notebook.clone();
                self.last_active_sec = st.active_section.clone();
            }
            if let Some(closed) = strings(st.settings.ui("collapsedSpaces")) {
                st.collapsed_spaces = closed;
            }
        }
        let mut open: Vec<String> = self.expanded.iter().cloned().collect();
        open.sort();
        let mut closed: Vec<String> = st.collapsed_spaces.iter().cloned().collect();
        closed.sort();
        let now = (open, closed);
        if self.saved.as_ref() != Some(&now) {
            st.settings.set_ui("railExpanded", serde_json::json!(now.0));
            st.settings.set_ui("collapsedSpaces", serde_json::json!(now.1));
            self.saved = Some(now);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, collapse: &mut bool) {
        self.persist_folding(st);
        self.sync(st);
        let p = env.pal.clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::side_bg(&p));

        if st.spaces.is_empty() {
            let r = rect.shrink2(egui::vec2(RAIL_X0, 18.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
            child.label(egui::RichText::new(crate::i18n::tr("Noch kein Speicherort eingerichtet.").into_owned()).color(p.dim));
            child.add_space(8.0);
            if super::widgets::primary_btn(&mut child, &p, "Ordner hinzufügen", 13.0, 32.0).clicked() {
                env.pick_space = true;
            }
            child.add_space(14.0);
            child.label(
                egui::RichText::new(
                    crate::i18n::tr("Tipp: Ein synchronisierter Ordner hält deine Notizen auf allen Geräten aktuell. Du kannst auch mehrere Ordner einrichten.").into_owned(),
                )
                .size(12.0)
                .color(p.dim),
            );
            return;
        }

        // Kopf
        let head = Rect::from_min_size(rect.min, egui::vec2(rect.width(), HEADER_H));
        text_spaced(ui, &painter, pos2(head.left() + 18.0, head.center().y), Align2::LEFT_CENTER, "NOTIZBÜCHER", theme::body(11.5), p.dim, 0.08);
        if !env.compact {
            let cb = Rect::from_center_size(pos2(head.right() - 12.0 - 12.0, head.center().y), egui::vec2(24.0, 24.0));
            let cresp = hit(ui, cb, "rail-collapse").tip("Notizbücher einklappen");
            if cresp.hovered() {
                painter.rect_filled(cb, 6.0, p.hover_strong);
            }
            double_chevron(&painter, cb.center(), true, if cresp.hovered() { p.text } else { p.dim });
            if cresp.clicked() {
                *collapse = true;
            }
        }

        // Fusszeile
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOTER_H), rect.max);
        let add = Rect::from_min_max(pos2(foot.left() + 12.0, foot.top() + 9.0), pos2(foot.right() - 12.0, foot.bottom() - 8.0));

        // Liste
        let list = Rect::from_min_max(pos2(rect.left(), head.bottom()), pos2(rect.right(), foot.top()));
        let mut actions = Vec::new();
        // Hintergrund zuerst anmelden: später angemeldete Zeilen liegen darüber und bekommen
        // ihre eigenen Klicks (sonst stiehlt das Hintergrundmenü den Rechtsklick).
        let list_resp = ui.interact(list, ui.scope_id().with("nb-list-bg"), Sense::click());
        let content_h = self.list(ui, st, env, list, &mut actions);
        let max_scroll = (content_h - list.height()).max(0.0);
        if ui.rect_contains_pointer(list) {
            let d = ui.input(|i| i.smooth_scroll_delta.y);
            self.scroll = (self.scroll - d).clamp(0.0, max_scroll);
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        list_resp.pn_menu(&p, None, |ui| {
            if menu_item(ui, "Neues Notizbuch", false, &p) {
                actions.push(Action::AddNotebook(None));
                ui.close();
            }
        });

        if pane_add(ui, &mut env.icons, &p, add, "Neues Notizbuch", "nb-add").tip("Im ersten erreichbaren Speicherort").clicked() {
            actions.push(Action::AddNotebook(None));
        }

        for a in actions {
            self.apply(a, st, env);
        }
    }

    fn list(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, list: Rect, actions: &mut Vec<Action>) -> f32 {
        let p = env.pal.clone();
        let painter = ui.painter_at(list);
        let mut y = list.top() - self.scroll;
        let x0 = list.left();
        let x1 = list.right();
        let spaces = st.spaces.clone();
        let pointer_up = ui.input(|i| i.pointer.any_released());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        self.dnd.begin_frame();
        if self.drag_nb.is_none() && self.drag_sec.is_none() {
            self.dnd.drag = None;
        }
        let in_list = ui.rect_contains_pointer(list);
        let invisible = {
            let mut i = painter.clone();
            i.set_invisible();
            i
        };

        // Die Markierung liegt unter allen Zeilen, ihr Platz steht aber erst danach fest.
        let slot = painter.add(egui::Shape::Noop);
        self.selected = None;
        for sp in &spaces {
            let open = !st.collapsed_spaces.contains(&sp.id);
            // Kopf des Speicherorts
            let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + 29.0));
            let vis = row.intersect(list);
            let resp = if vis.height() > 0.0 { hit(ui, vis, ("space", &sp.id)) } else { ui.interact(Rect::NOTHING, ui.scope_id().with(("space", &sp.id)), Sense::hover()) };
            let alpha = if sp.available { 1.0 } else { 0.6 };
            let dim = p.dim.gamma_multiply(alpha);
            let drop_ok = sp.available
                && self.drag_nb.as_ref().map(|n| st.tree.find_notebook(n).map(|nb| nb.space_id != sp.id).unwrap_or(false)).unwrap_or(false);
            let renaming_this = self.renaming_space.as_ref().map(|r| r.0 == sp.id).unwrap_or(false);
            twisty(&painter, pos2(x0 + RAIL_X0 + 8.0, row.center().y), open, dim);
            env.icons.paint(&painter, "Folder", pos2(x0 + 37.0, row.center().y), 13.0, dim);
            if renaming_this {
                let r = Rect::from_min_max(pos2(x0 + 50.0, row.top() + 3.0), pos2(x1 - 12.0, row.bottom() - 3.0));
                let (_, buf) = self.renaming_space.as_mut().unwrap();
                if let Some(res) = inline_rename(ui, r, buf, &sp.id, theme::body(12.5)) {
                    if let Some(n) = res {
                        actions.push(Action::RenameSpace(sp.id.clone(), n));
                    }
                    self.renaming_space = None;
                }
            } else {
                let g = galley_spaced_raw(ui, &sp.name.to_uppercase(), theme::body(11.5), dim, 0.08);
                let r = put(&painter, g, pos2(x0 + 50.0, row.center().y), Align2::LEFT_CENTER);
                if !sp.available {
                    text(ui, &painter, pos2(r.right() + 6.0, row.center().y), Align2::LEFT_CENTER, "nicht erreichbar", egui::FontId::new(11.0, egui::FontFamily::Name(theme::ITALIC.into())), Color32::from_rgb(0xb4, 0x53, 0x09));
                }
            }
            if resp.clicked() {
                actions.push(Action::ToggleSpace(sp.id.clone()));
            }
            if resp.double_clicked() {
                self.renaming_space = Some((sp.id.clone(), sp.name.clone()));
            }
            let resp = resp.tip(format!("Speicherort „{}“ ({})", sp.name, sp.path));
            resp.pn_menu(&p, Some(&sp.name), |ui| {
                if sp.available {
                    if menu_item(ui, "Neues Notizbuch hier", false, &p) {
                        actions.push(Action::AddNotebook(Some(sp.id.clone())));
                        ui.close();
                    }
                    if menu_item(ui, "Notizbuch importieren (.projectnotes) …", false, &p) {
                        actions.push(Action::ImportArchive(sp.id.clone()));
                        ui.close();
                    }
                }
                if menu_item(ui, "Umbenennen", false, &p) {
                    self.renaming_space = Some((sp.id.clone(), sp.name.clone()));
                    ui.close();
                }
                menu_sep(ui, &p);
                if menu_item(ui, "Aus der Liste entfernen", true, &p) {
                    actions.push(Action::RemoveSpace(sp.id.clone(), sp.name.clone(), sp.path.clone()));
                    ui.close();
                }
            });
            let group_top = y;
            y += 29.0;

            if sp.available && open {
                let nbs: Vec<NotebookNode> = st.tree.notebooks.iter().filter(|nb| nb.space_id == sp.id).cloned().collect();
                if nbs.is_empty() {
                    let label = if st.loading() { "wird geladen …" } else { "noch kein Notizbuch" };
                    let it = egui::FontId::new(12.0, egui::FontFamily::Name(theme::ITALIC.into()));
                    text(ui, &painter, pos2(x0 + RAIL_X1, y + 4.0), Align2::LEFT_TOP, label, it, p.dim);
                    y += 26.0;
                }
                // Umsortieren: die anderen Notizbücher machen Platz (siehe dnd.rs).
                let group = format!("nbs:{}", sp.id);
                let drop_at = if in_list { self.dnd.target(&group, pointer) } else { None };
                for nb in &nbs {
                    let shift = self.dnd.shift(ui.ctx(), &group, &nb.path, if in_list { pointer } else { None });
                    let pnt = if self.dnd.is_dragging(&nb.path) { &invisible } else { &painter };
                    let top = y;
                    let end = self.notebook(ui, st, env, pnt, list, nb, y + shift, actions);
                    y = end - shift;
                    self.dnd.record(&group, &nb.path, top, y - top);
                }
                if pointer_up {
                    if let (Some(from), Some((fi, ti))) = (self.drag_nb.clone(), drop_at) {
                        if fi != ti && self.dnd.is_dragging(&from) {
                            if let Some(target) = nbs.get(ti) {
                                actions.push(Action::ReorderNb(from, target.path.clone()));
                                self.drag_nb = None;
                                self.dnd.dropped();
                            }
                        }
                    }
                }
            }
            let group = Rect::from_min_max(pos2(x0, group_top), pos2(x1, y));
            if drop_ok && ui.rect_contains_pointer(group.intersect(list)) {
                rect_stroke_inside(&painter, group.shrink(1.0), 2.0, p.accent);
                if pointer_up {
                    if let Some(from) = self.drag_nb.take() {
                        actions.push(Action::MoveNbToSpace(from, sp.id.clone()));
                    }
                }
            }
            y += 6.0;
        }
        if pointer_up {
            self.drag_nb = None;
            self.drag_sec = None;
        } else if self.drag_nb.is_some() || self.drag_sec.is_some() {
            self.dnd.paint_ghost(ui.ctx(), &p);
        }
        if let Some((r, color)) = self.selected {
            // In Inhaltskoordinaten gleiten, damit Blättern die Markierung nicht nachziehen lässt.
            let origin = list.top() - self.scroll;
            let top = glide(ui.ctx(), egui::Id::unique("rail-sel-y"), r.top() - origin);
            let left = glide(ui.ctx(), egui::Id::unique("rail-sel-x"), r.left() - list.left());
            let r = Rect::from_min_max(pos2(list.left() + left, origin + top), pos2(r.right(), origin + top + r.height()));
            painter.set(slot, selection_pill(&p, r, color));
        }
        y + self.scroll - list.top() + 8.0
    }

    #[allow(clippy::too_many_arguments)]
    fn notebook(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, painter: &egui::Painter, list: Rect, nb: &NotebookNode, mut y: f32, actions: &mut Vec<Action>) -> f32 {
        let p = env.pal.clone();
        let (x0, x1) = (list.left(), list.right());
        let open = self.expanded.contains(&nb.path);
        let active = st.active_notebook.as_deref() == Some(nb.path.as_str());
        let color = nb.color.as_deref().and_then(theme::parse_css_color).unwrap_or(Color32::from_rgb(0x94, 0xa3, 0xb8));
        let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + nb_h()));
        let vis = row.intersect(list);
        let resp = ui.interact(vis, ui.scope_id().with(("nb", &nb.path)), Sense::click_and_drag());
        let pill = Rect::from_min_max(pos2(x0 + 8.0, row.top() + 2.0), pos2(x1 - 8.0, row.bottom() - 2.0));
        let hover = fade(ui.ctx(), resp.id.with("hover"), resp.hovered());
        if hover > 0.0 {
            painter.rect_filled(pill, theme::R_MD, p.hover.gamma_multiply(hover));
        }
        // Zugeklappt steht die Markierung beim Notizbuch selbst.
        if active && !open && !self.dnd.is_dragging(&nb.path) {
            self.selected = Some((pill, color));
        }
        let tw = Rect::from_center_size(pos2(x0 + 22.0, row.center().y), egui::vec2(16.0, 24.0));
        twisty(painter, tw.center(), open, if resp.hovered() { p.text } else { p.dim });
        painter.rect_filled(Rect::from_center_size(pos2(x0 + 39.0, row.center().y), egui::vec2(12.0, 12.0)), 3.0, color);
        let renaming = self.renaming.as_ref().map(|r| r.0 == nb.path).unwrap_or(false);
        if renaming {
            let r = Rect::from_min_max(pos2(x0 + 51.0, row.top() + 6.0), pos2(x1 - 10.0, row.bottom() - 6.0));
            let (_, buf) = self.renaming.as_mut().unwrap();
            if let Some(res) = inline_rename(ui, r, buf, &nb.path, theme::bold(13.5)) {
                if let Some(n) = res {
                    actions.push(Action::Rename(nb.path.clone()));
                    self.renaming = Some((nb.path.clone(), n));
                } else {
                    self.renaming = None;
                }
            }
        } else {
            let g = galley_elided_raw(ui, &nb.name, theme::semibold(14.0), p.text, x1 - 16.0 - (x0 + 53.0));
            put(painter, g, pos2(x0 + 53.0, row.center().y), Align2::LEFT_CENTER);
        }
        if resp.drag_started() {
            self.drag_nb = Some(nb.path.clone());
            self.dnd.start(&format!("nbs:{}", nb.space_id), &nb.path, &nb.name, row, ui.input(|i| i.pointer.press_origin()));
        }
        if resp.clicked() {
            let on_twisty = ui.input(|i| i.pointer.interact_pos()).map(|p| tw.contains(p)).unwrap_or(false);
            // Erster Klick wählt und klappt auf, ein weiterer auf das offene Notizbuch klappt zu.
            if on_twisty || (active && open && !resp.double_clicked()) {
                actions.push(Action::ToggleExpand(nb.path.clone()));
            } else {
                actions.push(Action::SelectNotebook(nb.path.clone()));
            }
        }
        if resp.double_clicked() {
            self.renaming = Some((nb.path.clone(), nb.name.clone()));
        }
        let resp = resp.tip(format!("Notizbuch „{}“ · Rechtsklick für weitere Aktionen", nb.name));
        if resp.secondary_clicked() {
            actions.push(Action::SelectNotebook(nb.path.clone()));
        }
        resp.pn_menu(&p, Some(&nb.name), |ui| {
            if menu_item(ui, "Neuer Abschnitt", false, &p) {
                actions.push(Action::AddSection(nb.path.clone(), nb.path.clone()));
                ui.close();
            }
            if menu_item(ui, "Umbenennen", false, &p) {
                self.renaming = Some((nb.path.clone(), nb.name.clone()));
                ui.close();
            }
            if let Some(c) = color_menu(ui, nb.color.as_deref(), &p) {
                actions.push(Action::Color(nb.path.clone(), c));
                ui.close();
            }
            menu_sep(ui, &p);
            if menu_item(ui, "Als PDF exportieren …", false, &p) {
                actions.push(Action::ExportPdf(nb.path.clone()));
                ui.close();
            }
            if menu_item(ui, "Als .projectnotes exportieren …", false, &p) {
                actions.push(Action::ExportArchive(nb.path.clone()));
                ui.close();
            }
            menu_sep(ui, &p);
            if menu_item(ui, "In den Papierkorb", true, &p) {
                actions.push(Action::Trash(nb.path.clone(), nb.name.clone()));
                ui.close();
            }
        });
        y += nb_h();

        let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("rail-open", &nb.path)), open, OPEN_TIME);
        if t > 0.0 {
            let top = y;
            // Höhe vorab: beim Auf- und Zuklappen wird darauf zugeschnitten.
            let h = self.sections_height(ui.ctx(), &nb.sections) + 2.0 + 32.0 + 4.0 + if nb.sections.is_empty() { 22.0 } else { 0.0 };
            let clip = Rect::from_min_max(list.min, pos2(list.right(), (top + h * t).min(list.bottom()).max(list.top())));
            let inner = painter.with_clip_rect(clip);
            y += 2.0;
            if nb.sections.is_empty() {
                let it = egui::FontId::new(12.0, egui::FontFamily::Name(theme::ITALIC.into()));
                text(ui, &inner, pos2(x0 + SEC_X, y + 3.0), Align2::LEFT_TOP, "noch keine", it, p.dim);
                y += 22.0;
            }
            // Führungslinie in Notizbuchfarbe: zeigt, was dazugehört.
            let lines_end = y + self.sections_height(ui.ctx(), &nb.sections);
            guide(&inner, x0 + 39.0, top, lines_end, color);
            let siblings: Vec<String> = nb.sections.iter().map(|s| s.path.clone()).collect();
            y = self.sections(ui, st, env, &inner, clip, &nb.path, &nb.path, &nb.sections, &siblings, color, 0, y, actions);
            // „+ Abschnitt“
            let r = Rect::from_min_max(pos2(x0 + SEC_X - 10.0, y + 2.0), pos2(x1 - 8.0, y + 30.0));
            let resp = hit(ui, r.intersect(clip), ("sec-add", &nb.path));
            let c = if resp.hovered() { p.accent } else { p.dim };
            text(ui, &inner, pos2(x0 + SEC_X, r.center().y), Align2::LEFT_CENTER, "+ Abschnitt", theme::body(12.5), c);
            if resp.clicked() {
                actions.push(Action::AddSection(nb.path.clone(), nb.path.clone()));
            }
            y += 32.0 + 4.0;
            debug_assert!((y - top - h).abs() < 1.0);
            y = top + h * t;
        }
        y + 4.0
    }

    fn sections_height(&self, ctx: &egui::Context, secs: &[SectionNode]) -> f32 {
        let mut h = 0.0;
        for s in secs {
            h += sec_h();
            if !s.sections.is_empty() {
                let t = ctx.animate_bool_with_time(egui::Id::unique(("rail-open", &s.path)), self.expanded.contains(&s.path), OPEN_TIME);
                if t > 0.0 {
                    h += self.sections_height(ctx, &s.sections) * t;
                }
            }
        }
        h
    }

    #[allow(clippy::too_many_arguments)]
    fn sections(
        &mut self,
        ui: &mut Ui,
        st: &mut State,
        env: &mut Env,
        painter: &egui::Painter,
        list: Rect,
        nb_path: &str,
        parent: &str,
        secs: &[SectionNode],
        siblings: &[String],
        inherited: Color32,
        depth: usize,
        mut y: f32,
        actions: &mut Vec<Action>,
    ) -> f32 {
        let p = env.pal.clone();
        let (x0, x1) = (list.left(), list.right());
        let group = format!("secs:{parent}");
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let in_list = ui.rect_contains_pointer(list);
        let drop_at = if in_list { self.dnd.target(&group, pointer) } else { None };
        let invisible = {
            let mut i = painter.clone();
            i.set_invisible();
            i
        };
        let outer = painter;
        for sec in secs {
            // Umsortieren: Lücke für den gezogenen Abschnitt, die anderen rücken nach.
            let shift = self.dnd.shift(ui.ctx(), &group, &sec.path, if in_list { pointer } else { None });
            let top = y;
            y += shift;
            let painter = if self.dnd.is_dragging(&sec.path) { &invisible } else { outer };
            let has_children = !sec.sections.is_empty();
            let open = self.expanded.contains(&sec.path);
            let color = sec.color.as_deref().and_then(theme::parse_css_color).unwrap_or(inherited);
            let current = st.active_section.as_deref() == Some(sec.path.as_str());
            let row = Rect::from_min_max(pos2(x0, y), pos2(x1, y + sec_h()));
            let vis = row.intersect(list);
            let resp = ui.interact(vis, ui.scope_id().with(("sec", &sec.path)), Sense::click_and_drag());
            let indent = depth as f32 * INDENT_PER_LEVEL;
            let bx = x0 + SEC_X + indent;
            let pill = Rect::from_min_max(pos2(bx - 10.0, row.top() + 1.0), pos2(x1 - 8.0, row.bottom() - 1.0));
            let hover = fade(ui.ctx(), resp.id.with("hover"), resp.hovered() && !current);
            if hover > 0.0 {
                painter.rect_filled(pill, theme::R_MD, p.hover_strong.gamma_multiply(hover));
            }
            // Steckt der offene Abschnitt in einer zugeklappten Gruppe, trägt sie die Markierung.
            let holds = has_children && !open && st.active_section.as_deref().is_some_and(|a| a.starts_with(&format!("{}/", sec.path)));
            if (current || holds) && !self.dnd.is_dragging(&sec.path) {
                self.selected = Some((pill, color));
            }
            // Seite aus der Seitenliste hierher ziehen: Abschnitt als Ziel hervorheben.
            if env.drag_page.is_some() && ui.rect_contains_pointer(vis) && !current {
                painter.rect_filled(pill, theme::R_MD, p.accent_tint);
                painter.rect_stroke(pill, theme::R_MD, egui::Stroke::new(1.0, p.accent), egui::StrokeKind::Inside);
                if ui.input(|i| i.pointer.any_released()) {
                    if let Some(file) = env.drag_page.take() {
                        actions.push(Action::MovePage(file, sec.path.clone()));
                    }
                }
            }
            // Gruppen klappt ein Winkel am rechten Rand auf.
            let tw = Rect::from_center_size(pos2(x1 - 22.0, row.center().y), egui::vec2(24.0, 24.0));
            if has_children {
                let over = resp.hovered() && ui.rect_contains_pointer(tw);
                if over {
                    painter.rect_filled(tw, theme::R_SM, p.hover_strong);
                }
                twisty(painter, tw.center(), open, if over { p.text } else { p.dim });
            }
            // Eigene Farbe (abweichend vom Notizbuch) als Punkt vor dem Namen.
            let mut nx = bx;
            if sec.color.is_some() {
                painter.circle_filled(pos2(nx + 3.0, row.center().y), 3.0, color);
                nx += 13.0;
            }
            let renaming = self.renaming.as_ref().map(|r| r.0 == sec.path).unwrap_or(false);
            if renaming {
                let r = Rect::from_min_max(pos2(nx - 4.0, row.top() + 4.0), pos2(x1 - 10.0, row.bottom() - 4.0));
                let (_, buf) = self.renaming.as_mut().unwrap();
                if let Some(res) = inline_rename(ui, r, buf, &sec.path, theme::body(13.0)) {
                    if let Some(n) = res {
                        actions.push(Action::Rename(sec.path.clone()));
                        self.renaming = Some((sec.path.clone(), n));
                    } else {
                        self.renaming = None;
                    }
                }
            } else {
                let font = if current { theme::semibold(13.0) } else { theme::body(13.0) };
                let mut right = if has_children { 38.0 } else { 14.0 };
                if sec.protected {
                    padlock(painter, pos2(x1 - right - 8.0, row.center().y), st.is_locked(&sec.path), p.dim);
                    right += 18.0;
                }
                let g = galley_elided_raw(ui, &sec.name, font, p.text, x1 - right - nx);
                put(painter, g, pos2(nx, row.center().y), Align2::LEFT_CENTER);
            }
            if resp.drag_started() {
                self.drag_sec = Some((sec.path.clone(), siblings.to_vec()));
                self.dnd.start(&group, &sec.path, &sec.name, row, ui.input(|i| i.pointer.press_origin()));
            }
            if resp.clicked() {
                let on_twisty = ui.input(|i| i.pointer.interact_pos()).map(|p| tw.contains(p)).unwrap_or(false);
                if has_children {
                    // Gruppe ohne eigene Seiten: wie ein Ordner nur auf- und zuklappen, damit nie eine
                    // leere Seitenliste erscheint. Mit Seiten: erst wählen und aufklappen, dann zuklappen.
                    if on_twisty || sec.pages.is_empty() || (current && open && !resp.double_clicked()) {
                        actions.push(Action::ToggleExpand(sec.path.clone()));
                    } else {
                        actions.push(Action::SelectSection(nb_path.to_string(), sec.path.clone()));
                        if !open {
                            actions.push(Action::ToggleExpand(sec.path.clone()));
                        }
                    }
                } else {
                    actions.push(Action::SelectSection(nb_path.to_string(), sec.path.clone()));
                }
            }
            if resp.double_clicked() {
                self.renaming = Some((sec.path.clone(), sec.name.clone()));
            }
            if resp.secondary_clicked() {
                actions.push(Action::SelectSection(nb_path.to_string(), sec.path.clone()));
            }
            let tip = if has_children {
                format!("Abschnittsgruppe „{}“ · Rechtsklick für weitere Aktionen", sec.name)
            } else {
                format!("Abschnitt „{}“ · Rechtsklick für weitere Aktionen", sec.name)
            };
            let resp = resp.tip(tip);
            resp.pn_menu(&p, Some(&sec.name), |ui| {
                if menu_item(ui, "Neue Seite", false, &p) {
                    actions.push(Action::AddPage(sec.path.clone()));
                    ui.close();
                }
                if menu_item(ui, "Neuer Unterabschnitt", false, &p) {
                    actions.push(Action::AddSection(sec.path.clone(), nb_path.to_string()));
                    ui.close();
                }
                if menu_item(ui, "Umbenennen", false, &p) {
                    self.renaming = Some((sec.path.clone(), sec.name.clone()));
                    ui.close();
                }
                if let Some(c) = color_menu(ui, sec.color.as_deref(), &p) {
                    actions.push(Action::Color(sec.path.clone(), c));
                    ui.close();
                }
                menu_sep(ui, &p);
                match st.lock_root(&sec.path) {
                    None => {
                        if menu_item(ui, "Mit Passwort schützen …", false, &p) {
                            actions.push(Action::Protect(sec.path.clone()));
                            ui.close();
                        }
                    }
                    Some(root) => {
                        if st.is_locked(&root) {
                            if menu_item(ui, "Entsperren …", false, &p) {
                                actions.push(Action::Unlock(root.clone()));
                                ui.close();
                            }
                        } else if menu_item(ui, "Jetzt sperren", false, &p) {
                            actions.push(Action::Lock(root.clone()));
                            ui.close();
                        }
                        // Aufheben nur dort, wo der Schutz eingerichtet ist.
                        if root == sec.path && menu_item(ui, "Passwortschutz aufheben …", false, &p) {
                            actions.push(Action::Unprotect(root));
                            ui.close();
                        }
                    }
                }
                menu_sep(ui, &p);
                if menu_item(ui, "Als PDF exportieren …", false, &p) {
                    actions.push(Action::ExportPdf(sec.path.clone()));
                    ui.close();
                }
                menu_sep(ui, &p);
                if menu_item(ui, "In den Papierkorb", true, &p) {
                    actions.push(Action::Trash(sec.path.clone(), sec.name.clone()));
                    ui.close();
                }
            });
            y += sec_h();
            if has_children {
                let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("rail-open", &sec.path)), open, OPEN_TIME);
                if t > 0.0 {
                    let h = self.sections_height(ui.ctx(), &sec.sections);
                    let clip = Rect::from_min_max(list.min, pos2(list.right(), (y + h * t).min(list.bottom()).max(list.top())));
                    let inner = painter.with_clip_rect(clip);
                    guide(&inner, bx + 2.0, y, y + h, color);
                    let sibs: Vec<String> = sec.sections.iter().map(|s| s.path.clone()).collect();
                    self.sections(ui, st, env, &inner, clip, nb_path, &sec.path, &sec.sections, &sibs, color, depth + 1, y, actions);
                    y += h * t;
                }
            }
            y -= shift;
            self.dnd.record(&group, &sec.path, top, y - top);
        }
        if ui.input(|i| i.pointer.any_released()) {
            if let (Some((from, sibs)), Some((fi, ti))) = (self.drag_sec.clone(), drop_at) {
                if fi != ti && sibs == siblings && self.dnd.is_dragging(&from) {
                    if let Some(target) = secs.get(ti) {
                        actions.push(Action::ReorderSec(parent.to_string(), sibs, from, target.path.clone()));
                        self.drag_sec = None;
                        self.dnd.dropped();
                    }
                }
            }
        }
        y
    }

    fn apply(&mut self, a: Action, st: &mut State, env: &mut Env) {
        match a {
            Action::SelectNotebook(p) => {
                if st.active_notebook.as_deref() != Some(p.as_str()) {
                    st.set_active_notebook(Some(p.clone()));
                }
                self.expanded.insert(p);
            }
            Action::SelectSection(nb, sec) => {
                env.activated = Some(super::compact::Activated::Section);
                if st.active_notebook.as_deref() != Some(nb.as_str()) {
                    st.set_active_notebook(Some(nb));
                }
                st.set_active_section(Some(sec));
            }
            Action::ToggleExpand(p) => {
                if !self.expanded.remove(&p) {
                    self.expanded.insert(p);
                }
            }
            Action::ToggleSpace(id) => {
                if !st.collapsed_spaces.remove(&id) {
                    st.collapsed_spaces.insert(id);
                }
            }
            Action::AddNotebook(space) => {
                let target = space.or_else(|| st.spaces.iter().find(|s| s.available).map(|s| s.id.clone()));
                if let Some(t) = target {
                    st.collapsed_spaces.remove(&t);
                    if let Some(p) = st.create_notebook(&t) {
                        self.expanded.insert(p.clone());
                        self.renaming = Some((p, "Neues Notizbuch".into()));
                    }
                }
            }
            Action::AddSection(parent, nb) => {
                if st.active_notebook.as_deref() != Some(nb.as_str()) {
                    st.set_active_notebook(Some(nb));
                }
                if let Some(p) = st.create_section(&parent) {
                    self.expanded.insert(parent);
                    self.renaming = Some((p, "Neuer Abschnitt".into()));
                }
            }
            Action::AddPage(sec) => {
                env.activated = Some(super::compact::Activated::Page);
                st.create_page(&sec);
            }
            Action::Rename(path) => {
                if let Some((p, name)) = self.renaming.take() {
                    if p == path {
                        let was_expanded = self.expanded.remove(&path);
                        st.rename(&path, &name);
                        if was_expanded {
                            // Neuer Pfad: das umbenannte Element bleibt aufgeklappt.
                            let parent = path.rsplit_once('/').map(|(a, _)| a.to_string()).unwrap_or_default();
                            let np = if parent.is_empty() { name.clone() } else { format!("{parent}/{}", pn_core::vault::sanitize_name(&name)) };
                            self.expanded.insert(np);
                        }
                    }
                }
            }
            Action::RenameSpace(id, name) => st.rename_space(&id, &name),
            Action::Trash(path, label) => {
                env.confirm = Some(super::Confirm {
                    text: format!("„{label}“ in den Papierkorb verschieben?"),
                    ok: "In den Papierkorb".into(),
                    action: Box::new(move |st: &mut State| st.trash(&path)),
                });
            }
            Action::Color(path, c) => st.set_color(&path, c.as_deref()),
            Action::Protect(path) => env.lock = Some(super::lockdialog::LockDialog::new(super::lockdialog::Mode::Protect, &path)),
            Action::Unlock(path) => env.lock = Some(super::lockdialog::LockDialog::new(super::lockdialog::Mode::Unlock, &path)),
            Action::Unprotect(path) => env.lock = Some(super::lockdialog::LockDialog::new(super::lockdialog::Mode::Unprotect, &path)),
            Action::Lock(path) => st.lock_section(&path),
            Action::RemoveSpace(id, name, path) => {
                env.confirm = Some(super::Confirm {
                    text: format!("„{name}“ aus der Liste entfernen?\n\nDie Notizen bleiben im Ordner {path} liegen."),
                    ok: "Entfernen".into(),
                    action: Box::new(move |st: &mut State| st.remove_space(&id)),
                });
            }
            Action::MovePage(file, sec) => {
                let source = file.rsplit_once('/').map(|(a, _)| a).unwrap_or("");
                if source != sec {
                    st.move_page(&file, &sec);
                }
            }
            Action::ReorderNb(from, target) => {
                let (Some(t), Some(s)) = (st.tree.find_notebook(&target).cloned(), st.tree.find_notebook(&from).cloned()) else { return };
                if t.space_id != s.space_id {
                    st.move_notebook(&from, &t.space_id);
                    return;
                }
                let sibs: Vec<String> = st.tree.notebooks.iter().filter(|nb| nb.space_id == t.space_id).map(|nb| nb.path.clone()).collect();
                st.set_order(&t.space_id, reorder(&sibs, &from, &target));
            }
            Action::MoveNbToSpace(from, space) => st.move_notebook(&from, &space),
            Action::ReorderSec(parent, sibs, from, target) => st.set_order(&parent, reorder(&sibs, &from, &target)),
            Action::ExportArchive(nb) => env.archive = Some(super::ArchiveReq::Export(nb)),
            Action::ImportArchive(space) => env.archive = Some(super::ArchiveReq::Import(space)),
            Action::ExportPdf(path) => {
                let name = path.rsplit('/').next().unwrap_or("Notizen").to_string();
                let is_nb = st.tree.notebooks.iter().any(|n| n.path == path);
                env.export_pdf = Some(if is_nb {
                    super::export_pdf::Scope::Notebook { path, name }
                } else {
                    super::export_pdf::Scope::Section { path, name }
                });
            }
        }
    }
}

/// Senkrechte Führungslinie neben den Unterpunkten.
fn guide(painter: &egui::Painter, x: f32, top: f32, bottom: f32, color: Color32) {
    if bottom - top > 8.0 {
        painter.rect_filled(Rect::from_min_max(pos2(x - 1.0, top + 2.0), pos2(x + 1.0, bottom - 4.0)), 1.0, color.gamma_multiply(0.4));
    }
}

/// Farbe eines Abschnitts: die eigene, sonst die geerbte vom Notizbuch bzw. der Gruppe darüber.
pub fn section_color(st: &State, path: &str) -> Option<Color32> {
    let mut all = ancestors(path);
    all.push(path.to_string());
    let mut color = None;
    for p in &all {
        let own = st.tree.find_notebook(p).and_then(|n| n.color.clone()).or_else(|| st.tree.find_section(p).and_then(|s| s.color.clone()));
        if let Some(c) = own.as_deref().and_then(theme::parse_css_color) {
            color = Some(c);
        }
    }
    color
}

/// Wie `util/reorder.ts`: `from` an die Stelle von `target` setzen; gespeichert werden Basisnamen.
pub fn reorder(siblings: &[String], from: &str, target: &str) -> Vec<String> {
    let mut next = siblings.to_vec();
    if let (Some(f), Some(t)) = (next.iter().position(|s| s == from), next.iter().position(|s| s == target)) {
        if f != t {
            let moved = next.remove(f);
            next.insert(t, moved);
        }
    }
    next.into_iter().map(|p| p.rsplit('/').next().unwrap_or(&p).to_string()).collect()
}
