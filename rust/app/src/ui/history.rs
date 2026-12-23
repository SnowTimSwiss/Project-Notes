//! Dialog „Versionsverlauf“: frühere Stände einer Seite ansehen (als Kopie) oder wiederherstellen.

use super::state::State;
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, vec2, Align2, Color32, Key, Rect, Sense, Ui};
use pn_core::history::VersionInfo;

pub struct HistoryDialog {
    file: String,
    title: String,
    versions: Vec<VersionInfo>,
    /// Für diesen Ordner eingeschaltet?
    enabled: bool,
}

/// „Heute, 14:05“, „Gestern, 09:10“ oder „3.12.2026, 18:00“.
pub fn when(ms: i64) -> String {
    use chrono::TimeZone;
    let Some(d) = chrono::Local.timestamp_millis_opt(ms).single() else { return String::new() };
    let today = chrono::Local::now().date_naive();
    let de = crate::i18n::lang() == crate::i18n::Lang::De;
    let day = if d.date_naive() == today {
        crate::i18n::tr("Heute").into_owned()
    } else if Some(d.date_naive()) == today.pred_opt() {
        crate::i18n::tr("Gestern").into_owned()
    } else {
        d.format(if de { "%-d.%-m.%Y" } else { "%m/%d/%Y" }).to_string()
    };
    format!("{day}, {}", if de { d.format("%H:%M").to_string() } else { d.format("%I:%M %p").to_string() })
}

fn details(v: &VersionInfo) -> String {
    let n = |n: usize, one: &str, many: &str| format!("{n} {}", crate::i18n::tr(if n == 1 { one } else { many }));
    let mut parts = vec![n(v.elements, "Element", "Elemente")];
    if v.strokes > 0 {
        parts.push(n(v.strokes, "Strich", "Striche"));
    }
    if !v.snippet.is_empty() {
        parts.push(v.snippet.clone());
    }
    parts.join(" · ")
}

impl HistoryDialog {
    pub fn open(st: &mut State, file: String, title: String) -> HistoryDialog {
        if st.current_file.as_deref() == Some(file.as_str()) {
            st.save();
        }
        let versions = st.vault.versions(&file);
        let enabled = st.vault.history_enabled(&file);
        HistoryDialog { file, title, versions, enabled }
    }

    /// `false`, sobald der Dialog geschlossen werden soll.
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &Env) -> bool {
        let p = env.pal.clone();
        let screen = ui.ctx().content_rect();
        let dark = st.dark;
        let mut open = true;
        let mut restore = None;
        let mut copy = None;
        egui::Area::new(egui::Id::unique("history-shade")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            let (bg, shade) = ui.allocate_exact_size(screen.size(), Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(bg, 0.0, if dark { Color32::from_black_alpha(140) } else { Color32::from_rgba_unmultiplied(32, 30, 29, 56) });
            let w = 560f32.min(screen.width() - 32.0);
            let h = 480f32.min(screen.height() - 64.0);
            let r = Rect::from_center_size(screen.center(), vec2(w, h));
            shadow_md(&painter, r, dark);
            painter.rect_filled(r, theme::R_LG, p.paper);
            painter.rect_stroke(r, theme::R_LG, egui::Stroke::new(1.0, p.divider), egui::StrokeKind::Inside);
            if shade.clicked() && shade.interact_pointer_pos().map(|pt| !r.contains(pt)).unwrap_or(false) {
                open = false;
            }
            let head = galley_elided(ui, &format!("Versionsverlauf · {}", self.title), theme::semibold(16.0), p.text, w - 80.0);
            put(&painter, head, pos2(r.left() + 20.0, r.top() + 28.0), Align2::LEFT_CENTER);
            let close = Rect::from_center_size(pos2(r.right() - 26.0, r.top() + 28.0), vec2(28.0, 28.0));
            let cr = hit(ui, close, "history-close").on_hover_cursor(egui::CursorIcon::PointingHand);
            if cr.hovered() {
                painter.rect_filled(close, theme::R_SM, p.hover_strong);
            }
            text(ui, &painter, close.center(), Align2::CENTER_CENTER, "×", theme::body(18.0), p.text);
            if cr.clicked() {
                open = false;
            }
            hline(&painter, r.left(), r.right(), r.top() + 54.0, 1.0, p.divider_soft);

            let body = Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 58.0), pos2(r.right() - 8.0, r.bottom() - 8.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
            child.set_clip_rect(body);
            if self.versions.is_empty() {
                let t = if self.enabled {
                    "Noch keine früheren Versionen. Ab jetzt wird beim Bearbeiten automatisch etwa alle zehn Minuten eine gesichert."
                } else {
                    "Der Versionsverlauf ist für diesen Ordner ausgeschaltet. Einschalten kannst du ihn unter Datei › Speicherorte."
                };
                let g = galley_wrapped(&child, t, theme::body(13.0), p.dim, body.width() - 24.0);
                child.painter().galley(pos2(body.center().x, body.top() + 12.0), g, p.dim);
                return;
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for v in &self.versions {
                    // Schmal: die Knöpfe unter die Angaben.
                    let narrow = ui.available_width() < 420.0;
                    let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if narrow { 92.0 } else { 52.0 }), Sense::hover());
                    if resp.hovered() || ui.rect_contains_pointer(row) {
                        ui.painter().rect_filled(row, theme::R_MD, p.hover);
                    }
                    let top = if narrow { row.bottom() - 40.0 } else { row.center().y - 14.0 };
                    let restore_r = Rect::from_min_size(pos2(row.right() - 122.0, top), vec2(112.0, 28.0));
                    let copy_r = Rect::from_min_size(pos2(restore_r.left() - 118.0, top), vec2(112.0, 28.0));
                    let max_w = if narrow { row.width() } else { copy_r.left() - row.left() } - 24.0;
                    let g = galley_raw(ui, &when(v.at), theme::semibold(13.5), p.text);
                    put(ui.painter(), g, pos2(row.left() + 12.0, row.top() + 9.0), Align2::LEFT_TOP);
                    let g = galley_elided_raw(ui, &details(v), theme::body(12.0), p.dim, max_w);
                    put(ui.painter(), g, pos2(row.left() + 12.0, row.top() + 29.0), Align2::LEFT_TOP);
                    for (br, label, id) in [(copy_r, "Als Kopie öffnen", "copy"), (restore_r, "Wiederherstellen", "restore")] {
                        let resp = ui.interact(br, ui.scope_id().with((id, &v.file)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(br, theme::R_SM, if resp.hovered() { p.hover_strong } else { p.paper });
                        ui.painter().rect_stroke(br, theme::R_SM, egui::Stroke::new(1.0, p.divider), egui::StrokeKind::Inside);
                        text(ui, ui.painter(), br.center(), Align2::CENTER_CENTER, label, theme::body(12.0), p.text);
                        if resp.clicked() {
                            if id == "copy" {
                                copy = Some((v.file.clone(), v.at));
                            } else {
                                restore = Some(v.file.clone());
                            }
                        }
                    }
                }
            });
        });
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            open = false;
        }
        if let Some(version) = restore {
            st.restore_version(&self.file, &version);
            open = false;
        }
        if let Some((version, at)) = copy {
            use chrono::TimeZone;
            let stamp = chrono::Local.timestamp_millis_opt(at).single().map(|d| d.format("%d.%m. %H.%M").to_string()).unwrap_or_default();
            let copy_title = crate::i18n::tr_fmt("{} (Stand {})", &[&self.title, &stamp]);
            st.copy_version(&self.file, &version, &copy_title);
            open = false;
        }
        open
    }
}
