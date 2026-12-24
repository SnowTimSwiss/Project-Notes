//! Einrichtung beim ersten Start: Sprache, Speicherort, fertig.
//!
//! Läuft als bildschirmfüllende Fläche über der App (wie die Datei-Ansicht), damit nichts
//! dahinter angeklickt werden kann, solange die Einrichtung offen ist.

use super::state::State;
use super::theme::{self, Palette};
use super::widgets::*;
use super::Env;
use crate::i18n::{self, tr, tr_fmt, Lang};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Key, Rect, RichText, Sense, Stroke, Ui};
use pn_core::types::SpaceInfo;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
enum Act {
    Lang(Lang),
    Step(usize),
    Pick,
    DefaultFolder,
    Finish,
}

pub struct Setup {
    /// 0 = Sprache, 1 = Speicherort, 2 = Fertig
    step: usize,
    /// In der Einrichtung gewählter Speicherort.
    space_id: Option<String>,
    /// Bereits gesehene Speicherorte: ein neu hinzugekommener wird gleich ausgewählt.
    known: Vec<String>,
    error: Option<String>,
}

impl Setup {
    pub fn new() -> Setup {
        Setup { step: 0, space_id: None, known: Vec::new(), error: None }
    }

    fn sync(&mut self, st: &State) {
        if let Some(id) = &self.space_id {
            if !st.spaces.iter().any(|s| &s.id == id) {
                self.space_id = None;
            }
        }
        for s in &st.spaces {
            if !self.known.contains(&s.id) {
                self.known.push(s.id.clone());
                self.space_id = Some(s.id.clone());
            }
        }
    }

    /// Zeigt die Einrichtung. `true`, sobald sie abgeschlossen ist.
    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, picking: bool) -> bool {
        self.sync(st);
        let p = env.pal.clone();
        let full = ui.ctx().content_rect();
        // Horizontal begrenzen, damit die Zeilen auf breiten Fenstern lesbar bleiben.
        let narrow = full.width() < super::compact::BREAKPOINT;
        let nav_w = if narrow { 0.0 } else { (full.width() * 0.27).clamp(218.0, 292.0) };
        let nav = Rect::from_min_size(full.min, vec2(nav_w, full.height()));
        let content = Rect::from_min_max(pos2(nav.right(), full.top()), full.max);
        let pad_x = if narrow { 20.0 } else { (content.width() * 0.085).clamp(26.0, 72.0) };
        let max_w = (content.width() - 2.0 * pad_x).min(620.0).max(240.0);
        let inner = Rect::from_min_size(pos2(content.left() + pad_x, content.top() + (full.height() * 0.085).clamp(24.0, 64.0)), vec2(max_w, (content.height() - 2.0 * (full.height() * 0.085).clamp(24.0, 64.0)).max(120.0)));

        let mut act: Option<Act> = None;
        let suggested = pn_core::platform::suggested_notes_dir();
        let current_space: Option<SpaceInfo> = self.space_id.as_ref().and_then(|id| st.spaces.iter().find(|s| &s.id == id)).cloned();

        egui::Area::new(egui::Id::unique("setup-wizard"))
            .order(egui::Order::Foreground)
            .fixed_pos(full.min)
            .show(ui.ctx(), |ui| {
                // Fängt alle Klicks ab; darunterliegende Ebenen dürfen nichts abbekommen.
                let (rect, _) = ui.allocate_exact_size(full.size(), Sense::click());
                let painter = ui.painter().clone();
                painter.rect_filled(rect, 0.0, p.bg);
                if !narrow {
                    painter.rect_filled(nav, 0.0, theme::side_bg(&p));
                    vline(&painter, nav.right(), nav.top(), nav.bottom(), 1.0, p.divider_soft);

                    // Navigation links: Name, Schritte, Version.
                    let nx = nav.left() + 22.0;
                    let icon_r = Rect::from_min_size(pos2(nx, nav.top() + 26.0), vec2(32.0, 32.0));
                    env.icons.paint(&painter, "Notebook", icon_r.center(), 24.0, p.accent);
                    text(ui, &painter, pos2(icon_r.right() + 10.0, nav.top() + 35.0), Align2::LEFT_CENTER, "Project Notes", theme::bold(16.0), p.text);
                    text(ui, &painter, pos2(icon_r.right() + 10.0, nav.top() + 53.0), Align2::LEFT_CENTER, &tr("Einrichtung"), theme::body(12.0), p.dim);

                    let steps = [tr("Sprache"), tr("Speicherort"), tr("Fertig")];
                    let mut y = nav.top() + 104.0;
                    for (i, label) in steps.iter().enumerate() {
                        let row = Rect::from_min_size(pos2(nav.left() + 12.0, y), vec2(nav.width() - 24.0, 46.0));
                        let active = i == self.step;
                        let done = i < self.step;
                        let clickable = done;
                        let resp = if clickable { Some(hit(ui, row, ("setup-step", i)).on_hover_cursor(egui::CursorIcon::PointingHand)) } else { None };
                        if active {
                            painter.rect_filled(row, 8.0, p.accent_tint);
                        } else if resp.as_ref().is_some_and(|r| r.hovered()) {
                            painter.rect_filled(row, 8.0, p.hover);
                        }
                        let (cx, cy) = (row.left() + 23.0, row.center().y);
                        let circle_bg = if active { p.accent } else if done { p.accent_tint } else { p.surface2 };
                        painter.circle_filled(pos2(cx, cy), 12.0, circle_bg);
                        if done {
                            // Häkchen
                            let chk = Stroke::new(1.8, p.accent);
                            painter.line_segment([pos2(cx - 5.0, cy), pos2(cx - 1.5, cy + 3.5)], chk);
                            painter.line_segment([pos2(cx - 1.5, cy + 3.5), pos2(cx + 5.5, cy - 4.0)], chk);
                        } else {
                            let num = (i + 1).to_string();
                            let nf = theme::semibold(12.0);
                            let ncol = if active { p.on_btn() } else { p.dim };
                            let g = galley(ui, &num, nf, ncol);
                            put(&painter, g, pos2(cx, cy), Align2::CENTER_CENTER);
                        }
                        let font = if active { theme::semibold(14.0) } else { theme::body(14.0) };
                        let fg = if active { p.accent } else if done { p.text } else { p.dim };
                        text(ui, &painter, pos2(row.left() + 46.0, row.center().y), Align2::LEFT_CENTER, label, font, fg);
                        if let Some(r) = resp {
                            if r.clicked() {
                                act = Some(Act::Step(i));
                            }
                        }
                        y = row.bottom() + 6.0;
                    }
                    let ver = format!("Project Notes v{}", env!("CARGO_PKG_VERSION"));
                    text(ui, &painter, pos2(nav.left() + 22.0, nav.bottom() - 22.0), Align2::LEFT_BOTTOM, &ver, theme::body(11.5), p.dim);

                    // Inhalt rechts, bei kleinen Fenstern scrollbar.
                }

                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::LEFT)));
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    match self.step {
                        0 => {
                            header(ui, &p, 0, &tr("Willkommen bei Project Notes"), &tr("Wähle deine Sprache. Du kannst sie später unter Datei → Informationen ändern."));
                            let stacked = ui.available_width() < 360.0;
                            let card_w = if stacked { ui.available_width() } else { ((ui.available_width() - 14.0) / 2.0).max(150.0) };
                            ui.with_layout(if stacked { egui::Layout::top_down(egui::Align::LEFT) } else { egui::Layout::left_to_right(egui::Align::TOP) }, |ui| {
                                ui.spacing_mut().item_spacing = vec2(14.0, 12.0);
                                if lang_card(ui, &p, card_w, "Deutsch", &tr("Oberfläche und Menüs auf Deutsch."), i18n::lang() == Lang::De, "setup-lang-de").clicked() {
                                    act = Some(Act::Lang(Lang::De));
                                }
                                if lang_card(ui, &p, card_w, "English", &tr("Oberfläche und Menüs auf Englisch."), i18n::lang() == Lang::En, "setup-lang-en").clicked() {
                                    act = Some(Act::Lang(Lang::En));
                                }
                            });
                            ui.add_space(14.0);
                            ui.add(egui::Label::new(RichText::new(tr("Die Auswahl gilt sofort für die ganze App.").into_owned()).size(12.0).color(p.dim)).wrap());
                            footer(ui, &p, &mut act, None, Some((&tr("Weiter"), Act::Step(1), true)));
                        }
                        1 => {
                            header(ui, &p, 1, &tr("Wo sollen deine Notizen liegen?"), &tr("Notizen werden als Dateien in einem Ordner gespeichert. Du kannst auch einen synchronisierten Ordner wählen."));
                            card(ui, &p, |ui| {
                                if let Some(sp) = &current_space {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        let (ir, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                                        env.icons.paint(ui.painter(), "Folder", ir.center(), 26.0, p.accent);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&sp.name).font(theme::bold(15.0)).color(p.text));
                                            ui.add(egui::Label::new(RichText::new(&sp.path).size(12.0).color(p.dim)).wrap());
                                        });
                                    });
                                    ui.add_space(10.0);
                                    hint_line(ui, &p, &tr("Dieser Speicherort ist eingerichtet."), true);
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        let (ir, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                                        env.icons.paint(ui.painter(), "Folder", ir.center(), 26.0, p.dim);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(tr("Noch kein Ordner eingerichtet").into_owned()).font(theme::semibold(14.5)).color(p.dim));
                                            ui.add(egui::Label::new(RichText::new(tr("Wähle unten einen Ordner aus.").into_owned()).size(12.0).color(p.dim)).wrap());
                                        });
                                    });
                                }
                            });
                            ui.add_space(16.0);
                            match &suggested {
                                Some(path) if !picking => {
                                    if primary_enabled(ui, &p, &tr("Standardordner anlegen"), true).clicked() {
                                        act = Some(Act::DefaultFolder);
                                    }
                                    ui.add_space(8.0);
                                    if ghost_btn(ui, &p, &tr("Anderen Ordner wählen …"), 13.0, 32.0, !picking).clicked() {
                                        act = Some(Act::Pick);
                                    }
                                    ui.add_space(10.0);
                                    hint_line(ui, &p, &tr_fmt("Vorschlag: {}", &[&path.display().to_string()]), false);
                                }
                                _ => {
                                    let label = if picking { tr("Ordnerauswahl geöffnet …") } else { tr("Ordner wählen …") };
                                    if primary_enabled(ui, &p, &label, !picking).clicked() && !picking {
                                        act = Some(Act::Pick);
                                    }
                                }
                            }
                            if picking {
                                ui.add_space(10.0);
                                hint_line(ui, &p, &tr("Wähle den Ordner im geöffneten Fenster aus."), false);
                            }
                            if let Some(e) = &self.error {
                                ui.add_space(10.0);
                                ui.add(egui::Label::new(RichText::new(e).size(12.5).color(p.accent)).wrap());
                            }
                            ui.add_space(12.0);
                            ui.add(egui::Label::new(RichText::new(tr("Project Notes richtet den Ordner ein. Weitere Ordner kannst du später unter Datei hinzufügen.").into_owned()).size(12.0).color(p.dim)).wrap());
                            footer(ui, &p, &mut act, Some(Act::Step(0)), Some((&tr("Weiter"), Act::Step(2), current_space.is_some() && !picking)));
                        }
                        _ => {
                            header(ui, &p, 2, &tr("Alles bereit"), &tr(if super::compact::touch() {
                                "Der Ordner ist eingerichtet. Erstelle ein Notizbuch, um loszulegen."
                            } else {
                                "Der Ordner ist eingerichtet. Erstelle links ein Notizbuch, um loszulegen."
                            }));
                            let space = current_space.clone();
                            card(ui, &p, |ui| {
                                let rows = [
                                    (tr("Sprache").to_string(), if i18n::lang() == Lang::De { "Deutsch".to_string() } else { "English".to_string() }),
                                    (tr("Speicherort").to_string(), space.as_ref().map(|s| s.path.clone()).unwrap_or_else(|| "—".into())),
                                ];
                                facts(ui, &p, &rows);
                            });
                            ui.add_space(16.0);
                            card(ui, &p, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                    env.icons.paint(ui.painter(), "Spark", ir.center(), 16.0, p.accent);
                                    ui.label(RichText::new(tr("Gut zu wissen").into_owned()).font(theme::bold(14.0)).color(p.text));
                                });
                                ui.add_space(10.0);
                                let tips = if super::compact::touch() {
                                    [
                                        "Erstelle ein Notizbuch und einen Abschnitt, dann mit „Neue Seite“ die erste Seite.",
                                        "Zum Schreiben tippst du auf die Seite. Ein Stift zeichnet immer, ein Finger verschiebt. Lange drücken öffnet weitere Aktionen.",
                                        "Weitere Ordner sowie Einstellungen für Stift und Assistent findest du in den Einstellungen.",
                                    ]
                                } else {
                                    [
                                        "Erstelle links ein Notizbuch und einen Abschnitt. Mit „+“ auf der Seite fügst du eine neue Seite hinzu.",
                                        "Zum Schreiben klickst du auf die Seite. Mit Stift, Marker oder Radierer kannst du auch zeichnen.",
                                        "Weitere Ordner sowie Einstellungen für Stift und Assistent findest du unter Datei. Die Sprache änderst du unter Datei → Informationen.",
                                    ]
                                };
                                for tip in tips {
                                    bullet(ui, &p, &tr(tip));
                                    ui.add_space(7.0);
                                }
                            });
                            footer(ui, &p, &mut act, Some(Act::Step(1)), Some((&tr("Los geht's"), Act::Finish, true)));
                        }
                    }
                });
            });

        // Enter wie „Weiter“/„Los geht's“ – aber nur, wenn kein anderer Klick dazukam.
        if act.is_none() && ui.input(|i| i.key_pressed(Key::Enter)) {
            act = match self.step {
                0 => Some(Act::Step(1)),
                1 if current_space.is_some() && !picking => Some(Act::Step(2)),
                2 => Some(Act::Finish),
                _ => None,
            };
        }

        let mut finish = false;
        match act {
            Some(Act::Lang(l)) => {
                i18n::set_lang(l);
                st.settings.set_ui("language", serde_json::json!(l.code()));
                self.error = None;
            }
            Some(Act::Step(n)) => {
                self.step = n.min(2);
                self.error = None;
            }
            Some(Act::Pick) => {
                self.error = None;
                env.pick_space = true;
            }
            Some(Act::DefaultFolder) => {
                if let Some(path) = pn_core::platform::suggested_notes_dir() {
                    match std::fs::create_dir_all(&path) {
                        Ok(()) => {
                            match st.add_space(path.clone()) {
                                Ok(()) => {
                                    self.space_id = st
                                        .spaces
                                        .iter()
                                        .find(|s| Path::new(&s.path) == path.as_path())
                                        .or_else(|| st.spaces.last())
                                        .map(|s| s.id.clone());
                                    for s in &st.spaces {
                                        if !self.known.contains(&s.id) {
                                            self.known.push(s.id.clone());
                                        }
                                    }
                                    self.error = None;
                                }
                                Err(e) => self.error = Some(tr_fmt("Ordner konnte nicht eingerichtet werden: {}", &[&e])),
                            }
                        }
                        Err(e) => self.error = Some(tr_fmt("Ordner konnte nicht angelegt werden: {}", &[&e.to_string()])),
                    }
                }
            }
            Some(Act::Finish) => {
                st.settings.set_ui("language", serde_json::json!(i18n::lang().code()));
                st.settings.set_ui("setupDone", serde_json::json!(true));
                finish = true;
            }
            None => {}
        }
        finish
    }

    pub fn set_folder_error(&mut self, error: &str) {
        self.error = Some(tr_fmt("Ordner konnte nicht eingerichtet werden: {}", &[error]));
    }
}

fn header(ui: &mut Ui, p: &Palette, step: usize, title: &str, sub: &str) {
    let kicker = tr_fmt("Schritt {} von 3", &[&(step + 1).to_string()]);
    ui.label(RichText::new(kicker).size(11.0).color(p.dim).extra_letter_spacing(0.08));
    ui.add_space(7.0);
    ui.add(egui::Label::new(RichText::new(title).font(FontId::new(30.0, FontFamily::Name(theme::BOLD.into()))).color(p.text)).wrap());
    ui.add_space(10.0);
    ui.add(egui::Label::new(RichText::new(sub).size(14.0).color(p.dim)).wrap());
    ui.add_space(22.0);
}

fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.paper)
        .corner_radius(12)
        .stroke(Stroke::new(1.0, p.divider_soft))
        .inner_margin(egui::Margin { left: 18, right: 18, top: 16, bottom: 16 })
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 36.0 - 2.0).max(100.0));
            add(ui)
        })
        .inner
}

fn hint_line(ui: &mut Ui, p: &Palette, s: &str, ok: bool) {
    if ok {
        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        let pen = Stroke::new(1.7, Color32::from_rgb(0x2e, 0x9d, 0x5b));
        let c = r.center();
        ui.painter().line_segment([pos2(c.x - 4.5, c.y), pos2(c.x - 1.2, c.y + 3.2)], pen);
        ui.painter().line_segment([pos2(c.x - 1.2, c.y + 3.2), pos2(c.x + 5.0, c.y - 3.8)], pen);
        ui.label(RichText::new(s).size(12.5).color(Color32::from_rgb(0x2e, 0x9d, 0x5b)));
    } else {
        ui.add(egui::Label::new(RichText::new(s).size(12.0).color(p.dim)).wrap());
    }
}

fn facts(ui: &mut Ui, p: &Palette, rows: &[(String, String)]) {
    for (k, v) in rows {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (r, _) = ui.allocate_exact_size(vec2(112.0, 18.0), Sense::hover());
            text(ui, ui.painter(), r.left_top() + vec2(0.0, 1.0), Align2::LEFT_TOP, k, theme::body(13.0), p.dim);
            ui.add(egui::Label::new(RichText::new(v).size(13.0).color(p.text)).wrap());
        });
        ui.add_space(6.0);
    }
}

fn bullet(ui: &mut Ui, p: &Palette, s: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 20.0), Sense::hover());
        ui.painter().circle_filled(pos2(r.left() + 3.0, r.top() + 9.5), 2.4, p.accent);
        ui.add(egui::Label::new(RichText::new(s).size(13.0).color(p.text)).wrap());
    });
}

/// Große, klickbare Sprachkarte (Radio-Auswahl).
fn lang_card(ui: &mut Ui, p: &Palette, w: f32, name: &str, desc: &str, selected: bool, id: &str) -> egui::Response {
    ui.push_id(id, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 112.0), Sense::click());
        let painter = ui.painter();
        let fill = if selected { p.accent_tint } else { p.paper };
        painter.rect_filled(r, 12.0, fill);
        let stroke = if selected { Stroke::new(2.0, p.accent) } else if resp.hovered() { Stroke::new(1.0, p.control()) } else { Stroke::new(1.0, p.divider_soft) };
        painter.rect_stroke(r, 12.0, stroke, egui::StrokeKind::Inside);
        focus_ring(ui, &resp, r, 12.0, p);
        let title_font = FontId::new(19.0, FontFamily::Name(theme::BOLD.into()));
        text(ui, painter, pos2(r.left() + 18.0, r.top() + 31.0), Align2::LEFT_CENTER, name, title_font, p.text);
        let dot_c = pos2(r.right() - 23.0, r.top() + 28.0);
        painter.circle_stroke(dot_c, 8.0, Stroke::new(1.5, if selected { p.accent } else { p.control() }));
        if selected {
            painter.circle_filled(dot_c, 4.0, p.accent);
        }
        let mut job = egui::text::LayoutJob::single_section(desc.to_string(), egui::TextFormat { font_id: theme::body(12.5), color: if selected { p.text } else { p.dim }, ..Default::default() });
        job.wrap.max_width = (r.width() - 36.0).max(60.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(r.left() + 18.0, r.top() + 52.0), g, Color32::PLACEHOLDER);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp
    })
    .inner
}

fn primary_enabled(ui: &mut Ui, p: &Palette, label: &str, enabled: bool) -> egui::Response {
    let g = galley(ui, label, theme::bold(13.0), if enabled { p.on_btn() } else { p.dim });
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 36.0), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        ui.painter().rect_filled(r, theme::R_MD, p.btn_fill(resp.hovered()));
        ui.painter().galley(r.center() - g.size() / 2.0, g, p.on_btn());
        focus_ring(ui, &resp, r, theme::R_MD, p);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        ui.painter().rect_filled(r, theme::R_MD, p.surface);
        ui.painter().rect_stroke(r, theme::R_MD, Stroke::new(1.0, p.divider_soft), egui::StrokeKind::Inside);
        ui.painter().galley(r.center() - g.size() / 2.0, g, p.dim);
        resp
    }
}

fn footer(ui: &mut Ui, p: &Palette, act: &mut Option<Act>, back: Option<Act>, next: Option<(&str, Act, bool)>) {
    ui.add_space(26.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if let Some(b) = back {
            if ghost_btn(ui, p, &tr("Zurück"), 13.0, 36.0, true).clicked() {
                *act = Some(b);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((label, a, enabled)) = next {
                if primary_enabled(ui, p, label, enabled).clicked() && enabled {
                    *act = Some(a);
                }
            }
        });
    });
}
