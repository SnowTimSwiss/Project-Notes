//! Passwortschutz eines Abschnitts: einrichten, entsperren, aufheben.

use super::state::State;
use super::theme::{self, Palette};
use super::widgets;
use egui::{pos2, vec2, Align2, Color32, Key, Ui};
use std::sync::mpsc::{Receiver, TryRecvError};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Protect,
    Unlock,
    Unprotect,
}

pub struct LockDialog {
    mode: Mode,
    path: String,
    name: String,
    password: String,
    repeat: String,
    error: Option<String>,
    /// Argon2 und das Umschlüsseln laufen im Hintergrund.
    job: Option<Receiver<Result<bool, String>>>,
    focus: bool,
    /// Die offene Seite, die fürs Umschlüsseln geschlossen wurde.
    reopen: Option<String>,
}

/// Was an der Eingabe noch fehlt.
fn problem(mode: Mode, password: &str, repeat: &str) -> Option<&'static str> {
    if password.is_empty() {
        return Some("Bitte ein Passwort eingeben.");
    }
    (mode == Mode::Protect && password != repeat).then_some("Die Passwörter sind nicht gleich.")
}

impl LockDialog {
    pub fn new(mode: Mode, path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        LockDialog { mode, path: path.to_string(), name, password: String::new(), repeat: String::new(), error: None, job: None, focus: true, reopen: None }
    }

    fn start(&mut self, st: &mut State, ctx: &egui::Context) {
        if let Some(p) = problem(self.mode, &self.password, &self.repeat) {
            self.error = Some(p.into());
            return;
        }
        // Währenddessen darf nichts mehr in den Abschnitt schreiben.
        if self.mode != Mode::Unlock {
            self.reopen = st.current_file.clone().filter(|f| f.starts_with(&format!("{}/", self.path))).or(self.reopen.take());
            st.leave_section(&self.path);
        }
        let (vault, mode, path, password, ctx) = (st.vault.shared(), self.mode, self.path.clone(), self.password.clone(), ctx.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = match mode {
                Mode::Protect => vault.protect_section(&path, &password).map(|_| true),
                Mode::Unlock => vault.unlock_section(&path, &password),
                Mode::Unprotect => vault.unprotect_section(&path, &password),
            };
            let _ = tx.send(res.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.error = None;
    }

    /// `false`, sobald der Dialog zu ist.
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, p: &Palette) -> bool {
        match self.job.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(Ok(true))) => {
                st.lock_changed(self.mode);
                if let Some(file) = self.reopen.take() {
                    st.reopen_rewritten(&file);
                }
                return false;
            }
            Some(Ok(Ok(false))) => {
                self.error = Some("Das Passwort stimmt nicht.".into());
                self.password.clear();
                self.focus = true;
                self.job = None;
            }
            Some(Ok(Err(e))) => {
                self.error = Some(e);
                self.job = None;
                st.refresh_tree();
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.error = Some("Das hat nicht geklappt.".into());
                self.job = None;
            }
            _ => {}
        }
        let busy = self.job.is_some();
        let screen = ui.ctx().content_rect();
        let dark = st.dark;
        let (title, note, ok) = match self.mode {
            Mode::Protect => (
                format!("„{}“ mit Passwort schützen", self.name),
                "Der Inhalt wird verschlüsselt. Seitentitel und Ordnernamen bleiben lesbar. Ohne das Passwort ist alles verloren, es gibt keine Wiederherstellung. Ältere Fassungen im Papierkorb, in Sicherungen oder in der Cloud bleiben unverschlüsselt.",
                "Schützen",
            ),
            Mode::Unlock => (format!("„{}“ entsperren", self.name), "", "Entsperren"),
            Mode::Unprotect => (format!("Passwortschutz von „{}“ aufheben", self.name), "Der Inhalt wird wieder unverschlüsselt gespeichert.", "Schutz aufheben"),
        };
        let mut close = false;
        let mut submit = false;
        egui::Area::new(egui::Id::unique("lock-shade")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            let (bg, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(bg, 0.0, if dark { Color32::from_black_alpha(140) } else { Color32::from_rgba_unmultiplied(32, 30, 29, 56) });
        });
        let w = 420f32.min(screen.width() * 0.92);
        egui::Area::new(egui::Id::unique("lock-dialog")).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ui.ctx(), |ui| {
            let frame = egui::Frame::new().fill(p.paper).corner_radius(theme::R_LG).stroke((1.0, p.divider_soft)).inner_margin(20);
            frame.show(ui, |ui| {
                ui.set_width(w - 40.0);
                ui.add(egui::Label::new(egui::RichText::new(title).font(theme::semibold(15.0)).color(p.text)).wrap());
                if !note.is_empty() {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tr(note)).font(theme::body(12.5)).color(p.dim)).wrap());
                }
                ui.add_space(10.0);
                let field = |ui: &mut Ui, text: &mut String, hint: &str, id: &str| {
                    let edit = egui::TextEdit::singleline(text).id(egui::Id::unique(id)).password(true).hint_text(crate::i18n::tr(hint).into_owned()).desired_width(f32::INFINITY);
                    ui.add_enabled(!busy, edit)
                };
                let first = field(ui, &mut self.password, "Passwort", "lock-pw");
                if self.focus && !busy {
                    first.request_focus();
                    self.focus = false;
                }
                if self.mode == Mode::Protect {
                    ui.add_space(6.0);
                    field(ui, &mut self.repeat, "Passwort wiederholen", "lock-pw2");
                }
                if let Some(e) = &self.error {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(egui::RichText::new(crate::i18n::tr(e)).font(theme::body(12.5)).color(p.accent)).wrap());
                }
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok = if busy { "Einen Moment …" } else { ok };
                    let ok_g = widgets::galley(ui, ok, theme::semibold(13.0), p.on_btn());
                    let (ok_r, ok_resp) = ui.allocate_exact_size(vec2(ok_g.size().x + 28.0, 30.0), egui::Sense::click());
                    ui.painter().rect_filled(ok_r, theme::R_MD, p.btn_fill(ok_resp.hovered()));
                    widgets::put(ui.painter(), ok_g, pos2(ok_r.center().x, ok_r.center().y), Align2::CENTER_CENTER);
                    let c_g = widgets::galley(ui, "Abbrechen", theme::semibold(13.0), p.text);
                    let (c_r, c_resp) = ui.allocate_exact_size(vec2(c_g.size().x + 28.0, 30.0), egui::Sense::click());
                    if c_resp.hovered() {
                        ui.painter().rect_filled(c_r, theme::R_MD, p.hover);
                    }
                    ui.painter().rect_stroke(c_r, theme::R_MD, (1.0, p.control()), egui::StrokeKind::Inside);
                    widgets::put(ui.painter(), c_g, c_r.center(), Align2::CENTER_CENTER);
                    submit |= ok_resp.clicked();
                    close |= c_resp.clicked();
                });
            });
        });
        // Ein laufender Vorgang lässt sich nicht abbrechen.
        if !busy {
            if submit || ui.input(|i| i.key_pressed(Key::Enter)) {
                self.start(st, ui.ctx());
            }
            if close || ui.input(|i| i.key_pressed(Key::Escape)) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_must_be_entered_and_repeated() {
        assert!(problem(Mode::Protect, "", "").is_some());
        assert!(problem(Mode::Protect, "a", "b").is_some());
        assert_eq!(problem(Mode::Protect, "a", "a"), None);
        assert_eq!(problem(Mode::Unlock, "a", ""), None);
    }
}
