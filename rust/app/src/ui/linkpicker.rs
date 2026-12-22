//! Verknüpfungsauswahl (LinkPicker.tsx): „@“ im Text oder Strg+K. Seiten, Abschnitte und
//! Notizbücher suchen oder eine Webadresse einfügen.

use super::editor::Editor;
use super::state::State;
use super::theme;
use super::widgets::*;
use super::Env;
use egui::{pos2, vec2, Align2, Color32, Key, Rect, Sense, Ui};
use pn_core::search::flatten_sections;
use pn_core::VaultTree;

const MAX_HITS: usize = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct NoteTarget {
    pub kind: &'static str,
    pub path: String,
    pub name: String,
    pub trail: String,
}

pub fn note_href(kind: &str, path: &str) -> String {
    let enc: Vec<String> = path.split('/').map(encode_uri_component).collect();
    format!("note://{kind}/{}", enc.join("/"))
}

/// encodeURIComponent
pub fn encode_uri_component(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        let c = b as char;
        if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) {
            o.push(c);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

pub fn link_targets(tree: &VaultTree) -> Vec<NoteTarget> {
    let mut out = Vec::new();
    for nb in &tree.notebooks {
        out.push(NoteTarget { kind: "notebook", path: nb.path.clone(), name: nb.name.clone(), trail: nb.name.clone() });
        for (sec, trail) in flatten_sections(&nb.sections, &nb.name) {
            out.push(NoteTarget { kind: "section", path: sec.path.clone(), name: sec.name.clone(), trail: trail.clone() });
            for p in &sec.pages {
                out.push(NoteTarget { kind: "page", path: p.file.clone(), name: p.title.clone(), trail: format!("{trail} / {}", p.title) });
            }
        }
    }
    out
}

pub fn match_targets(targets: &[NoteTarget], query: &str) -> Vec<NoteTarget> {
    let q = query.to_lowercase();
    let parts: Vec<&str> = q.split(|c: char| c == '/' || c.is_whitespace()).filter(|p| !p.is_empty()).collect();
    let mut scored: Vec<(usize, &NoteTarget)> = Vec::new();
    for t in targets {
        let hay = t.trail.to_lowercase();
        let mut from = 0;
        let ok = parts.iter().all(|p| match hay[from..].find(p) {
            Some(at) => {
                from += at + p.len();
                true
            }
            None => false,
        });
        if !ok {
            continue;
        }
        let rank = match t.kind {
            "page" => 0,
            "section" => 1,
            _ => 2,
        };
        scored.push((rank * 1000 + hay.chars().count(), t));
    }
    scored.sort_by_key(|s| s.0);
    scored.into_iter().map(|s| s.1.clone()).collect()
}

/// weblink.ts `normalizeUrl`
pub fn normalize_url(input: &str) -> Option<String> {
    use regex::Regex;
    use std::sync::OnceLock;
    static RE: OnceLock<[Regex; 4]> = OnceLock::new();
    let re = RE.get_or_init(|| {
        [
            Regex::new(r"(?i)^https?://[^\s/.]+\.[^\s]+$").unwrap(),
            Regex::new(r"(?i)^https?://localhost(:\d+)?(/\S*)?$").unwrap(),
            Regex::new(r"(?i)^www\.[^\s/.]+\.[^\s]+$").unwrap(),
            Regex::new(r"(?i)^[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}(:\d+)?(/\S*)?$").unwrap(),
        ]
    });
    let t = input.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    if re[0].is_match(t) || re[1].is_match(t) {
        return Some(t.to_string());
    }
    if re[2].is_match(t) || re[3].is_match(t) {
        return Some(format!("https://{t}"));
    }
    None
}

#[derive(Default)]
pub struct LinkPicker {
    query: String,
    index: usize,
    label: String,
    /// Für welche Öffnung Feld und Text schon vorbereitet sind.
    prepared: bool,
}

enum Row {
    Url(String),
    Target(NoteTarget),
}

impl LinkPicker {
    /// Zeichnen, solange `st.link_picker` gesetzt ist. Muss vor den Tastenkürzeln laufen
    /// (Esc gehört dann der Auswahl, nicht dem Textblock).
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, editor: Option<&mut Editor>) {
        let Some(from_at) = st.link_picker else {
            self.prepared = false;
            return;
        };
        if !self.prepared {
            self.prepared = true;
            self.query.clear();
            self.index = 0;
            self.label = if from_at { String::new() } else { editor.as_ref().map(|e| e.selected_text()).unwrap_or_default() };
        }
        let p = env.pal.clone();
        let screen = ui.ctx().content_rect();
        let targets = link_targets(&st.tree);
        let hits: Vec<NoteTarget> = match_targets(&targets, &self.query).into_iter().take(MAX_HITS).collect();
        let url = normalize_url(&self.query);
        let mut rows: Vec<Row> = Vec::new();
        if let Some(u) = &url {
            rows.push(Row::Url(u.clone()));
        }
        rows.extend(hits.into_iter().map(Row::Target));

        // Tasten vor dem Textfeld abfangen.
        let (esc, down, up, enter) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::Escape),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
            )
        });
        if down {
            self.index = (self.index + 1).min(rows.len().saturating_sub(1));
        }
        if up {
            self.index = self.index.saturating_sub(1);
        }
        let mut chosen: Option<usize> = if enter && !rows.is_empty() { Some(self.index.min(rows.len() - 1)) } else { None };
        let mut close = esc;

        egui::Area::new(egui::Id::unique("linkpicker-backdrop")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            let (bg, bresp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(bg, 0.0, Color32::from_rgba_unmultiplied(32, 30, 29, 56));
            let w = 560.0f32.min(screen.width() * 0.92);
            let top = screen.top() + screen.height() * 0.12;
            let x = screen.center().x - w / 2.0;
            let input_h = 12.0 + 22.5 + 12.0 + 1.0;
            let row_h = 8.0 + 21.0 + 17.25 + 8.0;
            let list_h = if rows.is_empty() { 10.0 + 18.0 + 10.0 } else { (rows.len() as f32 * row_h).min(screen.height() * 0.46) };
            let hint_h = 1.0 + 10.0 + 18.0 + 10.0;
            let card = Rect::from_min_size(pos2(x, top), vec2(w, input_h + list_h + hint_h + 2.0));
            if bresp.clicked() && !card.contains(bresp.interact_pointer_pos().unwrap_or_default()) {
                close = true;
            }
            shadow_md(ui.painter(), card, st.dark);
            ui.painter().rect_filled(card, theme::R_LG, p.paper);
            // Eingabe
            let ir = Rect::from_min_size(card.min + vec2(15.0, 1.0 + 12.0), vec2(w - 30.0, 22.5));
            let hint = if self.label.is_empty() {
                crate::i18n::tr("Seite suchen oder Webadresse einfügen, z. B. studium/analysis oder https://…").into_owned()
            } else {
                let l: String = self.label.chars().take(40).collect();
                crate::i18n::tr(&format!("„{}{}“ verknüpfen mit einer Seite oder https://…", l, if self.label.chars().count() > 40 { "…" } else { "" })).into_owned()
            };
            let resp = ui.put(
                ir,
                egui::TextEdit::singleline(&mut self.query)
                    .id(egui::Id::unique("linkpicker-input"))
                    .frame(egui::Frame::NONE)
                    .font(theme::body(15.0))
                    .hint_text(egui::RichText::new(hint).color(p.dim))
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER),
            );
            resp.request_focus();
            if resp.changed() {
                self.index = 0;
            }
            hline(ui.painter(), card.left() + 1.0, card.right() - 1.0, card.top() + input_h + 0.5, 1.0, p.divider_soft);
            // Liste
            let list = Rect::from_min_size(pos2(card.left() + 1.0, card.top() + 1.0 + input_h), vec2(w - 2.0, list_h));
            if rows.is_empty() {
                text(ui, ui.painter(), pos2(list.left() + 14.0, list.top() + 19.0), Align2::LEFT_CENTER, "Nichts gefunden.", theme::body(12.0), p.dim);
            } else {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(list));
                egui::ScrollArea::vertical().max_height(list_h).auto_shrink([false, false]).show(&mut child, |ui| {
                    for (i, row) in rows.iter().enumerate() {
                        let (r, rr) = ui.allocate_exact_size(vec2(list.width(), row_h), Sense::click());
                        if rr.hovered() && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                            self.index = i;
                        }
                        if i == self.index {
                            ui.painter().rect_filled(r.shrink2(egui::vec2(4.0, 0.0)), 7.0, p.accent_tint);
                        }
                        let (icon, name, trail, translate_name) = match row {
                            Row::Url(u) => ("Link", crate::i18n::tr("Webadresse einfügen").into_owned(), u.clone(), true),
                            Row::Target(t) => (
                                match t.kind {
                                    "page" => "Page",
                                    "section" => "Section",
                                    _ => "Notebook",
                                },
                                t.name.clone(),
                                t.trail.clone(),
                                false,
                            ),
                        };
                        env.icons.paint(ui.painter(), icon, pos2(r.left() + 14.0 + 7.5, r.center().y), 15.0, p.dim);
                        let tx = r.left() + 14.0 + 15.0 + 10.0;
                        let tw = r.right() - 14.0 - tx;
                        let g = if translate_name {
                            galley_elided(ui, &name, theme::semibold(14.0), p.text, tw)
                        } else {
                            galley_elided_raw(ui, &name, theme::semibold(14.0), p.text, tw)
                        };
                        put(ui.painter(), g, pos2(tx, r.top() + 8.0 + 10.5), Align2::LEFT_CENTER);
                        let g = galley_elided_raw(ui, &trail, theme::body(11.5), p.dim, tw);
                        put(ui.painter(), g, pos2(tx, r.top() + 8.0 + 21.0 + 8.6), Align2::LEFT_CENTER);
                        if rr.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
            }
            let hy = list.bottom();
            hline(ui.painter(), card.left() + 1.0, card.right() - 1.0, hy + 0.5, 1.0, p.divider_soft);
            text(ui, ui.painter(), pos2(card.left() + 15.0, hy + 1.0 + 19.0), Align2::LEFT_CENTER, "↑↓ wählen · Enter einfügen · Esc schliessen", theme::body(12.0), p.dim);
            ui.painter().rect_stroke(card, theme::R_LG, egui::Stroke::new(1.0, p.divider_soft), egui::StrokeKind::Inside);
        });

        if let Some(i) = chosen {
            let (label, href) = match &rows[i] {
                Row::Url(u) => (if self.label.is_empty() { self.query.trim().to_string() } else { self.label.clone() }, u.clone()),
                Row::Target(t) => (if self.label.is_empty() { format!("@{}", t.name) } else { self.label.clone() }, note_href(t.kind, &t.path)),
            };
            match editor {
                Some(ed) => {
                    ed.insert_link(&label, &href, from_at);
                    ed.blink_epoch = -1.0;
                }
                None => st.set_notice("Klicke zuerst in einen Textblock, um eine Verknüpfung einzufügen.", None),
            }
            close = true;
        }
        if close {
            st.link_picker = None;
            self.prepared = false;
            ui.ctx().memory_mut(|m| m.surrender_focus(egui::Id::unique("linkpicker-input")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(normalize_url("example.com/x").as_deref(), Some("https://example.com/x"));
        assert_eq!(normalize_url("www.a.ch").as_deref(), Some("https://www.a.ch"));
        assert_eq!(normalize_url("https://x.y").as_deref(), Some("https://x.y"));
        assert_eq!(normalize_url("studium/analysis"), None);
    }

    #[test]
    fn hrefs() {
        assert_eq!(note_href("page", "01ABC/Mathe/Ana lysis/Seite.page.json"), "note://page/01ABC/Mathe/Ana%20lysis/Seite.page.json");
        assert_eq!(super::super::state::percent_decode("Ana%20lysis"), "Ana lysis");
    }
}
