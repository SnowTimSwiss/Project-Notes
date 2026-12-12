//! Stift unter X11 über XInput2.
//!
//! winit liefert unter X11 Stiftbewegungen nur als Maus (ohne Druck, ohne Radierer). Darum hört
//! eine eigene X-Verbindung in einem Hintergrund-Thread direkt auf die Tablett-Geräte: XInput2
//! erlaubt jedem Client eine eigene Ereignisauswahl auf demselben Fenster, winit bleibt davon
//! unberührt. Der Druck kommt aus dem Valuator mit dem Label „Abs Pressure“, das Radierer-Ende
//! ist bei Wacom (xf86-input-wacom) und libinput ein eigenes Gerät mit „eraser“ im Namen.
//!
//! Solange der Stift in der Nähe ist, unterdrückt die Shell die gleichzeitig ankommenden
//! Maus-Ereignisse für die Zeichenfläche (die Oberfläche bekommt sie weiter, damit Knöpfe mit
//! dem Stift klickbar bleiben).

use super::{PenButton, PenEvent, PenKind, PenPhase};
use egui::pos2;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{ConnectionExt as _, Window};
use x11rb::protocol::Event;

/// Wie lange nach dem letzten Stiftereignis der Stift noch als „in der Nähe“ gilt.
const PROXIMITY_SECS: f64 = 0.35;

#[derive(Clone, Debug)]
struct Tablet {
    /// Index des Druck-Valuators und sein Wertebereich.
    pressure: Option<(u16, f64, f64)>,
    eraser: bool,
}

#[derive(Debug)]
enum Raw {
    Motion { x: f64, y: f64, pressure: Option<f64>, eraser: bool, at: Instant },
    Button { press: bool, button: u32, x: f64, y: f64, pressure: Option<f64>, eraser: bool, at: Instant },
}

pub struct X11Pen {
    rx: Receiver<Raw>,
    pending: Arc<AtomicBool>,
    start: Instant,
    down: bool,
    down_kind: PenKind,
    last_seen: Option<Instant>,
    /// Thread läuft noch (false = X-Verbindung verloren).
    alive: Arc<Mutex<bool>>,
}

fn fp1616(v: i32) -> f64 {
    v as f64 / 65536.0
}

fn fp3232(v: &xinput::Fp3232) -> f64 {
    v.integral as f64 + v.frac as f64 / 4294967296.0
}

/// Wert eines Valuators aus Maske und gepackten Werten.
fn valuator(mask: &[u32], values: &[xinput::Fp3232], number: u16) -> Option<f64> {
    let n = number as usize;
    let word = mask.get(n / 32)?;
    if word & (1 << (n % 32)) == 0 {
        return None;
    }
    // Index = Zahl der gesetzten Bits vor `n`.
    let mut idx = 0usize;
    for i in 0..n {
        if mask.get(i / 32).map(|w| w & (1 << (i % 32)) != 0).unwrap_or(false) {
            idx += 1;
        }
    }
    values.get(idx).map(fp3232)
}

fn query_tablets(conn: &impl Connection) -> HashMap<u16, Tablet> {
    let mut out = HashMap::new();
    let Ok(reply) = conn.xinput_xi_query_device(xinput::Device::ALL).map(|c| c.reply()) else { return out };
    let Ok(reply) = reply else { return out };
    let pressure_atom = conn.intern_atom(true, b"Abs Pressure").ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
    for info in reply.infos {
        if info.type_ != xinput::DeviceType::SLAVE_POINTER {
            continue;
        }
        let name = String::from_utf8_lossy(&info.name).to_lowercase();
        let mut pressure = None;
        for class in &info.classes {
            if let xinput::DeviceClassData::Valuator(v) = &class.data {
                if pressure_atom != 0 && v.label == pressure_atom {
                    let (min, max) = (fp3232(&v.min), fp3232(&v.max));
                    if max > min {
                        pressure = Some((v.number, min, max));
                    }
                }
            }
        }
        // In den Einstellungen gewählt: nur dieses Gerät (samt Radierer-Ende, das libinput als
        // „<Name> Eraser“ meldet) ist der Stift; alle anderen bleiben Maus.
        if let Some(want) = super::pen_device() {
            if !name.contains(&want.to_lowercase()) {
                continue;
            }
        }
        // PROJECT_NOTES_PEN_DEVICE=<Namensteil>: Gerät mit ungewöhnlichem Namen als Stift behandeln.
        let forced = super::pen_device().is_some()
            || std::env::var("PROJECT_NOTES_PEN_DEVICE").ok().filter(|f| !f.is_empty()).map(|f| name.contains(&f.to_lowercase())).unwrap_or(false);
        let tabletish = forced || name.contains("pen") || name.contains("stylus") || name.contains("eraser") || name.contains("wacom") || name.contains("tablet");
        if forced || pressure.is_some() || (tabletish && !name.contains("touch") && !name.contains("pad") && !name.contains("finger")) {
            let eraser = name.contains("eraser");
            out.insert(info.deviceid, Tablet { pressure, eraser });
        }
    }
    out
}

/// Namen aller Zeigegeräte (für die Auswahl in den Einstellungen), ohne die virtuellen
/// „XTEST“-Geräte des X-Servers.
pub fn list_devices() -> Vec<String> {
    let Ok((conn, _)) = x11rb::connect(None) else { return Vec::new() };
    let Ok(Ok(reply)) = conn.xinput_xi_query_device(xinput::Device::ALL).map(|c| c.reply()) else { return Vec::new() };
    let mut names: Vec<String> = reply
        .infos
        .iter()
        .filter(|i| i.type_ == xinput::DeviceType::SLAVE_POINTER)
        .map(|i| String::from_utf8_lossy(&i.name).to_string())
        .filter(|n| !n.to_lowercase().contains("xtest"))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn select(conn: &impl Connection, window: Window, root: Window, tablets: &HashMap<u16, Tablet>) {
    let mask = xinput::XIEventMask::MOTION | xinput::XIEventMask::BUTTON_PRESS | xinput::XIEventMask::BUTTON_RELEASE;
    let masks: Vec<xinput::EventMask> = tablets.keys().map(|&id| xinput::EventMask { deviceid: id, mask: vec![mask] }).collect();
    if !masks.is_empty() {
        let _ = conn.xinput_xi_select_events(window, &masks);
    }
    // Neue Geräte (das Radierer-Ende meldet libinput erst bei der ersten Benutzung).
    let _ = conn.xinput_xi_select_events(root, &[xinput::EventMask { deviceid: xinput::Device::ALL.into(), mask: vec![xinput::XIEventMask::HIERARCHY] }]);
    let _ = conn.flush();
}

fn run(window: Window, tx: Sender<Raw>, pending: Arc<AtomicBool>, wake: Box<dyn Fn() + Send>) -> Option<()> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let ver = conn.xinput_xi_query_version(2, 2).ok()?.reply().ok()?;
    if ver.major_version < 2 {
        return None;
    }
    let mut tablets = query_tablets(&conn);
    select(&conn, window, root, &tablets);
    loop {
        let ev = conn.wait_for_event().ok()?;
        let raw = match ev {
            Event::XinputHierarchy(_) => {
                tablets = query_tablets(&conn);
                select(&conn, window, root, &tablets);
                continue;
            }
            Event::XinputMotion(e) => {
                let Some(t) = tablets.get(&e.sourceid) else { continue };
                let pressure = t.pressure.and_then(|(n, min, max)| valuator(&e.valuator_mask, &e.axisvalues, n).map(|v| (v - min) / (max - min)));
                Raw::Motion { x: fp1616(e.event_x), y: fp1616(e.event_y), pressure, eraser: t.eraser, at: Instant::now() }
            }
            Event::XinputButtonPress(e) | Event::XinputButtonRelease(e) => {
                let Some(t) = tablets.get(&e.sourceid) else { continue };
                let pressure = t.pressure.and_then(|(n, min, max)| valuator(&e.valuator_mask, &e.axisvalues, n).map(|v| (v - min) / (max - min)));
                let press = e.event_type == xinput::BUTTON_PRESS_EVENT;
                Raw::Button { press, button: e.detail, x: fp1616(e.event_x), y: fp1616(e.event_y), pressure, eraser: t.eraser, at: Instant::now() }
            }
            _ => continue,
        };
        if tx.send(raw).is_err() {
            return Some(());
        }
        if !pending.swap(true, Ordering::AcqRel) {
            wake();
        }
    }
}

impl X11Pen {
    /// Nur unter X11 (unter Wayland liefert winit die Stiftdaten selbst).
    pub fn attach(w: &dyn winit::window::Window, start: Instant, wake: Box<dyn Fn() + Send>) -> Option<X11Pen> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let handle = w.window_handle().ok()?;
        let window: Window = match handle.as_raw() {
            RawWindowHandle::Xlib(h) => h.window as Window,
            RawWindowHandle::Xcb(h) => h.window.get(),
            _ => return None,
        };
        let (tx, rx) = channel();
        let pending = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(Mutex::new(true));
        {
            let pending = pending.clone();
            let alive = alive.clone();
            std::thread::Builder::new()
                .name("x11-pen".into())
                .spawn(move || {
                    if run(window, tx, pending, wake).is_none() {
                        eprintln!("Stift (XInput2): nicht verfügbar");
                    }
                    *alive.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
                })
                .ok()?;
        }
        Some(X11Pen { rx, pending, start, down: false, down_kind: PenKind::Pen, last_seen: None, alive })
    }

    /// Angekommene Stiftereignisse als `PenEvent` (Positionen in Punkten).
    pub fn poll(&mut self, ppp: f32, _t: f64) -> Vec<PenEvent> {
        self.pending.store(false, Ordering::Release);
        let mut out = Vec::new();
        while let Ok(raw) = self.rx.try_recv() {
            let time_of = |at: Instant| at.saturating_duration_since(self.start).as_secs_f64();
            match raw {
                Raw::Motion { x, y, pressure, eraser, at } => {
                    self.last_seen = Some(at);
                    let kind = if self.down { self.down_kind } else if eraser { PenKind::Eraser } else { PenKind::Pen };
                    let phase = if self.down { PenPhase::Move } else { PenPhase::Hover };
                    let (p, real) = match pressure {
                        Some(p) => (p.clamp(0.0, 1.0) as f32, true),
                        None => (0.5, false),
                    };
                    out.push(PenEvent { pos: pos2(x as f32 / ppp, y as f32 / ppp), pressure: p, real_pressure: real, kind, phase, button: PenButton::Primary, time: time_of(at) });
                }
                Raw::Button { press, button, x, y, pressure, eraser, at } => {
                    self.last_seen = Some(at);
                    // Mausrad-Emulation (4–7) ist kein Stiftknopf.
                    if (4..=7).contains(&button) {
                        continue;
                    }
                    let pb = match button {
                        1 => PenButton::Primary,
                        2 => PenButton::Middle,
                        _ => PenButton::Secondary,
                    };
                    let kind = if eraser { PenKind::Eraser } else { PenKind::Pen };
                    let (p, real) = match pressure {
                        Some(p) if p > 0.0 => (p.clamp(0.0, 1.0) as f32, true),
                        _ => (0.5, false),
                    };
                    let pos = pos2(x as f32 / ppp, y as f32 / ppp);
                    if press {
                        if self.down {
                            continue;
                        }
                        self.down = true;
                        self.down_kind = kind;
                        out.push(PenEvent { pos, pressure: p, real_pressure: real, kind, phase: PenPhase::Down, button: pb, time: time_of(at) });
                    } else if self.down {
                        self.down = false;
                        out.push(PenEvent { pos, pressure: p, real_pressure: real, kind: self.down_kind, phase: PenPhase::Up, button: pb, time: time_of(at) });
                    }
                }
            }
        }
        out
    }

    pub fn has_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// Stift auf der Fläche oder kürzlich in der Nähe.
    pub fn active(&self) -> bool {
        if !*self.alive.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            return false;
        }
        self.down || self.last_seen.map(|t| t.elapsed().as_secs_f64() < PROXIMITY_SECS).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valuator_index() {
        let v = |i: i32| xinput::Fp3232 { integral: i, frac: 0 };
        // Valuatoren 0, 1 und 2 gesetzt; Druck ist Nummer 2.
        assert_eq!(valuator(&[0b111], &[v(10), v(20), v(300)], 2), Some(300.0));
        // Nur 0 und 2 gesetzt: Nummer 2 ist der zweite Wert.
        assert_eq!(valuator(&[0b101], &[v(10), v(300)], 2), Some(300.0));
        assert_eq!(valuator(&[0b011], &[v(10), v(20)], 2), None);
    }
}
