//! „Datei“-Ansicht (`Backstage.tsx`): Informationen, Speicherorte, Assistent, Tastenkürzel.

use super::state::{Backstage, State};
use super::widgets::*;
use super::{theme, Env};
use egui::{pos2, vec2, Align2, Color32, Rect, RichText, Ui};
use pn_core::settings::{AiProfile, AiSettings};

const SHORTCUTS: [(&str, &str); 17] = [
    ("V", "Auswahl"),
    ("P", "Stift (auch Strg+P)"),
    ("M", "Marker"),
    ("E", "Radierer"),
    ("L", "Lasso"),
    ("F", "Form aufziehen"),
    ("Esc", "Zurück zur Auswahl, Markierung aufheben"),
    ("@", "Im Text: Verknüpfung auf eine andere Seite"),
    ("Strg+K", "Verknüpfung einfügen"),
    ("Strg+D", "Auswahl duplizieren"),
    ("Strg+Umschalt+< / >", "Schrift kleiner / grösser"),
    ("Entf", "Auswahl löschen"),
    ("Strg+Z / Y", "Rückgängig / Wiederholen"),
    ("Strg+S", "Speichern"),
    ("Strg+F1", "Menüband ein-/ausklappen"),
    ("Strg+0", "Zoom auf 100 %"),
    ("Leertaste halten und ziehen", "Seite verschieben"),
];

struct Preset {
    id: &'static str,
    label: &'static str,
    hint: &'static str,
    profile: fn() -> AiProfile,
}

const PRESETS: [Preset; 4] = [
    Preset {
        id: "local",
        label: "Ollama auf diesem Rechner",
        hint: "Alle Daten bleiben auf diesem Rechner. Erfordert einen laufenden Ollama-Dienst (ollama serve) und ausreichend Arbeitsspeicher.",
        profile: AiProfile::default_local,
    },
    Preset {
        id: "ollama-cloud",
        label: "Ollama Cloud",
        hint: "Dieselben Modelle, ausgeführt auf den Servern von Ollama. Den Schlüssel erstellst du unter ollama.com/settings/keys.",
        profile: || AiProfile { id: String::new(), label: "Ollama Cloud".into(), provider: "ollama".into(), base_url: "https://ollama.com".into(), model: String::new(), vision_model: None, api_key: None },
    },
    Preset {
        id: "groq",
        label: "Groq",
        hint: "Kostenlos mit Tageslimit und sehr schnell. Den Schlüssel erstellst du unter console.groq.com.",
        profile: || AiProfile { id: String::new(), label: "Groq".into(), provider: "openai".into(), base_url: "https://api.groq.com/openai/v1".into(), model: String::new(), vision_model: None, api_key: None },
    },
    Preset {
        id: "custom",
        label: "Eigene Adresse",
        hint: "Jeder Dienst mit Ollama- oder OpenAI-kompatibler Schnittstelle, zum Beispiel LM Studio, OpenRouter oder Mistral.",
        profile: || AiProfile { id: String::new(), label: "Eigenes Modell".into(), provider: "openai".into(), base_url: String::new(), model: String::new(), vision_model: None, api_key: None },
    },
];

const PANELS: [(Backstage, &str, &str); 5] = [
    (Backstage::Info, "Info", "Informationen"),
    (Backstage::Spaces, "Folder", "Speicherorte"),
    (Backstage::Assistant, "Spark", "Assistent"),
    (Backstage::Pen, "Pen", "Stift"),
    (Backstage::Shortcuts, "BulletList", "Tastenkürzel"),
];

#[derive(Default)]
pub struct BackstageView {
    renaming: Option<(String, String)>,
    ai: Option<AiSettings>,
    ai_selected: Option<String>,
    /// „Verbindung prüfen“: angebotene Modelle (Vorschläge für die Modellfelder) und Meldung.
    ai_models: Vec<String>,
    ai_status: Option<String>,
    ai_models_rx: Option<std::sync::mpsc::Receiver<Vec<String>>>,
    /// „Assistent testen“.
    ai_steps: Option<Vec<crate::ai::agent::ProbeStep>>,
    ai_probe_rx: Option<std::sync::mpsc::Receiver<Vec<crate::ai::agent::ProbeStep>>>,
    /// Zuletzt gemessener Speicher (alle 2 s neu, das Lesen kostet ein wenig).
    mem: Option<(std::time::Instant, Option<u64>)>,
    /// Zeigegeräte für die Stiftwahl (`Some(None)` = System liefert den Stift selbst).
    pen_devices: Option<Option<Vec<String>>>,
    /// Je Speicherort: Papierkorb (Einträge, Bytes) und ob ein Verlauf geführt wird; alle paar
    /// Sekunden neu gelesen.
    trash: Option<(std::time::Instant, std::collections::HashMap<String, (usize, u64, bool)>)>,
    /// Beides wird im Hintergrund gelesen: auf Netzlaufwerken dauert es.
    backup_pick: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
    trash_job: Option<std::sync::mpsc::Receiver<std::collections::HashMap<String, (usize, u64, bool)>>>,
    activity_job: Option<std::sync::mpsc::Receiver<std::collections::HashMap<chrono::NaiveDate, u32>>>,
    /// Aktivität je Tag (Änderungen), alle paar Minuten neu gezählt.
    activity: Option<(std::time::Instant, std::collections::HashMap<chrono::NaiveDate, u32>)>,
}

/// `work` in einem eigenen Thread; das Fenster wird geweckt, sobald das Ergebnis da ist.
fn in_background<T: Send + 'static>(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> std::sync::mpsc::Receiver<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

/// Abschrift der Handschrift im Hintergrund: an/aus, womit, und was gerade passiert.
fn ink_settings(ui: &mut Ui, st: &mut State, env: &mut Env, ai: &pn_core::settings::AiSettings) {
    use crate::ai::background::{is_cloud_model, pick_profile};
    use crate::i18n::tr;
    let p = env.pal.clone();
    card_head(ui, env, "Spark", "Handschrift durchsuchbar machen");
    let get = |st: &State, key| st.settings.ui(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut on = st.settings.ui("inkBackground").and_then(|v| v.as_bool()).unwrap_or(false);
    if ui.checkbox(&mut on, RichText::new(tr("Handschrift im Hintergrund abschreiben").into_owned()).size(13.0).color(p.text)).changed() {
        st.settings.set_ui("inkBackground", serde_json::json!(on));
    }
    if on {
        ui.add_space(8.0);
        let mut chosen = get(st, "inkProfile");
        let automatic = tr("Automatisch (nur auf diesem Rechner)").into_owned();
        let label = |id: &str| ai.profiles.iter().find(|x| x.id == id).map(|x| format!("{} · {}", x.label, x.model));
        let selected = if chosen.is_empty() { automatic.clone() } else { label(&chosen).unwrap_or_else(|| tr("Profil fehlt").into_owned()) };
        egui::ComboBox::from_id_salt("ink-profile").width(ui.available_width().min(320.0)).selected_text(selected).show_ui(ui, |ui| {
            let mut changed = ui.selectable_value(&mut chosen, String::new(), automatic.clone()).changed();
            for prof in &ai.profiles {
                changed |= ui.selectable_value(&mut chosen, prof.id.clone(), format!("{} · {}", prof.label, prof.model)).changed();
            }
            if changed {
                st.settings.set_ui("inkProfile", serde_json::json!(chosen));
                // Ein Modellname gehört zu seinem Profil.
                st.settings.set_ui("inkModel", serde_json::json!(""));
            }
        });
        ui.add_space(6.0);
        let mut model = get(st, "inkModel");
        let field = egui::TextEdit::singleline(&mut model).hint_text(tr("Modellname, leer = automatisch wählen").into_owned()).desired_width(ui.available_width().min(320.0));
        if ui.add(field).changed() {
            st.settings.set_ui("inkModel", serde_json::json!(model));
        }
        ui.add_space(6.0);
        let warn = |ui: &mut Ui, text: &str| {
            ui.add(egui::Label::new(RichText::new(tr(text).into_owned()).size(12.5).color(Color32::from_rgb(0xb4, 0x53, 0x09))).wrap());
        };
        match pick_profile(ai, &get(st, "inkProfile")) {
            None => warn(ui, "Kein Modell auf diesem Rechner eingerichtet. Richte unten eines ein oder wähle oben ausdrücklich eines."),
            Some(prof) if !crate::ai::provider::is_local(&prof.base_url) || is_cloud_model(&model) || (model.is_empty() && is_cloud_model(prof.vision_model.as_deref().unwrap_or(&prof.model))) => {
                if !get(st, "inkProfile").is_empty() {
                    warn(ui, "Achtung: Dieses Modell läuft in der Cloud. Bilder deiner gesamten Handschrift werden an den Anbieter geschickt, und das kann Geld kosten.");
                }
            }
            Some(_) => {}
        }
        let status = &env.ink_status;
        if let Some(e) = &status.error {
            warn(ui, e);
        } else if let Some(m) = &status.model {
            ui.label(RichText::new(crate::i18n::tr_fmt("Modell: {} · {} Seiten warten", &[m, &status.waiting.to_string()])).size(12.0).color(p.dim));
        }
    }
    hint(ui, &p, "Damit findet die Suche auch Handgeschriebenes. Gearbeitet wird nur, wenn du eine halbe Minute nichts tust, Seite für Seite. „Automatisch“ nimmt ein Modell auf diesem Rechner, das Bilder lesen kann, und schickt nichts ins Netz.");
}

fn card<R>(ui: &mut Ui, p: &theme::Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(p.paper)
        .corner_radius(12)
        .stroke(egui::Stroke::new(1.0, p.divider_soft))
        .inner_margin(egui::Margin { left: 18, right: 18, top: 16, bottom: 16 })
        .show(ui, |ui| {
            ui.set_width((ui.available_width() - 2.0).min(640.0 - 36.0 - 2.0).max(100.0));
            add(ui)
        })
        .inner
}

fn card_head(ui: &mut Ui, env: &mut Env, icon: &'static str, label: &str) {
    let p = env.pal.clone();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), egui::Sense::hover());
    env.icons.paint(ui.painter(), icon, pos2(r.left() + 9.0, r.center().y), 18.0, p.text);
    text(ui, ui.painter(), pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, label, theme::bold(14.0), p.text);
    ui.add_space(12.0);
}

fn facts(ui: &mut Ui, p: &theme::Palette, rows: &[(String, String)], dt_bold: bool) {
    for (k, v) in rows {
        let stacked = ui.available_width() < 380.0;
        ui.with_layout(if stacked { egui::Layout::top_down(egui::Align::LEFT) } else { egui::Layout::left_to_right(egui::Align::TOP) }, |ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 2.0);
            let (r, _) = ui.allocate_exact_size(vec2(150.0, 18.0), egui::Sense::hover());
            let font = if dt_bold { theme::bold(13.0) } else { theme::body(13.0) };
            let c = if dt_bold { p.text } else { p.dim };
            text(ui, ui.painter(), r.left_top() + vec2(0.0, 1.0), Align2::LEFT_TOP, k, font, c);
            ui.add(egui::Label::new(RichText::new(v).size(13.0).color(p.text)).wrap());
        });
        ui.add_space(6.0);
    }
}

fn hint(ui: &mut Ui, p: &theme::Palette, s: &str) {
    ui.add_space(14.0);
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(560.0));
        ui.add(egui::Label::new(RichText::new(crate::i18n::tr(s).into_owned()).size(12.5).color(p.dim)).wrap());
    });
}

fn ghost(ui: &mut Ui, p: &theme::Palette, label: &str) -> bool {
    super::widgets::ghost_btn(ui, p, label, 12.0, 26.0, true).clicked()
}

fn primary(ui: &mut Ui, p: &theme::Palette, label: &str) -> bool {
    super::widgets::primary_btn(ui, p, label, 13.0, 32.0).clicked()
}

impl BackstageView {
    /// Schmal: Zurück oben, darunter die Bereiche als umbrechende Reihe.
    fn compact_nav(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, painter: &egui::Painter, rect: Rect, panel: Backstage) -> Rect {
        let p = env.pal.clone();
        let back = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(44.0, 44.0));
        let r = hit(ui, back, "bs-back");
        env.icons.paint(painter, "ArrowLeft", back.center(), 20.0, p.text);
        if r.clicked() {
            st.backstage = None;
        }
        text(ui, painter, pos2(back.right() + 6.0, back.center().y), Align2::LEFT_CENTER, "Einstellungen", theme::semibold(16.0), p.text);
        let (mut x, mut y) = (rect.left() + 12.0, back.bottom() + 6.0);
        for (b, _, label) in PANELS {
            let font = theme::semibold(13.0);
            let w = super::widgets::text_width(ui, label, font.clone()) + 28.0;
            if x + w > rect.right() - 12.0 {
                x = rect.left() + 12.0;
                y += 40.0;
            }
            let chip = Rect::from_min_size(pos2(x, y), vec2(w, 34.0));
            let resp = hit(ui, chip, ("bs-nav", label));
            let active = panel == b;
            painter.rect_filled(chip, 17.0, if active { p.accent_tint } else { theme::side_bg(&p) });
            text(ui, painter, chip.center(), Align2::CENTER_CENTER, label, font, if active { p.accent } else { p.text });
            if resp.clicked() {
                st.backstage = Some(b);
            }
            x = chip.right() + 8.0;
        }
        let y = y + 44.0;
        super::widgets::hline(painter, rect.left(), rect.right(), y, 1.0, p.divider_soft);
        Rect::from_min_max(pos2(rect.left(), y), rect.max)
    }

    fn wide_nav(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, painter: &egui::Painter, rect: Rect, panel: Backstage) -> Rect {
        let p = env.pal.clone();
            let nav = Rect::from_min_size(rect.min, vec2(236.0, rect.height()));
            painter.rect_filled(nav, 0.0, theme::side_bg(&p));
            super::widgets::vline(painter, nav.right(), nav.top(), nav.bottom(), 1.0, p.divider_soft);
            // Zurück
            let back = Rect::from_min_size(pos2(nav.left() + 10.0, nav.top() + 14.0), vec2(nav.width() - 20.0, 34.0));
            let r = hit(ui, back, "bs-back").tip("Zurück (Esc)");
            if r.hovered() {
                painter.rect_filled(back, 7.0, p.hover);
            }
            let bc = if r.hovered() { p.text } else { p.dim };
            env.icons.paint(painter, "ArrowLeft", pos2(back.left() + 10.0 + 8.0, back.center().y), 16.0, bc);
            text(ui, painter, pos2(back.left() + 36.0, back.center().y), Align2::LEFT_CENTER, "Zurück zur Seite", theme::body(13.0), bc);
            if r.clicked() {
                st.backstage = None;
            }
            let mut y = back.bottom() + 14.0;
            for (b, icon, label) in PANELS {
                let row = Rect::from_min_size(pos2(nav.left() + 10.0, y), vec2(nav.width() - 20.0, 36.0));
                let resp = hit(ui, row, ("bs-nav", label));
                let active = panel == b;
                let fg = if active { p.accent } else { p.text };
                if active {
                    painter.rect_filled(row, 7.0, p.accent_tint);
                } else if resp.hovered() {
                    painter.rect_filled(row, 7.0, p.hover);
                }
                env.icons.paint(painter, icon, pos2(row.left() + 10.0 + 8.0, row.center().y), 16.0, fg);
                let font = if active { theme::semibold(13.5) } else { theme::body(13.5) };
                text(ui, painter, pos2(row.left() + 36.0, row.center().y), Align2::LEFT_CENTER, label, font, fg);
                if resp.clicked() {
                    st.backstage = Some(b);
                }
                y = row.bottom() + 2.0;
            }
            // Unten: Version und Speichern
            let save = Rect::from_min_max(pos2(nav.left(), nav.bottom() - 12.0 - 40.0), pos2(nav.right(), nav.bottom() - 12.0));
            let sresp = hit(ui, save, "bs-save");
            if st.dirty && sresp.hovered() {
                painter.rect_filled(save.shrink2(vec2(10.0, 0.0)), 7.0, p.hover);
            }
            let sc = if st.dirty { p.text } else { p.dim };
            text(ui, painter, pos2(save.left() + 20.0, save.center().y), Align2::LEFT_CENTER, if st.dirty { "Jetzt speichern" } else { "Gespeichert" }, theme::body(13.5), sc);
            if sresp.clicked() && st.dirty {
                st.save();
            }
            text_spaced(ui, painter, pos2(nav.left() + 20.0, save.top() - 12.0 - 8.0), Align2::LEFT_CENTER, concat!("Project Notes v", env!("CARGO_PKG_VERSION")), theme::body(11.5), p.dim, 0.02);
        Rect::from_min_max(pos2(nav.right(), rect.top()), rect.max)
    }

    pub fn show(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env, _body: Rect) {
        let p = env.pal.clone();
        let full = ui.ctx().content_rect();
        let panel = st.backstage.unwrap_or(Backstage::Info);
        egui::Area::new(egui::Id::unique("backstage")).order(egui::Order::Middle).fixed_pos(full.min).show(ui.ctx(), |ui| {
            let (rect, _) = ui.allocate_exact_size(full.size(), egui::Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(rect, 0.0, p.bg);
            let narrow = rect.width() < super::compact::BREAKPOINT;
            let body = if narrow {
                self.compact_nav(ui, st, env, &painter, rect, panel)
            } else {
                self.wide_nav(ui, st, env, &painter, rect, panel)
            };

            // Inhalt
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink2(if narrow { vec2(14.0, 16.0) } else { vec2(42.0, 34.0) })));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let title = match panel {
                    Backstage::Info => "Informationen",
                    Backstage::Spaces => "Speicherorte",
                    Backstage::Assistant => "Assistent",
                    Backstage::Pen => "Stift",
                    Backstage::Shortcuts => "Tastenkürzel",
                };
                ui.label(RichText::new(crate::i18n::tr(title).into_owned()).font(egui::FontId::new(30.0, egui::FontFamily::Name(theme::BOLD.into()))).color(p.text));
                ui.add_space(22.0);
                match panel {
                    Backstage::Info => self.info(ui, st, env),
                    Backstage::Spaces => self.spaces(ui, st, env),
                    Backstage::Assistant => self.assistant(ui, st, env),
                    Backstage::Pen => self.pen(ui, st, env),
                    Backstage::Shortcuts => {
                        card(ui, &p, |ui| {
                            let rows: Vec<(String, String)> = SHORTCUTS.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                            facts(ui, &p, &rows, true);
                        });
                    }
                }
            });
        });
    }

    fn info(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        let p = env.pal.clone();
        if let (Some(doc), Some(file)) = (&st.doc, &st.current_file) {
            let name = file.rsplit('/').next().unwrap_or("").trim_end_matches(".page.json").to_string();
            let saved = st
                .mtime_ms
                .and_then(|m| {
                    use chrono::TimeZone;
                    chrono::Local.timestamp_millis_opt(m as i64).single()
                })
                .map(|d| d.format(if crate::i18n::lang() == crate::i18n::Lang::En { "%m/%d/%Y, %I:%M %p" } else { "%d.%m.%Y, %H:%M" }).to_string())
                .unwrap_or_else(|| "—".into());
            let rows = vec![
                ("Pfad".to_string(), file.clone()),
                ("Zuletzt gespeichert".to_string(), saved),
                ("Status".to_string(), if st.dirty { crate::i18n::tr("Ungespeicherte Änderungen").into_owned() } else { crate::i18n::tr("Alle Änderungen gespeichert").into_owned() }),
                ("Inhalt".to_string(), {
                    let (n, s) = (doc.page.elements.len(), doc.strokes.len());
                    let obj = if n == 1 { crate::i18n::tr("Objekt") } else { crate::i18n::tr("Objekte") };
                    let strich = if s == 1 { crate::i18n::tr("Strich") } else { crate::i18n::tr("Striche") };
                    format!("{n} {obj} · {s} {strich}")
                }),
            ];
            card(ui, &p, |ui| {
                card_head(ui, env, "Page", &name);
                facts(ui, &p, &rows, false);
            });
            ui.add_space(18.0);
        } else {
            ui.label(RichText::new(crate::i18n::tr("Keine Seite geöffnet.").into_owned()).size(12.5).color(p.dim));
            ui.add_space(14.0);
        }
        let mut sections = 0;
        let mut pages = 0;
        st.tree.for_each_section(|_, s| {
            sections += 1;
            pages += s.pages.len();
        });
        let rows = vec![
            ("Notizbücher".to_string(), st.tree.notebooks.len().to_string()),
            ("Abschnitte".to_string(), sections.to_string()),
            ("Seiten".to_string(), pages.to_string()),
        ];
        card(ui, &p, |ui| {
            card_head(ui, env, "Notebook", "Alle Speicherorte");
            facts(ui, &p, &rows, false);
        });

        // Aktivität wie bei GitHub: ein Kästchen je Tag, je dunkler, desto mehr geändert.
        if let Some(days) = self.activity_job.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.activity = Some((std::time::Instant::now(), days));
            self.activity_job = None;
        }
        if self.activity_job.is_none() && self.activity.as_ref().map(|(t, _)| t.elapsed() > std::time::Duration::from_secs(120)).unwrap_or(true) {
            let spaces = st.vault.reachable_spaces();
            self.activity_job = Some(in_background(ui.ctx(), move || activity_days(&spaces)));
        }
        let days = self.activity.as_ref().map(|(_, d)| d.clone()).unwrap_or_default();
        ui.add_space(18.0);
        card(ui, &p, |ui| {
            card_head(ui, env, "Pen", "Aktivität");
            ui.add_space(10.0);
            activity_chart(ui, &p, &days);
        });

        // Diese App: Version und Speicher.
        if self.mem.map(|(t, _)| t.elapsed() > std::time::Duration::from_secs(2)).unwrap_or(true) {
            self.mem = Some((std::time::Instant::now(), crate::memstat::process_memory()));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
        let mem = self.mem.and_then(|(_, m)| m).map(crate::memstat::format_mb).unwrap_or_else(|| crate::i18n::tr("nicht verfügbar").into_owned());
        let rows = vec![
            ("Version".to_string(), env!("CARGO_PKG_VERSION").to_string()),
            ("Arbeitsspeicher".to_string(), mem),
        ];
        ui.add_space(18.0);
        card(ui, &p, |ui| {
            card_head(ui, env, "Info", "Project Notes");
            facts(ui, &p, &rows, false);
        });

        let current_language = crate::i18n::lang();
        let mut selected_language = current_language;
        card(ui, &p, |ui| {
            card_head(ui, env, "Info", "Sprache");
            ui.horizontal(|ui| {
                ui.label(crate::i18n::tr("Oberflächensprache").into_owned());
                egui::ComboBox::from_id_salt("interface-language")
                    .selected_text(match selected_language {
                        crate::i18n::Lang::De => "Deutsch",
                        crate::i18n::Lang::En => "English",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut selected_language, crate::i18n::Lang::De, "Deutsch");
                        ui.selectable_value(&mut selected_language, crate::i18n::Lang::En, "English");
                    });
            });
        });
        if selected_language != current_language {
            crate::i18n::set_lang(selected_language);
            st.settings.set_ui("language", serde_json::json!(selected_language.code()));
        }
    }

    fn pen(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        let p = env.pal.clone();
        card(ui, &p, |ui| {
            card_head(ui, env, "Pen", "Zeichnen");
            let mut changed = false;
            changed |= ui.checkbox(&mut st.eraser_partial, RichText::new(crate::i18n::tr("Teilradierer: nur den berührten Teil eines Strichs löschen").into_owned()).size(13.0).color(p.text)).changed();
            ui.add_space(6.0);
            changed |= ui.checkbox(&mut st.shape_recognition, RichText::new(crate::i18n::tr("Formen erkennen: Linien, Kreise und Rechtecke nach dem Zeichnen begradigen").into_owned()).size(13.0).color(p.text)).changed();
            if changed {
                st.save_prefs();
            }
            hint(ui, &p, "Beide Optionen findest du auch im Reiter „Zeichnen“. Die Formerkennung greift nur bei Strichen, die eindeutig einer Form entsprechen. Mit Strg+Z lässt sie sich rückgängig machen.");
        });
        // Android liefert Stift und Radiererende selbst.
        if cfg!(target_os = "android") {
            return;
        }
        ui.add_space(18.0);
        if self.pen_devices.is_none() {
            self.pen_devices = Some(crate::shell::pen_devices());
        }
        card(ui, &p, |ui| {
            card_head(ui, env, "Pen", "Stiftgerät");
            match self.pen_devices.clone().flatten() {
                None => {
                    ui.label(RichText::new(crate::i18n::tr("Unter Wayland und Windows liefert das System die Stiftdaten selbst. Eine Auswahl ist nicht nötig.").into_owned()).size(12.5).color(p.dim));
                }
                Some(devices) => {
                    let current = st.settings.ui("penDevice").and_then(|v| v.as_str()).map(String::from);
                    let mut pick = current.clone();
                    egui::ComboBox::from_id_salt("pen-device")
                        .width(ui.available_width().min(420.0))
                        .selected_text(pick.clone().unwrap_or_else(|| crate::i18n::tr("Automatisch erkennen").into_owned()))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut pick, None, crate::i18n::tr("Automatisch erkennen").into_owned());
                            for d in &devices {
                                ui.selectable_value(&mut pick, Some(d.clone()), d.as_str());
                            }
                        });
                    if pick != current {
                        st.settings.set_ui("penDevice", pick.clone().map(serde_json::Value::String).unwrap_or(serde_json::Value::Null));
                        crate::shell::set_pen_device(pick);
                    }
                    ui.add_space(8.0);
                    if super::widgets::ghost_btn(ui, &p, "Geräte neu suchen", 12.0, 26.0, true).clicked() {
                        self.pen_devices = None;
                    }
                    hint(ui, &p, "Wähle hier das Gerät, falls mehrere Tablets angeschlossen sind oder der Stift als Maus erkannt wird. Das Radiererende wird mit erkannt. Die Auswahl gilt sofort.");
                }
            }
        });
    }

    fn spaces(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        let p = env.pal.clone();
        let spaces = st.spaces.clone();
        let mut action: Option<Box<dyn FnOnce(&mut State, &mut Env)>> = None;
        if let Some(map) = self.trash_job.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.trash = Some((std::time::Instant::now(), map));
            self.trash_job = None;
        }
        if self.trash_job.is_none() && self.trash.as_ref().is_none_or(|(t, _)| t.elapsed() > std::time::Duration::from_secs(2)) {
            let vault = st.vault.shared();
            let ids: Vec<String> = spaces.iter().filter(|s| s.available).map(|s| s.id.clone()).collect();
            self.trash_job = Some(in_background(ui.ctx(), move || {
                ids.into_iter()
                    .map(|id| {
                        let (n, bytes) = vault.trash_info(&id);
                        let history = vault.history_enabled(&id);
                        (id, (n, bytes, history))
                    })
                    .collect()
            }));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(2));
        let trash = self.trash.as_ref().map(|(_, m)| m.clone()).unwrap_or_default();
        let mut history = None;
        card(ui, &p, |ui| {
            card_head(ui, env, "Folder", "Eingerichtete Ordner");
            if spaces.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("Noch kein Speicherort eingerichtet.").into_owned()).size(12.5).color(p.dim));
            }
            for sp in &spaces {
                ui.add_space(10.0);
                // Schmal: Umbenennen und Entfernen unter die Angaben.
                let narrow = ui.available_width() < 420.0;
                ui.with_layout(if narrow { egui::Layout::top_down(egui::Align::LEFT) } else { egui::Layout::left_to_right(egui::Align::TOP) }, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - if narrow { 0.0 } else { 190.0 });
                        if let Some((id, buf)) = self.renaming.as_mut().filter(|(id, _)| *id == sp.id) {
                            let r = ui.add(egui::TextEdit::singleline(buf).font(theme::bold(14.0)));
                            if !r.has_focus() && !r.lost_focus() {
                                r.request_focus();
                            }
                            if r.lost_focus() {
                                let name = buf.trim().to_string();
                                let id = id.clone();
                                if !name.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                    action = Some(Box::new(move |st, _| st.rename_space(&id, &name)));
                                }
                                self.renaming = None;
                            }
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&sp.name).font(theme::bold(14.0)).color(p.text));
                                if !sp.available {
                                    ui.label(RichText::new(crate::i18n::tr("nicht erreichbar").into_owned()).italics().size(11.0).color(Color32::from_rgb(0xb4, 0x53, 0x09)));
                                }
                            });
                        }
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(&sp.path).size(12.0).color(p.text)).wrap());
                        if sp.available {
                            ui.add_space(8.0);
                            let known = trash.get(&sp.id).map(|t| t.2);
                            let mut on = known.unwrap_or(true);
                            let check = egui::Checkbox::new(&mut on, RichText::new(crate::i18n::tr("Versionsverlauf führen").into_owned()).size(12.5).color(p.text));
                            if ui.add_enabled(known.is_some(), check).changed() {
                                history = Some((sp.id.clone(), on));
                            }
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if ghost(ui, &p, "Sichern …") {
                                    env.archive = Some(super::ArchiveReq::Backup(sp.id.clone(), sp.name.clone()));
                                }
                                if ghost(ui, &p, "Importieren …") {
                                    env.archive = Some(super::ArchiveReq::Import(sp.id.clone()));
                                }
                                let (n, bytes) = trash.get(&sp.id).map(|t| (t.0, t.1)).unwrap_or((0, 0));
                                if n > 0 {
                                    let label = format!("Papierkorb leeren ({}, {})", if n == 1 { crate::i18n::tr("1 Eintrag").into_owned() } else { crate::i18n::tr_fmt("{} Einträge", &[&n.to_string()]) }, human_bytes(bytes));
                                    if ghost(ui, &p, &label) {
                                        let (id, name) = (sp.id.clone(), sp.name.clone());
                                        action = Some(Box::new(move |_, env| {
                                            env.confirm = Some(super::Confirm {
                                                text: format!("Papierkorb von „{name}“ endgültig leeren?\n\n{n} gelöschte Seiten und Ordner werden dabei endgültig entfernt."),
                                                ok: "Leeren".into(),
                                                action: Box::new(move |st: &mut State| match st.vault.empty_trash(&id) {
                                                    Ok(()) => st.set_notice("Papierkorb geleert.", None),
                                                    Err(e) => st.set_notice(&format!("Leeren fehlgeschlagen: {e}"), None),
                                                }),
                                            });
                                        }));
                                    }
                                } else if trash.contains_key(&sp.id) {
                                    ui.label(RichText::new(crate::i18n::tr("Papierkorb leer").into_owned()).size(12.0).color(p.dim));
                                }
                            });
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if ghost(ui, &p, "Entfernen") {
                            let (id, name, path) = (sp.id.clone(), sp.name.clone(), sp.path.clone());
                            action = Some(Box::new(move |_, env| {
                                env.confirm = Some(super::Confirm {
                                    text: format!("„{name}“ aus der Liste entfernen?\n\nDie Notizen bleiben im Ordner {path} liegen."),
                                    ok: "Entfernen".into(),
                                    action: Box::new(move |st: &mut State| st.remove_space(&id)),
                                });
                            }));
                        }
                        if ghost(ui, &p, "Umbenennen") {
                            self.renaming = Some((sp.id.clone(), sp.name.clone()));
                        }
                    });
                });
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 0.0, p.divider_soft);
            }
            ui.add_space(12.0);
            if primary(ui, &p, "Ordner hinzufügen …") {
                env.pick_space = true;
            }
            hint(
                ui,
                &p,
                "Jeder Ordner ist ein Speicherort. Die Notizbücher aller Speicherorte stehen zusammen in einer Liste, jeweils unter dem Namen ihres Speicherorts. Liegt ein Ordner in einem synchronisierten Verzeichnis, bleiben deine Notizen auf allen Geräten aktuell.\n\n„Sichern“ speichert alle Notizbücher eines Speicherorts in einer .projectnotes-Datei. „Importieren“ lädt eine solche Datei wieder ein, egal ob einzelnes Notizbuch oder ganze Sicherung. Jedes Notizbuch darin wird neu angelegt, nichts wird überschrieben.\n\nDer Versionsverlauf hält frühere Stände jeder Seite im Ordner selbst fest. Ausgeschaltet kommen keine neuen dazu, vorhandene bleiben; die Einstellung gilt für alle Geräte, die den Ordner nutzen.",
            );
        });
        if let Some((id, on)) = history {
            if let Err(e) = st.vault.set_history_enabled(&id, on) {
                st.set_notice(&format!("Einstellung konnte nicht gespeichert werden: {e}"), None);
            } else if let Some(t) = self.trash.as_mut().and_then(|(_, m)| m.get_mut(&id)) {
                t.2 = on;
            }
            // Ein laufendes Lesen könnte noch den alten Stand bringen.
            self.trash_job = None;
        }
        if let Some(a) = action {
            a(st, env);
        }
        ui.add_space(18.0);
        self.backups(ui, st, env);
    }

    fn backups(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        let p = env.pal.clone();
        if let Some(dir) = self.backup_pick.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if let Some(dir) = dir {
                st.settings.set_ui("backupDir", serde_json::json!(dir.to_string_lossy()));
            }
            self.backup_pick = None;
        }
        card(ui, &p, |ui| {
            card_head(ui, env, "Folder", "Automatische Sicherungen");
            let days = st.settings.ui("backupDays").and_then(|v| v.as_u64()).unwrap_or(0);
            ui.horizontal_wrapped(|ui| {
                for (value, label) in [(0u64, "Aus"), (1, "Täglich"), (7, "Wöchentlich")] {
                    if ui.radio(days == value, RichText::new(crate::i18n::tr(label).into_owned()).size(13.0).color(p.text)).clicked() {
                        st.settings.set_ui("backupDays", serde_json::json!(value));
                    }
                }
            });
            ui.add_space(8.0);
            let dir = super::backup_dir(&st.settings);
            ui.add(egui::Label::new(RichText::new(dir.display().to_string()).size(12.0).color(p.text)).wrap());
            ui.add_space(6.0);
            if ghost(ui, &p, "Ordner wählen …") && self.backup_pick.is_none() {
                let title = crate::i18n::tr("Ordner für Sicherungen wählen").into_owned();
                self.backup_pick = Some(in_background(ui.ctx(), move || crate::dialogs::pick_directory(&title)));
            }
            hint(ui, &p, "Gesichert wird jeder erreichbare Speicherort als .projectnotes-Datei, während die App läuft. Die fünf neusten Sicherungen je Speicherort bleiben erhalten. Wiederherstellen kannst du sie oben mit „Importieren“.");
        });
    }

    fn assistant(&mut self, ui: &mut Ui, st: &mut State, env: &mut Env) {
        let p = env.pal.clone();
        let cfg = self.ai.get_or_insert_with(|| crate::secrets::load_ai(&st.settings)).clone();
        let selected = self.ai_selected.clone().or_else(|| Some(cfg.active_id.clone()));
        let mut next = cfg.clone();
        let mut changed = false;
        card(ui, &p, |ui| {
            card_head(ui, env, "Spark", "Verhalten");
            let mut ask = st.settings.ui("aiConfirmEdits").and_then(|v| v.as_bool()).unwrap_or(true);
            if ui.checkbox(&mut ask, RichText::new(crate::i18n::tr("Vor Änderungen an Seiten fragen").into_owned()).size(13.0).color(p.text)).changed() {
                st.settings.set_ui("aiConfirmEdits", serde_json::json!(ask));
            }
            hint(ui, &p, "Aus: Der Assistent ändert Seiten direkt. Änderungen lassen sich jederzeit mit Strg+Z rückgängig machen. Tippe im Chat „/“, um die Befehle zu sehen.");
        });
        ui.add_space(18.0);
        card(ui, &p, |ui| ink_settings(ui, st, env, &cfg));
        ui.add_space(18.0);
        card(ui, &p, |ui| {
            card_head(ui, env, "Spark", "Eingerichtete Modelle");
            for prof in &cfg.profiles {
                ui.horizontal(|ui| {
                    let is_sel = selected.as_deref() == Some(prof.id.as_str());
                    let w = ui.available_width() - 130.0;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 40.0), egui::Sense::click());
                    if is_sel {
                        ui.painter().rect_filled(r, theme::R_SM, p.accent_tint);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(r, theme::R_SM, p.hover);
                    }
                    text_raw(ui, ui.painter(), r.left_top() + vec2(8.0, 4.0), Align2::LEFT_TOP, &prof.label, theme::semibold(13.0), p.text);
                    let sub = format!(
                        "{} · {}",
                        if prof.model.is_empty() { crate::i18n::tr("kein Modell") } else { std::borrow::Cow::Borrowed(prof.model.as_str()) },
                        if prof.base_url.is_empty() { crate::i18n::tr("keine Adresse") } else { std::borrow::Cow::Borrowed(prof.base_url.as_str()) }
                    );
                    text_raw(ui, ui.painter(), r.left_top() + vec2(8.0, 22.0), Align2::LEFT_TOP, &sub, theme::body(11.5), p.dim);
                    if resp.clicked() {
                        self.ai_selected = Some(prof.id.clone());
                    }
                    let active = prof.id == cfg.active_id;
                    if ghost(ui, &p, if active { "aktiv" } else { "aktivieren" }) {
                        next.active_id = prof.id.clone();
                        changed = true;
                    }
                    if ghost(ui, &p, "×") {
                        next.profiles.retain(|x| x.id != prof.id);
                        if next.active_id == prof.id {
                            next.active_id = next.profiles.first().map(|x| x.id.clone()).unwrap_or_default();
                        }
                        changed = true;
                    }
                });
                ui.add_space(4.0);
            }
            if cfg.profiles.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("Noch kein Modell eingerichtet. Füge unten eines hinzu.").into_owned()).size(12.5).color(p.dim));
            }
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                for pr in &PRESETS {
                    let preset_label = format!("+ {}", crate::i18n::tr(pr.label));
                    if super::widgets::ghost_btn(ui, &p, &preset_label, 12.5, 26.0, true).tip(pr.hint).clicked() {
                        let mut prof = (pr.profile)();
                        prof.id = format!("{}-{}", pr.id, radix36(chrono::Utc::now().timestamp_millis() as u64));
                        if next.active_id.is_empty() {
                            next.active_id = prof.id.clone();
                        }
                        self.ai_selected = Some(prof.id.clone());
                        next.profiles.push(prof);
                        changed = true;
                    }
                }
            });
        });
        ui.add_space(18.0);
        if let Some(cur_id) = selected {
            if let Some(idx) = next.profiles.iter().position(|x| x.id == cur_id) {
                card(ui, &p, |ui| {
                    let label = next.profiles[idx].label.clone();
                    card_head(ui, env, "Spark", &label);
                    let prof = &mut next.profiles[idx];
                    let field = |ui: &mut Ui, k: &str, v: &mut String, hint_text: &str, password: bool| -> bool {
                        let mut ch = false;
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(150.0, 26.0), egui::Sense::hover());
                            text(ui, ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, k, theme::body(13.0), p.dim);
                            ch = ui.add(egui::TextEdit::singleline(v).hint_text(crate::i18n::tr(hint_text).into_owned()).password(password).desired_width(ui.available_width())).changed();
                        });
                        ui.add_space(6.0);
                        ch
                    };
                    changed |= field(ui, "Name", &mut prof.label, "", false);
                    changed |= field(ui, "Adresse", &mut prof.base_url, "http://localhost:11434", false);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(150.0, 26.0), egui::Sense::hover());
                        text(ui, ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, "Protokoll", theme::body(13.0), p.dim);
                        egui::ComboBox::from_id_salt("ai-provider")
                            .selected_text(if prof.provider == "ollama" { crate::i18n::tr("Ollama (/api/chat)").into_owned() } else { crate::i18n::tr("OpenAI-kompatibel (/v1)").into_owned() })
                            .show_ui(ui, |ui| {
                                changed |= ui.selectable_value(&mut prof.provider, "ollama".into(), crate::i18n::tr("Ollama (/api/chat)").into_owned()).changed();
                                changed |= ui.selectable_value(&mut prof.provider, "openai".into(), crate::i18n::tr("OpenAI-kompatibel (/v1)").into_owned()).changed();
                            });
                    });
                    ui.add_space(6.0);
                    let mut key = prof.api_key.clone().unwrap_or_default();
                    if field(ui, "Schlüssel", &mut key, "Nur für Cloud-Dienste nötig", true) {
                        prof.api_key = if key.is_empty() { None } else { Some(key) };
                        changed = true;
                    }
                    let models = self.ai_models.clone();
                    let suggest = |ui: &mut Ui, v: &mut String, id: &str| -> bool {
                        let mut ch = false;
                        if !models.is_empty() {
                            ui.horizontal(|ui| {
                                ui.add_space(150.0 + ui.spacing().item_spacing.x);
                                egui::ComboBox::from_id_salt(id).selected_text(RichText::new(crate::i18n::tr("Vorschläge").into_owned()).size(12.0).color(p.dim)).show_ui(ui, |ui| {
                                    for m in &models {
                                        if ui.selectable_label(v == m, m).clicked() {
                                            *v = m.clone();
                                            ch = true;
                                        }
                                    }
                                });
                            });
                            ui.add_space(6.0);
                        }
                        ch
                    };
                    changed |= field(ui, "Text-Modell", &mut prof.model, "z. B. gemma4", false);
                    changed |= suggest(ui, &mut prof.model, "ai-model-suggest");
                    let mut vm = prof.vision_model.clone().unwrap_or_default();
                    let vch = field(ui, "Bild-Modell", &mut vm, "Leer lassen für dasselbe Modell", false) | suggest(ui, &mut vm, "ai-vision-suggest");
                    if vch {
                        prof.vision_model = if vm.is_empty() { None } else { Some(vm) };
                        changed = true;
                    }
                    let prof_now = prof.clone();
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, &p, "Verbindung prüfen") && self.ai_models_rx.is_none() {
                            self.ai_status = Some("Verbinde …".into());
                            let (tx, rx) = std::sync::mpsc::channel();
                            self.ai_models_rx = Some(rx);
                            let ctx = ui.ctx().clone();
                            let prof = prof_now.clone();
                            std::thread::spawn(move || {
                                let _ = tx.send(crate::ai::provider::Provider::for_profile(&prof).list_models());
                                ctx.request_repaint();
                            });
                        }
                        let probing = self.ai_probe_rx.is_some();
                        if super::widgets::ghost_btn(ui, &p, if probing { "Teste …" } else { "Assistent testen" }, 12.0, 32.0, !probing).clicked() {
                            self.ai_steps = None;
                            let (tx, rx) = std::sync::mpsc::channel();
                            self.ai_probe_rx = Some(rx);
                            let ctx = ui.ctx().clone();
                            let prof = prof_now.clone();
                            std::thread::spawn(move || {
                                let _ = tx.send(crate::ai::agent::probe(&prof));
                                ctx.request_repaint();
                            });
                        }
                    });
                    if let Some(rx) = &self.ai_models_rx {
                        if let Ok(list) = rx.try_recv() {
                            self.ai_status = Some(if list.is_empty() { "Keine Antwort. Prüfe, ob der Dienst läuft und Adresse und Schlüssel stimmen.".into() } else { if list.len() == 1 { "1 Modell erreichbar.".to_string() } else { format!("{} Modelle erreichbar.", list.len()) } });
                            self.ai_models = list;
                            self.ai_models_rx = None;
                        }
                    }
                    if let Some(rx) = &self.ai_probe_rx {
                        if let Ok(steps) = rx.try_recv() {
                            self.ai_steps = Some(steps);
                            self.ai_probe_rx = None;
                        }
                    }
                    if let Some(st_) = &self.ai_status {
                        hint(ui, &p, st_);
                    }
                    if let Some(steps) = &self.ai_steps {
                        ui.add_space(8.0);
                        for s in steps {
                            let mut job = egui::text::LayoutJob::default();
                            let (mark, color) = if s.ok { ("✓", Color32::from_rgb(0x15, 0x80, 0x3d)) } else { ("✕", Color32::from_rgb(0xb4, 0x23, 0x18)) };
                            job.append(mark, 0.0, egui::TextFormat { font_id: theme::bold(13.0), color, ..Default::default() });
                            job.append("  ", 0.0, egui::TextFormat { font_id: theme::body(13.0), color: p.text, ..Default::default() });
                            job.append(&crate::i18n::tr_fmt("{}:", &[&crate::i18n::tr(&s.name)]), 0.0, egui::TextFormat { font_id: theme::bold(13.0), color: p.text, ..Default::default() });
                            job.append(&format!(" {}", crate::i18n::tr(&s.detail)), 0.0, egui::TextFormat { font_id: theme::body(13.0), color: p.text, ..Default::default() });
                            job.wrap.max_width = 560.0;
                            ui.label(job);
                            ui.add_space(4.0);
                        }
                    }
                    hint(
                        ui,
                        &p,
                        "Nach der Prüfung schlagen die Modellfelder die Namen vor, die der Dienst anbietet. Handschrift liest das Bild-Modell, es muss also Bilder verarbeiten können (z. B. gemma4). Das Ergebnis wird neben der Seite in einer .ink.json gespeichert und nur neu berechnet, wenn sich die Striche ändern.",
                    );
                });
            }
        }
        if changed {
            crate::secrets::save_ai(&mut st.settings, &next);
            self.ai = Some(next);
        }
    }
}

fn radix36(mut n: u64) -> String {
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut s = Vec::new();
    while n > 0 {
        s.push(digits[(n % 36) as usize]);
        n /= 36;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

fn human_bytes(b: u64) -> String {
    let b = b as f64;
    let sep = |s: String| if crate::i18n::lang() == crate::i18n::Lang::En { s } else { s.replace('.', ",") };
    if b < 1024.0 * 1024.0 {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    } else if b < 1024.0 * 1024.0 * 1024.0 {
        sep(format!("{:.1} MB", b / 1024.0 / 1024.0))
    } else {
        sep(format!("{:.1} GB", b / 1024.0 / 1024.0 / 1024.0))
    }
}

/// Änderungen je Tag aus den Dateien der Speicherorte: Seitendateien (Änderungszeit),
/// Strich-Häppchen (ULID = Anlegezeit, dazu Änderungszeit) und eingefügte Dateien.
/// Je Datei zählt ein Tag höchstens einmal.
fn activity_days(spaces: &[(String, std::path::PathBuf)]) -> std::collections::HashMap<chrono::NaiveDate, u32> {
    use chrono::TimeZone;
    let mut out = std::collections::HashMap::new();
    let day = |ms: f64| chrono::Local.timestamp_millis_opt(ms as i64).single().map(|d| d.date_naive());
    let mtime = |p: &std::path::Path| {
        std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as f64)
    };
    let mut stack: Vec<(std::path::PathBuf, usize)> = spaces.iter().map(|(_, p)| (p.clone(), 0)).collect();
    let mut seen = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > 200_000 {
                return out;
            }
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if name != ".trash" && depth < 8 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let mut ds = Vec::new();
            let in_strokes = dir.parent().and_then(|p| p.file_name()).map(|n| n == ".strokes").unwrap_or(false);
            let in_assets = dir.file_name().map(|n| n == "assets").unwrap_or(false);
            if name.ends_with(".page.json") || in_assets {
                ds.extend(mtime(&path).and_then(day));
            } else if in_strokes && name.ends_with(".json") {
                if let Some(u) = name.get(..26).and_then(|u| ulid::Ulid::from_string(u).ok()) {
                    ds.extend(day(u.timestamp_ms() as f64));
                }
                ds.extend(mtime(&path).and_then(day));
            }
            ds.sort();
            ds.dedup();
            for d in ds {
                *out.entry(d).or_insert(0) += 1;
            }
        }
    }
    out
}

/// Kästchen-Raster der letzten Wochen (Spalten = Wochen ab Montag, Zeilen = Wochentage).
fn activity_chart(ui: &mut Ui, p: &theme::Palette, days: &std::collections::HashMap<chrono::NaiveDate, u32>) {
    use chrono::{Datelike, Duration};
    const CELL: f32 = 11.0;
    const GAP: f32 = 3.0;
    const LEFT: f32 = 26.0;
    const TOP: f32 = 16.0;
    let w = ui.available_width();
    let weeks = (((w - LEFT) / (CELL + GAP)).floor() as i64).clamp(10, 53);
    let today = chrono::Local::now().date_naive();
    let this_monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let start = this_monday - Duration::weeks(weeks - 1);
    let max = (start.iter_days().take_while(|d| *d <= today).filter_map(|d| days.get(&d)).copied().max().unwrap_or(0)).max(1);
    let total: u32 = start.iter_days().take_while(|d| *d <= today).filter_map(|d| days.get(&d)).sum();
    let active = start.iter_days().take_while(|d| *d <= today).filter(|d| days.get(d).copied().unwrap_or(0) > 0).count();

    let h = TOP + 7.0 * (CELL + GAP);
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
    let painter = ui.painter_at(r);
    const MONTHS_DE: [&str; 12] = ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];
    const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let months: &[&str; 12] = if crate::i18n::lang() == crate::i18n::Lang::En { &MONTHS_EN } else { &MONTHS_DE };
    let wd: [&str; 7] = if crate::i18n::lang() == crate::i18n::Lang::En { ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] } else { ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"] };
    for (row, label) in [(0, wd[0]), (2, wd[2]), (4, wd[4])] {
        painter.text(pos2(r.left(), r.top() + TOP + row as f32 * (CELL + GAP) + CELL / 2.0), Align2::LEFT_CENTER, label, theme::body(11.5), p.dim);
    }
    let empty = p.hover_strong;
    let level = |n: u32| -> Color32 {
        if n == 0 {
            return empty;
        }
        let f = n as f32 / max as f32;
        let a = if f <= 0.25 { 0.3 } else if f <= 0.5 { 0.5 } else if f <= 0.75 { 0.75 } else { 1.0 };
        p.accent.gamma_multiply(a)
    };
    let hover = resp.hover_pos();
    let mut tip = None;
    let mut last_month = None;
    for wk in 0..weeks {
        let monday = start + Duration::weeks(wk);
        let x = r.left() + LEFT + wk as f32 * (CELL + GAP);
        if last_month != Some(monday.month()) {
            if last_month.is_some() || monday.day() <= 7 {
                painter.text(pos2(x, r.top()), Align2::LEFT_TOP, months[monday.month0() as usize], theme::body(11.5), p.dim);
            }
            last_month = Some(monday.month());
        }
        for dow in 0..7 {
            let d = monday + Duration::days(dow);
            if d > today {
                break;
            }
            let cell = Rect::from_min_size(pos2(x, r.top() + TOP + dow as f32 * (CELL + GAP)), vec2(CELL, CELL));
            let n = days.get(&d).copied().unwrap_or(0);
            painter.rect_filled(cell, 2.5, level(n));
            if d == today {
                painter.rect_stroke(cell, 2.5, egui::Stroke::new(1.0, p.text.gamma_multiply(0.5)), egui::StrokeKind::Outside);
            }
            if hover.is_some_and(|h| cell.expand(GAP / 2.0).contains(h)) {
                let what = match n {
                    0 => crate::i18n::tr("Keine Änderungen").into_owned(),
                    1 => crate::i18n::tr("1 Änderung").into_owned(),
                    n => crate::i18n::tr_fmt("{} Änderungen", &[&n.to_string()]),
                };
                tip = Some(if crate::i18n::lang() == crate::i18n::Lang::En {
                    format!("{what} on {}", d.format("%m/%d/%Y"))
                } else {
                    format!("{what} am {}", d.format("%d.%m.%Y"))
                });
            }
        }
    }
    if let Some(t) = tip {
        resp.tip(t);
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let changes = if total == 1 { crate::i18n::tr("Änderung") } else { crate::i18n::tr("Änderungen") };
        let days = if active == 1 { crate::i18n::tr("Tag") } else { crate::i18n::tr("Tagen") };
        let weeks_w = if weeks == 1 { crate::i18n::tr("Woche") } else { crate::i18n::tr("Wochen") };
        let summary = crate::i18n::tr_fmt(
            "{} {} an {} {} in den letzten {} {}",
            &[&total.to_string(), &changes, &active.to_string(), &days, &weeks.to_string(), &weeks_w],
        );
        ui.label(RichText::new(summary).size(12.0).color(p.dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new(crate::i18n::tr("mehr").into_owned()).size(11.0).color(p.dim));
            for a in [1.0, 0.75, 0.5, 0.3] {
                let (c, _) = ui.allocate_exact_size(vec2(CELL, CELL), egui::Sense::hover());
                ui.painter().rect_filled(c, 2.5, p.accent.gamma_multiply(a));
            }
            let (c, _) = ui.allocate_exact_size(vec2(CELL, CELL), egui::Sense::hover());
            ui.painter().rect_filled(c, 2.5, empty);
            ui.label(RichText::new(crate::i18n::tr("weniger").into_owned()).size(11.0).color(p.dim));
        });
    });
}
