//! Menüband oben (`Ribbon.tsx`): Register, Suche, Schnellzugriff und die Werkzeuggruppen.

use super::shapes::paint_shape;
use super::state::{Backstage, RibbonTab, State, Tool, Viewport};
use super::widgets::*;
use super::{theme, Env, FormatCmd};
use egui::{pos2, vec2, Align2, Color32, Rect, Response, Sense, Ui};
use pn_core::types::{PageBackground, ShapeKind};

pub const TABS_H: f32 = 45.0;
pub const BAR_H: f32 = 46.0;
pub const COMPACT_TOP_H: f32 = 52.0;
pub const COMPACT_TABS_H: f32 = 44.0;

pub const PEN_COLORS: [&str; 6] = ["#1b1d22", "#1d4ed8", "#dc2626", "#15803d", "#7c3aed", "#b45309"];
pub const HIGHLIGHT_COLORS: [&str; 5] = ["#ffe066", "#a7f3d0", "#bfdbfe", "#fbcfe8", "#fed7aa"];
pub const TEXT_COLORS: [&str; 8] = ["#171a1f", "#dc2626", "#1d4ed8", "#15803d", "#7c3aed", "#b45309", "#0891b2", "#64748b"];
pub const FILL_COLORS: [&str; 7] = ["#ffe066", "#a7f3d0", "#bfdbfe", "#fbcfe8", "#fed7aa", "#e5e7eb", "#ffffff"];
pub const LINE_WIDTHS: [f64; 5] = [1.0, 2.0, 3.0, 5.0, 8.0];
pub const FONT_SIZES: [u32; 13] = [10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 40, 48, 64];

pub struct TagDef {
    pub id: &'static str,
    pub label: &'static str,
    pub glyph: &'static str,
    pub color: Color32,
    pub key: Option<&'static str>,
}

pub const TAGS: [TagDef; 6] = [
    TagDef { id: "todo", label: "Aufgabe", glyph: "", color: Color32::from_rgb(0x25, 0x63, 0xeb), key: Some("1") },
    TagDef { id: "done", label: "Erledigt", glyph: "✓", color: Color32::from_rgb(0x16, 0xa3, 0x4a), key: None },
    TagDef { id: "important", label: "Wichtig", glyph: "★", color: Color32::from_rgb(0xd9, 0x77, 0x06), key: Some("2") },
    TagDef { id: "question", label: "Frage", glyph: "?", color: Color32::from_rgb(0x08, 0x91, 0xb2), key: Some("3") },
    TagDef { id: "idea", label: "Idee", glyph: "✦", color: Color32::from_rgb(0x7c, 0x3a, 0xed), key: Some("4") },
    TagDef { id: "definition", label: "Definition", glyph: "=", color: Color32::from_rgb(0xdb, 0x27, 0x77), key: Some("5") },
];

const SHAPES: [(ShapeKind, &str); 7] = [
    (ShapeKind::Rect, "Rechteck"),
    (ShapeKind::Rounded, "Abgerundet"),
    (ShapeKind::Ellipse, "Ellipse"),
    (ShapeKind::Triangle, "Dreieck"),
    (ShapeKind::Diamond, "Raute"),
    (ShapeKind::Line, "Linie"),
    (ShapeKind::Arrow, "Pfeil"),
];

#[derive(Default)]
pub struct Ribbon {
    pub search: String,
    pub search_focus: bool,
    pub font_size: Option<u32>,
    pub searcher: Option<super::search::Searcher>,
    pub search_open: bool,
    /// Handy: Suchfeld ersetzt den Titel.
    pub(super) compact_search: bool,
    pub(super) compact_scroll: f32,
}

/// Tag-Symbol (`.tag-chip`).
pub fn tag_chip(ui: &Ui, painter: &egui::Painter, center: egui::Pos2, size: f32, t: &TagDef) {
    let r = Rect::from_center_size(center, vec2(size, size));
    let round = if t.id == "question" { size / 2.0 } else { 4.0 * size / 16.0 };
    if t.id == "todo" {
        painter.rect_filled(r, round, Color32::WHITE);
        painter.rect_stroke(r, round, egui::Stroke::new(2.0 * size / 16.0, t.color), egui::StrokeKind::Inside);
    } else {
        painter.rect_filled(r, round, t.color);
        text(ui, painter, r.center(), Align2::CENTER_CENTER, t.glyph, theme::bold(11.0 * size / 16.0), Color32::WHITE);
    }
}

/// Eine Zeile Werkzeuggruppen mit fortlaufender x-Position.
struct Bar {
    x: f32,
    cy: f32,
    group_x: f32,
    first: bool,
    enabled: bool,
    /// Die Aktiv-Fläche zeichnet der Aufrufer selbst (gleitende Markierung).
    own_active: bool,
}

impl Bar {
    fn begin(&mut self) {
        if !self.first {
            self.x += 12.0;
        }
        self.group_x = self.x;
    }
    /// Gruppe abschliessen: nur ein feiner Trenner, keine Beschriftung (Name bleibt für den Code).
    fn end(&mut self, ui: &Ui, p: &theme::Palette, _label: &str) {
        self.x += 6.0;
        vline(ui.painter(), self.x, self.cy - 10.0, self.cy + 10.0, 1.0, p.divider_soft);
        self.x += 1.0;
        self.first = false;
    }
    /// Fläche für einen Knopf; zeichnet Hover/Aktiv und liefert die Antwort.
    fn btn(&mut self, ui: &mut Ui, p: &theme::Palette, id: &str, w: f32, active: bool, tip: &str) -> (Rect, Response) {
        let r = Rect::from_min_size(pos2(self.x, self.cy - 16.0), vec2(w, 32.0));
        self.x += w + 4.0;
        let resp = if self.enabled { ui.interact(r, ui.scope_id().with(("rb", id)), Sense::click()) } else { ui.interact(r, ui.scope_id().with(("rb", id)), Sense::hover()) };
        let painter = ui.painter();
        let on = fade(ui.ctx(), resp.id.with("an"), active && !self.own_active);
        let hover = fade(ui.ctx(), resp.id.with("maus"), resp.hovered() && self.enabled && !active);
        if hover > 0.0 {
            painter.rect_filled(r, 7.0, p.hover.gamma_multiply(hover));
        }
        if on > 0.0 {
            painter.rect_filled(r, 7.0, p.accent_tint.gamma_multiply(on));
        }
        super::widgets::focus_ring(ui, &resp, r, 7.0, p);
        let resp = if tip.is_empty() { resp } else { resp.tip(tip) };
        (r, resp)
    }
}

fn select_box(ui: &mut Ui, p: &theme::Palette, bar: &mut Bar, id: &str, w: f32, label: &str, tip: &str) -> Response {
    let r = Rect::from_min_size(pos2(bar.x, bar.cy - 16.0), vec2(w, 32.0));
    bar.x += w + 4.0;
    let resp = ui.interact(r, ui.scope_id().with(("sel", id)), if bar.enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();
    painter.rect_filled(r, 7.0, if resp.hovered() && bar.enabled { p.surface2 } else { p.surface });
    text(ui, painter, pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, label, theme::semibold(12.5), p.text);
    chevron(painter, pos2(r.right() - 11.0, r.center().y + 1.0), vec2(0.0, 1.0), 3.5, p.text);
    super::widgets::focus_ring(ui, &resp, r, 7.0, p);
    resp.tip(tip)
}

fn swatch(ui: &mut Ui, p: &theme::Palette, bar: &mut Bar, color: &str, active: bool, tip: &str) -> Response {
    let r = Rect::from_min_size(pos2(bar.x + 3.0, bar.cy - 10.0), vec2(20.0, 20.0));
    bar.x += 28.0;
    let resp = ui.interact(r.expand(2.0), ui.scope_id().with(("sw", color, tip)), if bar.enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();
    let c = theme::parse_css_color(color).unwrap_or(Color32::GRAY);
    let c = if p.dark_mode() && color == PEN_COLORS[0] { p.text } else { c };
    if active {
        painter.circle_stroke(r.center(), 12.5, egui::Stroke::new(2.0, p.text));
    } else if resp.hovered() && bar.enabled {
        painter.circle_stroke(r.center(), 12.0, egui::Stroke::new(1.0, p.divider));
    }
    painter.circle_filled(r.center(), 9.0, c);
    resp.tip(tip)
}

/// Farbknopf mit Unterstrich und Menü (`ColorMenu`).
#[allow(clippy::too_many_arguments)]
fn color_menu(ui: &mut Ui, p: &theme::Palette, bar: &mut Bar, id: &str, label: &str, wide: bool, underline: Option<Color32>, colors: &[&str], none_label: Option<&str>, tip: &str) -> Option<Option<String>> {
    let font = if wide { theme::semibold(12.5) } else { theme::bold(13.0) };
    let tw = text_width(ui, label, font.clone());
    let w = if wide { tw + 30.0 } else { tw.max(15.0) + 12.0 };
    let (r, resp) = bar.btn(ui, p, id, w, false, tip);
    let painter = ui.painter();
    let cx = if wide { r.left() + 8.0 + tw / 2.0 } else { r.center().x };
    text(ui, painter, pos2(cx, r.center().y - 2.0), Align2::CENTER_CENTER, label, font, p.text);
    let bw = if wide { tw } else { 15.0 };
    let bar_r = Rect::from_center_size(pos2(cx, r.center().y + 8.0), vec2(bw, 4.0));
    match underline {
        Some(c) => {
            painter.rect_filled(bar_r, 0.0, c);
        }
        None => rect_stroke_inside(painter, bar_r, 1.0, p.divider),
    }
    if wide {
        // Breite Knöpfe: Pfeil neben der Beschriftung, nicht in der Ecke.
        text(ui, painter, pos2(r.right() - 8.0, r.center().y - 2.0), Align2::RIGHT_CENTER, "▾", theme::body(11.0), p.dim);
    } else {
        text(ui, painter, pos2(r.right() - 1.0, r.bottom()), Align2::RIGHT_BOTTOM, "▾", theme::body(11.0), p.dim);
    }
    let mut picked = None;
    egui::Popup::menu(&resp).show(|ui| {
        if let Some(n) = none_label {
            if super::widgets::menu_row(ui, p, n, 120.0, 24.0, 12.0) {
                picked = Some(None);
                ui.close();
            }
        }
        egui::Grid::new(("cm", id)).spacing(vec2(5.0, 5.0)).show(ui, |ui| {
            for (i, c) in colors.iter().enumerate() {
                let (sr, sresp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                ui.painter().rect_filled(sr.expand(1.0), 0.0, p.divider);
                ui.painter().rect_filled(sr, 0.0, theme::parse_css_color(c).unwrap_or(Color32::GRAY));
                if sresp.tip(*c).clicked() {
                    picked = Some(Some(c.to_string()));
                    ui.close();
                }
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });
    });
    picked
}

fn wide_btn(ui: &mut Ui, env: &mut Env, bar: &mut Bar, id: &str, icon: Option<&'static str>, label: &str, active: bool, tip: &str) -> Response {
    let p = env.pal.clone();
    let tw = text_width(ui, label, theme::semibold(12.5));
    let w = 20.0 + tw + if icon.is_some() { 18.0 + 6.0 } else { 0.0 };
    let (r, resp) = bar.btn(ui, &p, id, w, active, tip);
    let painter = ui.painter();
    let fg = if active { p.accent700 } else { p.text };
    let mut x = r.left() + 10.0;
    if let Some(i) = icon {
        env.icons.paint(painter, i, pos2(x + 9.0, r.center().y), 18.0, fg);
        x += 24.0;
    }
    text(ui, painter, pos2(x, r.center().y), Align2::LEFT_CENTER, label, theme::semibold(12.5), fg);
    resp
}

fn icon_btn(ui: &mut Ui, env: &mut Env, bar: &mut Bar, id: &str, icon: &'static str, tip: &str) -> Response {
    let p = env.pal.clone();
    let (r, resp) = bar.btn(ui, &p, id, 30.0, false, tip);
    env.icons.paint(ui.painter(), icon, r.center(), 16.0, p.text);
    resp
}

fn glyph_btn(ui: &mut Ui, p: &theme::Palette, bar: &mut Bar, id: &str, glyph: &str, font: egui::FontId, tip: &str) -> Response {
    let tw = text_width(ui, glyph, font.clone());
    let (r, resp) = bar.btn(ui, p, id, (tw + 14.0).max(30.0), false, tip);
    let g = text(ui, ui.painter(), r.center(), Align2::CENTER_CENTER, glyph, font, p.text);
    if id == "u" {
        hline(ui.painter(), g.left(), g.right(), g.bottom() - 1.0, 1.0, p.text);
    }
    if id == "s" {
        hline(ui.painter(), g.left() - 1.0, g.right() + 1.0, g.center().y, 1.0, p.text);
    }
    resp
}

/// Kleine Vorschau des Seitenhintergrunds (`.rb-bg-preview`).
fn bg_preview(painter: &egui::Painter, r: Rect, bg: PageBackground, p: &theme::Palette) {
    painter.rect_filled(r, 0.0, p.paper);
    rect_stroke_inside(painter, r, 1.0, p.divider);
    let inner = r.shrink(1.0);
    match bg {
        PageBackground::Lines | PageBackground::Grid => {
            let mut y = inner.top() + 4.0;
            while y < inner.bottom() {
                hline(painter, inner.left(), inner.right(), y, 1.0, p.divider);
                y += 5.0;
            }
            if bg == PageBackground::Grid {
                let mut x = inner.left() + 4.0;
                while x < inner.right() {
                    vline(painter, x, inner.top(), inner.bottom(), 1.0, p.divider);
                    x += 5.0;
                }
            }
        }
        PageBackground::Dots => {
            let mut y = inner.top() + 2.5;
            while y < inner.bottom() {
                let mut x = inner.left() + 2.5;
                while x < inner.right() {
                    painter.circle_filled(pos2(x, y), 0.9, p.divider);
                    x += 5.0;
                }
                y += 5.0;
            }
        }
        PageBackground::Blank => {}
    }
}

impl Ribbon {
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect) {
        let p = env.pal.clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.bg);

        // ---------- Kopfzeile: Register als Segment, Suche in der Mitte ----------
        painter.rect_filled(rect, 0.0, p.paper);
        let tabs = Rect::from_min_size(rect.min, vec2(rect.width(), TABS_H - 1.0));
        let cy = tabs.center().y;
        let font = theme::body(12.5);
        let items: [(Option<RibbonTab>, &str); 5] = [(None, "Datei"), (Some(RibbonTab::Start), "Start"), (Some(RibbonTab::Draw), "Zeichnen"), (Some(RibbonTab::Insert), "Einfügen"), (Some(RibbonTab::View), "Ansicht")];
        let widths: Vec<f32> = items.iter().map(|(_, l)| text_width(ui, l, theme::semibold(12.5)) + 24.0).collect();
        let seg = Rect::from_min_size(pos2(tabs.left() + 12.0, cy - 16.0), vec2(widths.iter().sum::<f32>() + 6.0 + 2.0 * (items.len() - 1) as f32, 32.0));
        painter.rect_filled(seg, 8.0, p.surface);
        let mut x = seg.left() + 3.0;
        let mut left = x;
        for ((tab, _), w) in items.iter().zip(&widths) {
            if matches!(tab, Some(t) if st.ribbon_tab == *t && !st.ribbon_collapsed) {
                let gx = glide(ui.ctx(), egui::Id::unique("tab-x"), left - seg.left());
                let gw = glide(ui.ctx(), egui::Id::unique("tab-w"), *w);
                let r = Rect::from_min_size(pos2(seg.left() + gx, seg.top() + 3.0), vec2(gw, seg.height() - 6.0));
                painter.rect_filled(r.translate(vec2(0.0, 1.0)), 6.0, p.divider_soft);
                painter.rect_filled(r, 6.0, p.paper);
            }
            left += w + 2.0;
        }
        for ((tab, label), w) in items.iter().zip(widths) {
            let r = Rect::from_min_size(pos2(x, seg.top() + 3.0), vec2(w, seg.height() - 6.0));
            let resp = hit(ui, r, ("tab", *label));
            let active = matches!(tab, Some(t) if st.ribbon_tab == *t && !st.ribbon_collapsed);
            if !active && resp.hovered() && tab.is_none() {
                painter.rect_filled(r, 6.0, p.accent_tint);
            }
            let (f, c) = match tab {
                None => (theme::semibold(12.5), p.btn_fill(false)),
                Some(_) if active => (theme::semibold(12.5), p.text),
                Some(_) => (font.clone(), if resp.hovered() { p.text } else { p.dim }),
            };
            text(ui, &painter, r.center(), Align2::CENTER_CENTER, label, f, c);
            if resp.clicked() {
                match tab {
                    None => st.backstage = Some(Backstage::Info),
                    Some(t) if st.ribbon_tab == *t => {
                        st.ribbon_collapsed = !st.ribbon_collapsed;
                        st.save_layout();
                    }
                    Some(t) => {
                        st.set_ribbon_tab(*t);
                        st.ribbon_collapsed = false;
                        st.save_layout();
                    }
                }
            }
            x = r.right() + 2.0;
        }
        x = seg.right();
        let tabs_end = x;

        // Rechts: Thema, Tablet-Modus, Speicherstand
        let mut qx = tabs.right() - 12.0;
        let quick_btn = |ui: &mut Ui, qx: &mut f32, id: &str, tip: &str, enabled: bool| -> (Rect, Response) {
            let r = Rect::from_min_size(pos2(*qx - 30.0, cy - 15.0), vec2(30.0, 30.0));
            *qx -= 34.0;
            let resp = ui.interact(r, ui.scope_id().with(("q", id)), if enabled { Sense::click() } else { Sense::hover() });
            if resp.hovered() && enabled {
                ui.painter().rect_filled(r, 7.0, p.hover);
            }
            (r, resp.tip(tip))
        };
        let (r, resp) = quick_btn(ui, &mut qx, "theme", if st.dark { "Zum hellen Modus wechseln" } else { "Zum dunklen Modus wechseln" }, true);
        env.icons.paint(ui.painter(), if st.dark { "Sun" } else { "Moon" }, r.center(), 16.0, if resp.hovered() { p.text } else { p.dim });
        if resp.clicked() {
            let d = !st.dark;
            st.set_theme(d);
        }
        let (r, resp) = quick_btn(ui, &mut qx, "focus", "Tablet-Modus: Vollbild mit Seite und Stiftleiste (F11)", st.doc.is_some());
        env.icons.paint(ui.painter(), "Expand", r.center(), 16.0, if resp.hovered() { p.text } else { p.dim });
        if resp.clicked() {
            st.focus_toggle = true;
        }
        // Status
        let sr = Rect::from_min_size(pos2(qx - 138.0 + 2.0, cy - 10.0), vec2(138.0, 20.0));
        qx = sr.left() - 6.0;
        let tight = super::compact::touch() && rect.width() < 1000.0;
        if tight {
            qx = sr.right() - 10.0;
        }
        let status = if st.doc.is_none() || tight {
            None
        } else if st.dirty {
            Some("Speichert …".to_string())
        } else {
            use chrono::TimeZone;
            Some(match st.mtime_ms.and_then(|m| chrono::Local.timestamp_millis_opt(m as i64).single()) {
                Some(d) => format!("Gespeichert · {}", d.format("%H:%M")),
                None => "Gespeichert".to_string(),
            })
        };
        if let Some(s) = &status {
            // Der Speicherstand führt zum Versionsverlauf (wie in Google Docs).
            let resp = hit(ui, sr.expand2(vec2(2.0, 5.0)), "save-status").tip("Versionsverlauf dieser Seite öffnen").on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(sr.expand2(vec2(2.0, 5.0)), theme::R_MD, p.hover_strong);
            }
            if resp.clicked() {
                if let (Some(file), Some(d)) = (st.current_file.clone(), st.doc.as_ref()) {
                    env.show_history = Some((file, d.page.title.clone()));
                }
            }
            let g = galley_elided(ui, s, theme::body(12.0), p.dim, sr.width() - 16.0);
            let tr = put(ui.painter(), g, pos2(sr.right() - 4.0, sr.center().y), Align2::RIGHT_CENTER);
            let dot = if st.dirty { theme::hex(0xf5a524) } else { theme::hex(0x3ecf8e) };
            ui.painter().circle_filled(pos2(tr.left() - 8.0, sr.center().y), 3.5, dot);
        }
        let has_page = st.doc.is_some();
        // Assistent: immer sichtbar in der Kopfzeile
        {
            let open = st.ai_open;
            let label = "Assistent";
            let w = text_width(ui, label, theme::semibold(12.5)) + 12.0 + 16.0 + 6.0 + 12.0;
            let ar = Rect::from_min_size(pos2(qx - w, cy - 15.0), vec2(w, 30.0));
            qx = ar.left() - 10.0;
            let resp = hit(ui, ar, "ai-toggle").tip("Stelle Fragen zu deinen Notizen. Der Assistent durchsucht Seiten und liest auch Handschrift und Skizzen.");
            let (bg, fg) = if open { (p.accent_tint, p.accent) } else { (if resp.hovered() { p.text.gamma_multiply(0.85) } else { p.text }, p.paper) };
            ui.painter().rect_filled(ar, 7.0, bg);
            env.icons.paint(ui.painter(), "Spark", pos2(ar.left() + 12.0 + 8.0, ar.center().y), 15.0, fg);
            text(ui, ui.painter(), pos2(ar.left() + 12.0 + 16.0 + 6.0, ar.center().y), Align2::LEFT_CENTER, label, theme::semibold(12.5), fg);
            if resp.clicked() {
                st.ai_open = !open;
                st.save_layout();
            }
        }
        let mut quick_start = qx;

        // Aufnahme-Abzeichen links der Schnellknöpfe (.recording-badge), sichtbar in jedem Register.
        if let Some(rec) = st.recording.clone() {
            let secs = rec.started.elapsed().as_secs();
            let label = format!("Aufnahme {}:{:02}", secs / 60, secs % 60);
            let red = Color32::from_rgb(0xdc, 0x26, 0x26);
            let g = super::widgets::galley(ui, &label, theme::semibold(11.5), red);
            let w = 10.0 + 7.0 + 6.0 + g.size().x + 10.0;
            let br = Rect::from_min_size(pos2(quick_start - 8.0 - w, tabs.top() + 4.0 + 4.0), vec2(w, tabs.height() - 16.0));
            let resp = ui.interact(br, ui.scope_id().with("recording-badge"), Sense::click()).tip(format!("Aufnahme läuft auf „{}“. Zum Stoppen klicken", rec.page_title));
            let bg = theme::mix_t(red, if resp.hovered() { 0.18 } else { 0.10 });
            ui.painter().rect_filled(br, theme::R_SM, bg);
            ui.painter().rect_stroke(br, theme::R_SM, (1.0, theme::mix_t(red, 0.35)), egui::StrokeKind::Inside);
            // Pulsierender Punkt (recording-pulse 1.4 s)
            let t = ui.input(|i| i.time);
            let a = 0.55 + 0.45 * ((t * std::f64::consts::TAU / 1.4).cos() as f32 * 0.5 + 0.5);
            ui.painter().circle_filled(pos2(br.left() + 10.0 + 3.5, br.center().y), 3.5, red.gamma_multiply(a));
            super::widgets::put(ui.painter(), g, pos2(br.left() + 10.0 + 7.0 + 6.0, br.center().y), Align2::LEFT_CENTER);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            if resp.clicked() {
                env.toggle_recording = true;
            }
            quick_start = br.left();
        }

        // Suchfeld in der Mitte des Fensters (wenn Platz), sonst mittig im freien Raum
        let free_l = tabs_end + 16.0;
        let free_r = quick_start - 16.0;
        let sw = (rect.width() * 0.32).clamp(200.0, 440.0).min((free_r - free_l).max(120.0));
        let mut sx = rect.center().x - sw / 2.0;
        if sx < free_l || sx + sw > free_r {
            sx = free_l + ((free_r - free_l) - sw).max(0.0) / 2.0;
        }
        let srect = Rect::from_min_size(pos2(sx, cy - 15.0), vec2(sw, 30.0));
        self.search_box(ui, st, env, srect);

        hline(&painter, rect.left(), rect.right(), tabs.bottom(), 1.0, p.divider_soft);

        // ---------- Werkzeugleiste ----------
        if st.ribbon_collapsed {
            hline(&painter, rect.left(), rect.right(), rect.bottom() - 1.0, 1.0, p.divider);
            return;
        }
        let bar_r = Rect::from_min_max(pos2(rect.left(), tabs.bottom() + 1.0), pos2(rect.right(), rect.bottom() - 2.0));
        if super::compact::touch() {
            self.swipe_bar(ui, st, env, bar_r);
            hline(ui.painter(), rect.left(), rect.right(), rect.bottom() - 2.0, 1.0, p.divider_soft);
            return;
        }
        let mut bar = Bar { x: bar_r.left() + 12.0, cy: bar_r.center().y, group_x: 0.0, first: true, enabled: has_page, own_active: false };
        // Rückgängig / Wiederholen vorne in jeder Zeile
        bar.begin();
        if icon_btn(ui, env, &mut bar, "undo", "Undo", "Rückgängig (Strg+Z)").clicked() {
            st.undo();
        }
        if icon_btn(ui, env, &mut bar, "redo", "Redo", "Wiederholen (Strg+Umschalt+Z)").clicked() {
            st.redo();
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Verlauf");
        let now = ui.input(|i| i.time);
        let id = egui::Id::unique("ribbon-wechsel");
        let (tab, since) = ui.data(|d| d.get_temp::<(RibbonTab, f64)>(id)).unwrap_or((st.ribbon_tab, f64::NEG_INFINITY));
        let since = if tab == st.ribbon_tab { since } else { now };
        ui.data_mut(|d| d.insert_temp(id, (st.ribbon_tab, since)));
        let t = ((now - since) / 0.18).clamp(0.0, 1.0) as f32;
        let t = 1.0 - (1.0 - t).powi(3);
        let content_left = bar.x;
        bar.x += (1.0 - t) * 14.0;
        match st.ribbon_tab {
            RibbonTab::Start => self.start_tab(ui, st, env, &mut bar),
            RibbonTab::Draw => self.draw_tab(ui, st, env, &mut bar),
            RibbonTab::Insert => self.insert_tab(ui, st, env, &mut bar),
            RibbonTab::View => self.view_tab(ui, st, env, &mut bar),
        }
        if t < 1.0 {
            let content = Rect::from_min_max(pos2(content_left, bar_r.top()), bar_r.max);
            ui.painter().rect_filled(content, 0.0, p.paper.gamma_multiply(1.0 - t));
            ui.ctx().request_repaint();
        }
        if !has_page {
            // .ribbon-bar.is-disabled { opacity: 0.55 }
            ui.painter().rect_filled(bar_r, 0.0, p.paper.gamma_multiply(0.45));
        }
        hline(ui.painter(), rect.left(), rect.right(), rect.bottom() - 2.0, 1.0, p.divider_soft);
    }

    pub fn compact_close_search(&mut self) -> bool {
        self.search.clear();
        std::mem::take(&mut self.compact_search)
    }

    /// Kopfleiste am Handy. `true`, wenn "zurück" angetippt wurde.
    pub fn compact_top(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, title: &str, can_back: bool) -> bool {
        let p = env.pal.clone();
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, p.paper);
        hline(&painter, rect.left(), rect.right(), rect.bottom() - 1.0, 1.0, p.divider_soft);
        let cy = rect.center().y;
        let button = |ui: &mut Ui, x: f32, id: &str| -> (Rect, Response) {
            let r = Rect::from_center_size(pos2(x, cy), vec2(44.0, 44.0));
            let resp = hit(ui, r, ("compact", id));
            if resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(r, 10.0, p.hover_strong);
            }
            (r, resp)
        };
        let mut back = false;
        let mut left = rect.left() + 16.0;
        if self.compact_search {
            let (r, resp) = button(ui, rect.left() + 26.0, "search-back");
            env.icons.paint(ui.painter(), "ArrowLeft", r.center(), 20.0, p.text);
            if resp.clicked() {
                self.compact_close_search();
            }
            let field = Rect::from_min_max(pos2(rect.left() + 50.0, cy - 18.0), pos2(rect.right() - 10.0, cy + 18.0));
            self.search_box(ui, st, env, field);
            return false;
        }
        env.search_rect = None;
        env.search_active = false;
        if can_back {
            let (r, resp) = button(ui, rect.left() + 26.0, "back");
            env.icons.paint(ui.painter(), "ArrowLeft", r.center(), 20.0, p.text);
            back = resp.clicked();
            left = r.right() + 4.0;
        }

        // Rechts: Menü, Assistent, Suche
        let mut x = rect.right() - 26.0;
        let (r, menu) = button(ui, x, "more");
        for dy in [-6.0, 0.0, 6.0] {
            ui.painter().circle_filled(r.center() + vec2(0.0, dy), 1.9, p.text);
        }
        x -= 44.0;
        let (r, ai) = button(ui, x, "ai");
        env.icons.paint(ui.painter(), "Spark", r.center(), 20.0, p.accent);
        if ai.clicked() {
            st.ai_open = true;
            st.save_layout();
        }
        x -= 44.0;
        let (r, find) = button(ui, x, "search");
        env.icons.paint(ui.painter(), "Search", r.center(), 19.0, p.text);
        if find.clicked() {
            self.compact_search = true;
            self.search_focus = true;
        }
        let mut right = r.left() - 4.0;

        if let Some(rec) = st.recording.clone() {
            let secs = rec.started.elapsed().as_secs();
            let label = format!("● {}:{:02}", secs / 60, secs % 60);
            let red = Color32::from_rgb(0xdc, 0x26, 0x26);
            let br = Rect::from_min_max(pos2(right - 62.0, cy - 16.0), pos2(right, cy + 16.0));
            let resp = hit(ui, br, "compact-recording");
            ui.painter().rect_filled(br, theme::R_SM, theme::mix_t(red, 0.12));
            text(ui, ui.painter(), br.center(), Align2::CENTER_CENTER, &label, theme::semibold(12.0), red);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            if resp.clicked() {
                env.toggle_recording = true;
            }
            right = br.left() - 4.0;
        }
        let g = super::widgets::galley_elided_raw(ui, title, theme::semibold(16.0), p.text, (right - left).max(20.0));
        put(&painter, g, pos2(left, cy), Align2::LEFT_CENTER);

        egui::Popup::menu(&menu).show(|ui| {
            let row = |ui: &mut Ui, label: &str| super::widgets::menu_row(ui, &p, label, 220.0, 44.0, 14.0);
            if st.doc.is_some() {
                if row(ui, "Vollbild zum Schreiben") {
                    st.focus_toggle = true;
                    ui.close();
                }
                if row(ui, "Versionsverlauf") {
                    if let (Some(file), Some(d)) = (st.current_file.clone(), st.doc.as_ref()) {
                        env.show_history = Some((file, d.page.title.clone()));
                    }
                    ui.close();
                }
            }
            if row(ui, if st.dark { "Zum hellen Modus wechseln" } else { "Zum dunklen Modus wechseln" }) {
                let d = !st.dark;
                st.set_theme(d);
                ui.close();
            }
            if row(ui, "Einstellungen") {
                st.backstage = Some(Backstage::Info);
                ui.close();
            }
        });
        back
    }

    /// Werkzeuge am unteren Rand: die Leiste (seitlich wischbar), darunter die Register.
    pub fn compact_tools(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect) {
        let p = env.pal.clone();
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0.0, p.paper);
        hline(&painter, rect.left(), rect.right(), rect.top(), 1.0, p.divider);
        let tabs = Rect::from_min_max(pos2(rect.left(), rect.bottom() - COMPACT_TABS_H), rect.max);
        if !st.ribbon_collapsed {
            let bar_r = Rect::from_min_max(rect.min + vec2(0.0, 1.0), pos2(rect.right(), tabs.top()));
            self.swipe_bar(ui, st, env, bar_r);
        }
        hline(&painter, rect.left(), rect.right(), tabs.top(), 1.0, p.divider_soft);
        let items = [(RibbonTab::Start, "Start"), (RibbonTab::Draw, "Zeichnen"), (RibbonTab::Insert, "Einfügen"), (RibbonTab::View, "Ansicht")];
        let w = tabs.width() / items.len() as f32;
        for (i, (tab, label)) in items.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(tabs.left() + i as f32 * w, tabs.top()), vec2(w, tabs.height()));
            let resp = hit(ui, r, ("compact-tab", label));
            let active = st.ribbon_tab == tab && !st.ribbon_collapsed;
            if active {
                painter.rect_filled(r.shrink2(vec2(8.0, 7.0)), 15.0, p.accent_tint);
            }
            let (font, color) = if active { (theme::semibold(13.0), p.accent) } else { (theme::body(13.0), p.dim) };
            text(ui, &painter, r.center(), Align2::CENTER_CENTER, label, font, color);
            if resp.clicked() {
                if st.ribbon_tab == tab {
                    st.ribbon_collapsed = !st.ribbon_collapsed;
                } else {
                    st.set_ribbon_tab(tab);
                    st.ribbon_collapsed = false;
                }
                st.save_layout();
            }
        }
    }

    /// Die Werkzeugleiste für Finger: ziehen verschiebt, tippen wählt.
    fn swipe_bar(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, bar_r: Rect) {
        let p = env.pal.clone();
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("swipe-bar").max_rect(bar_r));
        child.set_clip_rect(bar_r);
        // Zuerst die Wischfläche, die Knöpfe liegen darüber.
        let drag = child.interact(bar_r, child.scope_id().with("swipe"), Sense::drag());
        let id = egui::Id::unique("swipe-bar-tab");
        if child.data(|d| d.get_temp::<RibbonTab>(id)) != Some(st.ribbon_tab) {
            self.compact_scroll = 0.0;
            child.data_mut(|d| d.insert_temp(id, st.ribbon_tab));
        }
        self.compact_scroll -= drag.drag_delta().x;
        let has_page = st.doc.is_some();
        let start = bar_r.left() + 8.0 - self.compact_scroll;
        let mut bar = Bar { x: start, cy: bar_r.center().y, group_x: 0.0, first: true, enabled: has_page, own_active: false };
        bar.begin();
        if icon_btn(&mut child, env, &mut bar, "undo", "Undo", "").clicked() {
            st.undo();
        }
        if icon_btn(&mut child, env, &mut bar, "redo", "Redo", "").clicked() {
            st.redo();
        }
        bar.x -= 4.0;
        bar.end(&child, &p, "Verlauf");
        match st.ribbon_tab {
            RibbonTab::Start => self.start_tab(&mut child, st, env, &mut bar),
            RibbonTab::Draw => self.draw_tab(&mut child, st, env, &mut bar),
            RibbonTab::Insert => self.insert_tab(&mut child, st, env, &mut bar),
            RibbonTab::View => self.view_tab(&mut child, st, env, &mut bar),
        }
        let max = (bar.x + 8.0 - start - bar_r.width()).max(0.0);
        self.compact_scroll = self.compact_scroll.clamp(0.0, max);
        if !has_page {
            child.painter().rect_filled(bar_r, 0.0, p.paper.gamma_multiply(0.45));
        }
    }

    fn search_box(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, r: Rect) {
        let p = env.pal.clone();
        let id = egui::Id::unique("notes-search-input");
        let focused = ui.memory(|m| m.has_focus(id));
        let hovered = ui.rect_contains_pointer(r);
        let painter = ui.painter();
        painter.rect_filled(r, 8.0, if focused { p.paper } else if hovered { p.surface2 } else { p.surface });
        if focused {
            painter.rect_stroke(r, 8.0, egui::Stroke::new(1.0, p.divider), egui::StrokeKind::Inside);
        }
        env.icons.paint(painter, "Search", pos2(r.left() + 12.0 + 7.0, r.center().y), 14.0, p.dim);
        if self.search.is_empty() && !focused && !super::compact::touch() {
            let kr = Rect::from_min_size(pos2(r.right() - 8.0 - 46.0, r.center().y - 9.0), vec2(46.0, 18.0));
            painter.rect_filled(kr, 4.0, p.paper);
            text(ui, painter, kr.center(), Align2::CENTER_CENTER, "Strg+F", theme::body(11.5), p.dim);
        }
        let te_rect = Rect::from_min_max(pos2(r.left() + 35.0, r.top() + 4.0), pos2(r.right() - 60.0, r.bottom() - 4.0));
        let resp = ui.put(
            te_rect,
            egui::TextEdit::singleline(&mut self.search)
                .id(id)
                .frame(egui::Frame::NONE)
                .font(theme::body(13.0))
                .hint_text(egui::RichText::new(crate::i18n::tr("Suchen …").into_owned()).color(p.dim))
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER),
        );
        if self.search_focus {
            resp.request_focus();
            self.search_focus = false;
        }
        if resp.changed() || resp.gained_focus() {
            self.search_open = true;
        }
        // Klick ausserhalb von Feld und Liste schliesst die Liste.
        if ui.input(|i| i.pointer.any_pressed()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let list = ui.ctx().memory(|m| m.area_rect(egui::Id::unique("search-results")));
                if !r.contains(pos) && !list.map(|l| l.contains(pos)).unwrap_or(false) {
                    self.search_open = false;
                }
            }
        }
        if let Some(s) = &mut self.searcher {
            s.update(ui, st, &self.search);
            if self.search_open && !self.search.trim().is_empty() && s.answered == self.search.trim() {
                if let Some(file) = super::search::results_popup(ui, env, st, r, s) {
                    self.search.clear();
                    self.search_open = false;
                    if let Err(e) = st.open_page(&file) {
                        st.set_notice(&format!("Seite konnte nicht geöffnet werden: {e}"), None);
                    }
                }
            }
        }
        if !self.search.is_empty() {
            let cr = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
            let c = hit(ui, cr, "search-clear");
            text(ui, ui.painter(), cr.center(), Align2::CENTER_CENTER, "×", theme::body(15.0), if c.hovered() { p.text } else { p.dim });
            if c.clicked() {
                self.search.clear();
            }
        }
        env.search_rect = Some(r);
        env.search_active = resp.has_focus() || !self.search.trim().is_empty();
    }

    fn start_tab(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, bar: &mut Bar) {
        let p = env.pal.clone();
        bar.begin();
        let r = select_box(ui, &p, bar, "style", 132.0, "Formatvorlage", "Formatvorlage");
        egui::Popup::menu(&r).show(|ui| {
            for (label, tag) in [("Fliesstext", "P"), ("Titel", "H1"), ("Überschrift 1", "H2"), ("Überschrift 2", "H3")] {
                if menu_row(ui, &p, label, 130.0, 26.0, 13.0) {
                    env.format = Some(FormatCmd::Block(tag));
                    ui.close();
                }
            }
            super::rail::menu_sep(ui, &p);
            for (label, font) in [("Standardschrift", None), ("Serif", Some("serif")), ("Monospace", Some("mono")), ("Handschrift", Some("hand"))] {
                if menu_row(ui, &p, label, 130.0, 26.0, 13.0) {
                    env.format = Some(FormatCmd::Font(font));
                    ui.close();
                }
            }
        });
        let size_label = self.font_size.map(|s| s.to_string()).unwrap_or_else(|| "Grösse".into());
        let r = select_box(ui, &p, bar, "size", 86.0, &size_label, "Schriftgrösse");
        egui::Popup::menu(&r).show(|ui| {
            for s in FONT_SIZES {
                if menu_row(ui, &p, &s.to_string(), 80.0, 24.0, 13.0) {
                    env.format = Some(FormatCmd::FontSize(s));
                    ui.close();
                }
            }
        });
        if glyph_btn(ui, &p, bar, "aup", "A", egui::FontId::new(16.0, egui::FontFamily::Name(theme::SEMIBOLD.into())), "Schrift vergrössern (Strg+Shift+>)").clicked() {
            env.format = Some(FormatCmd::StepSize(1));
        }
        if glyph_btn(ui, &p, bar, "adown", "A", egui::FontId::new(11.0, egui::FontFamily::Name(theme::SEMIBOLD.into())), "Schrift verkleinern (Strg+Shift+<)").clicked() {
            env.format = Some(FormatCmd::StepSize(-1));
        }
        bar.x += 6.0;
        if glyph_btn(ui, &p, bar, "b", "F", theme::bold(13.5), "Fett (Strg+B)").clicked() {
            env.format = Some(FormatCmd::Bold);
        }
        if glyph_btn(ui, &p, bar, "i", "K", egui::FontId::new(13.5, egui::FontFamily::Name(theme::ITALIC.into())), "Kursiv (Strg+I)").clicked() {
            env.format = Some(FormatCmd::Italic);
        }
        if glyph_btn(ui, &p, bar, "u", "U", theme::body(13.5), "Unterstrichen (Strg+U)").clicked() {
            env.format = Some(FormatCmd::Underline);
        }
        if glyph_btn(ui, &p, bar, "s", "S", theme::body(13.5), "Durchgestrichen").clicked() {
            env.format = Some(FormatCmd::Strike);
        }
        if let Some(Some(c)) = color_menu(ui, &p, bar, "fore", "A", false, Some(Color32::from_rgb(0xdc, 0x26, 0x26)), &TEXT_COLORS, None, "Schriftfarbe") {
            env.format = Some(FormatCmd::Color(c));
        }
        if let Some(Some(c)) = color_menu(ui, &p, bar, "hilite", "A", false, Some(Color32::from_rgb(0xff, 0xe0, 0x66)), &HIGHLIGHT_COLORS, None, "Texthervorhebung") {
            env.format = Some(FormatCmd::Highlight(c));
        }
        if glyph_btn(ui, &p, bar, "tx", "Tx", theme::body(13.5), "Formatierung löschen").clicked() {
            env.format = Some(FormatCmd::ClearFormat);
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Schriftart");

        bar.begin();
        if icon_btn(ui, env, bar, "ul", "BulletList", "Aufzählung").clicked() {
            env.format = Some(FormatCmd::BulletList);
        }
        if icon_btn(ui, env, bar, "ol", "NumberList", "Nummerierung").clicked() {
            env.format = Some(FormatCmd::NumberList);
        }
        if glyph_btn(ui, &p, bar, "outdent", "⇤", theme::body(13.5), "Einzug verkleinern").clicked() {
            env.format = Some(FormatCmd::Indent(-1));
        }
        if glyph_btn(ui, &p, bar, "indent", "⇥", theme::body(13.5), "Einzug vergrössern").clicked() {
            env.format = Some(FormatCmd::Indent(1));
        }
        let (r, resp) = bar.btn(ui, &p, "align", 40.0, false, "Ausrichtung");
        env.icons.paint(ui.painter(), "AlignLeft", pos2(r.left() + 15.0, r.center().y), 16.0, p.text);
        text(ui, ui.painter(), pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, "▾", theme::body(11.0), p.dim);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_width(140.0);
            for (label, side) in [("Linksbündig", "left"), ("Zentriert", "center"), ("Rechtsbündig", "right")] {
                if menu_row(ui, &p, label, 130.0, 28.0, 13.0) {
                    env.format = Some(FormatCmd::Align(side));
                    ui.close();
                }
            }
        });
        bar.x -= 4.0;
        bar.end(ui, &p, "Absatz");

        bar.begin();
        let tw = text_width(ui, "Aufgabe", theme::semibold(12.5));
        let (r, resp) = bar.btn(ui, &p, "tag-todo", 10.0 + 16.0 + 6.0 + tw + 6.0, false, "Aufgabe (Strg+1)");
        tag_chip(ui, ui.painter(), pos2(r.left() + 10.0 + 8.0, r.center().y), 16.0, &TAGS[0]);
        text(ui, ui.painter(), pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, "Aufgabe", theme::semibold(12.5), p.text);
        if resp.clicked() {
            env.format = Some(FormatCmd::Tag("todo"));
        }
        bar.x -= 4.0;
        let (r, resp) = bar.btn(ui, &p, "tag-more", 18.0, false, "Weitere Tags");
        text(ui, ui.painter(), r.center(), Align2::CENTER_CENTER, "▾", theme::body(11.0), p.dim);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(210.0);
            for t in &TAGS {
                let (rr, rresp) = ui.allocate_exact_size(vec2(210.0, 28.0), Sense::click());
                if rresp.hovered() {
                    ui.painter().rect_filled(rr, theme::R_SM, p.surface2);
                }
                tag_chip(ui, ui.painter(), pos2(rr.left() + 12.0 + 8.0, rr.center().y), 16.0, t);
                text(ui, ui.painter(), pos2(rr.left() + 38.0, rr.center().y), Align2::LEFT_CENTER, t.label, theme::body(13.0), p.text);
                if let Some(k) = t.key {
                    text(ui, ui.painter(), pos2(rr.right() - 12.0, rr.center().y), Align2::RIGHT_CENTER, &format!("Strg+{k}"), theme::body(11.0), p.dim);
                }
                if rresp.clicked() {
                    env.format = Some(FormatCmd::Tag(t.id));
                    ui.close();
                }
            }
            ui.separator();
            if menu_row(ui, &p, "Übersicht aller Aufgaben …", 200.0, 28.0, 13.0) {
                st.tags_open = true;
                ui.close();
            }
        });
        bar.x -= 4.0;
        bar.end(ui, &p, "Tags");

        bar.begin();
        let inking = matches!(st.tool, Tool::Pen | Tool::Highlighter);
        let tw = text_width(ui, "Stift", theme::semibold(12.5));
        let (r, resp) = bar.btn(ui, &p, "penonoff", 10.0 + 18.0 + 6.0 + tw + 24.0, inking, "Stift ein-/ausschalten");
        let fg = if inking { p.accent700 } else { p.text };
        env.icons.paint(ui.painter(), "Pen", pos2(r.left() + 19.0, r.center().y), 18.0, fg);
        text(ui, ui.painter(), pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, "Stift", theme::semibold(12.5), fg);
        let pen = theme::parse_css_color(&st.pen_color).unwrap_or(p.text);
        let pen = if p.dark_mode() && st.pen_color == PEN_COLORS[0] { p.text } else { pen };
        ui.painter().circle_filled(pos2(r.right() - 12.0, r.center().y), 6.0, pen);
        if resp.clicked() {
            st.set_tool(if inking { Tool::Select } else { Tool::Pen });
        }
        bar.x -= 4.0;
        let (r, resp) = bar.btn(ui, &p, "pen-colors", 18.0, false, "Stiftfarbe");
        text(ui, ui.painter(), r.center(), Align2::CENTER_CENTER, "▾", theme::body(11.0), p.dim);
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let mut picked = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for c in PEN_COLORS.iter().map(|c| c.to_string()).chain(st.custom_pens.clone()) {
                    let (sr, sresp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    let col = theme::parse_css_color(&c).unwrap_or(Color32::GRAY);
                    let col = if p.dark_mode() && c == PEN_COLORS[0] { p.text } else { col };
                    if st.pen_color == c {
                        ui.painter().circle_stroke(sr.center(), 12.0, egui::Stroke::new(2.0, p.text));
                    } else if sresp.hovered() {
                        ui.painter().circle_stroke(sr.center(), 11.5, egui::Stroke::new(1.0, p.divider));
                    }
                    ui.painter().circle_filled(sr.center(), 9.0, col);
                    if sresp.clicked() {
                        picked = Some(c);
                    }
                }
            });
            ui.collapsing("Eigene Farbe", |ui| {
                let start = theme::parse_css_color(&st.pen_color).unwrap_or(p.text);
                if let Some(c) = super::colorpick::show(ui, &p, start) {
                    st.add_color(false, c.clone());
                    picked = Some(c);
                }
            });
            if let Some(c) = picked {
                st.pen_color = c;
                st.save_prefs();
                if !inking {
                    st.set_tool(Tool::Pen);
                }
                ui.close();
            }
        });
        bar.x -= 4.0;
        bar.end(ui, &p, "Stift");
    }

    fn draw_tab(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, bar: &mut Bar) {
        let p = env.pal.clone();
        bar.begin();
        let slot = ui.painter().add(egui::Shape::Noop);
        let origin = bar.x;
        let mut chosen = None;
        bar.own_active = true;
        for (tool, label, icon, hint) in [
            (Tool::Pen, "Stift", "Pen", "Freihand zeichnen"),
            (Tool::Highlighter, "Marker", "Marker", "Transparent markieren"),
            (Tool::Eraser, "Radierer", "Eraser", "Striche löschen, ganz oder mit „Teilradierer“ nur den berührten Teil"),
            (Tool::Lasso, "Lasso", "Lasso", "Handschrift und Objekte einkreisen"),
        ] {
            let resp = wide_btn(ui, env, bar, label, Some(icon), label, st.tool == tool, hint);
            if st.tool == tool {
                chosen = Some(resp.rect);
            }
            if resp.clicked() {
                st.set_tool(tool);
            }
        }
        let resp = wide_btn(ui, env, bar, "Auswahl", Some("Cursor"), "Auswahl", st.tool == Tool::Select, "Zurück zum Auswählen und Schreiben");
        if st.tool == Tool::Select {
            chosen = Some(resp.rect);
        }
        if resp.clicked() {
            st.set_tool(Tool::Select);
        }
        bar.own_active = false;
        if let Some(r) = chosen {
            let x = glide(ui.ctx(), egui::Id::unique("werkzeug-x"), r.left() - origin);
            let w = glide(ui.ctx(), egui::Id::unique("werkzeug-w"), r.width());
            let r = Rect::from_min_size(pos2(origin + x, r.top()), vec2(w, r.height()));
            ui.painter().set(slot, egui::Shape::rect_filled(r, 7.0, p.accent_tint));
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Werkzeuge");

        bar.begin();
        let hl = st.tool == Tool::Highlighter;
        let colors: &[&str] = if hl { &HIGHLIGHT_COLORS } else { &PEN_COLORS };
        let custom = if hl { st.custom_highlighters.clone() } else { st.custom_pens.clone() };
        let current = if hl { st.highlighter_color.clone() } else { st.pen_color.clone() };
        let ring = ui.painter().add(egui::Shape::Noop);
        let origin = bar.x;
        let mut chosen = None;
        for (i, c) in colors.iter().map(|c| c.to_string()).chain(custom).enumerate() {
            let own = i >= colors.len();
            let tip = if own { "Eigene Farbe · Rechtsklick entfernt sie" } else { c.as_str() };
            let resp = swatch(ui, &p, bar, &c, false, tip);
            if current == c {
                chosen = Some(resp.rect.center());
            }
            if resp.clicked() {
                if hl {
                    st.highlighter_color = c.clone();
                } else {
                    st.pen_color = c.clone();
                }
                st.save_prefs();
            }
            if own && resp.secondary_clicked() {
                st.remove_color(hl, &c);
            }
        }
        if let Some(c) = chosen {
            let x = glide(ui.ctx(), egui::Id::unique("farbe-x"), c.x - origin);
            ui.painter().set(ring, egui::Shape::circle_stroke(pos2(origin + x, c.y), 12.5, egui::Stroke::new(2.0, p.text)));
        }
        let (r, resp) = bar.btn(ui, &p, "eigene-farbe", 28.0, false, "Eigene Farbe wählen");
        ui.painter().circle_stroke(r.center(), 9.0, egui::Stroke::new(1.0, p.dim));
        text(ui, ui.painter(), r.center(), Align2::CENTER_CENTER, "+", theme::body(14.0), p.dim);
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            let start = theme::parse_css_color(&current).unwrap_or(p.text);
            if let Some(c) = super::colorpick::show(ui, &p, start) {
                st.add_color(hl, c);
                ui.close();
            }
        });
        bar.x += 4.0;
        // Schieberegler 1..12 (Schritt 0.2)
        let inking = matches!(st.tool, Tool::Pen | Tool::Highlighter);
        let sr = Rect::from_min_size(pos2(bar.x, bar.cy - 8.0), vec2(92.0, 16.0));
        bar.x += 96.0;
        let resp = ui.interact(sr, ui.scope_id().with("pen-size"), if inking && bar.enabled { Sense::click_and_drag() } else { Sense::hover() });
        let painter = ui.painter();
        let track_c = if inking { p.text } else { p.dim.gamma_multiply(0.6) };
        let t = ((st.pen_size - 1.0) / 11.0) as f32;
        let track = Rect::from_min_max(pos2(sr.left() + 6.0, sr.center().y - 2.0), pos2(sr.right() - 6.0, sr.center().y + 2.0));
        painter.rect_filled(track, 2.0, p.divider);
        let kx = track.left() + t * track.width();
        painter.rect_filled(Rect::from_min_max(track.min, pos2(kx, track.bottom())), 2.0, track_c);
        painter.circle_filled(pos2(kx, sr.center().y), 7.0, track_c);
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.dragged() || resp.clicked() {
                let t = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0) as f64;
                let v = (1.0 + t * 11.0) / 0.2;
                st.pen_size = (v.round() * 0.2 * 10.0).round() / 10.0;
            }
        }
        if resp.drag_stopped() || resp.clicked() {
            st.save_prefs();
        }
        resp.tip("Strichstärke");
        let vr = Rect::from_min_size(pos2(bar.x, bar.cy - 10.0), vec2(30.0, 20.0));
        text(ui, ui.painter(), vr.center(), Align2::CENTER_CENTER, &format!("{:.1}", st.pen_size), theme::body(12.0), p.dim);
        bar.x += 30.0;
        bar.end(ui, &p, "Farbe und Stärke");

        bar.begin();
        if wide_btn(ui, env, bar, "eraser-partial", Some("Eraser"), "Teilradierer", st.eraser_partial, "Radierer löscht nur den berührten Teil eines Strichs statt des ganzen Strichs").clicked() {
            st.eraser_partial = !st.eraser_partial;
            st.save_prefs();
        }
        if wide_btn(ui, env, bar, "shape-recog", Some("ShapeRounded"), "Formen erkennen", st.shape_recognition, "Grob gezeichnete Linien, Kreise und Rechtecke nach dem Zeichnen begradigen. Mit Strg+Z rückgängig zu machen.").clicked() {
            st.shape_recognition = !st.shape_recognition;
            st.save_prefs();
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Optionen");
    }

    fn insert_tab(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, bar: &mut Bar) {
        let p = env.pal.clone();
        bar.begin();
        if wide_btn(ui, env, bar, "insfile", Some("Image"), "Datei einfügen", false, "PDFs und Bilder werden direkt auf der Seite eingefügt, alle anderen Dateien als Anhang. Auch per Drag & Drop möglich.").clicked() {
            env.pick_insert = true;
        }
        if wide_btn(ui, env, bar, "instable", Some("Table"), "Tabelle", false, "Tabelle einfügen").clicked() {
            let v = st.viewport;
            let x = (-v.tx + 60.0) / v.zoom;
            let y = (-v.ty + 60.0) / v.zoom;
            let z = st.top_z();
            st.add_elements(vec![super::canvas::new_table(x, y, z)]);
        }
        if wide_btn(ui, env, bar, "inslink", Some("Link"), "Verknüpfung", false, "Verknüpfung zu einer anderen Seite (Strg+K). Im Text geht das auch mit @.").clicked() {
            st.link_picker = Some(false);
        }
        let rec = st.recording.clone();
        let (label, tip) = match &rec {
            Some(r) => ("Aufnahme stoppen", format!("Aufnahme läuft auf „{}“. Hier stoppen", r.page_title)),
            None => ("Audio aufnehmen", "Nimmt Ton auf und fügt ihn beim Beenden der Seite hinzu. Die Aufnahme läuft auch weiter, wenn du die Seite wechselst.".to_string()),
        };
        if wide_btn(ui, env, bar, "insaudio", Some("Mic"), label, rec.is_some(), &tip).clicked() {
            env.toggle_recording = true;
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Objekte");

        bar.begin();
        let stroke = theme::parse_css_color(&st.shape_stroke).unwrap_or(Color32::BLACK);
        let fill = st.shape_fill.as_deref().and_then(theme::parse_css_color);
        for (kind, label) in SHAPES {
            let active = st.tool == Tool::Shape && st.shape_kind == kind;
            let (r, resp) = bar.btn(ui, &p, label, 34.0, active, &format!("{label} aufziehen. Danach ist wieder die Auswahl aktiv."));
            let o = pos2(r.center().x - 13.0, r.center().y - 10.0);
            let (stroke, fill) = if st.dark { (theme::invert_hue(stroke), fill.map(theme::invert_hue)) } else { (stroke, fill) };
            paint_shape(ui.painter(), kind, o, 26.0, 20.0, 1.0, stroke, fill, st.shape_width.min(3.0) as f32, false, false, 0.0);
            if resp.clicked() {
                let was = st.tool == Tool::Shape && st.shape_kind == kind;
                st.shape_kind = kind;
                st.save_prefs();
                st.set_tool(if was { Tool::Select } else { Tool::Shape });
            }
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Formen");

        bar.begin();
        if let Some(Some(c)) = color_menu(ui, &p, bar, "kontur", "Kontur", true, Some(stroke), &TEXT_COLORS, None, "Konturfarbe") {
            super::canvas::style_shapes(st, Some(c), None, None);
        }
        if let Some(c) = color_menu(ui, &p, bar, "fuellung", "Füllung", true, fill, &FILL_COLORS, Some("ohne Füllung"), "Füllfarbe. Ohne Füllung wird die Form zum Rahmen") {
            super::canvas::style_shapes(st, None, Some(c), None);
        }
        let label = format!("{} px", st.shape_width);
        let r = select_box(ui, &p, bar, "width", 74.0, &label, "Linienstärke");
        egui::Popup::menu(&r).show(|ui| {
            for w in LINE_WIDTHS {
                if menu_row(ui, &p, &format!("{w} px"), 70.0, 24.0, 13.0) {
                    super::canvas::style_shapes(st, None, None, Some(w));
                    ui.close();
                }
            }
        });
        bar.x -= 4.0;
        bar.end(ui, &p, "Formstil");
    }

    fn view_tab(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, bar: &mut Bar) {
        let p = env.pal.clone();
        bar.begin();
        let cur = st.doc.as_ref().map(|d| d.page.background).unwrap_or(PageBackground::Lines);
        for (bg, label) in [(PageBackground::Blank, "Leer"), (PageBackground::Lines, "Liniert"), (PageBackground::Grid, "Raster"), (PageBackground::Dots, "Punkte")] {
            let tw = text_width(ui, label, theme::semibold(12.5));
            let active = cur == bg;
            let (r, resp) = bar.btn(ui, &p, label, 20.0 + 18.0 + 6.0 + tw, active, "");
            bg_preview(ui.painter(), Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 9.0), vec2(18.0, 18.0)), bg, &p);
            text(ui, ui.painter(), pos2(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, theme::semibold(12.5), if active { p.accent700 } else { p.text });
            if resp.clicked() {
                st.set_background(bg);
            }
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Seitenhintergrund");

        bar.begin();
        let v = st.viewport;
        if glyph_btn(ui, &p, bar, "zminus", "−", theme::body(13.5), "Verkleinern").clicked() {
            st.set_viewport(Viewport { zoom: (v.zoom - 0.15).max(0.15), ..v });
        }
        let zr = Rect::from_min_size(pos2(bar.x, bar.cy - 10.0), vec2(46.0, 20.0));
        text(ui, ui.painter(), zr.center(), Align2::CENTER_CENTER, &format!("{}%", (v.zoom * 100.0).round()), theme::semibold(12.0), p.text);
        bar.x += 50.0;
        if glyph_btn(ui, &p, bar, "zplus", "+", theme::body(13.5), "Vergrössern").clicked() {
            st.set_viewport(Viewport { zoom: (v.zoom + 0.15).min(6.0), ..v });
        }
        if wide_btn(ui, env, bar, "zreset", None, "100 % · Anfang", false, "").clicked() {
            st.set_viewport(Viewport { tx: 0.0, ty: st.head_h, zoom: 1.0 });
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Zoom");

        bar.begin();
        let dark = st.dark;
        // Das Umschalten gilt auch ohne offene Seite.
        let was = bar.enabled;
        bar.enabled = true;
        if wide_btn(ui, env, bar, "themebtn", Some(if dark { "Sun" } else { "Moon" }), if dark { "Hell" } else { "Dunkel" }, false, if dark { "Helle Oberfläche und Notizinhalte" } else { "Dunkle Oberfläche und invertierte Notizinhalte" }).clicked() {
            st.set_theme(!dark);
        }
        bar.enabled = was;
        bar.x -= 4.0;
        bar.end(ui, &p, "Darstellung");

        bar.begin();
        if wide_btn(ui, env, bar, "historybtn", None, "Versionsverlauf", false, "Frühere Stände dieser Seite ansehen und wiederherstellen").clicked() {
            if let (Some(file), Some(d)) = (st.current_file.clone(), st.doc.as_ref()) {
                env.show_history = Some((file, d.page.title.clone()));
            }
        }
        bar.x -= 4.0;
        bar.end(ui, &p, "Versionen");
    }
}
