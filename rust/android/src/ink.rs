//! Striche zeichnen: dieselbe Umrissform wie am Desktop, je Strich einmal trianguliert.

use egui::{Color32, Mesh, Pos2, Vec2};
use lyon_tessellation::{math::point, path::Path, BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use pn_core::{InkTool, Stroke};

#[path = "../../app/src/ink/freehand.rs"]
#[allow(dead_code)]
mod freehand;

/// Dreiecke in Seitenkoordinaten.
pub struct Shape {
    points: Vec<Pos2>,
    indices: Vec<u32>,
    outline: Vec<Pos2>,
    color: Color32,
    bbox: egui::Rect,
}

pub fn color(css: &str, highlighter: bool) -> Color32 {
    let hex = css.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok()).unwrap_or(0x222222);
    let c = Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    if highlighter {
        c.gamma_multiply(0.4)
    } else {
        c
    }
}

pub fn shape(s: &Stroke, finished: bool) -> Option<Shape> {
    let highlighter = s.tool == InkTool::Highlighter;
    let outline = freehand::stroke_outline(&s.points, s.size, highlighter, finished);
    let (first, rest) = outline.split_first()?;
    let p = |v: &freehand::V| point(v[0] as f32, v[1] as f32);
    let mut path = Path::builder();
    path.begin(p(first));
    for v in rest {
        path.line_to(p(v));
    }
    path.end(true);
    let mut out: VertexBuffers<Pos2, u32> = VertexBuffers::new();
    let options = FillOptions::default().with_fill_rule(FillRule::NonZero).with_tolerance(0.1);
    FillTessellator::new()
        .tessellate_path(&path.build(), &options, &mut BuffersBuilder::new(&mut out, |v: FillVertex| Pos2::new(v.position().x, v.position().y)))
        .ok()?;
    let bbox = egui::Rect::from_points(&out.vertices);
    let edge = outline.iter().map(|v| Pos2::new(v[0] as f32, v[1] as f32)).collect();
    Some(Shape { points: out.vertices, indices: out.indices, outline: edge, color: color(&s.color, highlighter), bbox })
}

impl Shape {
    /// Ins Bild setzen; was nicht sichtbar ist, kostet nichts.
    pub fn paint(&self, painter: &egui::Painter, origin: Vec2, zoom: f32) {
        let place = |p: Pos2| (p.to_vec2() * zoom + origin).to_pos2();
        if !painter.clip_rect().intersects(egui::Rect::from_min_max(place(self.bbox.min), place(self.bbox.max))) {
            return;
        }
        let mut mesh = Mesh::default();
        mesh.vertices.extend(self.points.iter().map(|&p| egui::epaint::Vertex { pos: place(p), uv: egui::epaint::WHITE_UV, color: self.color }));
        mesh.indices.extend_from_slice(&self.indices);
        painter.add(egui::Shape::mesh(mesh));
        // egui glättet Linien; ein feiner Rand nimmt dem Dreiecksnetz die Treppen. Beim
        // durchscheinenden Textmarker würde er als dunklere Kante auffallen.
        if self.color.is_opaque() {
            let edge = self.outline.iter().map(|&p| place(p)).collect();
            painter.add(egui::Shape::closed_line(edge, egui::Stroke::new(0.6, self.color)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stroke_becomes_triangles() {
        let s: Stroke = Stroke { id: "s".into(), tool: InkTool::Pen, color: "#ff0000".into(), size: 3.0, points: vec![0.0, 0.0, 0.5, 20.0, 5.0, 0.6, 40.0, 0.0, 0.7], bbox: [0.0; 4], extra: Default::default() };
        let shape = shape(&s, true).unwrap();
        assert!(shape.indices.len() >= 3 && shape.indices.len() % 3 == 0);
        assert_eq!(shape.color, Color32::from_rgb(255, 0, 0));
    }
}
