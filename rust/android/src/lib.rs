//! Android-Prototyp: Seite öffnen, tippen, mit dem Stift schreiben. Kern und Dateiformat sind
//! dieselben wie am Desktop, die Oberfläche ist neu und klein.

pub mod ime;
pub mod ink;
pub mod layout;
pub mod store;
pub mod text;

#[cfg(target_os = "android")]
mod android;

use egui::{pos2, vec2, Color32, Pos2, Rect, Sense, Ui, Vec2};
use layout::Layout;
use pn_core::vault::Vault;
use pn_core::{InkTool, Page, PageElement, Stroke, VaultTree};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const EDITOR: &str = "editor";
const SAVE_AFTER: Duration = Duration::from_millis(600);
const COLORS: [&str; 4] = ["#1c1c1e", "#1d4ed8", "#dc2626", "#15803d"];

/// Die Bildschirmtastatur; am Desktop gibt es keine, dort tippt egui selbst.
pub trait Keyboard {
    fn read(&self) -> ime::Field;
    fn write(&self, field: &ime::Field);
    /// Womit zuletzt berührt wurde (Android `MotionEvent.TOOL_TYPE_*`).
    fn tool_type(&self) -> i32;
}

const TOOL_STYLUS: i32 = 2;

struct Open {
    file: String,
    page: Page,
    mtime: f64,
    shapes: HashMap<String, ink::Shape>,
    /// Verschiebung und Vergrösserung der Seite in der Ansicht.
    pan: Vec2,
    zoom: f32,
    dirty: Option<Instant>,
}

struct Editing {
    element: String,
    buffer: String,
    /// Stand, auf dem Textfeld und Tastatur zuletzt gleich waren.
    synced: ime::Field,
    started: bool,
}

pub struct App {
    vault: Vault,
    tree: VaultTree,
    keyboard: Option<Box<dyn Keyboard>>,
    section: Option<String>,
    open: Option<Open>,
    editing: Option<Editing>,
    drawing: Option<Stroke>,
    /// Sobald ein Stift gesehen wurde, verschiebt der Finger nur noch (Handballen).
    pen_seen: bool,
    finger_draws: bool,
    color: usize,
    error: Option<String>,
    /// Ränder für Statusleiste und Navigationsleiste in Punkten.
    pub insets: (f32, f32),
}

impl App {
    pub fn new(mut vault: Vault, keyboard: Option<Box<dyn Keyboard>>) -> Self {
        let tree = vault.read_tree();
        App { vault, tree, keyboard, section: None, open: None, editing: None, drawing: None, pen_seen: false, finger_draws: false, color: 0, error: None, insets: (0.0, 0.0) }
    }

    fn open_page(&mut self, file: &str) {
        self.save();
        self.editing = None;
        self.drawing = None;
        match self.vault.read_page(file, true) {
            Ok(l) => self.open = Some(Open { file: file.into(), page: l.page, mtime: l.mtime_ms, shapes: HashMap::new(), pan: Vec2::ZERO, zoom: 1.0, dirty: None }),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub fn save(&mut self) {
        let Some(open) = &mut self.open else { return };
        if open.dirty.take().is_none() {
            return;
        }
        match self.vault.write_page(&open.file, &open.page, Some(open.mtime), &mut Vec::new()) {
            Ok(r) => open.mtime = r.mtime_ms,
            Err(e) => {
                open.dirty = Some(Instant::now());
                self.error = Some(format!("Nicht gespeichert: {e}"));
            }
        }
    }

    fn new_page(&mut self, section: &str) {
        match self.vault.create_page(section, "Neue Seite") {
            Ok(file) => {
                self.tree = self.vault.read_tree();
                self.open_page(&file);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        // Papier ist weiss; die Leisten passen sich an.
        ctx.set_theme(egui::Theme::Light);
        let mut full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, ui.visuals().panel_fill);
        full.min.y += self.insets.0;
        full.max.y -= self.insets.1;
        let layout = layout::for_width(full.width());
        let list_width = match layout {
            Layout::Phone => 0.0,
            Layout::Tablet => 240.0,
            Layout::Wide => 440.0,
        };
        match layout {
            Layout::Phone if self.open.is_none() => self.lists(&mut child(ui, full, "listen"), layout),
            Layout::Phone => self.page(&mut child(ui, full, "seite"), true),
            _ => {
                let (left, right) = full.split_left_right_at_x(full.left() + list_width);
                self.lists(&mut child(ui, left, "listen"), layout);
                ui.painter().vline(left.right(), left.y_range(), (1.0, Color32::from_gray(210)));
                self.page(&mut child(ui, right.shrink2(vec2(1.0, 0.0)), "seite"), false);
            }
        }
        if let Some(due) = self.open.as_ref().and_then(|o| o.dirty) {
            // Beim Verlassen der App sofort speichern: Android beendet sie ohne Vorwarnung.
            if due.elapsed() >= SAVE_AFTER || !ctx.input(|i| i.focused) {
                self.save();
            } else {
                ctx.request_repaint_after(SAVE_AFTER - due.elapsed());
            }
        }
    }

    /// Abschnitte und Seiten: auf dem Handy untereinander, auf breiten Schirmen nebeneinander.
    fn lists(&mut self, ui: &mut Ui, layout: Layout) {
        let mut pick_section = None;
        let mut pick_page = None;
        let mut add = false;
        let sections = |ui: &mut Ui, tree: &VaultTree, current: &Option<String>, pick: &mut Option<String>| {
            ui.heading("Notizbücher");
            for nb in &tree.notebooks {
                ui.label(egui::RichText::new(&nb.name).strong());
                for s in &nb.sections {
                    if row(ui, &s.name, current.as_deref() == Some(s.path.as_str())) {
                        *pick = Some(s.path.clone());
                    }
                }
            }
        };
        let open_file = self.open.as_ref().map(|o| o.file.clone());
        let pages = |ui: &mut Ui, tree: &VaultTree, section: &str, pick: &mut Option<String>, add: &mut bool| {
            let Some(s) = tree.find_section(section) else { return };
            ui.heading(&s.name);
            for p in &s.pages {
                if row(ui, &p.title, open_file.as_deref() == Some(p.file.as_str())) {
                    *pick = Some(p.file.clone());
                }
            }
            *add |= row(ui, "+ Neue Seite", false);
        };
        match (layout, self.section.clone()) {
            (Layout::Wide, section) => {
                ui.columns(2, |c| {
                    scroll(&mut c[0], "abschnitte", |ui| sections(ui, &self.tree, &self.section, &mut pick_section));
                    if let Some(s) = &section {
                        scroll(&mut c[1], "seiten", |ui| pages(ui, &self.tree, s, &mut pick_page, &mut add));
                    }
                });
            }
            (_, None) => scroll(ui, "abschnitte", |ui| sections(ui, &self.tree, &self.section, &mut pick_section)),
            (_, Some(s)) => scroll(ui, "seiten", |ui| {
                if row(ui, "‹ Abschnitte", false) {
                    pick_section = Some(String::new());
                }
                pages(ui, &self.tree, &s, &mut pick_page, &mut add);
            }),
        }
        if let Some(s) = pick_section {
            self.section = (!s.is_empty()).then_some(s);
        }
        if let Some(file) = pick_page {
            self.open_page(&file);
        }
        if add {
            if let Some(s) = self.section.clone() {
                self.new_page(&s);
            }
        }
    }

    fn page(&mut self, ui: &mut Ui, back: bool) {
        if let Some(e) = self.error.clone() {
            if row(ui, &e, false) {
                self.error = None;
            }
        }
        if self.open.is_none() {
            ui.centered_and_justified(|ui| ui.label("Wähle links eine Seite."));
            return;
        }
        let mut leave = false;
        let mut add_text = false;
        ui.horizontal_wrapped(|ui| {
            leave = back && big_button(ui, "‹");
            add_text = big_button(ui, "Text");
            for (i, c) in COLORS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                ui.painter().circle_filled(r.center(), if i == self.color { 14.0 } else { 9.0 }, ink::color(c, false));
                if resp.clicked() {
                    self.color = i;
                }
            }
            if !self.pen_seen {
                ui.toggle_value(&mut self.finger_draws, "Finger schreibt");
            }
        });
        ui.separator();
        if leave {
            self.save();
            self.editing = None;
            self.open = None;
            return;
        }
        if add_text {
            let open = self.open.as_mut().unwrap();
            let at = (-open.pan / open.zoom) + vec2(24.0, 24.0);
            let el = store::text_element(at.x.into(), at.y.into(), "");
            let id = el.id().to_string();
            open.page.elements.push(el);
            open.dirty = Some(Instant::now());
            self.edit(id);
        }
        // Das Textfeld steht oben: unten liegt die Bildschirmtastatur.
        if self.editing.is_some() {
            self.editor(ui);
        }
        self.canvas(ui);
    }

    fn edit(&mut self, element: String) {
        let Some(open) = &self.open else { return };
        let Some(PageElement::Text(t)) = open.page.elements.iter().find(|e| e.id() == element) else { return };
        if !text::is_plain(&t.html) {
            self.error = Some("Formatierten Text kann der Prototyp nur anzeigen.".into());
            return;
        }
        let buffer = text::to_plain(&t.html);
        let end = buffer.chars().count();
        self.editing = Some(Editing { element, synced: ime::Field { text: buffer.clone(), start: end, end }, buffer, started: false });
    }

    fn editor(&mut self, ui: &mut Ui) {
        let id = egui::Id::unique(EDITOR);
        let ctx = ui.ctx().clone();
        let Some(editing) = &mut self.editing else { return };
        let done = big_button(ui, "Fertig");
        let response = egui::ScrollArea::vertical()
            .id_salt("eingabe")
            .max_height(160.0)
            .show(ui, |ui| ui.add(egui::TextEdit::multiline(&mut editing.buffer).id(id).desired_width(f32::INFINITY).desired_rows(3)))
            .inner;
        let first = !editing.started;
        if first {
            response.request_focus();
            editing.started = true;
        }
        if let Some(kb) = &self.keyboard {
            sync_keyboard(&ctx, id, editing, kb.as_ref(), first);
            // Die Tastatur weckt das Fenster nicht selbst.
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        if let Some(open) = &mut self.open {
            if let Some(PageElement::Text(t)) = open.page.elements.iter_mut().find(|e| e.id() == editing.element) {
                let html = text::to_html(&editing.buffer);
                if text::to_plain(&t.html) != editing.buffer {
                    t.html = html;
                    open.dirty = Some(Instant::now());
                }
            }
        }
        if done {
            response.surrender_focus();
            self.editing = None;
            self.save();
        }
    }

    fn canvas(&mut self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let tool = self.keyboard.as_ref().map(|k| k.tool_type()).unwrap_or(0);
        let Some(open) = &mut self.open else { return };
        let ctx = ui.ctx().clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::WHITE);

        let multi = ctx.input(|i| i.multi_touch());
        let draws = self.finger_draws || tool == TOOL_STYLUS;
        if let Some(m) = multi.filter(|m| rect.contains(m.center_pos)) {
            // Zwei Finger: verschieben und zoomen um die Mitte.
            self.drawing = None;
            let zoom = (open.zoom * m.zoom_delta).clamp(0.3, 4.0);
            let anchor = m.center_pos - rect.min - open.pan;
            open.pan += anchor - anchor * (zoom / open.zoom) + m.translation_delta;
            open.zoom = zoom;
        } else if !draws {
            open.pan += response.drag_delta();
        }
        if tool == TOOL_STYLUS {
            self.pen_seen = true;
            self.finger_draws = false;
        }
        let origin = rect.min.to_vec2() + open.pan;
        let zoom = open.zoom;
        let to_page = |p: Pos2| ((p.to_vec2() - origin) / zoom).to_pos2();

        if draws && multi.is_none() {
            // Alle Abtastpunkte des Bildes nehmen, nicht nur den letzten.
            let events = ctx.input(|i| i.events.clone());
            let touch = events.iter().any(|e| matches!(e, egui::Event::Touch { .. }));
            for e in events {
                let (phase, pos, force) = match e {
                    egui::Event::Touch { phase, pos, force, .. } => (phase, pos, force.unwrap_or(0.5)),
                    egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, .. } if !touch => (if pressed { egui::TouchPhase::Start } else { egui::TouchPhase::End }, pos, 0.5),
                    egui::Event::PointerMoved(pos) if !touch => (egui::TouchPhase::Move, pos, 0.5),
                    _ => continue,
                };
                let at = to_page(pos);
                let point = [f64::from(at.x), f64::from(at.y), f64::from(force)];
                match phase {
                    egui::TouchPhase::Start if rect.contains(pos) => {
                        self.drawing = Some(Stroke { id: ulid::Ulid::generate().to_string(), tool: InkTool::Pen, color: COLORS[self.color].into(), size: 3.2, points: point.to_vec(), bbox: [0.0; 4], extra: Default::default() });
                    }
                    egui::TouchPhase::Move => {
                        if let Some(s) = &mut self.drawing {
                            s.points.extend(point);
                        }
                    }
                    egui::TouchPhase::End => {
                        if let Some(mut s) = self.drawing.take() {
                            // Ein blosses Antippen ist kein Strich.
                            if length(&s.points) > 3.0 {
                                s.bbox = bounds(&s.points);
                                open.page.strokes.push(s);
                                open.dirty = Some(Instant::now());
                            }
                        }
                    }
                    egui::TouchPhase::Cancel => self.drawing = None,
                    _ => {}
                }
            }
        }

        let mut tapped = None;
        for el in &open.page.elements {
            let at = pos2(el.x() as f32, el.y() as f32).to_vec2() * zoom + origin;
            let (label, width) = match el {
                PageElement::Text(t) => (text::to_plain(&t.html), t.w as f32),
                PageElement::Image(_) => ("[Bild]".into(), 160.0),
                PageElement::Pdf(_) => ("[PDF-Seite]".into(), 160.0),
                PageElement::Table(_) => ("[Tabelle]".into(), 160.0),
                PageElement::File(f) => (format!("[Anhang: {}]", f.name), 240.0),
                PageElement::Audio(_) => ("[Tonaufnahme]".into(), 160.0),
                PageElement::Shape(_) => ("[Form]".into(), 160.0),
            };
            let galley = painter.layout(label, egui::FontId::proportional(16.0 * zoom), Color32::from_gray(20), width * zoom);
            let area = Rect::from_min_size(at.to_pos2(), vec2(width * zoom, galley.size().y.max(24.0 * zoom)));
            painter.galley(at.to_pos2(), galley, Color32::BLACK);
            if response.clicked() && response.interact_pointer_pos().is_some_and(|p| area.contains(p)) {
                tapped = Some(el.id().to_string());
            }
        }
        for s in &open.page.strokes {
            if !open.shapes.contains_key(&s.id) {
                if let Some(shape) = ink::shape(s, true) {
                    open.shapes.insert(s.id.clone(), shape);
                }
            }
            if let Some(shape) = open.shapes.get(&s.id) {
                shape.paint(&painter, origin, zoom);
            }
        }
        if let Some(shape) = self.drawing.as_ref().and_then(|s| ink::shape(s, false)) {
            shape.paint(&painter, origin, zoom);
        }
        if let Some(id) = tapped {
            self.edit(id);
        }
    }
}

fn sync_keyboard(ctx: &egui::Context, id: egui::Id, editing: &mut Editing, keyboard: &dyn Keyboard, first: bool) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let (start, end) = match state.cursor.char_range() {
        Some(r) => {
            let [a, b] = r.sorted_cursors();
            (a.index.0, b.index.0)
        }
        None => (editing.synced.start, editing.synced.end),
    };
    let widget = ime::Field { text: editing.buffer.clone(), start, end };
    let action = if first { ime::Sync::ToKeyboard } else { ime::decide(&editing.synced, &keyboard.read(), &widget) };
    match action {
        ime::Sync::Nothing => {}
        ime::Sync::ToKeyboard => {
            keyboard.write(&widget);
            editing.synced = widget;
        }
        ime::Sync::FromKeyboard => {
            let field = keyboard.read();
            editing.buffer.clone_from(&field.text);
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(field.start), CCursor::new(field.end))));
            state.store(ctx, id);
            editing.synced = field;
        }
    }
}

fn child(ui: &mut Ui, rect: Rect, id: &str) -> Ui {
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(6.0)).id_salt(id));
    c.set_clip_rect(rect);
    c
}

fn scroll(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, add);
}

/// Zeile in Fingergrösse.
fn row(ui: &mut Ui, label: &str, selected: bool) -> bool {
    let size = vec2(ui.available_width(), 44.0);
    ui.allocate_ui_with_layout(size, egui::Layout::top_down_justified(egui::Align::Min), |ui| ui.add(egui::Button::selectable(selected, label).min_size(size))).inner.clicked()
}

fn big_button(ui: &mut Ui, label: &str) -> bool {
    ui.add(egui::Button::new(label).min_size(vec2(48.0, 40.0))).clicked()
}

fn length(points: &[f64]) -> f64 {
    points.chunks_exact(3).zip(points.chunks_exact(3).skip(1)).map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1])).sum()
}

fn bounds(points: &[f64]) -> [f64; 4] {
    points.chunks_exact(3).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

pub fn options() -> eframe::NativeOptions {
    // Kantenglättung für die Striche; die Vorschau unter Xvfb kennt kein MSAA.
    eframe::NativeOptions { multisampling: if cfg!(target_os = "android") { 4 } else { 0 }, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Stellt die Android-Tastatur nach: hält Text und Auswahl wie GameTextInput.
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<ime::Field>>);

    impl Keyboard for Fake {
        fn read(&self) -> ime::Field {
            self.0.borrow().clone()
        }
        fn write(&self, f: &ime::Field) {
            *self.0.borrow_mut() = f.clone();
        }
        fn tool_type(&self) -> i32 {
            0
        }
    }

    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(390.0, 844.0))), events, focused: true, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.show(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn typing_on_the_keyboard_is_saved() {
        let dir = std::env::temp_dir().join(format!("pn-android-ime-{}", ulid::Ulid::generate()));
        let kb = Fake::default();
        let mut app = App::new(store::open(&dir).unwrap(), Some(Box::new(kb.clone())));
        let file = app.tree.notebooks[0].sections[0].pages[0].file.clone();
        app.open_page(&file);
        let element = app.open.as_ref().unwrap().page.elements[0].id().to_string();
        let ctx = egui::Context::default();
        app.edit(element);
        frame(&ctx, &mut app, Vec::new());
        // Die Tastatur hat den Text bekommen …
        let before = kb.read();
        assert!(before.text.starts_with("Tippe"), "{before:?}");
        // … und hängt etwas an.
        let text = format!("{} 中文😀", before.text);
        let end = text.chars().count();
        kb.write(&ime::Field { text: text.clone(), start: end, end });
        frame(&ctx, &mut app, Vec::new());
        frame(&ctx, &mut app, Vec::new());
        assert_eq!(app.editing.as_ref().unwrap().buffer, text);
        assert_eq!(kb.read().text, text);
        // Auch ohne Umweg über die Tastatur Getipptes (Hardwaretastatur) kommt dort an.
        frame(&ctx, &mut app, vec![egui::Event::Text("!".into())]);
        frame(&ctx, &mut app, Vec::new());
        assert_eq!(kb.read().text, format!("{text}!"));
        app.save();
        let page = app.vault.read_page(&file, true).unwrap().page;
        let PageElement::Text(t) = &page.elements[0] else { panic!() };
        assert_eq!(text::to_plain(&t.html), format!("{text}!"));
        std::fs::remove_dir_all(dir).ok();
    }
}
