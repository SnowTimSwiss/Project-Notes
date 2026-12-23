//! Suche im Menüband (SearchBox.tsx): Treffer erscheinen 150 ms nach dem Tippen unter dem Feld.
//! Gesucht wird in einem eigenen Thread, damit das Tippen nie hängt.

use super::state::State;
use super::theme;
use super::widgets::*;
use super::Env;
use egui::{pos2, vec2, Align2, Rect, Sense, Ui};
use pn_core::search::{SearchCache, SearchHit};
use pn_core::vault::Vault;
use pn_core::VaultTree;
use std::sync::mpsc::{channel, Receiver, Sender};

struct Job {
    seq: u64,
    query: String,
    vault: Vault,
    tree: VaultTree,
    scope: Option<String>,
    limit: Option<usize>,
}

/// Suche im Hintergrund; dieselbe Instanz bedient Suchfeld und Verknüpfungsauswahl.
pub struct Searcher {
    tx: Sender<Job>,
    rx: Receiver<(u64, Vec<SearchHit>)>,
    seq: u64,
    pub results: Vec<SearchHit>,
    /// Anfrage, zu der `results` gehören.
    pub answered: String,
    pending: Option<(String, f64)>,
    asked: String,
}

impl Searcher {
    pub fn new(ctx: &egui::Context) -> Searcher {
        let (tx, jobs) = channel::<Job>();
        let (out, rx) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("search".into())
            .spawn(move || {
                let mut cache = SearchCache::default();
                while let Ok(mut job) = jobs.recv() {
                    // Nur die neueste Anfrage zählt.
                    while let Ok(newer) = jobs.try_recv() {
                        job = newer;
                    }
                    let hits = cache.search(&job.vault, &job.tree, &job.query, job.scope.as_deref(), job.limit);
                    if out.send((job.seq, hits)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("Suchthread");
        Searcher { tx, rx, seq: 0, results: Vec::new(), answered: String::new(), pending: None, asked: String::new() }
    }

    /// Ergebnisse verwerfen; die Anfrage wird gleich neu gestellt.
    pub fn forget(&mut self) {
        self.results.clear();
        self.answered.clear();
        self.asked.clear();
        self.pending = None;
        // Was noch unterwegs ist, gehört zum alten Stand.
        self.seq += 1;
    }

    /// Jedes Bild aufrufen: wartet die Pause ab, schickt die Anfrage und holt Ergebnisse ab.
    pub fn update(&mut self, ui: &Ui, st: &State, query: &str) {
        let now = ui.input(|i| i.time);
        let q = query.trim().to_string();
        if q.is_empty() {
            self.results.clear();
            self.answered.clear();
            self.pending = None;
            self.asked.clear();
        } else if q != self.asked && self.pending.as_ref().map(|p| p.0 != q).unwrap_or(true) {
            self.pending = Some((q, now + 0.15));
        }
        if let Some((pq, at)) = self.pending.clone() {
            if now >= at {
                self.seq += 1;
                let _ = self.tx.send(Job { seq: self.seq, query: pq.clone(), vault: st.vault.reader(), tree: st.tree.clone(), scope: None, limit: None });
                self.asked = pq;
                self.pending = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(at - now));
            }
        }
        while let Ok((seq, hits)) = self.rx.try_recv() {
            if seq == self.seq {
                self.results = hits;
                self.answered = self.asked.clone();
            }
        }
    }
}

/// Trefferliste unter dem Suchfeld. Gibt die gewählte Datei zurück.
pub fn results_popup(ui: &Ui, env: &Env, st: &State, anchor: Rect, searcher: &Searcher) -> Option<String> {
    let p = &env.pal;
    let mut picked = None;
    egui::Area::new(egui::Id::unique("search-results"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor.left_bottom() + vec2(0.0, 4.0))
        .show(ui.ctx(), |ui| {
            let w = anchor.width();
            let pad = 12.0;
            // Höhe jeder Zeile vorab, damit Rahmen und Schatten passen.
            let rows: Vec<(f32, &SearchHit)> = searcher
                .results
                .iter()
                .map(|h| {
                    let snip = if h.snippet.is_empty() { 0.0 } else { 2.0 + snippet_galley(ui, &h.snippet, w - 2.0 * pad, p.dim).size().y };
                    (8.0 + 21.0 + 16.5 + snip + 8.0 + 1.0, h)
                })
                .collect();
            let content_h: f32 = if rows.is_empty() { 14.0 * 2.0 + 19.5 } else { rows.iter().map(|r| r.0).sum() };
            let h = content_h.min(360.0) + 2.0;
            let (outer, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            shadow_md(ui.painter(), outer, st.dark);
            ui.painter().rect_filled(outer, theme::R_LG, p.paper);
            let inner = outer.shrink(1.0);
            if rows.is_empty() {
                text(ui, ui.painter(), pos2(inner.left() + 12.0, inner.top() + 14.0 + 9.75), Align2::LEFT_CENTER, "Keine Treffer.", theme::body(13.0), p.dim);
            } else {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                egui::ScrollArea::vertical().max_height(inner.height()).auto_shrink([false, false]).show(&mut child, |ui| {
                    for (rh, hitr) in &rows {
                        let (r, resp) = ui.allocate_exact_size(vec2(inner.width(), *rh), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(r.shrink2(egui::vec2(4.0, 0.0)), 7.0, p.hover);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let x = r.left() + pad;
                        let mut y = r.top() + 8.0;
                        let g = galley_elided_raw(ui, &hitr.title, theme::semibold(14.0), p.text, r.width() - 2.0 * pad);
                        put(ui.painter(), g, pos2(x, y + 10.5), Align2::LEFT_CENTER);
                        y += 21.0;
                        let g = galley_elided_raw(ui, &format!("{} › {}", hitr.notebook, hitr.section), theme::body(11.0), p.dim, r.width() - 2.0 * pad);
                        put(ui.painter(), g, pos2(x, y + 8.25), Align2::LEFT_CENTER);
                        y += 16.5;
                        if !hitr.snippet.is_empty() {
                            let g = snippet_galley(ui, &hitr.snippet, r.width() - 2.0 * pad, p.dim);
                            ui.painter().galley(pos2(x, y + 2.0), g, p.dim);
                        }
                        hline(ui.painter(), r.left(), r.right(), r.bottom() - 0.5, 1.0, p.divider_soft);
                        if resp.clicked() {
                            picked = Some(hitr.file.clone());
                        }
                    }
                });
            }
            ui.painter().rect_stroke(outer, theme::R_LG, egui::Stroke::new(1.0, p.divider_soft), egui::StrokeKind::Inside);
        });
    picked
}

/// Ausschnitt: 12 px, höchstens zwei Zeilen (-webkit-line-clamp: 2).
fn snippet_galley(ui: &Ui, s: &str, width: f32, color: egui::Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(s.to_string(), egui::text::TextFormat { font_id: theme::body(12.0), color, line_height: Some(18.0), ..Default::default() });
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
    ui.fonts_mut(|f| f.layout_job(job))
}
