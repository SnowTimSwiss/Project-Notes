//! Tinte direkt auf der Grafikkarte.
//!
//! Jeder Strich wird einmal in Dreiecke zerlegt (in Seitenkoordinaten) und liegt danach in einem
//! Vertex-Puffer. Verschieben und Zoomen ändern nur eine Matrix im Shader — die Striche bleiben
//! auf jeder Zoomstufe gestochen scharf, ohne dass irgendetwas neu berechnet wird. Das ersetzt den
//! Kachel-Cache der Electron-Fassung (bis zu 160 MB Kacheln) durch ein paar Byte pro Punkt.

use super::freehand;
use egui_glow::glow::{self, HasContext};
use lyon_tessellation::path::Path;
use lyon_tessellation::{BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers};
use pn_core::types::{InkTool, Stroke};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub rgba: [u8; 4],
}

/// Zerlegter Strich (CPU-Seite), wird beim Hochladen in den gemeinsamen Puffer kopiert.
#[derive(Clone, Default)]
pub struct StrokeMesh {
    pub verts: Vec<Vertex>,
    pub indices: Vec<u32>,
}

pub const HIGHLIGHT_ALPHA: f32 = 0.38;

pub fn parse_color(c: &str) -> [u8; 3] {
    crate::ui::theme::parse_css_color(c).map(|c| [c.r(), c.g(), c.b()]).unwrap_or([0, 0, 0])
}

pub fn tessellate_outline(outline: &[[f64; 2]], rgba: [u8; 4]) -> StrokeMesh {
    tessellate(std::slice::from_ref(&outline.to_vec()), rgba, FillRule::NonZero)
}

fn tessellate(rings: &[Vec<[f64; 2]>], rgba: [u8; 4], rule: FillRule) -> StrokeMesh {
    let mut b = Path::builder();
    let mut any = false;
    for outline in rings.iter().filter(|r| r.len() >= 3) {
        any = true;
        b.begin(lyon_tessellation::math::point(outline[0][0] as f32, outline[0][1] as f32));
        for p in &outline[1..] {
            if p[0].is_finite() && p[1].is_finite() {
                b.line_to(lyon_tessellation::math::point(p[0] as f32, p[1] as f32));
            }
        }
        b.end(true);
    }
    if !any {
        return StrokeMesh::default();
    }
    let path = b.build();
    let mut buffers: VertexBuffers<Vertex, u32> = VertexBuffers::new();
    // Ein Zerleger pro Thread: spart beim Öffnen tausender Striche die Speicheranforderungen.
    thread_local! {
        static TESS: std::cell::RefCell<FillTessellator> = std::cell::RefCell::new(FillTessellator::new());
    }
    let opts = FillOptions::default().with_fill_rule(rule).with_tolerance(0.05);
    TESS.with_borrow_mut(|tess| {
        let _ = tess.tessellate_path(
            &path,
            &opts,
            &mut BuffersBuilder::new(&mut buffers, |v: FillVertex| {
                let p = v.position();
                Vertex { x: p.x, y: p.y, rgba }
            }),
        );
    });
    StrokeMesh { verts: buffers.vertices, indices: buffers.indices }
}

pub fn stroke_rgba(s: &Stroke) -> [u8; 4] {
    let [r, g, b] = parse_color(&s.color);
    let a = if s.is_fill() {
        // Durchscheinend: ein Bild unter der Fläche bleibt erkennbar.
        170
    } else if s.tool == InkTool::Highlighter {
        (HIGHLIGHT_ALPHA * 255.0).round() as u8
    } else {
        255
    };
    [r, g, b, a]
}

/// Die Vielecke eines Strichs: ein Umriss, bei gestrichelten einer je Stück, bei Farbflächen die
/// Ringe (mit Löchern, gerade/ungerade zu füllen).
pub fn outlines(s: &Stroke, last: bool) -> Vec<Vec<[f64; 2]>> {
    if s.is_fill() {
        return super::fill::rings(&s.points);
    }
    let highlighter = s.tool == InkTool::Highlighter;
    match s.dash() {
        Some(kind) => dash_pieces(&s.points, s.size, kind).iter().map(|p| freehand::stroke_outline(p, s.size, highlighter, true)).collect(),
        None => vec![freehand::stroke_outline(&s.points, s.size, highlighter, last)],
    }
}

/// Zerlegt eine Linie in Striche (`dashed`) oder Punkte (`dotted`), passend zur Strichstärke.
pub fn dash_pieces(points: &[f64], size: f64, kind: &str) -> Vec<Vec<f64>> {
    let (on, off) = if kind == "dotted" { (0.0, size * 2.4 + 1.0) } else { (size * 3.0 + 4.0, size * 2.0 + 4.0) };
    let mut out: Vec<Vec<f64>> = Vec::new();
    let mut piece: Vec<f64> = Vec::new();
    let mut drawing = true;
    let mut left = on;
    let mut prev: Option<[f64; 3]> = None;
    for c in points.chunks_exact(3) {
        let p = [c[0], c[1], c[2]];
        let Some(mut a) = prev.replace(p) else {
            piece.extend(p);
            continue;
        };
        let mut len = (p[0] - a[0]).hypot(p[1] - a[1]);
        while len > left {
            let t = if len == 0.0 { 1.0 } else { left / len };
            let m = [a[0] + (p[0] - a[0]) * t, a[1] + (p[1] - a[1]) * t, a[2] + (p[2] - a[2]) * t];
            piece.extend(m);
            if drawing {
                out.push(std::mem::take(&mut piece));
            }
            drawing = !drawing;
            len -= left;
            left = if drawing { on } else { off };
            a = m;
        }
        left -= len;
        if drawing {
            piece.extend(p);
        }
    }
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}


pub fn mesh_for_stroke(s: &Stroke, last: bool) -> StrokeMesh {
    let rgba = stroke_rgba(s);
    let rings = outlines(s, last);
    if s.is_fill() {
        return tessellate(&rings, rgba, FillRule::EvenOdd);
    }
    let mut mesh = StrokeMesh::default();
    for ring in &rings {
        let part = tessellate_outline(ring, rgba);
        let base = mesh.verts.len() as u32;
        mesh.verts.extend(part.verts);
        mesh.indices.extend(part.indices.into_iter().map(|i| i + base));
    }
    mesh
}

/// Was der Renderer pro Bild braucht. Wird zwischen UI-Thread und Zeichen-Rückruf geteilt.
#[derive(Default)]
pub struct InkScene {
    /// Striche in Zeichenreihenfolge mit ihren Netzen.
    pub strokes: Vec<Arc<StrokeMesh>>,
    /// Zähler: ändert sich, wenn `strokes` anders ist als beim letzten Hochladen.
    pub version: u64,
    /// Wie viele Striche beim letzten Mal schon da waren (nur hinten angehängt → nur das Neue laden).
    pub live: Option<StrokeMesh>,
    pub live_version: u64,
    /// Ausgewählte Striche: werden mit einem Schein hervorgehoben.
    pub tx: f32,
    pub ty: f32,
    pub zoom: f32,
    /// Bildschirmrechteck der Fläche in physischen Pixeln (für Scissor und Projektion).
    pub invert: bool,
}

struct Gpu {
    program: glow::Program,
    vao: Option<glow::VertexArray>,
    vbo: glow::Buffer,
    ibo: glow::Buffer,
    live_vbo: glow::Buffer,
    live_ibo: glow::Buffer,
    u_xform: Option<glow::UniformLocation>,
    u_invert: Option<glow::UniformLocation>,
    uploaded_version: u64,
    /// Die hochgeladenen Netze: derselbe `Arc` = schon im Puffer.
    uploaded: Vec<Arc<StrokeMesh>>,
    vert_count: usize,
    index_count: i32,
    vert_cap: usize,
    index_cap: usize,
    live_version: u64,
    live_count: i32,
    /// Pro hochgeladenem Strich: erster Index, Anzahl Indizes, Rahmen in Seitenkoordinaten.
    ranges: Vec<StrokeRange>,
    /// Wiederverwendeter Puffer für die sichtbaren Bereiche eines Bilds.
    visible: Vec<(u32, u32)>,
}

#[derive(Clone, Copy)]
struct StrokeRange {
    first: u32,
    count: u32,
    bbox: [f32; 4],
}

fn mesh_bbox(m: &StrokeMesh) -> [f32; 4] {
    m.verts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, v| [b[0].min(v.x), b[1].min(v.y), b[2].max(v.x), b[3].max(v.y)])
}

/// Zusammenhängende Index-Bereiche der Striche, die `view` (Seitenkoordinaten) berühren, in
/// Zeichenreihenfolge. Kleine Lücken unsichtbarer Striche werden mitgezeichnet, damit es bei
/// verstreuten Strichen nicht viele kleine Zeichenaufrufe werden.
fn visible_ranges(ranges: &[StrokeRange], view: [f32; 4], out: &mut Vec<(u32, u32)>) {
    const MERGE_GAP: u32 = 6000;
    out.clear();
    for r in ranges {
        if r.count == 0 || r.bbox[2] < view[0] || r.bbox[0] > view[2] || r.bbox[3] < view[1] || r.bbox[1] > view[3] {
            continue;
        }
        match out.last_mut() {
            Some((first, count)) if r.first - (*first + *count) <= MERGE_GAP => *count = r.first + r.count - *first,
            _ => out.push((r.first, r.count)),
        }
    }
}

pub struct InkRenderer {
    pub scene: Arc<Mutex<InkScene>>,
    gpu: Arc<Mutex<Option<Gpu>>>,
    /// Die Rückrufe der festen Tinte und des Strichs unter dem Stift, mit dem Stand, den sie
    /// zeigen. Derselbe Rückruf heisst für die Shell: hier hat sich nichts geändert.
    callbacks: Mutex<[Option<(SceneKey, Arc<egui_glow::CallbackFn>)>; 2]>,
}

/// Version, Verschiebung, Zoom, Farbumkehr.
type SceneKey = (u64, [u32; 3], bool);

const VS: &str = r#"
IN vec2 a_pos;
IN vec4 a_color;
uniform vec4 u_xform; // tx, ty (Pixel), zoom, 0
uniform vec2 u_screen_dummy;
OUT vec4 v_color;
uniform vec4 u_view;  // x0, y0, w, h des Zeichenbereichs in Pixeln
void main() {
    vec2 p = a_pos * u_xform.z + u_xform.xy;           // Pixel im Bereich
    vec2 ndc = vec2(p.x / u_view.z * 2.0 - 1.0, 1.0 - p.y / u_view.w * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_color = a_color;
}
"#;

const FS: &str = r#"
IN vec4 v_color;
uniform float u_invert;
void main() {
    vec3 c = v_color.rgb;
    if (u_invert > 0.5) {
        // CSS: filter: invert(1) hue-rotate(180deg)
        c = vec3(1.0) - c;
        mat3 hr = mat3(
            -0.574, 1.430, 0.144,
             0.426, 0.430, 0.144,
             0.426, 1.430, -0.856);
        c = clamp(c * hr, 0.0, 1.0);
    }
    OUT_COLOR = vec4(c * v_color.a, v_color.a);
}
"#;

impl InkRenderer {
    pub fn new() -> InkRenderer {
        InkRenderer { scene: Arc::new(Mutex::new(InkScene::default())), gpu: Arc::new(Mutex::new(None)), callbacks: Default::default() }
    }

    /// Der OpenGL-Kontext ist neu (GPU-Reset): Shader und Puffer im nächsten Bild neu anlegen und
    /// alle Striche neu hochladen. Die alten Namen gehören zum verlorenen Kontext und werden nicht
    /// mehr angefasst.
    pub fn gpu_lost(&self) {
        *self.gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// Fügt die Zeichen-Rückrufe für diese Fläche in egui ein: die feste Tinte und darüber den
    /// Strich unter dem Stift, dieser nur so gross wie nötig.
    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect) {
        let scene = self.scene.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let view = ([scene.tx, scene.ty, scene.zoom].map(f32::to_bits), scene.invert);
        painter.add(self.callback(0, (scene.version, view.0, view.1), rect));
        if let Some(m) = &scene.live {
            let [x0, y0, x1, y1] = mesh_bbox(m);
            let at = |x: f32, y: f32| rect.min + egui::vec2(x * scene.zoom + scene.tx, y * scene.zoom + scene.ty);
            let clip = egui::Rect::from_min_max(at(x0, y0), at(x1, y1)).expand(2.0).intersect(painter.clip_rect());
            if clip.is_positive() {
                painter.with_clip_rect(clip).add(self.callback(1, (scene.live_version, view.0, view.1), rect));
            }
        }
    }

    fn callback(&self, layer: usize, key: SceneKey, rect: egui::Rect) -> egui::PaintCallback {
        let mut slots = self.callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, cb)) = slots[layer].as_ref().filter(|(k, _)| *k == key) {
            return egui::PaintCallback { rect, callback: cb.clone() };
        }
        let scene = self.scene.clone();
        let gpu = self.gpu.clone();
        let cb = Arc::new(egui_glow::CallbackFn::new(move |info, p| {
            let gl = p.gl();
            let mut g = gpu.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if g.is_none() {
                *g = unsafe { Gpu::new(gl) };
            }
            let Some(g) = g.as_mut() else { return };
            let scene = scene.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            unsafe { g.draw(gl, &scene, &info, layer == 1) };
        }));
        slots[layer] = Some((key, cb.clone()));
        egui::PaintCallback { rect, callback: cb }
    }
}

fn compile(gl: &glow::Context, kind: u32, src: &str, version: &egui_glow::ShaderVersion) -> Option<glow::Shader> {
    let new = version.is_new_shader_interface();
    let header = if kind == glow::VERTEX_SHADER {
        if new { "#define IN in\n#define OUT out\n" } else { "#define IN attribute\n#define OUT varying\n" }
    } else if new {
        "#define IN in\nout vec4 frag_color;\n#define OUT_COLOR frag_color\n"
    } else {
        "#define IN varying\n#define OUT_COLOR gl_FragColor\n"
    };
    let precision = "#ifdef GL_ES\nprecision highp float;\n#endif\n";
    let full = format!("{}\n{}{}{}", version.version_declaration(), precision, header, src);
    unsafe {
        let s = gl.create_shader(kind).ok()?;
        gl.shader_source(s, &full);
        gl.compile_shader(s);
        if !gl.get_shader_compile_status(s) {
            eprintln!("Tinten-Shader: {}", gl.get_shader_info_log(s));
            return None;
        }
        Some(s)
    }
}

impl Gpu {
    unsafe fn new(gl: &glow::Context) -> Option<Gpu> {
        let version = egui_glow::ShaderVersion::get(gl);
        let vs = compile(gl, glow::VERTEX_SHADER, VS, &version)?;
        let fs = compile(gl, glow::FRAGMENT_SHADER, FS, &version)?;
        unsafe {
            let program = gl.create_program().ok()?;
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.bind_attrib_location(program, 0, "a_pos");
            gl.bind_attrib_location(program, 1, "a_color");
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                eprintln!("Tinten-Shader: {}", gl.get_program_info_log(program));
                return None;
            }
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            let vao = if version.is_new_shader_interface() { gl.create_vertex_array().ok() } else { None };
            Some(Gpu {
                u_xform: gl.get_uniform_location(program, "u_xform"),
                u_invert: gl.get_uniform_location(program, "u_invert"),
                program,
                vao,
                vbo: gl.create_buffer().ok()?,
                ibo: gl.create_buffer().ok()?,
                live_vbo: gl.create_buffer().ok()?,
                live_ibo: gl.create_buffer().ok()?,
                uploaded_version: u64::MAX,
                uploaded: Vec::new(),
                vert_count: 0,
                index_count: 0,
                vert_cap: 0,
                index_cap: 0,
                live_version: u64::MAX,
                live_count: 0,
                ranges: Vec::new(),
                visible: Vec::new(),
            })
        }
    }

    unsafe fn upload(&mut self, gl: &glow::Context, scene: &InkScene) {
        unsafe {
            // Nur hinten angehängt (der übliche Fall beim Schreiben)? Dann nur das Neue laden.
            let appended = scene.strokes.len() >= self.uploaded.len()
                && self.uploaded.iter().zip(&scene.strokes).all(|(a, b)| Arc::ptr_eq(a, b));
            let total_v: usize = scene.strokes.iter().map(|m| m.verts.len()).sum();
            let total_i: usize = scene.strokes.iter().map(|m| m.indices.len()).sum();
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
            let fits = appended && total_v <= self.vert_cap && total_i <= self.index_cap;
            if !fits {
                // Neu aufbauen, mit Luft für weitere Striche.
                self.vert_cap = (total_v * 3 / 2).max(4096);
                self.index_cap = (total_i * 3 / 2).max(8192);
                gl.buffer_data_size(glow::ARRAY_BUFFER, (self.vert_cap * 12) as i32, glow::DYNAMIC_DRAW);
                gl.buffer_data_size(glow::ELEMENT_ARRAY_BUFFER, (self.index_cap * 4) as i32, glow::DYNAMIC_DRAW);
                self.ranges.clear();
                (self.vert_count, self.index_count) = (0, 0);
            }
            // In kleinen Portionen über einen wiederverwendeten Puffer: der bleibt im
            // Prozessor-Cache, statt dass die ganze Seite noch einmal im Speicher liegt.
            const PORTION: usize = 16 * 1024;
            let (mut verts, mut idx): (Vec<Vertex>, Vec<u32>) = (Vec::new(), Vec::new());
            let (mut v_at, mut i_at) = (self.vert_count, self.index_count as usize);
            let fresh = &scene.strokes[self.ranges.len()..];
            for (n, m) in fresh.iter().enumerate() {
                let base = (v_at + verts.len()) as u32;
                self.ranges.push(StrokeRange { first: (i_at + idx.len()) as u32, count: m.indices.len() as u32, bbox: mesh_bbox(m) });
                verts.extend_from_slice(&m.verts);
                idx.extend(m.indices.iter().map(|i| i + base));
                if verts.len() >= PORTION || n + 1 == fresh.len() {
                    gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, (v_at * 12) as i32, as_bytes(&verts));
                    gl.buffer_sub_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, (i_at * 4) as i32, as_bytes(&idx));
                    v_at += verts.len();
                    i_at += idx.len();
                    verts.clear();
                    idx.clear();
                }
            }
            self.vert_count = total_v;
            self.index_count = total_i as i32;
            self.uploaded.clone_from(&scene.strokes);
            self.uploaded_version = scene.version;
        }
    }

    unsafe fn bind_attribs(&self, gl: &glow::Context) {
        unsafe {
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 12, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::UNSIGNED_BYTE, true, 12, 8);
        }
    }

    unsafe fn draw(&mut self, gl: &glow::Context, scene: &InkScene, info: &egui::PaintCallbackInfo, live: bool) {
        unsafe {
            if let Some(vao) = self.vao {
                gl.bind_vertex_array(Some(vao));
            }
            if !live && self.uploaded_version != scene.version {
                self.upload(gl, scene);
            }
            if live && self.live_version != scene.live_version {
                self.live_version = scene.live_version;
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.live_vbo));
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.live_ibo));
                match &scene.live {
                    Some(m) => {
                        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, as_bytes(&m.verts), glow::STREAM_DRAW);
                        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, as_bytes(&m.indices), glow::STREAM_DRAW);
                        self.live_count = m.indices.len() as i32;
                    }
                    None => self.live_count = 0,
                }
            }
            let vp = info.viewport_in_pixels();
            let clip = info.clip_rect_in_pixels();
            gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
            gl.use_program(Some(self.program));
            let ppp = info.pixels_per_point;
            if let Some(u) = &self.u_xform {
                gl.uniform_4_f32(Some(u), scene.tx * ppp, scene.ty * ppp, scene.zoom * ppp, 0.0);
            }
            let u_view = gl.get_uniform_location(self.program, "u_view");
            gl.uniform_4_f32(u_view.as_ref(), 0.0, 0.0, vp.width_px as f32, vp.height_px as f32);
            if let Some(u) = &self.u_invert {
                gl.uniform_1_f32(Some(u), if scene.invert { 1.0 } else { 0.0 });
            }
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func_separate(glow::ONE, glow::ONE_MINUS_SRC_ALPHA, glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);

            if !live && self.index_count > 0 {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ibo));
                self.bind_attribs(gl);
                // Nur Striche zeichnen, die im Ausschnitt liegen, der gerade gezeichnet wird (in
                // Seitenkoordinaten, mit etwas Rand). Reihenfolge und Überblendung bleiben dieselben.
                let z = scene.zoom.max(1e-6);
                let margin = 2.0 / z;
                let (origin, clip) = (info.viewport.min, info.clip_rect);
                let view = [
                    (clip.min.x - origin.x - scene.tx) / z - margin,
                    (clip.min.y - origin.y - scene.ty) / z - margin,
                    (clip.max.x - origin.x - scene.tx) / z + margin,
                    (clip.max.y - origin.y - scene.ty) / z + margin,
                ];
                let mut visible = std::mem::take(&mut self.visible);
                visible_ranges(&self.ranges, view, &mut visible);
                for &(first, count) in &visible {
                    gl.draw_elements(glow::TRIANGLES, count as i32, glow::UNSIGNED_INT, first as i32 * 4);
                }
                self.visible = visible;
            }
            if live && self.live_count > 0 {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.live_vbo));
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.live_ibo));
                self.bind_attribs(gl);
                gl.draw_elements(glow::TRIANGLES, self.live_count, glow::UNSIGNED_INT, 0);
            }
            gl.disable_vertex_attrib_array(0);
            gl.disable_vertex_attrib_array(1);
            if self.vao.is_some() {
                gl.bind_vertex_array(None);
            }
        }
    }
}

fn as_bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

/// Ein zerlegter Strich: der Strich selbst (derselbe `Arc` = sicher unverändert), Inhalts-Hash, Netz.
type Made = (Arc<Stroke>, u64, Arc<StrokeMesh>);

/// Cache: Strich-ID + Inhalt → Netz. Unveränderte Striche werden nie neu zerlegt.
#[derive(Default)]
pub struct MeshCache {
    map: HashMap<String, Made>,
    /// Striche ausserhalb des Bilds, die gerade im Hintergrund zerlegt werden.
    job: Option<std::sync::mpsc::Receiver<Vec<Made>>>,
}

/// Ab so vielen neuen Strichen werden zuerst nur die sichtbaren zerlegt.
const DEFER_FROM: usize = 1000;

fn stroke_hash(s: &Stroke) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.color.hash(&mut h);
    s.size.to_bits().hash(&mut h);
    (s.tool == InkTool::Highlighter).hash(&mut h);
    (s.is_fill(), s.dash()).hash(&mut h);
    s.points.len().hash(&mut h);
    for p in &s.points {
        p.to_bits().hash(&mut h);
    }
    h.finish()
}

/// Zerlegt Striche, viele davon auf `threads` Threads verteilt (Reihenfolge bleibt).
fn make_meshes(strokes: &[Arc<Stroke>], threads: usize) -> Vec<Made> {
    // Ein Strich, an dem das Zerlegen scheitert, bleibt leer, statt andere mitzureissen.
    let make = |s: &Arc<Stroke>| {
        let mesh = std::panic::catch_unwind(|| mesh_for_stroke(s, true)).unwrap_or_default();
        (s.clone(), stroke_hash(s), Arc::new(mesh))
    };
    if strokes.len() < 64 || threads < 2 {
        return strokes.iter().map(make).collect();
    }
    std::thread::scope(|sc| {
        let jobs: Vec<_> = strokes
            .chunks(strokes.len().div_ceil(threads))
            .map(|part| sc.spawn(move || part.iter().map(make).collect::<Vec<_>>()))
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_else(|p| std::panic::resume_unwind(p))).collect()
    })
}

/// Berührt der Strich `view` (x0, y0, x1, y1 in Seitenkoordinaten)?
fn stroke_in(s: &Stroke, view: [f64; 4]) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in s.points.chunks_exact(3) {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    let r = s.size;
    x1 + r >= view[0] && x0 - r <= view[2] && y1 + r >= view[1] && y0 - r <= view[3]
}

impl MeshCache {
    fn cached(&self, s: &Arc<Stroke>) -> Option<Arc<StrokeMesh>> {
        let (old, hh, m) = self.map.get(&s.id)?;
        (Arc::ptr_eq(old, s) || *hh == stroke_hash(s)).then(|| m.clone())
    }

    /// Übernimmt fertige Netze aus dem Hintergrund. true = es gibt neue, `meshes` neu aufrufen.
    pub fn poll(&mut self) -> bool {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.job else { return false };
        match rx.try_recv() {
            Ok(made) => {
                for m in made {
                    // Inzwischen geänderte Striche sind schon neu zerlegt.
                    self.map.entry(m.0.id.clone()).or_insert(m);
                }
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {}
        }
        self.job = None;
        true
    }

    /// Andere Seite: was noch im Hintergrund läuft, braucht niemand mehr.
    pub fn cancel(&mut self) {
        self.job = None;
    }

    /// Netze aller Striche in Zeichenreihenfolge. Fehlen viele (Seite mit viel Handschrift
    /// geöffnet), kommen zuerst nur die in `view`; der Rest folgt aus dem Hintergrund, `wake`
    /// meldet ihn, und `poll` übernimmt ihn.
    pub fn meshes(&mut self, strokes: &[Arc<Stroke>], view: [f64; 4], wake: impl FnOnce() + Send + 'static) -> Vec<Arc<StrokeMesh>> {
        let mut out: Vec<Option<Arc<StrokeMesh>>> = strokes.iter().map(|s| self.cached(s)).collect();
        let mut missing: Vec<usize> = (0..strokes.len()).filter(|&i| out[i].is_none()).collect();
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(16);
        if missing.len() >= DEFER_FROM {
            let (near, far): (Vec<usize>, Vec<usize>) = missing.iter().partition(|&&i| stroke_in(&strokes[i], view));
            if self.job.is_some() {
                missing = near;
            } else if !far.is_empty() {
                // Nur die halben Kerne: beim Start legt der Haupt-Thread gerade OpenGL an.
                let far: Vec<Arc<Stroke>> = far.iter().map(|&i| strokes[i].clone()).collect();
                let (tx, rx) = std::sync::mpsc::channel();
                let spawned = std::thread::Builder::new().name("tinte".into()).spawn(move || {
                    let _ = tx.send(make_meshes(&far, cores.div_ceil(2)));
                    wake();
                });
                if spawned.is_ok() {
                    self.job = Some(rx);
                    missing = near;
                }
            }
        }
        let todo: Vec<Arc<Stroke>> = missing.iter().map(|&i| strokes[i].clone()).collect();
        for (i, made) in missing.into_iter().zip(make_meshes(&todo, cores)) {
            out[i] = Some(made.2.clone());
            self.map.insert(made.0.id.clone(), made);
        }
        // Farbflächen liegen unter aller Tinte, egal wann sie entstanden sind.
        let mut list: Vec<_> = strokes.iter().zip(out).filter_map(|(s, m)| Some((!s.is_fill(), m?))).collect();
        list.sort_by_key(|x| x.0);
        list.into_iter().map(|(_, m)| m).collect()
    }

    pub fn retain(&mut self, ids: &std::collections::HashSet<&str>) {
        self.map.retain(|k, _| ids.contains(k.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_cover_parts_of_the_line() {
        let line: Vec<f64> = (0..=10).flat_map(|i| [i as f64 * 10.0, 0.0, 0.5]).collect();
        let pieces = dash_pieces(&line, 2.0, "dashed");
        // 10 an, 8 aus auf 100 Einheiten.
        assert_eq!(pieces.len(), 6);
        assert_eq!((pieces[0][0], pieces[0][pieces[0].len() - 3]), (0.0, 10.0));
        assert_eq!(pieces[1][0], 18.0);
        assert!(dash_pieces(&line, 2.0, "dotted").len() > 15);
    }

    #[test]
    fn far_strokes_follow_from_the_background() {
        let strokes: Vec<Arc<Stroke>> = (0..1500)
            .map(|i| {
                let y = i as f64 * 20.0;
                let points = vec![0.0, y, 0.5, 10.0, y + 3.0, 0.5, 20.0, y, 0.5];
                Arc::new(Stroke { id: format!("s{i}"), tool: InkTool::Pen, color: "#000000".into(), size: 2.0, points, bbox: [0.0; 4], extra: Default::default() })
            })
            .collect();
        let view = [0.0, 0.0, 100.0, 190.0];
        let mut c = MeshCache::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let first = c.meshes(&strokes, view, move || tx.send(()).unwrap());
        assert_eq!(first.len(), 10);
        rx.recv_timeout(std::time::Duration::from_secs(20)).unwrap();
        assert!(c.poll());
        let all = c.meshes(&strokes, view, || panic!("nichts mehr zu tun"));
        assert_eq!(all.len(), 1500);
        // Was schon da war, bleibt dasselbe Netz; jedes steht an seinem Platz.
        assert!(first.iter().zip(&all).all(|(a, b)| Arc::ptr_eq(a, b)));
        for (s, m) in strokes.iter().zip(&all) {
            assert!((mesh_bbox(m)[1] as f64 - s.points[1]).abs() < 4.0);
        }
        assert!(!c.poll());
    }

    #[test]
    fn visible_ranges_keep_order_and_skip_far_strokes() {
        let r = |first, count, y: f32| StrokeRange { first, count, bbox: [0.0, y, 10.0, y + 10.0] };
        // 0 und 1 sichtbar, 2 weit weg (grosse Lücke), 3 sichtbar
        let ranges = [r(0, 30, 0.0), r(30, 30, 20.0), r(60, 9000, 5000.0), r(9060, 30, 40.0)];
        let mut out = Vec::new();
        visible_ranges(&ranges, [0.0, 0.0, 100.0, 100.0], &mut out);
        assert_eq!(out, vec![(0, 60), (9060, 30)]);
        // kleine Lücke wird mitgezeichnet statt einen weiteren Aufruf zu machen
        let ranges = [r(0, 30, 0.0), r(30, 30, 5000.0), r(60, 30, 40.0)];
        visible_ranges(&ranges, [0.0, 0.0, 100.0, 100.0], &mut out);
        assert_eq!(out, vec![(0, 90)]);
        visible_ranges(&ranges, [0.0, 9000.0, 100.0, 9100.0], &mut out);
        assert!(out.is_empty());
    }
}
