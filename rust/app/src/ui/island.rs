//! Tablet-Modus: Vollbild ohne Menüband und Spalten, oben eine schwebende Leiste im Stil einer
//! „Dynamic Island“ mit Zeiger, Stiften, Farben, Strichstärke, Rückgängig, Assistent und Ausgang.

use super::ribbon::{HIGHLIGHT_COLORS, PEN_COLORS};
use super::state::{State, Tool};
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Shadow, Ui};

const H: f32 = 48.0;
const BTN: f32 = 36.0;
const DOT: f32 = 26.0;
const SEP: f32 = 17.0;
const PAD: f32 = 8.0;
const BG: Color32 = Color32::from_rgb(0x17, 0x18, 0x1c);
const ACTIVE: Color32 = Color32::from_rgba_premultiplied(0x2e, 0x2e, 0x30, 0x2e);
const SIZES: [f64; 3] = [1.6, 3.2, 6.0];

#[derive(Default)]
pub struct IslandOut {
    pub exit: bool,
}

enum Slot {
    Tool(Tool, &'static str, &'static str),
    Color(String),
    Size(f64),
    Undo,
    Redo,
    Ai,
    Exit,
    Sep,
}

fn slot_w(s: &Slot) -> f32 {
    match s {
        Slot::Color(_) | Slot::Size(_) => DOT + 4.0,
        Slot::Sep => SEP,
        _ => BTN + 2.0,
    }
}

pub fn show(ui: &mut Ui, st: &mut State, env: &mut Env, area: Rect) -> IslandOut {
    let mut out = IslandOut::default();
    let hl = st.tool == Tool::Highlighter;
    let mut slots: Vec<Slot> = vec![
        Slot::Tool(Tool::Select, "Cursor", "Auswahl"),
        Slot::Tool(Tool::Pen, "Pen", "Stift"),
        Slot::Tool(Tool::Highlighter, "Marker", "Marker"),
        Slot::Tool(Tool::Eraser, "Eraser", "Radierer"),
        Slot::Tool(Tool::Lasso, "Lasso", "Lasso"),
        Slot::Tool(Tool::Fill, "Fill", "Füllen"),
        Slot::Sep,
    ];
    let colors: &[&'static str] = if hl { &HIGHLIGHT_COLORS } else { &PEN_COLORS };
    let custom = if hl { &st.custom_highlighters } else { &st.custom_pens };
    slots.extend(colors.iter().map(|c| c.to_string()).chain(custom.iter().cloned()).map(Slot::Color));
    slots.push(Slot::Sep);
    slots.extend(SIZES.iter().map(|s| Slot::Size(*s)));
    slots.extend([Slot::Sep, Slot::Undo, Slot::Redo, Slot::Sep, Slot::Ai, Slot::Exit]);

    let w: f32 = slots.iter().map(slot_w).sum::<f32>() + PAD * 2.0;
    let pill = Rect::from_min_size(pos2(area.center().x - w / 2.0, area.top() + 10.0), vec2(w, H));
    // Eigene Ebene: die Zeichenfläche nimmt dort weder Maus noch Stift an.
    egui::Area::new(egui::Id::unique("island"))
        .order(egui::Order::Foreground)
        .fixed_pos(pill.min)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            let (pill, _) = ui.allocate_exact_size(vec2(w, H), Sense::click_and_drag());
            paint(ui, st, env, pill, &slots, hl, &mut out);
        });
    out
}

fn paint(ui: &mut Ui, st: &mut State, env: &mut Env, pill: Rect, slots: &[Slot], hl: bool, out: &mut IslandOut) {
    let painter = ui.painter().clone();
    let shadow = Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(70) };
    painter.add(shadow.as_shape(pill, CornerRadius::same((H / 2.0) as u8)));
    // Im dunklen Modus etwas heller mit feinem Rand, sonst verschwimmt die Leiste mit dem Grund.
    if st.dark {
        painter.rect_filled(pill, H / 2.0, Color32::from_rgb(0x26, 0x27, 0x2c));
        painter.rect_stroke(pill, H / 2.0, egui::Stroke::new(1.0, Color32::from_white_alpha(26)), egui::StrokeKind::Inside);
    } else {
        painter.rect_filled(pill, H / 2.0, BG);
    }

    let white = Color32::from_rgb(0xf4, 0xf4, 0xf5);
    let dim = Color32::from_rgb(0xa1, 0xa1, 0xaa);
    let mut x = pill.left() + PAD;
    let cy = pill.center().y;
    let has_page = st.doc.is_some();
    for (i, s) in slots.iter().enumerate() {
        let sw = slot_w(s);
        let r = Rect::from_center_size(pos2(x + sw / 2.0, cy), vec2(sw - 2.0, BTN));
        x += sw;
        if let Slot::Sep = s {
            painter.line_segment([pos2(r.center().x, cy - 12.0), pos2(r.center().x, cy + 12.0)], egui::Stroke::new(1.0, Color32::from_white_alpha(28)));
            continue;
        }
        let resp = ui.interact(r, ui.scope_id().with(("island", i)), Sense::click());
        let hov = resp.hovered();
        let circle = |active: bool| {
            if active {
                painter.circle_filled(r.center(), BTN / 2.0, ACTIVE);
            } else if hov {
                painter.circle_filled(r.center(), BTN / 2.0, Color32::from_white_alpha(14));
            }
        };
        match s {
            Slot::Tool(tool, icon, tip) => {
                let active = st.tool == *tool;
                circle(active);
                env.icons.paint(&painter, icon, r.center(), 18.0, if active || hov { white } else { dim });
                if resp.tip(*tip).clicked() {
                    st.set_tool(*tool);
                }
            }
            Slot::Color(c) => {
                let active = if hl { st.highlighter_color == *c } else { st.pen_color == *c };
                let col = theme::parse_css_color(c).unwrap_or(Color32::GRAY);
                if active {
                    painter.circle_stroke(r.center(), 11.5, egui::Stroke::new(2.0, white));
                } else if hov {
                    painter.circle_stroke(r.center(), 11.5, egui::Stroke::new(1.5, Color32::from_white_alpha(60)));
                }
                // Dunkle Stiftfarben auf dem dunklen Grund mit hellem Rand sichtbar halten.
                painter.circle_filled(r.center(), 8.0, col);
                painter.circle_stroke(r.center(), 8.0, egui::Stroke::new(1.0, Color32::from_white_alpha(110)));
                if resp.tip(c.as_str()).clicked() {
                    if hl {
                        st.highlighter_color = c.clone();
                    } else {
                        st.pen_color = c.clone();
                        if !matches!(st.tool, Tool::Pen) {
                            st.set_tool(Tool::Pen);
                        }
                    }
                    st.save_prefs();
                }
            }
            Slot::Size(sz) => {
                let active = (st.pen_size - sz).abs() < 0.05;
                circle(active);
                let rad = 1.5 + *sz as f32 * 0.75;
                painter.circle_filled(r.center(), rad, if active || hov { white } else { dim });
                if resp.tip(format!("Strichstärke {sz:.1}")).clicked() {
                    st.pen_size = *sz;
                    st.save_prefs();
                }
            }
            Slot::Undo | Slot::Redo => {
                let undo = matches!(s, Slot::Undo);
                circle(false);
                env.icons.paint(&painter, if undo { "Undo" } else { "Redo" }, r.center(), 17.0, if !has_page { Color32::from_white_alpha(50) } else if hov { white } else { dim });
                if resp.tip(if undo { "Rückgängig (Strg+Z)" } else { "Wiederholen (Strg+Umschalt+Z)" }).clicked() && has_page {
                    if undo {
                        st.undo();
                    } else {
                        st.redo();
                    }
                }
            }
            Slot::Ai => {
                let open = st.ai_open;
                circle(open);
                env.icons.paint(&painter, "Spark", r.center(), 18.0, if open { Color32::from_rgb(0xff, 0x8a, 0x65) } else if hov { white } else { dim });
                if resp.tip(if open { "Assistent schliessen" } else { "Assistent öffnen" }).clicked() {
                    st.ai_open = !open;
                    st.save_layout();
                }
            }
            Slot::Exit => {
                circle(false);
                env.icons.paint(&painter, "Shrink", r.center(), 17.0, if hov { white } else { dim });
                if resp.tip("Tablet-Modus beenden (F11)").clicked() {
                    out.exit = true;
                }
            }
            Slot::Sep => {}
        }
    }
}
