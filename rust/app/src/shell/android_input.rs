//! Eingaben, die unter Android aus `MainActivity` kommen: Finger und Stift (mit Druck und allen
//! Zwischenpunkten), die Bildschirmtastatur, Zurück und Pause. Sie werden in dieselben
//! Ereignisse übersetzt, die am Desktop winit liefert.

use super::*;
use crate::android::Input;

// MotionEvent aus Android.
const DOWN: i32 = 0;
const UP: i32 = 1;
const MOVE: i32 = 2;
const CANCEL: i32 = 3;
const HOVER_MOVE: i32 = 7;
const TOOL_STYLUS: i32 = 2;
const TOOL_MOUSE: i32 = 3;
const TOOL_ERASER: i32 = 4;
const BUTTON_SECONDARY: i32 = 2;
const BUTTON_STYLUS_PRIMARY: i32 = 32;
const BUTTON_STYLUS_SECONDARY: i32 = 64;


fn key_of(code: i32) -> Option<egui::Key> {
    use egui::Key;
    const LETTERS: [Key; 26] = [
        Key::A, Key::B, Key::C, Key::D, Key::E, Key::F, Key::G, Key::H, Key::I, Key::J, Key::K, Key::L, Key::M,
        Key::N, Key::O, Key::P, Key::Q, Key::R, Key::S, Key::T, Key::U, Key::V, Key::W, Key::X, Key::Y, Key::Z,
    ];
    const DIGITS: [Key; 10] = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
    const FUNCTION: [Key; 12] = [Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12];
    Some(match code {
        7..=16 => DIGITS[(code - 7) as usize],
        19 => Key::ArrowUp,
        20 => Key::ArrowDown,
        21 => Key::ArrowLeft,
        22 => Key::ArrowRight,
        29..=54 => LETTERS[(code - 29) as usize],
        55 => Key::Comma,
        56 => Key::Period,
        61 => Key::Tab,
        62 => Key::Space,
        66 | 160 => Key::Enter,
        67 => Key::Backspace,
        69 => Key::Minus,
        70 => Key::Equals,
        76 => Key::Slash,
        81 => Key::Plus,
        92 => Key::PageUp,
        93 => Key::PageDown,
        111 => Key::Escape,
        112 => Key::Delete,
        122 => Key::Home,
        123 => Key::End,
        131..=142 => FUNCTION[(code - 131) as usize],
        _ => return None,
    })
}

impl<A: ShellApp> Shell<A> {
    pub(super) fn android_inputs(&mut self) {
        let inputs = crate::android::drain();
        if inputs.is_empty() {
            return;
        }
        for input in inputs {
            match input {
                Input::Motion { action, pointer, tool, x, y, pressure, buttons } => {
                    let pos = self.to_points(x as f64, y as f64);
                    match tool {
                        TOOL_STYLUS | TOOL_ERASER => self.android_pen(action, pos, tool, pressure, buttons),
                        TOOL_MOUSE => self.android_mouse(action, pos, buttons),
                        _ => self.android_touch(action, pointer as u64, pos, pressure),
                    }
                    // Die Marke steht danach vielleicht woanders: die Tastatur neu anfangen
                    // lassen (und wieder zeigen, falls sie weggewischt wurde).
                    if action == UP && self.ime_enabled {
                        self.reset_ime = true;
                        self.last_up = pos;
                    }
                }
                Input::Scroll { x, y, dx, dy } => {
                    let pos = self.to_points(x as f64, y as f64);
                    self.events.push(egui::Event::PointerMoved(pos));
                    self.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: vec2(dx, dy) * WHEEL_LINES,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: self.modifiers,
                    });
                }
                Input::Text { move_by, delete, insert } => {
                    self.fling = None;
                    let arrow = if move_by < 0 { egui::Key::ArrowLeft } else { egui::Key::ArrowRight };
                    for _ in 0..move_by.unsigned_abs().min(500) {
                        self.tap_key(arrow);
                    }
                    for _ in 0..delete.clamp(0, 5000) {
                        self.tap_key(egui::Key::Backspace);
                    }
                    for (i, line) in insert.split('\n').enumerate() {
                        if i > 0 {
                            self.tap_key(egui::Key::Enter);
                        }
                        if !line.is_empty() {
                            self.events.push(egui::Event::Text(line.to_string()));
                        }
                    }
                }
                Input::Key { code, meta, down } => self.android_key(code, meta, down),
                Input::Back => {
                    if !self.app.get().on_back() {
                        crate::android::leave();
                    }
                }
                Input::Pause => self.app.get().on_pause(),
                Input::Shared(files) => self.app.get().on_shared(files),
            }
        }
        self.request_redraw();
    }

    fn tap_key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.events.push(egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: self.modifiers });
        }
    }

    fn android_key(&mut self, code: i32, meta: i32, down: bool) {
        let command = meta & (0x1000 | 0x10000) != 0;
        let modifiers = egui::Modifiers { shift: meta & 1 != 0, alt: meta & 2 != 0, ctrl: command, command, mac_cmd: false };
        let Some(key) = key_of(code) else { return };
        self.fling = None;
        if down && command && key == egui::Key::V && !modifiers.shift {
            self.paste();
        } else if down && command && key == egui::Key::C && !modifiers.alt {
            self.events.push(egui::Event::Copy);
        } else if down && command && key == egui::Key::X && !modifiers.alt {
            self.events.push(egui::Event::Cut);
        }
        self.events.push(egui::Event::ModifiersChanged(modifiers));
        self.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: down, repeat: false, modifiers });
        if !down {
            self.events.push(egui::Event::ModifiersChanged(egui::Modifiers::default()));
        }
    }

    fn android_touch(&mut self, action: i32, id: u64, pos: Pos2, pressure: f32) {
        let force = Some(pressure.clamp(0.0, 1.0));
        let (phase, pen_phase) = match action {
            DOWN => (egui::TouchPhase::Start, PenPhase::Down),
            MOVE => (egui::TouchPhase::Move, PenPhase::Move),
            UP => (egui::TouchPhase::End, PenPhase::Up),
            CANCEL => {
                if self.primary_touch == Some(id) {
                    self.primary_touch = None;
                    self.events.push(egui::Event::PointerGone);
                }
                self.cancel_touch(id);
                return;
            }
            _ => return,
        };
        self.fling = None;
        self.events.push(egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos, force });
        match action {
            DOWN => {
                if self.primary_touch.is_none() {
                    self.primary_touch = Some(id);
                    self.events.push(egui::Event::PointerMoved(pos));
                    self.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: self.modifiers });
                }
                self.touch_pos.insert(id, pos);
            }
            MOVE => {
                if self.primary_touch == Some(id) {
                    self.events.push(egui::Event::PointerMoved(pos));
                }
                self.touch_pos.insert(id, pos);
            }
            _ => {
                if self.primary_touch == Some(id) {
                    self.primary_touch = None;
                    self.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: self.modifiers });
                    self.events.push(egui::Event::PointerGone);
                }
                self.touch_pos.remove(&id);
            }
        }
        self.push_pen(pos, PenKind::Touch(id), pen_phase, PenButton::Primary, None);
    }

    fn android_pen(&mut self, action: i32, pos: Pos2, tool: i32, pressure: f32, buttons: i32) {
        // Kommt der Stift, gelten liegende Finger nicht mehr (Handballen).
        if action == DOWN {
            let ids: Vec<u64> = self.touch_pos.keys().copied().collect();
            for id in ids {
                self.cancel_touch(id);
            }
            self.primary_touch = None;
            self.fling = None;
        }
        let kind = if tool == TOOL_ERASER || buttons & BUTTON_STYLUS_SECONDARY != 0 { PenKind::Eraser } else { PenKind::Pen };
        let barrel = buttons & (BUTTON_STYLUS_PRIMARY | BUTTON_SECONDARY) != 0;
        let (eb, pb) = if barrel { (egui::PointerButton::Secondary, PenButton::Secondary) } else { (egui::PointerButton::Primary, PenButton::Primary) };
        let force = Some(pressure as f64);
        self.pointer = Some(pos);
        self.events.push(egui::Event::PointerMoved(pos));
        match action {
            DOWN => {
                self.pen_down = true;
                self.pen_button = (eb, pb);
                self.events.push(egui::Event::PointerButton { pos, button: eb, pressed: true, modifiers: self.modifiers });
                self.push_pen(pos, kind, PenPhase::Down, pb, force);
            }
            MOVE => self.push_pen(pos, kind, if self.pen_down { PenPhase::Move } else { PenPhase::Hover }, self.pen_button.1, force),
            UP | CANCEL => {
                if std::mem::take(&mut self.pen_down) {
                    let (eb, pb) = self.pen_button;
                    self.events.push(egui::Event::PointerButton { pos, button: eb, pressed: false, modifiers: self.modifiers });
                    self.push_pen(pos, kind, if action == UP { PenPhase::Up } else { PenPhase::Cancel }, pb, force);
                }
            }
            HOVER_MOVE => self.push_pen(pos, kind, PenPhase::Hover, PenButton::Primary, None),
            _ => {}
        }
    }

    fn android_mouse(&mut self, action: i32, pos: Pos2, buttons: i32) {
        self.pointer = Some(pos);
        self.events.push(egui::Event::PointerMoved(pos));
        match action {
            DOWN => {
                self.pen_button = if buttons & BUTTON_SECONDARY != 0 {
                    (egui::PointerButton::Secondary, PenButton::Secondary)
                } else {
                    (egui::PointerButton::Primary, PenButton::Primary)
                };
                let (eb, pb) = self.pen_button;
                self.events.push(egui::Event::PointerButton { pos, button: eb, pressed: true, modifiers: self.modifiers });
                self.push_pen(pos, PenKind::Mouse, PenPhase::Down, pb, None);
            }
            UP | CANCEL => {
                let (eb, pb) = self.pen_button;
                self.events.push(egui::Event::PointerButton { pos, button: eb, pressed: false, modifiers: self.modifiers });
                self.push_pen(pos, PenKind::Mouse, PenPhase::Up, pb, None);
            }
            MOVE => self.push_pen(pos, PenKind::Mouse, PenPhase::Move, self.pen_button.1, None),
            _ => self.push_pen(pos, PenKind::Mouse, PenPhase::Hover, PenButton::Primary, None),
        }
    }
}
