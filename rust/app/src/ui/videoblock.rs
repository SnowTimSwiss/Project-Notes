//! Videos auf der Seite: Vorschaubild, Steuerleiste und die eine laufende Wiedergabe.
//!
//! Dekodiert wird in `crate::video`; hier landen nur fertige Bilder in einer Textur. Es spielt
//! immer höchstens ein Video, und nur solange es auf der offenen Seite steht.

use super::canvas::{clock, AudioPrefs};
use super::state::State;
use super::theme;
use super::widgets::*;
use super::Env;
use crate::video::{Movie, Player};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Stroke, TextureHandle, TextureOptions, Ui};
use pn_core::types::VideoElement;
use std::collections::HashMap;
use std::sync::mpsc::Receiver;

/// Längere Seite der Vorschaubilder in Pixeln.
const POSTER_PX: u32 = 1280;
/// Ruht die Maus so lange (Sekunden), verschwindet die Leiste während der Wiedergabe.
const HIDE_AFTER: f32 = 2.5;
const FG: Color32 = Color32::from_gray(245);

enum Poster {
    Loading(Receiver<Result<(egui::ColorImage, u8), String>>),
    Ready(TextureHandle, u8),
    Failed(String),
}

struct Playing {
    /// Element, zu dem die Wiedergabe gehört.
    id: String,
    asset: String,
    section: String,
    /// Noch am Öffnen (grosse Dateien haben ein grosses Verzeichnis).
    opening: Option<Receiver<Result<Movie, String>>>,
    player: Option<Player>,
    turns: u8,
    tex: Option<TextureHandle>,
}

#[derive(Default)]
pub struct VideoBlocks {
    posters: HashMap<String, Poster>,
    active: Option<Playing>,
}

/// Was ein Klick in die Leiste bedeutet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Nicht in der Leiste: das Video selbst.
    Picture,
    Toggle,
    Track,
    Volume,
    Menu(Pos2),
}

/// Lage der Steuerleiste. Sie wächst mit dem Zoom nur wenig mit, damit sie bedienbar bleibt.
struct Bar {
    k: f32,
    area: Rect,
    play: Pos2,
    time: Pos2,
    track: Option<Rect>,
    volume: Pos2,
    menu: Pos2,
}

fn bar(r: Rect, zoom: f32) -> Option<Bar> {
    let k = zoom.clamp(0.75, 1.3);
    if r.width() < 170.0 * k || r.height() < 80.0 * k {
        return None;
    }
    let area = r.with_min_y(r.bottom() - 40.0 * k);
    let cy = area.center().y + 2.0 * k;
    // Rechts Abstand zum Griff für die Grösse.
    let menu = pos2(r.right() - 30.0 * k, cy);
    let volume = pos2(menu.x - 32.0 * k, cy);
    let (left, right) = (r.left() + 138.0 * k, volume.x - 24.0 * k);
    let track = (right - left > 40.0 * k).then(|| Rect::from_min_max(pos2(left, cy - 2.0 * k), pos2(right, cy + 2.0 * k)));
    Some(Bar { k, area, play: pos2(r.left() + 22.0 * k, cy), time: pos2(r.left() + 42.0 * k, cy), track, volume, menu })
}

fn poster_key(section: &str, asset: &str) -> String {
    format!("{section}/{asset}")
}

impl VideoBlocks {
    /// Texturen sind nach einem GPU-Reset weg.
    pub fn gpu_lost(&mut self) {
        self.posters.clear();
        if let Some(a) = &mut self.active {
            a.tex = None;
            if let Some(p) = &mut a.player {
                p.seek(p.position());
            }
        }
    }

    /// Nach dem Sperren eines Abschnitts darf auch kein Vorschaubild übrig bleiben.
    pub fn forget(&mut self) {
        *self = VideoBlocks::default();
    }

    pub fn pause(&mut self) {
        if let Some(p) = self.active.as_mut().and_then(|a| a.player.as_mut()) {
            p.pause();
        }
    }

    pub fn apply(&mut self, prefs: &AudioPrefs) {
        if let Some(p) = self.active.as_mut().and_then(|a| a.player.as_mut()) {
            p.set_volume(prefs.volume, prefs.muted);
            p.set_speed(prefs.speed);
        }
    }

    /// Wird das Vorschaubild noch geladen? (Der PDF-Export wartet darauf.)
    pub fn loading(&self, section: &str, asset: &str) -> bool {
        matches!(self.posters.get(&poster_key(section, asset)), Some(Poster::Loading(_)))
    }

    /// Einmal pro Bild, auch wenn das Video gerade nicht im Ausschnitt ist: der Ton läuft weiter.
    pub fn tick(&mut self, ctx: &egui::Context, st: &mut State, section: &str, prefs: &AudioPrefs) {
        let Some(a) = &mut self.active else { return };
        // Seite gewechselt oder Video gelöscht: Schluss.
        let there = a.section == section && st.doc.as_ref().and_then(|d| d.element(&a.id)).is_some_and(|e| e.asset() == Some(&a.asset));
        if !there {
            self.active = None;
            return;
        }
        if let Some(res) = a.opening.as_ref().and_then(|rx| rx.try_recv().ok()) {
            a.opening = None;
            match res {
                Ok(movie) => {
                    a.turns = movie.quarter_turns;
                    let c = ctx.clone();
                    let mut p = Player::new(movie, move || c.request_repaint());
                    p.set_volume(prefs.volume, prefs.muted);
                    p.set_speed(prefs.speed);
                    p.play();
                    a.player = Some(p);
                }
                Err(e) => {
                    st.set_notice(&e, None);
                    self.active = None;
                    return;
                }
            }
        }
        let Some(p) = &mut a.player else { return };
        if let Some(e) = p.error() {
            st.set_notice(&e, None);
            self.active = None;
            return;
        }
        let (image, next) = p.frame();
        if let Some(image) = image {
            match &mut a.tex {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => a.tex = Some(ctx.load_texture("video", image, TextureOptions::LINEAR)),
            }
        }
        if let Some(d) = next {
            ctx.request_repaint_after(d);
        }
    }

    fn poster(&mut self, ui: &Ui, st: &State, section: &str, asset: &str) -> &Poster {
        let key = poster_key(section, asset);
        if let Some(Poster::Loading(rx)) = self.posters.get(&key) {
            if let Ok(res) = rx.try_recv() {
                let p = match res {
                    Ok((image, turns)) => Poster::Ready(ui.ctx().load_texture(format!("poster-{asset}"), image, TextureOptions::LINEAR), turns),
                    Err(e) => Poster::Failed(e),
                };
                self.posters.insert(key.clone(), p);
            }
        }
        self.posters.entry(key).or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            let (ctx, path) = (ui.ctx().clone(), st.vault.asset_file(section, asset));
            std::thread::spawn(move || {
                let res = path.map_err(|e| e.to_string()).and_then(|path| {
                    if !path.is_file() {
                        return Err(crate::i18n::tr("Video nicht gefunden").to_string());
                    }
                    let m = Movie::open(&path)?;
                    Ok((m.poster(POSTER_PX)?, m.quarter_turns))
                });
                let _ = tx.send(res);
                ctx.request_repaint();
            });
            Poster::Loading(rx)
        })
    }

    /// Zeichnet ein Video in `r`. Gibt die Mitte des Lautsprechers zurück, wenn die Maus darauf
    /// steht (dann öffnet sich der Regler).
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, ui: &Ui, painter: &egui::Painter, st: &State, env: &mut Env, section: &str, v: &VideoElement, r: Rect, zoom: f32, hovered: bool, printing: bool, prefs: &AudioPrefs) -> Option<(Pos2, f32)> {
        painter.rect_filled(r, 0.0, Color32::from_gray(18));
        let failed = match self.poster(ui, st, section, &v.asset) {
            Poster::Ready(t, turns) => {
                paint_turned(painter, t.id(), r, *turns);
                None
            }
            Poster::Loading(_) => None,
            Poster::Failed(e) => Some(e.clone()),
        };
        let active = self.active.as_mut().filter(|a| a.id == v.id && !printing);
        if let Some(a) = &active {
            if let Some(t) = &a.tex {
                paint_turned(painter, t.id(), r, a.turns);
            }
        }
        if printing {
            return None;
        }
        if let Some(e) = failed.filter(|_| active.is_none()) {
            let k = zoom.clamp(0.6, 1.3);
            env.icons.paint(painter, "Video", r.center() - vec2(0.0, 26.0 * k), 28.0 * k, FG);
            let g = galley_elided_raw(ui, &v.name, theme::semibold(13.0 * k), FG, r.width() - 24.0);
            put(painter, g, r.center() + vec2(0.0, 2.0 * k), Align2::CENTER_CENTER);
            let g = galley_elided_raw(ui, &e, theme::body(11.5 * k), Color32::from_gray(190), r.width() - 24.0);
            put(painter, g, r.center() + vec2(0.0, 22.0 * k), Align2::CENTER_CENTER);
            return None;
        }
        let (mut playing, mut opening, mut pos, mut dur) = (false, false, 0.0, v.duration);
        if let Some(a) = &active {
            opening = a.opening.is_some();
            if let Some(p) = &a.player {
                (playing, pos, dur) = (p.is_playing(), p.position(), p.duration);
            }
        }
        if let Some(p) = active.and_then(|a| a.player.as_mut()) {
            p.set_target(r.width().max(r.height()) * ui.ctx().pixels_per_point());
        }

        // In der Mitte: Abspielen, solange nichts läuft.
        if opening {
            egui::Spinner::new().color(FG).paint_at(ui, Rect::from_center_size(r.center(), vec2(32.0, 32.0)));
        } else if !playing {
            let rad = (30.0 * zoom.clamp(0.6, 1.4)).min(r.width().min(r.height()) * 0.3);
            painter.circle_filled(r.center(), rad, Color32::from_black_alpha(if hovered { 190 } else { 140 }));
            triangle(painter, r.center(), rad * 0.42, FG);
        }

        let b = bar(r, zoom)?;
        let still = ui.input(|i| i.pointer.time_since_last_movement());
        let show = if playing { hovered && still < HIDE_AFTER } else { hovered || pos > 0.0 };
        if !show {
            if !playing && dur > 0.0 {
                // Nur die Länge, unten rechts.
                let g = galley(ui, &clock(dur.round()), theme::semibold(11.5 * b.k), FG);
                let br = Rect::from_min_size(r.right_bottom() - g.size() - vec2(20.0, 14.0) * b.k, g.size() + vec2(12.0, 6.0) * b.k);
                painter.rect_filled(br, 4.0 * b.k, Color32::from_black_alpha(160));
                put(painter, g, br.center(), Align2::CENTER_CENTER);
            }
            return None;
        }
        if playing {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f32((HIDE_AFTER - still).max(0.05)));
        }
        shade(painter, b.area.with_min_y(b.area.top() - 24.0 * b.k));
        if playing {
            for dx in [-3.5, 3.5] {
                painter.rect_filled(Rect::from_center_size(b.play + vec2(dx * b.k, 0.0), vec2(3.5, 13.0) * b.k), 0.0, FG);
            }
        } else {
            triangle(painter, b.play, 7.0 * b.k, FG);
        }
        let g = galley(ui, &format!("{} / {}", clock(pos), clock(dur.round())), theme::body(12.5 * b.k), FG);
        put(painter, g, b.time, Align2::LEFT_CENTER);
        if let Some(t) = b.track {
            let x = t.left() + t.width() * if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
            painter.rect_filled(t, 2.0 * b.k, Color32::from_white_alpha(80));
            painter.rect_filled(t.with_max_x(x), 2.0 * b.k, env.pal.accent);
            painter.circle_filled(pos2(x, t.center().y), 6.0 * b.k, FG);
        }
        let silent = prefs.muted || prefs.volume <= 0.0;
        env.icons.paint(painter, if silent { "VolumeX" } else { "Volume2" }, b.volume, 18.0 * b.k, FG);
        for dy in [-5.0, 0.0, 5.0] {
            painter.circle_filled(b.menu + vec2(0.0, dy * b.k), 1.8 * b.k, FG);
        }
        let h = ui.input(|i| i.pointer.hover_pos())?;
        (hovered && near(b.volume, h, b.k)).then_some((b.volume, b.k))
    }

    /// Wohin zielt ein Klick auf `at` in einem Video, das `r` einnimmt?
    pub fn hit(&self, r: Rect, zoom: f32, at: Pos2) -> Hit {
        let Some(b) = bar(r, zoom).filter(|b| b.area.contains(at)) else { return Hit::Picture };
        if near(b.volume, at, b.k) {
            return Hit::Volume;
        }
        if near(b.menu, at, b.k) {
            return Hit::Menu(b.menu + vec2(14.0, 16.0) * b.k);
        }
        match b.track {
            Some(t) if t.expand2(vec2(8.0, 14.0) * b.k).contains(at) => Hit::Track,
            _ => Hit::Toggle,
        }
    }

    /// Spult an die Stelle unter `at`; ein Video, das noch nicht offen ist, fängt an zu laufen.
    pub fn seek_at(&mut self, id: &str, r: Rect, zoom: f32, at: Pos2) {
        let Some(t) = bar(r, zoom).and_then(|b| b.track) else { return };
        let Some(p) = self.active.as_mut().filter(|a| a.id == id).and_then(|a| a.player.as_mut()) else { return };
        let f = f64::from(((at.x - t.left()) / t.width()).clamp(0.0, 1.0));
        p.seek(f * p.duration);
    }

    /// Ist das Video geladen und kann spulen?
    pub fn is_open(&self, id: &str) -> bool {
        self.active.as_ref().is_some_and(|a| a.id == id && a.player.is_some())
    }

    /// Abspielen oder anhalten. false = dieses Video kann die App nicht abspielen.
    pub fn toggle(&mut self, ctx: &egui::Context, st: &State, section: &str, v: &VideoElement) -> bool {
        if matches!(self.posters.get(&poster_key(section, &v.asset)), Some(Poster::Failed(_))) {
            return false;
        }
        if let Some(a) = self.active.as_mut().filter(|a| a.id == v.id) {
            if let Some(p) = &mut a.player {
                p.toggle();
            }
            ctx.request_repaint();
            return true;
        }
        let Ok(path) = st.vault.asset_file(section, &v.asset) else { return false };
        let (tx, rx) = std::sync::mpsc::channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Movie::open(&path));
            c.request_repaint();
        });
        self.active = Some(Playing { id: v.id.clone(), asset: v.asset.clone(), section: section.to_string(), opening: Some(rx), player: None, turns: 0, tex: None });
        true
    }
}

fn near(c: Pos2, at: Pos2, k: f32) -> bool {
    Rect::from_center_size(c, vec2(30.0, 34.0) * k).contains(at)
}

fn triangle(painter: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    // Etwas nach rechts: so sitzt das Dreieck optisch in der Mitte.
    let c = c + vec2(s * 0.12, 0.0);
    painter.add(egui::Shape::convex_polygon(vec![c + vec2(-0.75 * s, -s), c + vec2(-0.75 * s, s), c + vec2(s, 0.0)], color, Stroke::NONE));
}

/// Verlauf nach unten ins Dunkle, damit die Leiste auf jedem Bild lesbar ist.
fn shade(painter: &egui::Painter, r: Rect) {
    let mut m = egui::Mesh::default();
    let (top, bottom) = (Color32::TRANSPARENT, Color32::from_black_alpha(200));
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(m));
}

/// Das ganze Bild in `r`, um `turns` Viertel im Uhrzeigersinn gedreht.
fn paint_turned(painter: &egui::Painter, id: egui::TextureId, r: Rect, turns: u8) {
    let uv = turned_uv(turns);
    let mut m = egui::Mesh::with_texture(id);
    for (p, uv) in [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].into_iter().zip(uv) {
        m.vertices.push(egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(m));
}

/// Texturecken für oben links, oben rechts, unten rechts, unten links.
fn turned_uv(turns: u8) -> [Pos2; 4] {
    let c = [pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0), pos2(0.0, 1.0)];
    let t = 4 - usize::from(turns % 4);
    [0, 1, 2, 3].map(|i| c[(i + t) % 4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_moves_the_bottom_left_corner_up() {
        assert_eq!(turned_uv(0)[0], pos2(0.0, 0.0));
        // Im Uhrzeigersinn gedreht liegt oben links, was im Bild unten links war.
        assert_eq!(turned_uv(1)[0], pos2(0.0, 1.0));
        assert_eq!(turned_uv(1)[1], pos2(0.0, 0.0));
        assert_eq!(turned_uv(2)[0], pos2(1.0, 1.0));
    }

    #[test]
    fn bar_parts_are_hit() {
        let v = VideoBlocks::default();
        let r = Rect::from_min_size(pos2(100.0, 100.0), vec2(640.0, 360.0));
        let b = bar(r, 1.0).unwrap();
        assert_eq!(v.hit(r, 1.0, r.center()), Hit::Picture);
        assert_eq!(v.hit(r, 1.0, b.play), Hit::Toggle);
        assert_eq!(v.hit(r, 1.0, b.volume), Hit::Volume);
        assert_eq!(v.hit(r, 1.0, b.track.unwrap().center()), Hit::Track);
        assert!(matches!(v.hit(r, 1.0, b.menu), Hit::Menu(_)));
        // Sehr kleine Kacheln haben keine Leiste.
        assert_eq!(v.hit(Rect::from_min_size(r.min, vec2(80.0, 45.0)), 1.0, r.min + vec2(5.0, 44.0)), Hit::Picture);
    }
}
