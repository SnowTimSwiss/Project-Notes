//! Zweite Spalte: Seiten des aktiven Abschnitts (`PageList.tsx`).

use super::rail::{inline_rename, menu_item, menu_sep, reorder, PnMenu};
use super::state::State;
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, Align2, Rect, Sense, Ui};

pub const HEADER_H: f32 = 58.0;
fn row_h() -> f32 {
    if super::compact::touch() { 48.0 } else { 36.0 }
}

#[derive(Default)]
pub struct PageList {
    renaming: Option<(String, String)>,
    scroll: f32,
    dnd: super::dnd::Dnd,
}

enum Action {
    Open(String),
    Add,
    Rename(String, String),
    Trash(String, String),
    Reorder(String, String),
    ExportPdf(String, String),
    History(String, String),
}

impl PageList {
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, collapse: &mut bool) {
        let p = env.pal.clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::list_bg(&p));
        let section = st.active_section.as_ref().and_then(|s| st.tree.find_section(s)).cloned();

        // Kopf
        let head = Rect::from_min_size(rect.min, egui::vec2(rect.width(), HEADER_H));
        // Kopf: oben der Weg dorthin, darunter Farbpunkt, Abschnitt und Anzahl Seiten
        let title = section.as_ref().map(|s| s.name.clone()).unwrap_or_else(|| crate::i18n::tr("Seiten").into_owned());
        let color = section.as_ref().and_then(|s| super::rail::section_color(st, &s.path)).unwrap_or(p.accent);
        let count = section.as_ref().map(|s| s.pages.len()).unwrap_or(0);
        let count_s = if section.is_some() { format!("{count} {}", if count == 1 { "Seite" } else { "Seiten" }) } else { String::new() };
        let cw = text_width(ui, &count_s, theme::body(12.0));
        let parts: Vec<&str> = section.as_ref().map(|s| s.path.split('/').collect()).unwrap_or_default();
        let trail = if parts.len() > 2 { parts[1..parts.len() - 1].join("  ›  ") } else { String::new() };
        let line = head.top() + if trail.is_empty() { head.height() / 2.0 } else { 38.0 };
        if !trail.is_empty() {
            let g = galley_elided_raw(ui, &trail, theme::body(11.5), p.dim, head.width() - 60.0);
            put(&painter, g, pos2(head.left() + 16.0, head.top() + 17.0), Align2::LEFT_CENTER);
        }
        let mut tx = head.left() + 16.0;
        if section.is_some() {
            painter.circle_filled(pos2(tx + 4.0, line), 4.5, color);
            tx += 17.0;
        }
        let g = galley_elided_raw(ui, &title, theme::semibold(15.0), p.text, head.right() - 16.0 - cw - 10.0 - tx);
        put(&painter, g, pos2(tx, line), Align2::LEFT_CENTER);
        text(ui, &painter, pos2(head.right() - 14.0, line), Align2::RIGHT_CENTER, &count_s, theme::body(12.0), p.dim);
        if !env.compact {
            let chevron_y = if trail.is_empty() { head.center().y - 14.0 } else { head.top() + 17.0 };
            let cb = Rect::from_center_size(pos2(head.right() - 22.0, chevron_y), egui::vec2(24.0, 22.0));
            let cresp = hit(ui, cb, "pages-collapse").tip("Seiten einklappen");
            if cresp.hovered() {
                painter.rect_filled(cb, 6.0, p.hover_strong);
            }
            double_chevron(&painter, cb.center(), true, if cresp.hovered() { p.text } else { p.dim });
            if cresp.clicked() {
                *collapse = true;
            }
        }
        hline(&painter, rect.left(), rect.right(), head.bottom() - 1.0, 1.0, p.divider_soft);

        let Some(section) = section else {
            text(ui, &painter, pos2(rect.left() + 12.0, head.bottom() + 14.0), Align2::LEFT_TOP, "Kein Abschnitt ausgewählt.", theme::body(13.0), p.dim);
            return;
        };

        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - super::rail::FOOTER_H), rect.max);
        let list = Rect::from_min_max(pos2(rect.left(), head.bottom()), pos2(rect.right(), foot.top()));
        let lp = ui.painter_at(list);
        let mut actions = Vec::new();
        let bg = ui.interact(list, ui.scope_id().with("page-list-bg"), Sense::click());
        bg.pn_menu(&p, None, |ui| {
            if menu_item(ui, "Neue Seite", false, &p) {
                actions.push(Action::Add);
                ui.close();
            }
        });

        if st.is_locked(&section.path) {
            super::rail::padlock(&lp, pos2(list.center().x, list.top() + 40.0), true, p.dim);
            text(ui, &lp, pos2(list.center().x, list.top() + 66.0), Align2::CENTER_CENTER, "Dieser Abschnitt ist gesperrt.", theme::body(13.0), p.dim);
            let g = galley(ui, "Entsperren …", theme::semibold(13.0), p.on_btn());
            let button = Rect::from_center_size(pos2(list.center().x, list.top() + 100.0), egui::vec2(g.size().x + 28.0, 30.0));
            let resp = hit(ui, button, "pages-unlock");
            lp.rect_filled(button, theme::R_MD, p.btn_fill(resp.hovered()));
            put(&lp, g, button.center(), Align2::CENTER_CENTER);
            if resp.clicked() {
                env.lock = Some(super::lockdialog::LockDialog::new(super::lockdialog::Mode::Unlock, &section.path));
            }
            return;
        }
        if section.pages.is_empty() {
            text(ui, &lp, pos2(list.left() + 12.0, list.top() + 14.0), Align2::LEFT_TOP, "Noch keine Seite in diesem Abschnitt.", theme::body(13.0), p.dim);
        }
        let content_h = section.pages.len() as f32 * row_h() + 12.0;
        let max_scroll = (content_h - list.height()).max(0.0);
        if ui.rect_contains_pointer(list) {
            let d = ui.input(|i| i.smooth_scroll_delta.y);
            self.scroll = (self.scroll - d).clamp(0.0, max_scroll);
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        let released = ui.input(|i| i.pointer.any_released());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut y = list.top() + 6.0 - self.scroll;
        self.dnd.begin_frame();
        if env.drag_page.is_none() {
            self.dnd.drag = None;
        }
        // Wo die gezogene Seite landen würde (vor dem Zeichnen, aus der Lage des vorigen Bilds).
        let drop_at = if ui.rect_contains_pointer(list) { self.dnd.target(&section.path, pointer) } else { None };
        let invisible = {
            let mut lp = lp.clone();
            lp.set_invisible();
            lp
        };
        let slot = lp.add(egui::Shape::Noop);
        let mut selected = None;
        for pg in &section.pages {
            let row = Rect::from_min_max(pos2(list.left() + 8.0, y + 1.0), pos2(list.right() - 8.0, y + row_h() - 1.0));
            self.dnd.record(&section.path, &pg.file, y, row_h());
            y += row_h();
            // Beim Ziehen rücken die anderen Seiten zur Seite; die gezogene hinterlässt eine Lücke.
            let shift = if ui.rect_contains_pointer(list) || self.dnd.drag.is_none() { self.dnd.shift(ui.ctx(), &section.path, &pg.file, pointer) } else { self.dnd.shift(ui.ctx(), &section.path, &pg.file, None) };
            let row = row.translate(egui::vec2(0.0, shift));
            let lp = if self.dnd.is_dragging(&pg.file) { &invisible } else { &lp };
            let vis = row.intersect(list);
            if vis.height() <= 0.0 {
                continue;
            }
            let current = st.shown_file() == Some(pg.file.as_str());
            let resp = ui.interact(vis, ui.scope_id().with(("page", &pg.file)), Sense::click_and_drag());
            let hover = fade(ui.ctx(), resp.id.with("hover"), resp.hovered() && !current);
            if hover > 0.0 {
                lp.rect_filled(row, theme::R_MD, p.hover_strong.gamma_multiply(hover));
            }
            if current && !self.dnd.is_dragging(&pg.file) {
                selected = Some(row);
            }
            let renaming = self.renaming.as_ref().map(|r| r.0 == pg.file).unwrap_or(false);
            if renaming {
                let r = Rect::from_min_max(pos2(row.left() + 10.0, row.center().y - 13.0), pos2(row.right() - 4.0, row.center().y + 13.0));
                let (_, buf) = self.renaming.as_mut().unwrap();
                if let Some(res) = inline_rename(ui, r, buf, &pg.file, theme::body(13.5)) {
                    if let Some(n) = res {
                        actions.push(Action::Rename(pg.file.clone(), n));
                    }
                    self.renaming = None;
                }
            } else {
                let font = if current { theme::semibold(13.5) } else { theme::body(13.5) };
                let g = galley_elided_raw(ui, &pg.title, font, p.text, row.width() - 28.0);
                put(&lp, g, pos2(row.left() + 16.0, row.center().y), Align2::LEFT_CENTER);
            }
            if resp.drag_started() && !renaming {
                env.drag_page = Some(pg.file.clone());
                self.dnd.start(&section.path, &pg.file, &pg.title, row, ui.input(|i| i.pointer.press_origin()));
            }
            if resp.clicked() && !renaming {
                actions.push(Action::Open(pg.file.clone()));
            }
            if resp.double_clicked() {
                self.renaming = Some((pg.file.clone(), pg.title.clone()));
            }
            let resp = resp.tip(format!("„{}“ · geändert {} · Rechtsklick für weitere Aktionen", pg.title, super::history::when(pg.modified as i64)));
            resp.pn_menu(&p, Some(&pg.title), |ui| {
                if menu_item(ui, "Umbenennen", false, &p) {
                    self.renaming = Some((pg.file.clone(), pg.title.clone()));
                    ui.close();
                }
                if menu_item(ui, "Versionsverlauf …", false, &p) {
                    actions.push(Action::History(pg.file.clone(), pg.title.clone()));
                    ui.close();
                }
                if menu_item(ui, "Als PDF exportieren …", false, &p) {
                    actions.push(Action::ExportPdf(pg.file.clone(), pg.title.clone()));
                    ui.close();
                }
                menu_sep(ui, &p);
                if menu_item(ui, "In den Papierkorb", true, &p) {
                    actions.push(Action::Trash(pg.file.clone(), pg.title.clone()));
                    ui.close();
                }
            });
        }
        if let Some(r) = selected {
            // Nur innerhalb desselben Abschnitts gleiten.
            let origin = list.top() - self.scroll;
            let top = glide(ui.ctx(), egui::Id::unique(("pages-sel", &section.path)), r.top() - origin);
            let r = Rect::from_min_size(pos2(r.left(), origin + top), r.size());
            lp.set(slot, selection_pill(&p, r, color));
        }
        if released {
            if let (Some(from), Some((fi, ti))) = (env.drag_page.clone(), drop_at) {
                if fi != ti && self.dnd.is_dragging(&from) {
                    if let Some(target) = section.pages.get(ti) {
                        actions.push(Action::Reorder(from, target.file.clone()));
                        env.drag_page = None;
                        self.dnd.dropped();
                    }
                }
            }
            // Zug ausserhalb jeder Ablagestelle: verwerfen (nach der Abschnittsliste, die zuerst dran war).
            env.drag_page_release = true;
        }
        if env.drag_page.is_some() && !released {
            self.dnd.paint_ghost(ui.ctx(), &p);
        }

        let add = Rect::from_min_max(pos2(foot.left() + 12.0, foot.top() + 9.0), pos2(foot.right() - 12.0, foot.bottom() - 8.0));
        if pane_add(ui, &mut env.icons, &p, add, "Neue Seite", "page-add").clicked() {
            actions.push(Action::Add);
        }

        st.prefetch(&section.path, section.pages.iter().map(|p| p.file.clone()));

        for a in actions {
            match a {
                Action::Open(f) => {
                    env.activated = Some(super::compact::Activated::Page);
                    st.open_page_fast(&f)
                }
                Action::Add => {
                    env.activated = Some(super::compact::Activated::Page);
                    let order: Vec<String> = section.pages.iter().map(|p| p.file.clone()).collect();
                    let at = st.current_file.as_ref().and_then(|c| order.iter().position(|f| f == c));
                    if let Some(file) = st.vault.create_page(&section.path, "Neue Seite").ok() {
                        if let Some(at) = at {
                            let mut o = order.clone();
                            o.insert(at + 1, file.clone());
                            let names: Vec<String> = o.iter().map(|f| f.rsplit('/').next().unwrap_or(f).to_string()).collect();
                            let _ = st.vault.set_order(&section.path, &names);
                        }
                        st.refresh_tree();
                        let _ = st.open_page(&file);
                        st.just_created_page = Some(file);
                    }
                }
                Action::Rename(f, n) => {
                    st.rename(&f, &n);
                }
                Action::Trash(f, title) => {
                    env.confirm = Some(super::Confirm {
                        text: format!("„{title}“ in den Papierkorb verschieben?"),
                        ok: "In den Papierkorb".into(),
                        action: Box::new(move |st: &mut State| st.trash(&f)),
                    });
                }
                Action::Reorder(from, target) => {
                    let sibs: Vec<String> = section.pages.iter().map(|p| p.file.clone()).collect();
                    st.set_order(&section.path, reorder(&sibs, &from, &target));
                }
                Action::History(file, title) => env.show_history = Some((file, title)),
                Action::ExportPdf(file, title) => env.export_pdf = Some(super::export_pdf::Scope::Page { file, title }),
            }
        }
    }
}
