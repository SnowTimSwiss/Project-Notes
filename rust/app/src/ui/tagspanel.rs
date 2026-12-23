//! Übersicht „Aufgaben und Tags“ (TagsPanel.tsx): alle getaggten Zeilen im Vault, nach Seite
//! gruppiert, mit Filter und Abhaken direkt in der Liste.

use super::ribbon::{tag_chip, TagDef, TAGS};
use super::state::State;
use super::theme;
use super::widgets::*;
use super::Env;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Ui};
use pn_core::tags::{list_tags, retag_on_disk, set_tag_at, TagEntry};
use std::sync::mpsc::{channel, Receiver};

const FILTERS: [(&str, &str); 6] = [("open", "Offene Aufgaben"), ("done", "Erledigt"), ("important", "Wichtig"), ("question", "Frage"), ("idea", "Idee"), ("definition", "Definition")];

fn matches(e: &TagEntry, filter: &str) -> bool {
    if filter == "open" {
        e.found.tag == "todo"
    } else {
        e.found.tag == filter
    }
}

fn tag_def(id: &str) -> Option<&'static TagDef> {
    TAGS.iter().find(|t| t.id == id)
}

pub struct TagsPanel {
    entries: Option<Vec<TagEntry>>,
    loading: Option<Receiver<Vec<TagEntry>>>,
    filter: &'static str,
    only_notebook: bool,
    error: Option<String>,
    was_open: bool,
}

impl Default for TagsPanel {
    fn default() -> Self {
        TagsPanel { entries: None, loading: None, filter: "open", only_notebook: false, error: None, was_open: false }
    }
}

impl TagsPanel {
    pub fn forget(&mut self) {
        self.entries = None;
        self.loading = None;
        self.was_open = false;
    }

    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        if !st.tags_open {
            self.was_open = false;
            return;
        }
        if !self.was_open {
            self.was_open = true;
            self.entries = None;
            self.error = None;
            st.editing_id = None;
            st.save();
            let (tx, rx) = channel();
            let vault = st.vault.reader();
            let tree = st.tree.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let _ = tx.send(list_tags(&vault, &tree));
                ctx.request_repaint();
            });
            self.loading = Some(rx);
        }
        if let Some(rx) = &self.loading {
            if let Ok(list) = rx.try_recv() {
                self.entries = Some(list);
                self.loading = None;
            }
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            st.tags_open = false;
            return;
        }

        let p = env.pal.clone();
        let screen = ui.ctx().content_rect();
        let active_nb = st.active_notebook.clone();
        let entries = self.entries.clone().unwrap_or_default();
        let scoped: Vec<&TagEntry> = entries.iter().filter(|e| !self.only_notebook || Some(&e.notebook_path) == active_nb.as_ref()).collect();
        let shown: Vec<&TagEntry> = scoped.iter().copied().filter(|e| matches(e, self.filter)).collect();
        let mut groups: Vec<Vec<&TagEntry>> = Vec::new();
        for e in &shown {
            match groups.iter_mut().find(|g| g[0].file == e.file) {
                Some(g) => g.push(e),
                None => groups.push(vec![e]),
            }
        }
        let mut close = false;
        let mut go: Option<String> = None;
        let mut toggle: Option<TagEntry> = None;

        egui::Area::new(egui::Id::unique("tagspanel")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            let (bg, bresp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(bg, 0.0, Color32::from_rgba_unmultiplied(20, 20, 20, 89));
            let w = 720.0f32.min(screen.width() * 0.94);
            let x = screen.center().x - w / 2.0;
            let top = screen.top() + screen.height() * 0.08;
            let max_h = screen.height() * 0.8;
            let head_h = 10.0 + 24.0 + 10.0 + 1.0;
            // Filterknöpfe umbrechen wie flex-wrap; „nur dieses Notizbuch“ steht rechts (margin-left: auto).
            let sw = text_width(ui, "nur dieses Notizbuch", theme::body(12.0)) + 18.0;
            let avail = w - 2.0 - 28.0;
            let mut chips: Vec<(f32, f32, f32)> = Vec::new(); // x, Zeile, Breite
            let (mut cx, mut row) = (0.0f32, 0.0f32);
            for (id, label) in FILTERS {
                let count = entries.iter().filter(|e| (!self.only_notebook || Some(&e.notebook_path) == active_nb.as_ref()) && matches(e, id)).count();
                let bw = 1.0 + 9.0 + 16.0 + 6.0 + text_width(ui, label, theme::body(12.0)) + 6.0 + text_width(ui, &count.to_string(), theme::body(12.0)) + 9.0 + 1.0;
                if cx > 0.0 && cx + bw > avail {
                    cx = 0.0;
                    row += 1.0;
                }
                chips.push((cx, row, bw));
                cx += bw + 6.0;
            }
            let (scope_x, scope_row) = if cx + sw > avail { (avail - sw, row + 1.0) } else { (avail - sw, row) };
            let rows_n = scope_row + 1.0;
            let filters_h = 8.0 + rows_n * 26.0 + (rows_n - 1.0) * 6.0 + 8.0 + 1.0;
            let hint_h = 1.0 + 6.0 + 16.5 + 6.0;
            // Listenhöhe aus dem Inhalt
            let text_w = w - 2.0 - 24.0 - 16.0 - 9.0 - 14.0;
            let mut content_h = 6.0 + 6.0;
            let mut layouts: Vec<Vec<std::sync::Arc<egui::Galley>>> = Vec::new();
            for g in &groups {
                content_h += 4.0 + 4.0 + 21.0 + 16.5 + 4.0 + 8.0;
                let mut ls = Vec::new();
                for e in g {
                    let t = if e.found.text.is_empty() { crate::i18n::tr("(leer)").into_owned() } else { e.found.text.clone() };
                    let gal = ui.fonts_mut(|f| f.layout(t, theme::body(14.0), p.text, text_w));
                    content_h += 3.0 + gal.size().y.max(21.0) + 3.0;
                    ls.push(gal);
                }
                layouts.push(ls);
            }
            let empty = groups.is_empty();
            if empty {
                content_h = 120.0;
            }
            let list_h = content_h.max(120.0).min(max_h - head_h - filters_h - hint_h - 2.0);
            let card = Rect::from_min_size(pos2(x, top), vec2(w, head_h + filters_h + list_h + hint_h + 2.0));
            if bresp.clicked() && !card.contains(bresp.interact_pointer_pos().unwrap_or_default()) {
                close = true;
            }
            let shadow = egui::epaint::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(64) };
            ui.painter().add(shadow.as_shape(card, 0));
            shadow_md(ui.painter(), card, st.dark);
            ui.painter().rect_filled(card, theme::R_LG, p.paper);
            ui.painter().rect_stroke(card, theme::R_LG, egui::Stroke::new(1.0, p.divider_soft), egui::StrokeKind::Inside);
            let inner = card.shrink(1.0);
            // Kopf
            text(ui, ui.painter(), pos2(inner.left() + 14.0, inner.top() + 10.0 + 12.0), Align2::LEFT_CENTER, "Aufgaben und Tags", theme::bold(16.0), p.text);
            let cb = Rect::from_center_size(pos2(inner.right() - 14.0 - 14.0, inner.top() + 22.0), vec2(28.0, 26.0));
            let cr = hit(ui, cb, "tags-close");
            if cr.hovered() {
                ui.painter().rect_filled(cb, 6.0, p.hover);
            }
            text(ui, ui.painter(), cb.center(), Align2::CENTER_CENTER, "✕", theme::body(12.0), p.text);
            if cr.tip("Schliessen (Esc)").clicked() {
                close = true;
            }
            hline(ui.painter(), inner.left(), inner.right(), inner.top() + head_h - 0.5, 1.0, p.divider);
            // Filter
            let fy0 = inner.top() + head_h + 8.0;
            for (fi, (id, label)) in FILTERS.into_iter().enumerate() {
                let (cx, crow, bw) = chips[fi];
                let fx = inner.left() + 14.0 + cx;
                let fy = fy0 + crow * 32.0;
                let def = tag_def(if id == "open" { "todo" } else { id });
                let count = scoped.iter().filter(|e| matches(e, id)).count();
                let br = Rect::from_min_size(pos2(fx, fy), vec2(bw, 26.0));
                let r = hit(ui, br, ("tagfilter", id));
                let active = self.filter == id;
                ui.painter().rect_filled(br, 14.0, if active { p.accent_tint } else { p.surface });
                if let Some(d) = def {
                    tag_chip(ui, ui.painter(), pos2(br.left() + 10.0 + 8.0, br.center().y), 16.0, d);
                }
                text(ui, ui.painter(), pos2(br.left() + 10.0 + 16.0 + 6.0, br.center().y), Align2::LEFT_CENTER, label, theme::body(12.0), p.text);
                text(ui, ui.painter(), pos2(br.right() - 10.0, br.center().y), Align2::RIGHT_CENTER, &count.to_string(), theme::body(12.0), p.dim);
                if r.clicked() {
                    self.filter = id;
                }
            }
            // „nur dieses Notizbuch“
            let sr = Rect::from_min_size(pos2(inner.left() + 14.0 + scope_x, fy0 + scope_row * 32.0), vec2(sw, 26.0));
            let enabled = active_nb.is_some();
            let srr = hit(ui, sr, "tags-scope");
            let boxr = Rect::from_center_size(pos2(sr.left() + 6.5, sr.center().y), vec2(13.0, 13.0));
            ui.painter().rect_filled(boxr, 2.0, if self.only_notebook { p.btn_fill(false) } else { p.paper });
            ui.painter().rect_stroke(boxr, 2.0, egui::Stroke::new(1.0, if self.only_notebook { p.accent } else { p.dim }), egui::StrokeKind::Inside);
            if self.only_notebook {
                text(ui, ui.painter(), boxr.center(), Align2::CENTER_CENTER, "✓", theme::bold(10.0), p.on_btn());
            }
            text(ui, ui.painter(), pos2(sr.left() + 18.0, sr.center().y), Align2::LEFT_CENTER, "nur dieses Notizbuch", theme::body(12.0), if enabled { p.dim } else { p.dim.gamma_multiply(0.5) });
            if enabled && srr.clicked() {
                self.only_notebook = !self.only_notebook;
            }
            hline(ui.painter(), inner.left(), inner.right(), inner.top() + head_h + filters_h - 0.5, 1.0, p.divider_soft);
            // Liste
            let list = Rect::from_min_size(pos2(inner.left(), inner.top() + head_h + filters_h), vec2(inner.width(), list_h));
            let msg = if let Some(e) = &self.error {
                Some(crate::i18n::tr(&format!("Die Tags konnten nicht gelesen werden: {e}")).into_owned())
            } else if self.entries.is_none() {
                Some(crate::i18n::tr("Wird gelesen …").into_owned())
            } else if empty {
                Some(crate::i18n::tr(if self.filter == "open" { "Keine offenen Aufgaben. Mit Strg+1 wird eine Zeile im Textblock zur Aufgabe." } else { "Nichts mit diesem Tag gefunden." }).into_owned())
            } else {
                None
            };
            if let Some(m) = msg {
                let g = ui.fonts_mut(|f| f.layout(m, theme::body(14.0), p.dim, list.width() - 32.0));
                let gw = g.size().x;
                ui.painter().galley(pos2(list.center().x - gw / 2.0, list.top() + 6.0 + 24.0), g, p.dim);
            } else {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
                egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(&mut child, |ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    for (gi, g) in groups.iter().enumerate() {
                        ui.add_space(4.0);
                        let (pr, presp) = ui.allocate_exact_size(vec2(list.width(), 4.0 + 21.0 + 16.5 + 4.0), Sense::click());
                        if presp.hovered() {
                            ui.painter().rect_filled(pr, 7.0, p.hover);
                        }
                        let tg = galley_elided_raw(ui, &g[0].title, theme::semibold(14.0), p.text, pr.width() - 28.0);
                        put(ui.painter(), tg, pos2(pr.left() + 14.0, pr.top() + 4.0 + 10.5), Align2::LEFT_CENTER);
                        let trail = galley_elided_raw(ui, &format!("{} / {}", g[0].notebook, g[0].section), theme::body(11.0), p.dim, pr.width() - 28.0);
                        put(ui.painter(), trail, pos2(pr.left() + 14.0, pr.top() + 4.0 + 21.0 + 8.25), Align2::LEFT_CENTER);
                        if presp.clicked() {
                            go = Some(g[0].file.clone());
                        }
                        for (ri, e) in g.iter().enumerate() {
                            let gal = layouts[gi][ri].clone();
                            let h = 3.0 + gal.size().y.max(21.0) + 3.0;
                            let (rr, rresp) = ui.allocate_exact_size(vec2(list.width(), h), Sense::click());
                            let chip_c = pos2(rr.left() + 24.0 + 8.0, rr.top() + 3.0 + 2.0 + 8.0);
                            let chip_r = Rect::from_center_size(chip_c, vec2(16.0, 16.0));
                            let is_todo = e.found.tag == "todo" || e.found.tag == "done";
                            let on_chip = is_todo && rresp.hover_pos().map(|hp| chip_r.expand(3.0).contains(hp)).unwrap_or(false);
                            if rresp.hovered() {
                                ui.painter().rect_filled(rr, 7.0, p.hover);
                            }
                            if let Some(d) = tag_def(&e.found.tag) {
                                if on_chip {
                                    ui.painter().rect_stroke(chip_r.expand(1.0), 5.0, egui::Stroke::new(2.0, d.color), egui::StrokeKind::Outside);
                                }
                                tag_chip(ui, ui.painter(), chip_c, 16.0, d);
                            }
                            ui.painter().galley(pos2(rr.left() + 24.0 + 16.0 + 9.0, rr.top() + 3.0), gal, p.text);
                            let rresp = if on_chip { rresp.tip(if e.found.tag == "todo" { "Abhaken" } else { "Wieder öffnen" }) } else { rresp };
                            if rresp.clicked() {
                                if on_chip {
                                    toggle = Some((*e).clone());
                                } else {
                                    go = Some(e.file.clone());
                                }
                            }
                        }
                        ui.add_space(8.0);
                    }
                    ui.add_space(6.0);
                });
            }
            let hy = list.bottom();
            hline(ui.painter(), inner.left(), inner.right(), hy + 0.5, 1.0, p.divider_soft);
            text(
                ui,
                ui.painter(),
                pos2(inner.left() + 14.0, hy + 1.0 + 6.0 + 8.25),
                Align2::LEFT_CENTER,
                &format!("{} Tags · Strg+1 Aufgabe · Strg+2 Wichtig · Strg+3 Frage · Strg+4 Idee · Strg+5 Definition", TAGS.len()),
                theme::body(11.0),
                p.dim,
            );
        });

        if let Some(e) = toggle {
            let tag = if e.found.tag == "done" { "todo" } else { "done" };
            let result: anyhow::Result<bool> = if st.current_file.as_deref() == Some(e.file.as_str()) {
                match st.doc.as_ref().and_then(|d| d.element(&e.el_id)).cloned() {
                    Some(pn_core::PageElement::Text(t)) => match set_tag_at(&t.html, e.found.index, tag) {
                        Some(html) => {
                            let before = pn_core::PageElement::Text(t.clone());
                            let mut nt = t.clone();
                            nt.html = html;
                            st.commit(vec![super::doc::Op::UpdEl { before, after: pn_core::PageElement::Text(nt) }]);
                            Ok(true)
                        }
                        None => Ok(false),
                    },
                    _ => Ok(false),
                }
            } else {
                retag_on_disk(&st.vault, &e.file, &e.el_id, e.found.index, tag)
            };
            match result {
                Ok(true) => {
                    if let Some(list) = &mut self.entries {
                        for x in list.iter_mut() {
                            if x.file == e.file && x.el_id == e.el_id && x.found.index == e.found.index {
                                x.found.tag = tag.to_string();
                            }
                        }
                    }
                }
                Ok(false) => self.error = Some("Diese Zeile gibt es nicht mehr.".into()),
                Err(err) => self.error = Some(err.to_string()),
            }
        }
        if let Some(f) = go {
            st.tags_open = false;
            if let Err(e) = st.open_page(&f) {
                st.set_notice(&format!("Seite konnte nicht geöffnet werden: {e}"), None);
            }
        }
        if close {
            st.tags_open = false;
        }
    }
}
