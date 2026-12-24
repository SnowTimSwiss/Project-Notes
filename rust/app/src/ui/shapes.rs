//! Formen zeichnen — dieselbe Geometrie wie `geometry()` in `ShapeBlock.tsx`.

use egui::epaint::{PathShape, PathStroke};
use egui::{pos2, Color32, Painter, Pos2, Shape, Stroke};
use pn_core::types::ShapeElement;
use pn_core::types::ShapeKind;

/// Umriss einer geschlossenen Form im eigenen Raster (0..w, 0..h), `inset` = halbe Linienstärke.
fn closed_points(kind: ShapeKind, w: f32, h: f32, inset: f32) -> Vec<[f32; 2]> {
    let (x0, y0) = (inset, inset);
    let x1 = inset.max(w - inset);
    let y1 = inset.max(h - inset);
    let (cx, cy) = (w / 2.0, h / 2.0);
    match kind {
        ShapeKind::Rect => vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        ShapeKind::Rounded => {
            let r = 18f32.min((x1 - x0) / 4.0).min((y1 - y0) / 4.0).max(0.0);
            let mut v = Vec::new();
            let corners = [(x1 - r, y0 + r, -90.0f32), (x1 - r, y1 - r, 0.0), (x0 + r, y1 - r, 90.0), (x0 + r, y0 + r, 180.0)];
            for (ccx, ccy, start) in corners {
                for i in 0..=8 {
                    let a = (start + i as f32 * 90.0 / 8.0).to_radians();
                    v.push([ccx + r * a.cos(), ccy + r * a.sin()]);
                }
            }
            v
        }
        ShapeKind::Ellipse => {
            let rx = (cx - inset).max(1.0);
            let ry = (cy - inset).max(1.0);
            let n = ((rx + ry) * 0.6).clamp(24.0, 160.0) as usize;
            (0..n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    [cx + rx * a.cos(), cy + ry * a.sin()]
                })
                .collect()
        }
        ShapeKind::Triangle => vec![[cx, y0], [x1, y1], [x0, y1]],
        ShapeKind::Diamond => vec![[cx, y0], [x1, cy], [cx, y1], [x0, cy]],
        _ => vec![],
    }
}

/// Linie/Pfeil: Start- und Endpunkt im eigenen Raster.
pub fn line_points(w: f32, h: f32, inset: f32, flip_x: bool, flip_y: bool) -> ([f32; 2], [f32; 2]) {
    let (x0, y0) = (inset, inset);
    let x1 = inset.max(w - inset);
    let y1 = inset.max(h - inset);
    let s = [if flip_x { x1 } else { x0 }, if flip_y { y0 } else { y1 }];
    let e = [if flip_x { x0 } else { x1 }, if flip_y { y1 } else { y0 }];
    (s, e)
}

/// Die beiden Enden einer Linie in Seitenkoordinaten (Drehung eingerechnet).
pub fn endpoints(s: &ShapeElement) -> [(f64, f64); 2] {
    let (a, b) = line_points(s.w as f32, s.h as f32, (s.stroke_width / 2.0) as f32, s.flip_x.unwrap_or(false), s.flip_y.unwrap_or(false));
    let (sn, cs) = s.extra.get("rotation").and_then(serde_json::Value::as_f64).unwrap_or(0.0).to_radians().sin_cos();
    let (cx, cy) = (s.w / 2.0, s.h / 2.0);
    [a, b].map(|p| {
        let (dx, dy) = (p[0] as f64 - cx, p[1] as f64 - cy);
        (s.x + cx + dx * cs - dy * sn, s.y + cy + dx * sn + dy * cs)
    })
}

/// Dieselbe Linie mit neuen Enden. Die Drehung steckt danach in den Enden selbst.
pub fn with_endpoints(s: &ShapeElement, [a, b]: [(f64, f64); 2]) -> ShapeElement {
    let pad = s.stroke_width / 2.0;
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut n = s.clone();
    n.extra.remove("rotation");
    n.x = round(a.0.min(b.0) - pad);
    n.y = round(a.1.min(b.1) - pad);
    n.w = round((a.0 - b.0).abs() + 2.0 * pad);
    n.h = round((a.1 - b.1).abs() + 2.0 * pad);
    n.flip_x = Some(a.0 > b.0);
    n.flip_y = Some(a.1 < b.1);
    n
}

fn round_line(painter: &Painter, a: Pos2, b: Pos2, width: f32, color: Color32) {
    painter.line_segment([a, b], Stroke::new(width, color));
    if width > 1.5 {
        painter.circle_filled(a, width / 2.0, color);
        painter.circle_filled(b, width / 2.0, color);
    }
}

/// Zeichnet eine Form. `origin` = Bildschirmposition der linken oberen Ecke, `scale` = Zoom.
#[allow(clippy::too_many_arguments)]
pub fn paint_shape(
    painter: &Painter,
    kind: ShapeKind,
    origin: Pos2,
    w: f32,
    h: f32,
    scale: f32,
    stroke: Color32,
    fill: Option<Color32>,
    stroke_width: f32,
    flip_x: bool,
    flip_y: bool,
    rot_deg: f32,
) {
    let inset = stroke_width / 2.0;
    let center = pos2(origin.x + w * scale / 2.0, origin.y + h * scale / 2.0);
    let (sn, cs) = rot_deg.to_radians().sin_cos();
    let tf = |p: [f32; 2]| {
        let q = pos2(origin.x + p[0] * scale, origin.y + p[1] * scale);
        if rot_deg == 0.0 {
            return q;
        }
        let d = q - center;
        pos2(center.x + d.x * cs - d.y * sn, center.y + d.x * sn + d.y * cs)
    };
    let sw = (stroke_width * scale).max(0.5);
    match kind {
        ShapeKind::Line | ShapeKind::Arrow => {
            let (s, e) = line_points(w, h, inset, flip_x, flip_y);
            if kind == ShapeKind::Line {
                round_line(painter, tf(s), tf(e), sw, stroke);
                return;
            }
            let (ax, ay, tx, ty) = (s[0], s[1], e[0], e[1]);
            let len = (tx - ax).hypot(ty - ay).max(1e-6);
            let head = 24f32.min(len / 3.0);
            let (ux, uy) = ((tx - ax) / len, (ty - ay) / len);
            let (bx, by) = (tx - ux * head, ty - uy * head);
            let (nx, ny) = (-uy * head * 0.42, ux * head * 0.42);
            round_line(painter, tf([ax, ay]), tf([bx, by]), sw, stroke);
            let pts = vec![tf([bx + nx, by + ny]), tf([tx, ty]), tf([bx - nx, by - ny])];
            painter.add(Shape::Path(PathShape { points: pts.clone(), closed: false, fill: Color32::TRANSPARENT, stroke: PathStroke::new(sw, stroke) }));
            for p in pts {
                painter.circle_filled(p, sw / 2.0, stroke);
            }
        }
        _ => {
            let pts: Vec<Pos2> = closed_points(kind, w, h, inset).into_iter().map(tf).collect();
            if pts.len() < 3 {
                return;
            }
            painter.add(Shape::Path(PathShape {
                points: pts,
                closed: true,
                fill: fill.unwrap_or(Color32::TRANSPARENT),
                stroke: PathStroke::new(sw, stroke),
            }));
        }
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;

    #[test]
    fn endpoints_survive_the_round_trip() {
        let base: ShapeElement = serde_json::from_str(r##"{"id":"l","x":0,"y":0,"w":10,"h":10,"z":1,"shape":"arrow","stroke":"#000","fill":null,"strokeWidth":4}"##).unwrap();
        for ends in [[(10.0, 20.0), (110.0, 60.0)], [(110.0, 60.0), (10.0, 20.0)], [(50.0, 90.0), (90.0, 10.0)], [(5.0, 5.0), (80.0, 5.0)]] {
            let n = with_endpoints(&base, ends);
            let back = endpoints(&n);
            for i in 0..2 {
                assert!((back[i].0 - ends[i].0).abs() < 0.02 && (back[i].1 - ends[i].1).abs() < 0.02, "{ends:?} -> {back:?}");
            }
        }
    }
}
