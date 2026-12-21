//! Kleine Farbwahl für eigene Stift- und Markerfarben: Fläche für Sättigung und Helligkeit,
//! darunter der Farbton. Bewusst ohne Zahlenfelder, damit es auch mit dem Stift leicht geht.

use super::theme::{self, Palette};
use egui::ecolor::Hsva;
use egui::{pos2, vec2, Color32, Rect, Sense, Ui};

const W: f32 = 200.0;
const SV_H: f32 = 130.0;
const HUE_H: f32 = 16.0;
const STEPS: usize = 16;

fn color(h: f32, s: f32, v: f32) -> Color32 {
    Color32::from(Hsva::new(h, s, v, 1.0))
}

pub fn hex_of(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Verlauf als Gitter: die Farbe an jeder Ecke kommt aus `at(x, y)` mit x, y in 0..1.
fn gradient(ui: &Ui, r: Rect, nx: usize, ny: usize, at: impl Fn(f32, f32) -> Color32) {
    let mut mesh = egui::Mesh::default();
    for j in 0..=ny {
        for i in 0..=nx {
            let (x, y) = (i as f32 / nx as f32, j as f32 / ny as f32);
            mesh.colored_vertex(pos2(r.left() + x * r.width(), r.top() + y * r.height()), at(x, y));
        }
    }
    let row = nx as u32 + 1;
    for j in 0..ny as u32 {
        for i in 0..nx as u32 {
            let a = j * row + i;
            mesh.add_triangle(a, a + 1, a + row);
            mesh.add_triangle(a + 1, a + row + 1, a + row);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn knob(ui: &Ui, at: egui::Pos2, fill: Color32) {
    ui.painter().circle(at, 7.0, fill, egui::Stroke::new(2.5, Color32::WHITE));
    ui.painter().circle_stroke(at, 8.5, egui::Stroke::new(1.0, Color32::from_black_alpha(90)));
}

/// Zeigt die Farbwahl und liefert die Farbe, sobald sie übernommen wird. `start` ist die Farbe,
/// mit der die Auswahl beginnt.
pub fn show(ui: &mut Ui, p: &Palette, start: Color32) -> Option<String> {
    let id = ui.scope_id().with("farbwahl");
    let first = Hsva::from(start);
    // Fast schwarze oder graue Farben: mit einem kräftigen Ton anfangen, sonst sieht man nichts.
    let first = if first.s < 0.1 || first.v < 0.2 { [0.6, 0.75, 0.8] } else { [first.h, first.s, first.v] };
    let [mut h, mut s, mut v] = ui.data(|d| d.get_temp::<[f32; 3]>(id)).unwrap_or(first);

    let (sv, resp) = ui.allocate_exact_size(vec2(W, SV_H), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos() {
        s = ((at.x - sv.left()) / sv.width()).clamp(0.0, 1.0);
        v = 1.0 - ((at.y - sv.top()) / sv.height()).clamp(0.0, 1.0);
    }
    gradient(ui, sv, STEPS, STEPS, |x, y| color(h, x, 1.0 - y));
    ui.add_space(8.0);
    let (hue, resp) = ui.allocate_exact_size(vec2(W, HUE_H), Sense::click_and_drag());
    if let Some(at) = resp.interact_pointer_pos() {
        h = ((at.x - hue.left()) / hue.width()).clamp(0.0, 0.999);
    }
    gradient(ui, hue, STEPS * 2, 1, |x, _| color(x, 0.85, 0.9));
    knob(ui, pos2(sv.left() + s * sv.width(), sv.top() + (1.0 - v) * sv.height()), color(h, s, v));
    knob(ui, pos2(hue.left() + h * hue.width(), hue.center().y), color(h, 0.85, 0.9));
    ui.data_mut(|d| d.insert_temp(id, [h, s, v]));

    ui.add_space(10.0);
    let c = color(h, s, v);
    let (row, resp) = ui.allocate_exact_size(vec2(W, 30.0), Sense::click());
    ui.painter().rect_filled(row, theme::R_MD, if resp.hovered() { p.surface2 } else { p.surface });
    ui.painter().circle_filled(pos2(row.left() + 16.0, row.center().y), 9.0, c);
    super::widgets::text(ui, ui.painter(), pos2(row.left() + 34.0, row.center().y), egui::Align2::LEFT_CENTER, "Farbe übernehmen", theme::semibold(12.5), p.text);
    resp.clicked().then(|| hex_of(c))
}
