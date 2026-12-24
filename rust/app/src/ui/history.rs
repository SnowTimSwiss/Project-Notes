//! Dialog „Versionsverlauf“: frühere Stände einer Seite ansehen (als Kopie) oder wiederherstellen.

use std::collections::HashSet;

use super::state::State;
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, vec2, Align2, Color32, Key, Rect, Sense, Ui};
use pn_core::history::VersionInfo;
use pn_core::types::Page;
use crate::ai::ops::{word_diff, DiffKind};
use pn_core::ai::element_text;

pub struct HistoryDialog {
    file: String,
    title: String,
    versions: Vec<VersionInfo>,
    /// Für diesen Ordner eingeschaltet?
    enabled: bool,
    /// Aufgeklappter Vergleich mit dem heutigen Stand.
    compare: Option<(String, Comparison)>,
    /// Gerade eingegebener Name für eine Version.
    naming: Option<(String, String)>,
}

/// Was seit einer früheren Version dazugekommen, weggefallen oder anders ist.
#[derive(Default, Debug)]
struct Comparison {
    strokes_added: usize,
    strokes_removed: usize,
    added: usize,
    removed: usize,
    /// Verschoben, vergrössert, umgefärbt: ohne Textunterschied.
    changed: usize,
    /// Textunterschiede, Wort für Wort (auch ganz neue und gelöschte Texte).
    texts: Vec<Vec<(DiffKind, String)>>,
}

impl Comparison {
    fn is_empty(&self) -> bool {
        self.strokes_added + self.strokes_removed + self.added + self.removed + self.changed == 0 && self.texts.is_empty()
    }

    fn summary(&self) -> String {
        let n = |n: usize, one: &str, many: &str| format!("{n} {}", crate::i18n::tr(if n == 1 { one } else { many }));
        let mut parts = Vec::new();
        if self.strokes_added > 0 {
            parts.push(format!("+{}", n(self.strokes_added, "Strich", "Striche")));
        }
        if self.strokes_removed > 0 {
            parts.push(format!("−{}", n(self.strokes_removed, "Strich", "Striche")));
        }
        if self.added > 0 {
            parts.push(format!("+{}", n(self.added, "Element", "Elemente")));
        }
        if self.removed > 0 {
            parts.push(format!("−{}", n(self.removed, "Element", "Elemente")));
        }
        if self.changed > 0 {
            parts.push(format!("{} {}", self.changed, crate::i18n::tr("verschoben oder umgestaltet")));
        }
        parts.join(" · ")
    }
}

fn compare(old: &Page, new: &Page) -> Comparison {
    let mut c = Comparison::default();
    let old_strokes: HashSet<&str> = old.strokes.iter().map(|s| s.id.as_str()).collect();
    let new_strokes: HashSet<&str> = new.strokes.iter().map(|s| s.id.as_str()).collect();
    c.strokes_added = new_strokes.difference(&old_strokes).count();
    c.strokes_removed = old_strokes.difference(&new_strokes).count();
    for before in &old.elements {
        match new.elements.iter().find(|e| e.id() == before.id()) {
            None => {
                c.removed += 1;
                let t = element_text(before);
                if !t.is_empty() {
                    c.texts.push(word_diff(&t, ""));
                }
            }
            Some(after) => {
                let (a, b) = (element_text(before), element_text(after));
                if a != b {
                    c.texts.push(word_diff(&a, &b));
                } else if serde_json::to_value(before).ok() != serde_json::to_value(after).ok() {
                    c.changed += 1;
                }
            }
        }
    }
    for after in new.elements.iter().filter(|e| !old.elements.iter().any(|o| o.id() == e.id())) {
        c.added += 1;
        let t = element_text(after);
        if !t.is_empty() {
            c.texts.push(word_diff("", &t));
        }
    }
    c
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

fn show_comparison(ui: &mut Ui, p: &theme::Palette, c: &Comparison) {
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 2, bottom: 10 }).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let note = |ui: &mut Ui, t: &str| ui.add(egui::Label::new(egui::RichText::new(t).font(theme::body(12.0)).color(p.dim)).wrap());
        if c.is_empty() {
            note(ui, &crate::i18n::tr("Kein Unterschied zum heutigen Stand."));
            return;
        }
        note(ui, &crate::i18n::tr("Von dieser Version bis heute: Grün kam dazu, Rot fiel weg."));
        let summary = c.summary();
        if !summary.is_empty() {
            note(ui, &summary);
        }
        for parts in &c.texts {
            egui::Frame::new().stroke(egui::Stroke::new(1.0, p.divider)).corner_radius(theme::R_SM).inner_margin(8).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(super::assistant::diff_job(p, parts)).wrap());
            });
        }
    });
}

impl HistoryDialog {
    pub fn open(st: &mut State, file: String, title: String) -> HistoryDialog {
        if st.current_file.as_deref() == Some(file.as_str()) {
            st.save();
        }
        let versions = st.vault.versions(&file);
        let enabled = st.vault.history_enabled(&file);
        HistoryDialog { file, title, versions, enabled, compare: None, naming: None }
    }

    /// `false`, sobald der Dialog geschlossen werden soll.
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &Env) -> bool {
        let p = env.pal.clone();
        let screen = ui.ctx().content_rect();
        let dark = st.dark;
        let mut open = true;
        let mut restore = None;
        let mut copy = None;
        let mut toggle = None;
        let mut rename = None;
        let was_naming = self.naming.is_some();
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
                    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 82.0), Sense::hover());
                    if ui.rect_contains_pointer(row) {
                        ui.painter().rect_filled(row, theme::R_MD, p.hover);
                    }
                    let max_w = row.width() - 24.0;
                    let naming = self.naming.as_mut().filter(|(f, _)| *f == v.file);
                    if let Some((_, name)) = naming {
                        let field = Rect::from_min_size(pos2(row.left() + 8.0, row.top() + 4.0), vec2(max_w.min(320.0), 26.0));
                        // Eigene Kind-Fläche: `ui.put` würde den Zeilenumbruch des Verlaufs zurücksetzen.
                        let mut slot = ui.new_child(egui::UiBuilder::new().max_rect(field));
                        let edit = slot.add_sized(field.size(), egui::TextEdit::singleline(name).hint_text(crate::i18n::tr("Name der Version")).char_limit(80));
                        if edit.lost_focus() {
                            rename = Some((v.file.clone(), ui.input(|i| !i.key_pressed(Key::Escape)).then(|| name.trim().to_string())));
                        } else {
                            edit.request_focus();
                        }
                    } else {
                        let title = match &v.name {
                            Some(name) => format!("{name} · {}", when(v.at)),
                            None => when(v.at),
                        };
                        let g = galley_elided_raw(ui, &title, theme::semibold(13.5), p.text, max_w);
                        put(ui.painter(), g, pos2(row.left() + 12.0, row.top() + 9.0), Align2::LEFT_TOP);
                    }
                    let g = galley_elided_raw(ui, &details(v), theme::body(12.0), p.dim, max_w);
                    put(ui.painter(), g, pos2(row.left() + 12.0, row.top() + 30.0), Align2::LEFT_TOP);

                    let open_compare = self.compare.as_ref().filter(|(f, _)| *f == v.file);
                    let bw = ((max_w - 18.0) / 4.0).min(120.0);
                    let buttons = [
                        (if open_compare.is_some() { "Zuklappen" } else { "Vergleichen" }, "compare"),
                        (if v.name.is_some() { "Umbenennen" } else { "Benennen" }, "name"),
                        ("Als Kopie öffnen", "copy"),
                        ("Wiederherstellen", "restore"),
                    ];
                    for (i, (label, id)) in buttons.into_iter().enumerate() {
                        let br = Rect::from_min_size(pos2(row.left() + 12.0 + i as f32 * (bw + 6.0), row.top() + 49.0), vec2(bw, 27.0));
                        let resp = ui.interact(br, ui.scope_id().with((id, &v.file)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        ui.painter().rect_filled(br, theme::R_SM, if resp.hovered() { p.hover_strong } else { p.paper });
                        ui.painter().rect_stroke(br, theme::R_SM, egui::Stroke::new(1.0, p.divider), egui::StrokeKind::Inside);
                        let g = galley_elided(ui, label, theme::body(12.0), p.text, bw - 8.0);
                        put(ui.painter(), g, br.center(), Align2::CENTER_CENTER);
                        if resp.clicked() {
                            match id {
                                "compare" => toggle = Some(v.file.clone()),
                                "name" => self.naming = Some((v.file.clone(), v.name.clone().unwrap_or_default())),
                                "copy" => copy = Some((v.file.clone(), v.at)),
                                _ => restore = Some(v.file.clone()),
                            }
                        }
                    }
                    if let Some((_, c)) = self.compare.as_ref().filter(|(f, _)| *f == v.file) {
                        show_comparison(ui, &p, c);
                    }
                }
            });
        });
        if let Some(version) = toggle {
            self.compare = match self.compare.take() {
                Some((f, _)) if f == version => None,
                _ => match (st.vault.load_version(&self.file, &version), st.vault.read_page(&self.file, true)) {
                    (Ok(old), Ok(now)) => Some((version, compare(&old, &now.page))),
                    (Err(e), _) | (_, Err(e)) => {
                        st.set_notice(&crate::i18n::tr_fmt("Version konnte nicht gelesen werden: {}", &[&e.to_string()]), None);
                        None
                    }
                },
            };
        }
        if let Some((version, name)) = rename {
            // `None`: mit Escape abgebrochen.
            if let Some(name) = name {
                match st.vault.name_version(&self.file, &version, Some(name.as_str()).filter(|n| !n.is_empty())) {
                    Ok(()) => self.versions = st.vault.versions(&self.file),
                    Err(e) => st.set_notice(&crate::i18n::tr_fmt("Name konnte nicht gespeichert werden: {}", &[&e.to_string()]), None),
                }
            }
            self.naming = None;
        }
        if !was_naming && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn page(elements: &str, strokes: &[&str]) -> Page {
        let strokes: Vec<String> = strokes.iter().map(|id| format!(r##"{{"id":"{id}","tool":"pen","color":"#000","size":2,"points":[0,0,0.5],"bbox":[0,0,0,0]}}"##)).collect();
        serde_json::from_str(&format!(r##"{{"v":1,"id":"p","title":"t","created":"","modified":"","background":"blank","elements":[{elements}],"strokes":[{}]}}"##, strokes.join(","))).unwrap()
    }

    #[test]
    fn compares_text_and_ink() {
        let text = |html: &str| format!(r##"{{"kind":"text","id":"a","x":0,"y":0,"w":100,"h":20,"z":1,"html":"{html}"}}"##);
        let old = page(&text("<p>eins zwei</p>"), &["s1", "s2"]);
        let new = page(&text("<p>eins drei</p>"), &["s2", "s3", "s4"]);
        let c = compare(&old, &new);
        assert_eq!((c.strokes_added, c.strokes_removed, c.added, c.removed, c.changed), (2, 1, 0, 0, 0));
        assert!(c.texts[0].iter().any(|(k, w)| *k == DiffKind::Removed && w.trim() == "zwei"));
        assert!(c.texts[0].iter().any(|(k, w)| *k == DiffKind::Added && w.trim() == "drei"));
        assert!(compare(&old, &old).is_empty());
    }
}
