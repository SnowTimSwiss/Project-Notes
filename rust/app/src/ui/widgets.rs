//! Kleine Zeichenhelfer: die Oberfläche wird pixelgenau nach dem CSS der Electron-Fassung gemalt,
//! nicht aus den Standard-Widgets von egui zusammengesetzt.

use super::icons::Icons;
use super::theme::{self, Palette};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontId, Galley, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use std::sync::Arc;

/// Text mit Laufweite (CSS `letter-spacing`, in em).
pub fn galley_spaced(ui: &Ui, text: &str, font: FontId, color: Color32, spacing_em: f32) -> Arc<Galley> {
    galley_spaced_raw(ui, &crate::i18n::tr(text), font, color, spacing_em)
}

/// Wie [`galley_spaced`], aber ohne Übersetzung (für Nutzerinhalte wie Namen und Titel).
pub fn galley_spaced_raw(ui: &Ui, text: &str, font: FontId, color: Color32, spacing_em: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    let spacing = font.size * spacing_em;
    job.append(text, 0.0, TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn galley(ui: &Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    galley_raw(ui, &crate::i18n::tr(text), font, color)
}

/// Wie [`galley`], aber ohne Übersetzung (für Nutzerinhalte).
pub fn galley_raw(ui: &Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, color))
}

/// Text in eine Breite kürzen (CSS `text-overflow: ellipsis`).
pub fn galley_elided(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    galley_elided_raw(ui, &crate::i18n::tr(text), font, color, max_w)
}

/// Wie [`galley_elided`], aber ohne Übersetzung (für Nutzerinhalte).
pub fn galley_elided_raw(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let g = galley_raw(ui, text, font.clone(), color);
    if g.size().x <= max_w || max_w <= 0.0 {
        return g;
    }
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Galerie an einem Anker ausgerichtet zeichnen.
pub fn put(painter: &Painter, g: Arc<Galley>, pos: Pos2, align: Align2) -> Rect {
    let r = align.anchor_size(pos, g.size());
    painter.galley(r.min, g, Color32::PLACEHOLDER);
    r
}

pub fn text(ui: &Ui, painter: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32) -> Rect {
    let g = galley(ui, s, font, color);
    put(painter, g, pos, align)
}

/// Wie [`text`], aber ohne Übersetzung (für Nutzerinhalte wie Namen und Titel).
pub fn text_raw(ui: &Ui, painter: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32) -> Rect {
    let g = galley_raw(ui, s, font, color);
    put(painter, g, pos, align)
}

pub fn text_spaced(ui: &Ui, painter: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32, em: f32) -> Rect {
    let g = galley_spaced(ui, s, font, color, em);
    put(painter, g, pos, align)
}

/// Klickfläche ohne eigenes Aussehen.
/// Tooltip wie in der Electron-Fassung (Chromiums `title`-Tooltip): schwarz, weisser Rand,
/// weisse Schrift, am Mauszeiger. Ersetzt `on_hover_text`, dessen Popup wie ein Menü aussieht.
pub trait Tip {
    fn tip(self, text: impl AsRef<str>) -> Self;
}

impl Tip for Response {
    fn tip(self, text: impl AsRef<str>) -> Response {
        let text = crate::i18n::tr(text.as_ref()).into_owned();
        // Auf Touch öffnet langes Drücken das Kontextmenü; ein Tooltip läge nur darüber.
        if text.is_empty() || super::compact::touch() {
            return self;
        }
        let mut t = egui::Tooltip::for_enabled(&self).at_pointer();
        t.popup = t.popup.frame(
            egui::Frame::new()
                .fill(Color32::BLACK)
                .stroke(Stroke::new(1.0, Color32::WHITE))
                .inner_margin(egui::Margin::symmetric(8, 4)),
        );
        t.show(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(text).font(theme::body(12.5)).color(Color32::WHITE)).wrap());
        });
        self
    }
}

/// Zeile in einem Aufklappmenü des Menübands (`.rb-menu-item`): beim Überfahren `surface-2`.
pub fn menu_row(ui: &mut Ui, p: &theme::Palette, label: &str, min_w: f32, h: f32, size: f32) -> bool {
    let label = crate::i18n::tr(label);
    let label = &*label;
    let w = ui.available_width().max(min_w);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, p.hover_strong);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().text(egui::pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, label, theme::body(size), p.text);
    resp.clicked()
}

pub fn hit(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug) -> Response {
    ui.interact(rect, ui.scope_id().with(id), Sense::click())
}

pub fn rect_stroke_inside(painter: &Painter, r: Rect, width: f32, color: Color32) {
    painter.rect_stroke(r, 0.0, Stroke::new(width, color), egui::StrokeKind::Inside);
}

pub fn hline(painter: &Painter, x0: f32, x1: f32, y: f32, width: f32, color: Color32) {
    painter.rect_filled(Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + width)), 0.0, color);
}

pub fn vline(painter: &Painter, x: f32, y0: f32, y1: f32, width: f32, color: Color32) {
    painter.rect_filled(Rect::from_min_max(egui::pos2(x, y0), egui::pos2(x + width, y1)), 0.0, color);
}

/// Gestrichelte Umrandung (CSS `border: 1px dashed`).
pub fn dashed_rect(painter: &Painter, r: Rect, color: Color32) {
    let st = Stroke::new(1.0, color);
    let r = r.shrink(0.5);
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    for w in pts.windows(2) {
        painter.extend(egui::Shape::dashed_line(&[w[0], w[1]], st, 3.0, 3.0));
    }
}

/// Kleines Dreieck ▸ / ▾ für Auf-/Zuklappen (statt Unicode, das nicht jede Schrift hat).
pub fn twisty(painter: &Painter, center: Pos2, open: bool, color: Color32) {
    let s = 3.2;
    let pts = if open {
        vec![center + Vec2::new(-s, -s * 0.55), center + Vec2::new(s, -s * 0.55), center + Vec2::new(0.0, s * 0.75)]
    } else {
        vec![center + Vec2::new(-s * 0.55, -s), center + Vec2::new(-s * 0.55, s), center + Vec2::new(s * 0.75, 0.0)]
    };
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// « und » als zwei Winkel gezeichnet.
pub fn double_chevron(painter: &Painter, center: Pos2, left: bool, color: Color32) {
    let d = if left { -1.0 } else { 1.0 };
    let st = Stroke::new(1.2, color);
    for off in [-2.4f32, 2.4] {
        let c = center + Vec2::new(off, 0.0);
        painter.line_segment([c + Vec2::new(-1.6 * d, -3.0), c + Vec2::new(1.6 * d, 0.0)], st);
        painter.line_segment([c + Vec2::new(1.6 * d, 0.0), c + Vec2::new(-1.6 * d, 3.0)], st);
    }
}

pub fn chevron(painter: &Painter, center: Pos2, dir: Vec2, size: f32, color: Color32) {
    let n = Vec2::new(-dir.y, dir.x);
    let st = Stroke::new(1.3, color);
    let tip = center + dir * size * 0.5;
    painter.line_segment([tip - dir * size - n * size, tip], st);
    painter.line_segment([tip, tip - dir * size + n * size], st);
}

/// Knopf „Neues Notizbuch“ in der Fusszeile: eine ruhige Zeile wie die Einträge darüber.
pub fn pane_add(ui: &mut Ui, icons: &mut Icons, p: &Palette, rect: Rect, label: &str, id: &str) -> Response {
    let label = crate::i18n::tr(label);
    let label = &*label;
    let resp = hit(ui, rect, id);
    let hover = fade(ui.ctx(), resp.id.with("hover"), resp.hovered());
    let painter = ui.painter();
    if hover > 0.0 {
        painter.rect_filled(rect, theme::R_MD, p.hover_strong.gamma_multiply(hover));
    }
    let fg = if resp.hovered() { p.text } else { p.dim };
    icons.paint(painter, "Plus", egui::pos2(rect.left() + 16.0, rect.center().y), 15.0, fg);
    text(ui, painter, egui::pos2(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, label, theme::body(13.0), fg);
    focus_ring(ui, &resp, rect, theme::R_MD, p);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Eingeklappte Spalte: schmaler Streifen mit senkrechtem Namen.
pub fn collapsed_strip(ui: &mut Ui, p: &Palette, rect: Rect, label: &str, right: bool, id: &str) -> Response {
    let label = crate::i18n::tr(label).into_owned();
    let resp = hit(ui, rect, id);
    let painter = ui.painter();
    // `.pane-collapsed:hover { background: var(--hover-tint-strong) }`: die halbdurchsichtige
    // Tönung ersetzt die Fläche, darunter liegt der Fensterhintergrund.
    if resp.hovered() {
        painter.rect_filled(rect, 0.0, p.bg);
        painter.rect_filled(rect, 0.0, p.hover_strong);
    } else {
        painter.rect_filled(rect, 0.0, p.surface);
    }
    if right {
        vline(painter, rect.left(), rect.top(), rect.bottom(), 2.0, p.divider);
    } else {
        vline(painter, rect.right() - 2.0, rect.top(), rect.bottom(), 2.0, p.divider);
    }
    let cx = if right { rect.center().x + 1.0 } else { rect.center().x - 1.0 };
    // Chevron zeigt in die Richtung, in die die Spalte aufgeht.
    chevron(painter, egui::pos2(cx, rect.top() + 20.0), if right { Vec2::new(-1.0, 0.0) } else { Vec2::new(1.0, 0.0) }, 3.0, p.dim);
    let g = galley_spaced(ui, &label.to_uppercase(), theme::semibold(11.0), p.dim, 0.06);
    // Senkrecht, von unten nach oben gelesen (writing-mode: vertical-rl + rotate(180deg)).
    let w = g.size().x;
    let h = g.size().y;
    let pos = egui::pos2(cx - h / 2.0, rect.top() + 32.0 + w);
    let shape = egui::epaint::TextShape::new(pos, g, p.dim).with_angle(-std::f32::consts::FRAC_PI_2);
    painter.add(shape);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Zieh-Griff zum Ändern der Spaltenbreite. Gibt die neue Breite zurück.
pub fn pane_handle(ui: &mut Ui, p: &Palette, x: f32, top: f32, bottom: f32, width: f32, min: f32, max: f32, right: bool, id: &str) -> Option<f32> {
    let rect = Rect::from_min_max(egui::pos2(x - 3.0, top), egui::pos2(x + 3.0, bottom));
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::drag());
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeColumn);
        ui.painter().rect_filled(rect, 0.0, theme::mix_t(p.accent, 0.35));
    }
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        let nw = if right { width - dx } else { width + dx };
        return Some(nw.clamp(min, max));
    }
    None
}

/// Breite eines Textes (für Layout-Berechnungen).
pub fn text_width(ui: &Ui, s: &str, font: FontId) -> f32 {
    galley(ui, s, font, Color32::WHITE).size().x
}

/// `--shadow-md`: 0 3px 10px (hell 16 %, dunkel 60 % Schwarz).
pub fn shadow_md(painter: &egui::Painter, r: Rect, dark: bool) {
    let shadow = egui::epaint::Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(if dark { 140 } else { 38 }) };
    painter.add(shadow.as_shape(r, 12));
}

/// `--shadow-sm`: 0 1px 3px (hell rgba(32,30,29,.14), dunkel 55 % Schwarz).
pub fn shadow_sm(painter: &egui::Painter, r: Rect, dark: bool) {
    let color = if dark { Color32::from_black_alpha(140) } else { Color32::from_rgba_unmultiplied(32, 30, 29, 36) };
    let shadow = egui::epaint::Shadow { offset: [0, 1], blur: 3, spread: 0, color };
    painter.add(shadow.as_shape(r, 0));
}

/// Umbrochener Text bis zur Breite `max_w`, zentriert.
pub fn galley_wrapped(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    galley_wrapped_raw(ui, &crate::i18n::tr(text), font, color, max_w)
}

/// Wie [`galley_wrapped`], aber ohne Übersetzung (für Nutzerinhalte).
pub fn galley_wrapped_raw(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap.max_width = max_w;
    job.halign = egui::Align::Center;
    ui.fonts_mut(|f| f.layout_job(job))
}

/// `.ghost` / `.select`-Knopf aus dem Electron-CSS: transparent mit Divider-Rand,
/// beim Hover `--hover-tint` und Rand in Textfarbe.
pub fn ghost_btn(ui: &mut Ui, p: &Palette, label: &str, size: f32, h: f32, enabled: bool) -> Response {
    let label = crate::i18n::tr(label);
    let g = galley_raw(ui, &label, theme::body(size), p.text);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 24.0, h), if enabled { Sense::click() } else { Sense::hover() });
    let hov = enabled && resp.hovered();
    ui.painter().rect_filled(r, theme::R_MD, if hov { p.hover } else { p.paper });
    ui.painter().rect_stroke(r, theme::R_MD, Stroke::new(1.0, if !enabled { p.divider } else if hov { p.text } else { p.control() }), egui::StrokeKind::Inside);
    let c = if enabled { p.text } else { p.dim };
    ui.painter().galley(r.center() - g.size() / 2.0, g, c);
    focus_ring(ui, &resp, r, theme::R_MD, p);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// `.primary`-Knopf: Akzentfläche, beim Hover `--color-accent-600`.
pub fn primary_btn(ui: &mut Ui, p: &Palette, label: &str, size: f32, h: f32) -> Response {
    let g = galley_raw(ui, &crate::i18n::tr(label), theme::bold(size), p.on_btn());
    let (r, resp) = ui.allocate_exact_size(egui::vec2(g.size().x + 28.0, h), Sense::click());
    ui.painter().rect_filled(r, theme::R_MD, p.btn_fill(resp.hovered()));
    ui.painter().galley(r.center() - g.size() / 2.0, g, p.on_btn());
    focus_ring(ui, &resp, r, theme::R_MD, p);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}


/// Sichtbarer Tastaturfokus (WCAG 2.4.7/2.4.13): doppelter Ring in Akzentfarbe um den Knopf.
pub fn focus_ring(ui: &Ui, resp: &Response, r: Rect, radius: f32, p: &Palette) {
    if resp.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), radius + 2.0, Stroke::new(2.0, p.accent), egui::StrokeKind::Outside);
    }
}

/// Weiches Nachziehen eines Werts (z. B. die Markierung, die zur neuen Zeile gleitet): schnell los,
/// sanft ankommen. War der Wert im letzten Bild nicht in Gebrauch, springt er direkt ans Ziel.
pub fn glide(ctx: &egui::Context, id: egui::Id, target: f32) -> f32 {
    let pass = ctx.cumulative_pass_nr();
    let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0);
    let prev = ctx.data(|d| d.get_temp::<(f32, u64)>(id));
    let v = match prev {
        Some((v, at)) if pass.saturating_sub(at) <= 1 => {
            let n = v + (target - v) * (1.0 - (-dt * 20.0).exp());
            if (target - n).abs() < 0.5 {
                target
            } else {
                ctx.request_repaint();
                n
            }
        }
        _ => target,
    };
    ctx.data_mut(|d| d.insert_temp(id, (v, pass)));
    v
}

/// Überblendung 0 → 1 beim Überfahren.
pub fn fade(ctx: &egui::Context, id: egui::Id, on: bool) -> f32 {
    ctx.animate_bool_with_time(id, on, 0.12)
}

/// Markierung der aktuellen Zeile: helle Karte mit Farbstreifen.
pub fn selection_pill(p: &Palette, r: Rect, color: Color32) -> egui::Shape {
    let fill = if p.dark_mode() { p.surface2 } else { p.paper };
    let bar = Rect::from_min_max(egui::pos2(r.left() + 3.0, r.top() + 7.0), egui::pos2(r.left() + 6.0, r.bottom() - 7.0));
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(r.translate(egui::vec2(0.0, 1.0)).expand(0.5), theme::R_MD, p.divider_soft),
        egui::Shape::rect_filled(r, theme::R_MD, fill),
        egui::Shape::rect_filled(bar, 2.0, color),
    ])
}
