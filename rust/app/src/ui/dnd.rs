//! Umsortieren per Ziehen: Die übrigen Einträge rücken animiert zur Seite und machen dort Platz,
//! wo der gezogene Eintrag landen würde; er selbst folgt als Karte dem Zeiger.
//!
//! Die Listen zeichnen sich weiter selbst. Pro Bild melden sie ihre Einträge (Gruppe, Pfad,
//! ursprüngliche Lage) und fragen für jeden die Verschiebung ab; gerechnet wird mit der Lage
//! aus dem vorigen Bild (die ändert sich durchs Verschieben nicht).

use egui::{pos2, vec2, Color32, Pos2, Rect};
use std::collections::HashMap;

#[derive(Clone)]
pub struct Drag {
    pub group: String,
    pub path: String,
    pub label: String,
    /// Abstand vom oberen Rand des Eintrags zum Zeiger beim Greifen.
    pub grab: f32,
    /// Abstand vom linken Rand (die Karte folgt dem Zeiger auch waagrecht).
    pub grab_x: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Default)]
pub struct Dnd {
    pub drag: Option<Drag>,
    /// Gruppe → Einträge (Pfad, oben, Höhe) aus dem vorigen Bild.
    last: HashMap<String, Vec<(String, f32, f32)>>,
    now: HashMap<String, Vec<(String, f32, f32)>>,
    /// Neue Animationsrunde nach dem Ablegen: Die Liste steht dann schon in der neuen
    /// Reihenfolge, die alten Verschiebungen dürfen nicht zurückfedern.
    gen: u64,
}

impl Dnd {
    pub fn begin_frame(&mut self) {
        self.last = std::mem::take(&mut self.now);
    }

    pub fn start(&mut self, group: &str, path: &str, label: &str, row: Rect, pointer: Option<Pos2>) {
        let grab = pointer.map(|p| p.y - row.top()).unwrap_or(row.height() / 2.0);
        let grab_x = pointer.map(|p| p.x - row.left()).unwrap_or(20.0);
        self.drag = Some(Drag { group: group.into(), path: path.into(), label: label.into(), grab, grab_x, width: row.width(), height: row.height() });
    }

    /// Abgelegt: die Liste wird neu sortiert, Verschiebungen sofort auf null.
    pub fn dropped(&mut self) {
        self.drag = None;
        self.gen += 1;
    }

    pub fn is_dragging(&self, path: &str) -> bool {
        self.drag.as_ref().map(|d| d.path == path).unwrap_or(false)
    }

    /// Eintrag für dieses Bild melden (ursprüngliche, unverschobene Lage).
    pub fn record(&mut self, group: &str, path: &str, top: f32, height: f32) {
        self.now.entry(group.to_string()).or_default().push((path.to_string(), top, height));
    }

    /// (von, nach): Index des gezogenen Eintrags und der Platz, an dem er landen würde.
    pub fn target(&self, group: &str, pointer: Option<Pos2>) -> Option<(usize, usize)> {
        let d = self.drag.as_ref().filter(|d| d.group == group)?;
        let items = self.last.get(group)?;
        let from = items.iter().position(|(p, _, _)| *p == d.path)?;
        let (first, last) = (items.first()?, items.last()?);
        let ptr = pointer?;
        // Mitte der Karte statt Zeigerspitze: fühlt sich beim Greifen am Rand natürlicher an.
        let y = ptr.y - d.grab + d.height / 2.0;
        // Weit ausserhalb der Gruppe: nichts verschieben.
        if y < first.1 - d.height || y > last.1 + last.2 + d.height {
            return Some((from, from));
        }
        let mut to = 0;
        for (i, (_, top, h)) in items.iter().enumerate() {
            if i != from && y > top + h / 2.0 {
                to += 1;
            }
        }
        Some((from, to.min(items.len() - 1)))
    }

    /// Senkrechte Verschiebung (animiert) für einen Eintrag der Gruppe.
    pub fn shift(&self, ctx: &egui::Context, group: &str, path: &str, pointer: Option<Pos2>) -> f32 {
        let want = self.target(group, pointer).and_then(|(from, to)| self.shift_for(group, path, from, to)).unwrap_or(0.0);
        ctx.animate_value_with_time(egui::Id::unique(("dnd-shift", self.gen, group, path)), want, 0.14)
    }

    fn shift_for(&self, group: &str, path: &str, from: usize, to: usize) -> Option<f32> {
        let items = self.last.get(group)?;
        let mut order: Vec<usize> = (0..items.len()).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let mut y = items.first()?.1;
        for &i in &order {
            if items[i].0 == path {
                return Some(y - items[i].1);
            }
            y += items[i].2;
        }
        None
    }

    /// Die mitgezogene Karte über allem anderen.
    pub fn paint_ghost(&self, ctx: &egui::Context, p: &super::theme::Palette) {
        let (Some(d), Some(ptr)) = (&self.drag, ctx.pointer_hover_pos()) else { return };
        let r = Rect::from_min_size(pos2(ptr.x - d.grab_x, ptr.y - d.grab), vec2(d.width, d.height));
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dnd-ghost")));
        let shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(50) };
        painter.add(shadow.as_shape(r, 0.0));
        painter.rect_filled(r, 0.0, p.paper);
        painter.rect_stroke(r, 0.0, (1.0, p.accent), egui::StrokeKind::Inside);
        painter.rect_filled(Rect::from_min_max(r.min, pos2(r.left() + 3.0, r.bottom())), 0.0, p.accent);
        let font = super::theme::semibold(13.0);
        let g = ctx.fonts_mut(|f| f.layout_no_wrap(d.label.clone(), font, p.text));
        let g = if g.size().x > d.width - 24.0 { ctx.fonts_mut(|f| f.layout(d.label.clone(), super::theme::semibold(13.0), p.text, d.width - 24.0)) } else { g };
        painter.galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, p.text);
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dnd_with(items: &[(&str, f32, f32)], dragging: &str) -> Dnd {
        let mut d = Dnd::default();
        for (p, t, h) in items {
            d.record("g", p, *t, *h);
        }
        d.begin_frame();
        d.drag = Some(Drag { group: "g".into(), path: dragging.into(), label: String::new(), grab: 10.0, grab_x: 10.0, width: 100.0, height: 20.0 });
        d
    }

    #[test]
    fn dragging_down_makes_room_below() {
        let d = dnd_with(&[("a", 0.0, 20.0), ("b", 20.0, 20.0), ("c", 40.0, 20.0)], "a");
        // Kartenmitte bei y = 55 → hinter c
        let (from, to) = d.target("g", Some(pos2(0.0, 55.0))).unwrap();
        assert_eq!((from, to), (0, 2));
        assert_eq!(d.shift_for("g", "b", from, to), Some(-20.0));
        assert_eq!(d.shift_for("g", "c", from, to), Some(-20.0));
        assert_eq!(d.shift_for("g", "a", from, to), Some(40.0));
    }

    #[test]
    fn different_heights_and_staying_put() {
        // b ist aufgeklappt (60 hoch)
        let d = dnd_with(&[("a", 0.0, 20.0), ("b", 20.0, 60.0), ("c", 80.0, 20.0)], "c");
        let (from, to) = d.target("g", Some(pos2(0.0, 30.0))).unwrap();
        assert_eq!((from, to), (2, 1));
        assert_eq!(d.shift_for("g", "b", from, to), Some(20.0));
        assert_eq!(d.target("g", Some(pos2(0.0, 500.0))), Some((2, 2)));
    }
}
