//! Zweite Spalte: Seiten des aktiven Abschnitts (`PageList.tsx`).

use super::rail::{inline_rename, menu_item, menu_sep, reorder, PnMenu};
use super::state::State;
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, Align2, Rect, Sense, Ui};

pub const HEADER_H: f32 = 59.0;
const ROW_H: f32 = 61.0;

#[derive(Default)]
pub struct PageList {
    renaming: Option<(String, String)>,
    scroll: f32,
    thumbs: super::thumbs::Thumbs,
    dnd: super::dnd::Dnd,
}

/// Heute: Uhrzeit, sonst Tag.Monat (wie `toLocale…('de-CH')`).
pub fn format_date(ms: f64) -> String {
    use chrono::TimeZone;
    let Some(d) = chrono::Local.timestamp_millis_opt(ms as i64).single() else { return String::new() };
    let today = chrono::Local::now();
    if d.date_naive() == today.date_naive() {
        d.format("%H:%M").to_string()
    } else {
        d.format("%d.%m.").to_string()
    }
}

enum Action {
    Open(String),
    Add,
    Rename(String, String),
    Trash(String, String),
    Reorder(String, String),
    ExportPdf(String, String),
}

impl PageList {
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, rect: Rect, collapse: &mut bool) {
        let p = env.pal.clone();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.surface);
        let section = st.active_section.as_ref().and_then(|s| st.tree.find_section(s)).cloned();

        // Kopf
        let head = Rect::from_min_size(rect.min, egui::vec2(rect.width(), HEADER_H));
        text_spaced(ui, &painter, pos2(head.left() + 12.0, head.top() + 17.0), Align2::LEFT_CENTER, "SEITEN", theme::bold(10.5), p.dim, 0.1);
        let title = section.as_ref().map(|s| s.name.as_str()).unwrap_or("—");
        let g = galley_elided(ui, title, egui::FontId::new(15.0, egui::FontFamily::Name(theme::BOLD.into())), p.text, head.width() - 60.0);
        put(&painter, g, pos2(head.left() + 12.0, head.top() + 37.0), Align2::LEFT_CENTER);
        let cb = Rect::from_center_size(pos2(head.right() - 24.0, head.center().y), egui::vec2(24.0, 24.0));
        let cresp = hit(ui, cb, "pages-collapse").tip("Seiten einklappen");
        if cresp.hovered() {
            painter.rect_filled(cb, 0.0, p.hover_strong);
        }
        double_chevron(&painter, cb.center(), true, if cresp.hovered() { p.text } else { p.dim });
        if cresp.clicked() {
            *collapse = true;
        }
        hline(&painter, rect.left(), rect.right(), head.bottom() - 1.0, 1.0, p.divider);

        let Some(section) = section else {
            text(ui, &painter, pos2(rect.left() + 12.0, head.bottom() + 14.0), Align2::LEFT_TOP, "Kein Abschnitt ausgewählt.", theme::body(13.0), p.dim);
            return;
        };

        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - super::rail::FOOTER_H), rect.max);
        hline(&painter, rect.left(), rect.right(), foot.top(), 1.0, p.divider);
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

        if section.pages.is_empty() {
            text(ui, &lp, pos2(list.left() + 12.0, list.top() + 14.0), Align2::LEFT_TOP, "Noch keine Seite in diesem Abschnitt.", theme::body(13.0), p.dim);
        }
        let content_h = section.pages.len() as f32 * ROW_H;
        let max_scroll = (content_h - list.height()).max(0.0);
        if ui.rect_contains_pointer(list) {
            let d = ui.input(|i| i.smooth_scroll_delta.y);
            self.scroll = (self.scroll - d).clamp(0.0, max_scroll);
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        let released = ui.input(|i| i.pointer.any_released());
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut y = list.top() - self.scroll;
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
        if st.just_created_page.is_some() && self.renaming.as_ref().map(|r| Some(&r.0) != st.just_created_page.as_ref()).unwrap_or(true) {
            let f = st.just_created_page.clone().unwrap();
            if let Some(pg) = section.pages.iter().find(|pg| pg.file == f) {
                self.renaming = Some((f, pg.title.clone()));
            }
        }
        for pg in &section.pages {
            let row = Rect::from_min_max(pos2(list.left(), y), pos2(list.right(), y + ROW_H - 1.0));
            self.dnd.record(&section.path, &pg.file, y, ROW_H);
            y += ROW_H;
            // Beim Ziehen rücken die anderen Seiten zur Seite; die gezogene hinterlässt eine Lücke.
            let shift = if ui.rect_contains_pointer(list) || self.dnd.drag.is_none() { self.dnd.shift(ui.ctx(), &section.path, &pg.file, pointer) } else { self.dnd.shift(ui.ctx(), &section.path, &pg.file, None) };
            let row = row.translate(egui::vec2(0.0, shift));
            let lp = if self.dnd.is_dragging(&pg.file) { &invisible } else { &lp };
            let vis = row.intersect(list);
            if vis.height() <= 0.0 {
                continue;
            }
            let current = st.current_file.as_deref() == Some(pg.file.as_str());
            let resp = ui.interact(vis, ui.scope_id().with(("page", &pg.file)), Sense::click_and_drag());
            if current {
                lp.rect_filled(row, 0.0, p.accent_tint);
                lp.rect_filled(Rect::from_min_max(row.min, pos2(row.left() + 3.0, row.bottom())), 0.0, p.accent);
            } else if resp.hovered() {
                lp.rect_filled(row, 0.0, p.hover);
            }
            hline(lp, row.left(), row.right(), row.bottom(), 1.0, p.divider_soft);
            let renaming = self.renaming.as_ref().map(|r| r.0 == pg.file).unwrap_or(false);
            if renaming {
                let r = Rect::from_min_max(pos2(row.left() + 8.0, row.center().y - 13.0), pos2(row.right() - 8.0, row.center().y + 13.0));
                let (_, buf) = self.renaming.as_mut().unwrap();
                if let Some(res) = inline_rename(ui, r, buf, &pg.file, theme::bold(13.5)) {
                    if let Some(n) = res {
                        actions.push(Action::Rename(pg.file.clone(), n));
                    }
                    if st.just_created_page.as_deref() == Some(pg.file.as_str()) {
                        st.just_created_page = None;
                    }
                    self.renaming = None;
                }
            } else {
                let color = if current { p.accent700 } else { p.text };
                // Vorschau rechts (nur wenn die Spalte breit genug ist).
                let show_thumb = row.width() >= 190.0;
                if show_thumb {
                    let tr = Rect::from_min_size(pos2(row.right() - 12.0 - super::thumbs::W, row.center().y - super::thumbs::H / 2.0), egui::vec2(super::thumbs::W, super::thumbs::H));
                    lp.rect_filled(tr, 0.0, p.paper);
                    if let Some(t) = self.thumbs.get(ui.ctx(), &st.vault, &pg.file, pg.modified, st.dark) {
                        lp.image(t.id(), tr, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    rect_stroke_inside(&lp, tr, 1.0, p.divider_soft);
                }
                let title_w = row.width() - 24.0 - if show_thumb { super::thumbs::W + 10.0 } else { 0.0 };
                let g = galley_elided(ui, &pg.title, theme::bold(13.5), color, title_w);
                let tr = put(&lp, g, pos2(row.left() + 12.0, row.top() + 10.0), Align2::LEFT_TOP);
                text(ui, &lp, pos2(row.left() + 12.0, tr.bottom() + 5.0), Align2::LEFT_TOP, &format_date(pg.modified), theme::body(11.0), p.dim);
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
            let resp = resp.tip(format!("„{}“. Rechtsklick für Umbenennen und Papierkorb", pg.title));
            resp.pn_menu(&p, Some(&pg.title), |ui| {
                if menu_item(ui, "Umbenennen", false, &p) {
                    self.renaming = Some((pg.file.clone(), pg.title.clone()));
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
        if pane_add(ui, &mut env.icons, &p, add, "Seite", "page-add").clicked() {
            actions.push(Action::Add);
        }

        for a in actions {
            match a {
                Action::Open(f) => {
                    if let Err(e) = st.open_page(&f) {
                        st.set_notice(&format!("Seite konnte nicht geöffnet werden: {e}"), None);
                    }
                }
                Action::Add => {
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
                Action::ExportPdf(file, title) => env.export_pdf = Some(super::export_pdf::Scope::Page { file, title }),
            }
        }
    }
}
