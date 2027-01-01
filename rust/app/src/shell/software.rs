//! Zeichnen ohne Grafikkarte (virtuelle Maschine, Remote Desktop): OpenGL rechnet dann auf dem
//! Prozessor, und jeder Bildpunkt kostet. egui zeichnet immer das ganze Fenster neu; hier wird
//! deshalb mit dem letzten Bild verglichen und nur das geänderte Rechteck gezeichnet. Ist nichts
//! anders, entfällt das Bild ganz. Mit einer echten Karte bleibt alles beim Alten.

use egui::epaint::ClippedShape;
use egui::{pos2, Rect};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Rechnet hinter diesem OpenGL der Prozessor?
pub fn is_software(renderer: &str) -> bool {
    let r = renderer.to_lowercase();
    ["llvmpipe", "softpipe", "swrast", "software rasterizer", "swiftshader", "microsoft basic render", "gdi generic"].iter().any(|n| r.contains(n))
}

/// Zwischen zwei Bildern bleibt mindestens so viel Pause, wie das letzte gekostet hat.
const MIN_INTERVAL: Duration = Duration::from_millis(16);
const MAX_INTERVAL: Duration = Duration::from_millis(50);

pub struct Software {
    /// Was das letzte Bild gezeigt hat (None: alles neu zeichnen).
    last: Option<Vec<ClippedShape>>,
    /// Grösse in Pixeln und Pixel je Punkt des letzten Bilds.
    size: ([u32; 2], f32),
    /// Änderungen der zuletzt gezeigten Bilder, das neueste vorne: Der Puffer, in den gezeichnet
    /// wird, ist meist zwei oder drei Bilder alt.
    history: VecDeque<Rect>,
    /// Frühester Beginn des nächsten Bilds.
    next: Option<Instant>,
}

impl Software {
    pub fn new() -> Software {
        Software { last: None, size: ([0, 0], 0.0), history: VecDeque::new(), next: None }
    }

    /// Der Fensterinhalt ist womöglich weg: nächstes Mal alles zeichnen.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Ist es für ein neues Bild noch zu früh? Dann der Zeitpunkt, ab dem es geht.
    pub fn wait_until(&self, now: Instant) -> Option<Instant> {
        self.next.filter(|t| *t > now)
    }

    pub fn finished(&mut self, began: Instant, now: Instant) {
        self.next = Some(began + ((now - began) * 2).clamp(MIN_INTERVAL, MAX_INTERVAL));
    }

    /// Bereich (in Punkten, auf ganze Pixel gerundet), in dem sich das Bild geändert hat;
    /// None = nichts. `all`: eine Textur hat sich geändert, die Formen sagen nichts aus.
    pub fn damage(&mut self, shapes: &[ClippedShape], size: [u32; 2], ppp: f32, all: bool) -> Option<Rect> {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(size[0] as f32, size[1] as f32) / ppp);
        let old = self.last.replace(shapes.to_vec());
        if self.size != (size, ppp) {
            self.size = (size, ppp);
            self.history.clear();
            return Some(screen);
        }
        let Some(old) = old.filter(|_| !all) else { return Some(screen) };
        let r = changed(&old, shapes).intersect(screen);
        if !r.is_positive() {
            return None;
        }
        // Etwas Rand für weiche Kanten.
        let r = r.expand(2.0);
        let px = |v: f32, up: bool| if up { (v * ppp).ceil() / ppp } else { (v * ppp).floor() / ppp };
        Some(Rect::from_min_max(pos2(px(r.min.x, false), px(r.min.y, false)), pos2(px(r.max.x, true), px(r.max.y, true))).intersect(screen))
    }

    /// Was in einem Puffer vom Alter `age` neu zu zeichnen ist (0 = Inhalt unbekannt: alles).
    pub fn repaint(&mut self, damage: Rect, age: u32) -> Option<Rect> {
        let missed = (age as usize).checked_sub(1).filter(|n| *n <= self.history.len());
        let area = missed.map(|n| self.history.iter().take(n).fold(damage, |a, r| a.union(*r)));
        self.history.push_front(damage);
        self.history.truncate(4);
        area
    }
}

/// Sichtbarer Rahmen einer Form.
pub fn bounds(s: &ClippedShape) -> Rect {
    let r = s.shape.visual_bounding_rect();
    if !r.is_positive() && !r.is_finite() {
        return Rect::NOTHING;
    }
    (s.transform_after_tessellation * r.expand(1.0)).intersect(s.clip_rect)
}

/// Rahmen um alles, was in `new` anders ist als in `old`.
fn changed(old: &[ClippedShape], new: &[ClippedShape]) -> Rect {
    let add = |a: Rect, s: &ClippedShape| {
        let b = bounds(s);
        if b.is_positive() { a.union(b) } else { a }
    };
    if old.len() == new.len() {
        return old.iter().zip(new).filter(|(a, b)| a != b).fold(Rect::NOTHING, |r, (a, b)| add(add(r, a), b));
    }
    // Etwas kam dazu oder fiel weg: gleicher Anfang und gleiches Ende zählen nicht.
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    old[head..old.len() - tail].iter().chain(&new[head..new.len() - tail]).fold(Rect::NOTHING, add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Shape};

    fn rect(x: f32, c: Color32) -> ClippedShape {
        let r = Rect::from_min_size(pos2(x, 10.0), egui::vec2(10.0, 10.0));
        ClippedShape::new(Rect::EVERYTHING, Shape::rect_filled(r, 0.0, c))
    }

    #[test]
    fn only_the_changed_part_is_damaged() {
        let (a, b) = (Color32::RED, Color32::BLUE);
        let mut s = Software::new();
        let base = [rect(0.0, a), rect(100.0, a), rect(200.0, a)];
        let full = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
        assert_eq!(s.damage(&base, [400, 300], 1.0, false), Some(full));
        assert_eq!(s.damage(&base, [400, 300], 1.0, false), None);
        let near = |r: Option<Rect>, x0: f32, x1: f32| {
            let r = r.unwrap();
            assert!(r.min.x <= x0 && r.min.x > x0 - 6.0 && r.max.x >= x1 && r.max.x < x1 + 6.0, "{r:?}");
        };
        // Andere Farbe, dann eine Form mehr, dann wieder weg.
        let blue = [rect(0.0, a), rect(100.0, b), rect(200.0, a)];
        near(s.damage(&blue, [400, 300], 1.0, false), 100.0, 110.0);
        let more = [rect(0.0, a), rect(100.0, b), rect(150.0, b), rect(200.0, a)];
        near(s.damage(&more, [400, 300], 1.0, false), 150.0, 160.0);
        near(s.damage(&blue, [400, 300], 1.0, false), 150.0, 160.0);
        // Neue Textur, neue Grösse: alles.
        assert_eq!(s.damage(&blue, [400, 300], 1.0, true), Some(full));
        assert!(s.damage(&blue, [800, 300], 1.0, false).is_some());
    }

    #[test]
    fn old_buffers_get_the_missed_changes_too() {
        let r = |x: f32| Rect::from_min_size(pos2(x, 0.0), egui::vec2(10.0, 10.0));
        let mut s = Software::new();
        assert_eq!(s.repaint(r(0.0), 0), None);
        assert_eq!(s.repaint(r(20.0), 1), Some(r(20.0)));
        assert_eq!(s.repaint(r(40.0), 2), Some(r(40.0).union(r(20.0))));
        assert_eq!(s.repaint(r(60.0), 3), Some(r(60.0).union(r(20.0))));
        assert_eq!(s.repaint(r(80.0), 9), None);
    }

    #[test]
    fn knows_software_renderers() {
        assert!(is_software("llvmpipe (LLVM 21.1, 256 bits)"));
        assert!(is_software("Microsoft Basic Render Driver"));
        assert!(!is_software("AMD Radeon RX 6700 XT (radeonsi, navi22)"));
    }
}
