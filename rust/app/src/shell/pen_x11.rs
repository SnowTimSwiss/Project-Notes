//! Stift unter X11 (Platzhalter, wird in einem eigenen Schritt mit XInput2 gefüllt).

use super::PenEvent;

pub struct X11Pen;

impl X11Pen {
    pub fn attach(_w: &dyn winit::window::Window) -> Option<X11Pen> {
        None
    }
    pub fn poll(&mut self, _ppp: f32, _t: f64) -> Vec<PenEvent> {
        Vec::new()
    }
    pub fn has_pending(&self) -> bool {
        false
    }
    pub fn active(&self) -> bool {
        false
    }
}
