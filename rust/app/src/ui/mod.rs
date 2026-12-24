//! Die Oberfläche: Menüband, Spalten, Seite und Dialoge (Port von `App.tsx`).

pub mod assistant;
pub mod backstage;
pub mod chatmd;
pub mod canvas;
mod compact;
pub mod colorpick;
pub mod doc;
pub mod dnd;
pub mod island;
pub mod mathlayout;
pub mod editor;
pub mod icons;
mod icons_data;
pub mod pagelist;
pub mod rail;
pub mod ribbon;
pub mod pdf;
pub mod export_pdf;
pub mod history;
pub mod import;
pub mod richtext;
pub mod search;
pub mod setup;
pub mod linkpicker;
pub mod lockdialog;
pub mod tagspanel;
pub mod shapes;
pub mod splitview;
pub mod state;
pub mod theme;
pub mod widgets;

use crate::shell::{FrameOutput, PenEvent, ShellApp};
use egui::{pos2, vec2, Align2, Color32, Key, Rect, Ui};
use state::{State, Tool, Viewport};
use std::path::PathBuf;
use theme::Palette;
use widgets::*;

/// Befehl an den Texteditor (aus dem Menüband oder per Tastenkürzel).
/// Kleinste Breiten, wenn das Fenster schmal ist: Seite, Assistent, linke Spalten.
const BACKUP_CHECK: std::time::Duration = std::time::Duration::from_secs(3600);

/// Zielordner der automatischen Sicherungen. Ohne Wahl im Datenordner, also ausserhalb
/// synchronisierter Ordner.
pub fn backup_dir(settings: &pn_core::settings::Settings) -> std::path::PathBuf {
    settings
        .ui("backupDir")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(Into::into)
        .unwrap_or_else(|| pn_core::platform::user_data_dir().join("backups"))
}

const MIN_MAIN_W: f32 = 280.0;
const AI_MIN_W: f32 = 260.0;
const MIN_PANE_W: f32 = 140.0;

#[derive(Clone, Debug, PartialEq)]
pub enum FormatCmd {
    Block(&'static str),
    FontSize(u32),
    /// Mitgelieferte Schrift; None = Standard.
    Font(Option<&'static str>),
    StepSize(i32),
    Bold,
    Italic,
    Underline,
    Strike,
    Color(String),
    Highlight(String),
    ClearFormat,
    BulletList,
    NumberList,
    Indent(i32),
    Align(&'static str),
    Tag(&'static str),
}

pub struct Confirm {
    pub text: String,
    pub ok: String,
    pub action: Box<dyn FnOnce(&mut State) + Send>,
}

fn open_copies_dir() -> PathBuf {
    std::env::temp_dir().join(format!("project-notes-open-{}", std::process::id()))
}

fn remove_open_copies() {
    let _ = std::fs::remove_dir_all(open_copies_dir());
}

/// Entschlüsselte Kopie in einem Ordner, den nur der eigene Benutzer lesen kann.
fn open_copy(source: &std::path::Path, name: &str) -> std::io::Result<PathBuf> {
    let dir = open_copies_dir();
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let copy = dir.join(std::path::Path::new(name).file_name().unwrap_or_default());
    std::fs::write(&copy, pn_core::lock::read(source)?)?;
    Ok(copy)
}

/// Laufende Dialoge und Hintergrundarbeit.
enum Job {
    Folder(std::sync::mpsc::Receiver<Option<PathBuf>>),
    Files(std::sync::mpsc::Receiver<Vec<PathBuf>>),
    Export(std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>),
    Import(std::sync::mpsc::Receiver<Result<Option<Vec<String>>, String>>),
    Pdf(std::sync::mpsc::Receiver<Result<Option<PathBuf>, String>>),
}

/// Archiv-Wünsche aus den Menüs.
pub enum ArchiveReq {
    Export(String),
    Import(String),
    /// Sicherung eines ganzen Speicherorts (Id, Name).
    Backup(String, String),
    /// Eine von aussen geöffnete .projectnotes-Datei.
    External(PathBuf),
}

/// Was die Teilansichten gemeinsam brauchen.
pub struct Env {
    /// Handy-Ansicht (eine Spalte) in diesem Bild.
    pub compact: bool,
    pub activated: Option<compact::Activated>,
    pub pal: Palette,
    pub icons: icons::Icons,
    pub confirm: Option<Confirm>,
    /// Passwortdialog für einen Abschnitt.
    pub lock: Option<lockdialog::LockDialog>,
    pub drag_page: Option<String>,
    pub drag_page_release: bool,
    pub pick_space: bool,
    /// Stand der Abschrift im Hintergrund (für die Einstellungen).
    pub ink_status: crate::ai::background::Status,
    pub pick_insert: bool,
    /// Aufnahme starten oder stoppen (Menüband, Abzeichen).
    pub toggle_recording: bool,
    pub archive: Option<ArchiveReq>,
    /// PDF-Export aus einem Kontextmenü.
    pub export_pdf: Option<export_pdf::Scope>,
    /// Versionsverlauf einer Seite öffnen (Datei, Titel).
    pub show_history: Option<(String, String)>,
    /// Assistent: Text ins Eingabefeld setzen bzw. gleich fragen (Kontextmenü der Fläche).
    pub ai_compose: Option<String>,
    pub ai_quick: Option<String>,
    pub format: Option<FormatCmd>,
    pub search_rect: Option<Rect>,
    pub search_active: bool,
    pub popup_closed_this_frame: bool,
}

pub struct App {
    /// Geteilte Dateien, die auf eine offene Seite warten.
    shared: Vec<PathBuf>,
    /// Stand, bei dem die Schreibmarke zuletzt ins Sichtbare geholt wurde.
    caret_seen: Option<(u64, f32)>,
    compact: compact::Compact,
    /// Puffer des Titelfelds auf der Seite.
    page_title: Option<TitleBuf>,
    /// Breite von Titel bzw. Datum im letzten Bild (Seiteneinheiten).
    title_w: f32,
    /// Zuletzt gezeigte Seite und seit wann (zum Einblenden).
    shown_page: (Option<String>, f64),
    keys_migrated: bool,
    st: State,
    env: Env,
    ribbon: ribbon::Ribbon,
    linkpicker: linkpicker::LinkPicker,
    history: Option<history::HistoryDialog>,
    /// Offene Nachfrage beim Einfügen eines PDFs.
    import_prompt: Option<import::ImportPrompt>,
    /// Laufender Dateidialog („Datei einfügen“).
    jobs: Vec<Job>,
    /// Laufende automatische Sicherung und wann zuletzt nachgesehen wurde.
    backup: Option<std::sync::mpsc::Receiver<Result<usize, String>>>,
    backup_checked: std::time::Instant,
    background: crate::ai::background::Background,
    background_checked: Option<std::time::Instant>,
    instance: Option<crate::instance::Instance>,
    pending_external: Vec<PathBuf>,
    /// Laufender PDF-Export.
    export: Option<export_pdf::Export>,
    ai: assistant::Assistant,
    updates: crate::updater::Updater,
    /// Die Zeichenfläche im letzten Bild (für den sichtbaren Ausschnitt).
    stage: Rect,
    /// Fehler beim Öffnen von Anlagen (das Öffnen läuft in einem eigenen Thread).
    open_errors: (std::sync::mpsc::Sender<String>, std::sync::mpsc::Receiver<String>),
    ctx: egui::Context,
    recorder: Option<crate::audio::Recorder>,
    watcher: Option<crate::watcher::Watcher>,
    /// Ein Dateiwächter, der gerade im Hintergrund eingerichtet wird.
    watcher_starting: Option<std::sync::mpsc::Receiver<crate::watcher::Watcher>>,
    tagspanel: tagspanel::TagsPanel,
    seen_locks: u64,
    rail: rail::Rail,
    pages: pagelist::PageList,
    canvas: canvas::Canvas,
    /// Geteilte Ansicht: Anlage (PDF/Bild) neben der Seite.
    split: splitview::SplitView,
    backstage: backstage::BackstageView,
    /// Einrichtung beim ersten Start (Sprache, Speicherort, fertig).
    setup: Option<setup::Setup>,
    styled_dark: Option<bool>,
    title: String,
}

impl App {
    pub fn new(ctx: &egui::Context) -> App {
        theme::install_fonts(ctx);
        crate::mark("Schriften");
        let mut st = State::new();
        crate::mark("State::new");
        crate::i18n::set_lang(crate::i18n::initial_lang(&st.settings));
        // Wer schon Speicherorte hat (auch aus einer älteren Fassung), braucht die Einrichtung nicht.
        let setup_done = !st.settings.space_entries().is_empty() || st.settings.ui("setupDone").and_then(|v| v.as_bool()).unwrap_or(false);
        let c = ctx.clone();
        st.start_loading(move || c.request_repaint());
        crate::secrets::init(&st.settings);
        crate::shell::set_pen_device(st.settings.ui("penDevice").and_then(|v| v.as_str()).map(String::from));
        // Ist die App beim letzten Mal abgestürzt (Marke aus on_crash), einmal darauf hinweisen.
        let marker = pn_core::platform::user_data_dir().join("crashed");
        if std::fs::remove_file(&marker).is_ok() {
            st.set_notice("Project Notes wurde beim letzten Mal unerwartet beendet. Deine Änderungen wurden gesichert. Details stehen in der Datei crash.log im Datenordner.", None);
        }
        let pal = if st.dark { Palette::dark() } else { Palette::light() };
        let ai = assistant::Assistant::new(&st);
        App {
            keys_migrated: false,
            env: Env {
                compact: false,
                activated: None,
                pal,
                icons: icons::Icons::default(),
                confirm: None,
                lock: None,
                drag_page: None,
                drag_page_release: false,
                pick_space: false,
                pick_insert: false,
                toggle_recording: false,
                archive: None,
                ink_status: Default::default(),
                export_pdf: None,
                show_history: None,
                ai_compose: None,
                ai_quick: None,
                format: None,
                search_rect: None,
                search_active: false,
                popup_closed_this_frame: false,
            },
            st,
            compact: Default::default(),
            caret_seen: None,
            shared: Vec::new(),
            linkpicker: Default::default(),
            history: None,
            import_prompt: None,
            jobs: Vec::new(),
            backup: None,
            background: crate::ai::background::Background::new(),
            background_checked: None,
            // Erst eine Minute nach dem Start: der soll nicht warten müssen.
            backup_checked: std::time::Instant::now() - BACKUP_CHECK + std::time::Duration::from_secs(60),
            instance: None,
            pending_external: Vec::new(),
            export: None,
            ai,
            updates: {
                let c = ctx.clone();
                crate::updater::Updater::start(std::sync::Arc::new(move || c.request_repaint()))
            },
            stage: Rect::NOTHING,
            open_errors: std::sync::mpsc::channel(),
            ctx: ctx.clone(),
            recorder: None,
            watcher: None,
            watcher_starting: None,
            tagspanel: Default::default(),
            seen_locks: 0,
            ribbon: ribbon::Ribbon { searcher: Some(search::Searcher::new(ctx)), ..Default::default() },
            rail: rail::Rail::default(),
            pages: pagelist::PageList::default(),
            canvas: canvas::Canvas::default(),
            split: splitview::SplitView::default(),
            page_title: None,
            title_w: 240.0,
            shown_page: (None, 0.0),
            backstage: backstage::BackstageView::default(),
            setup: if setup_done { None } else { Some(setup::Setup::new()) },
            styled_dark: None,
            title: String::new(),
        }
    }

    fn wide_layout(&mut self, ui: &mut Ui, full: Rect, focus: bool, pen: &[PenEvent], out: &mut FrameOutput) {
        let p = self.env.pal.clone();
        // Menüband
        let ribbon_h = if focus {
            0.0
        } else if self.st.ribbon_collapsed { ribbon::TABS_H + 1.0 } else { ribbon::TABS_H + ribbon::BAR_H + 2.0 };
        let ribbon_r = Rect::from_min_size(full.min, vec2(full.width(), ribbon_h));
        let body = Rect::from_min_max(pos2(full.left(), ribbon_r.bottom()), full.max);

        // Spalten
        let mut x = body.left();
        let pane = |id: &str, collapsed: bool, width: f32| -> (f32, bool) {
            let t = ui.ctx().animate_bool_with_time(egui::Id::unique(id), collapsed, 0.18);
            let e = t * t * (3.0 - 2.0 * t);
            (width + (26.0 - width) * e, t >= 1.0)
        };
        let (nb_anim, nb_strip) = pane("nb-anim", self.st.nb_collapsed, self.st.nb_width);
        let (pg_anim, pg_strip) = pane("pg-anim", self.st.pages_collapsed, self.st.pages_width);
        // Wird es eng, gibt zuerst der Assistent nach, dann die Spalten links: die Seite soll
        // sichtbar bleiben. Die gemerkten Breiten ändern sich dabei nicht.
        let (mut nb_w, mut pg_w) = if focus { (0.0, 0.0) } else { (nb_anim, pg_anim) };
        // Tablet hochkant: schmalere Spalten, mehr Seite.
        if compact::touch() && body.width() < 1000.0 {
            nb_w = nb_w.min(190.0);
            pg_w = pg_w.min(200.0);
        }
        let room = (body.width() - MIN_MAIN_W).max(0.0);
        let ai_w = if self.st.ai_open { self.st.ai_width.min((room - nb_w - pg_w).max(AI_MIN_W)) } else { 0.0 };
        if nb_w + pg_w + ai_w > room && nb_w + pg_w > 0.0 {
            let f = ((room - ai_w) / (nb_w + pg_w)).clamp(0.0, 1.0);
            if !nb_strip {
                nb_w = (nb_w * f).max(MIN_PANE_W.min(nb_w));
            }
            if !pg_strip {
                pg_w = (pg_w * f).max(MIN_PANE_W.min(pg_w));
            }
        }
        let nb_r = Rect::from_min_max(pos2(x, body.top()), pos2(x + nb_w, body.bottom()));
        x = nb_r.right() + if nb_strip || focus { 0.0 } else { 2.0 };
        let pg_r = Rect::from_min_max(pos2(x, body.top()), pos2(x + pg_w, body.bottom()));
        x = pg_r.right() + if pg_strip || focus { 0.0 } else { 2.0 };
        let ai_r = Rect::from_min_max(pos2(body.right() - ai_w, body.top()), body.max);
        let main_r = Rect::from_min_max(pos2(x, body.top()), pos2(ai_r.left() - if self.st.ai_open { 2.0 } else { 0.0 }, body.bottom()));

        // Geteilte Ansicht: rechts neben der Seite eine Anlage (nur bei genug Platz).
        let full_main_w = main_r.width();
        let (main_r, split_r) = if self.split.is_open() && !focus && full_main_w > 640.0 {
            let w = (full_main_w * self.split.frac).clamp(280.0, full_main_w - 320.0);
            (
                Rect::from_min_max(main_r.min, pos2(main_r.right() - w - 4.0, main_r.bottom())),
                Some(Rect::from_min_max(pos2(main_r.right() - w, main_r.top()), main_r.max)),
            )
        } else {
            (main_r, None)
        };

        self.env.popup_closed_this_frame = false;

        self.page_area(ui, main_r, focus, pen);

        if let Some(sr) = split_r {
            let act = self.split.show(ui, &p, &self.st.vault, self.st.dark, sr);
            if let Some(nw) = widgets::pane_handle(ui, &p, sr.left() - 2.0, sr.top(), sr.bottom(), sr.width(), 280.0, full_main_w - 320.0, true, "split-h") {
                self.split.frac = nw / full_main_w;
            }
            match act {
                splitview::Action::Close => self.split.close(),
                splitview::Action::External => {
                    if let Some((section, asset, name)) = self.split.current() {
                        self.open_attachment_in(section, asset, name);
                    }
                }
                splitview::Action::None => {}
            }
        }

        // Notizbücher
        if focus {
            // ausgeblendet
        } else if nb_strip {
            if collapsed_strip(ui, &p, nb_r, "Notizbücher", false, "nb-strip").clicked() {
                self.st.nb_collapsed = false;
                self.st.save_layout();
            }
        } else {
            let mut collapse = false;
            self.rail.show(ui, &mut self.st, &mut self.env, nb_r, &mut collapse);
            vline(ui.painter(), nb_r.right(), body.top(), body.bottom(), 1.0, p.divider_soft);
            if let Some(w) = pane_handle(ui, &p, nb_r.right() + 1.0, body.top(), body.bottom(), self.st.nb_width, 170.0, 420.0, false, "nb-handle") {
                self.st.nb_width = w;
            }
            if ui.input(|i| i.pointer.any_released()) {
                self.st.save_layout();
            }
            if collapse {
                self.st.nb_collapsed = true;
                self.st.save_layout();
            }
        }
        // Seiten
        if focus {
            // ausgeblendet
        } else if pg_strip {
            if collapsed_strip(ui, &p, pg_r, "Seiten", false, "pages-strip").clicked() {
                self.st.pages_collapsed = false;
                self.st.save_layout();
            }
        } else {
            let mut collapse = false;
            self.pages.show(ui, &mut self.st, &mut self.env, pg_r, &mut collapse);
            vline(ui.painter(), pg_r.right(), body.top(), body.bottom(), 1.0, p.divider_soft);
            if let Some(w) = pane_handle(ui, &p, pg_r.right() + 1.0, body.top(), body.bottom(), self.st.pages_width, 190.0, 420.0, false, "pg-handle") {
                self.st.pages_width = w;
            }
            if collapse {
                self.st.pages_collapsed = true;
                self.st.save_layout();
            }
        }
        if self.env.drag_page_release {
            self.env.drag_page = None;
            self.env.drag_page_release = false;
        }
        // Assistent
        if let Some(t) = self.env.ai_compose.take() {
            self.ai.compose(&mut self.st, &t);
        }
        if let Some(t) = self.env.ai_quick.take() {
            self.ai.quick(&mut self.st, ui.ctx(), &t);
        }
        if self.st.ai_open {
            vline(ui.painter(), ai_r.left() - 2.0, body.top(), body.bottom(), 1.0, p.divider_soft);
            let mut collapse = false;
            self.ai.show(ui, &mut self.st, &mut self.env, ai_r, &mut collapse);
            if collapse {
                self.st.ai_open = false;
                self.st.save_layout();
            }
            if let Some(w) = pane_handle(ui, &p, ai_r.left() - 1.0, body.top(), body.bottom(), self.st.ai_width, 260.0, 620.0, true, "ai-handle") {
                self.st.ai_width = w;
            }
        } else {
            // Geöffnet wird der Assistent über den Knopf rechts in der Werkzeugzeile.
            self.ai.hidden();
        }

        // Menüband zuletzt (Popups liegen darüber); im Tablet-Modus die schwebende Leiste
        if focus {
            if island::show(ui, &mut self.st, &mut self.env, main_r).exit {
                self.st.focus = false;
                out.fullscreen = Some(false);
            }
        } else {
            self.ribbon.show(ui, &mut self.st, &mut self.env, ribbon_r);
        }
    }

    /// Handy: oben Kopfleiste, unten auf der Seite die Werkzeuge, dazwischen eine Spalte.
    fn compact_layout(&mut self, ui: &mut Ui, full: Rect, pen: &[PenEvent]) {
        use compact::Pane;
        if let Some(t) = self.env.ai_compose.take() {
            self.ai.compose(&mut self.st, &t);
        }
        if let Some(t) = self.env.ai_quick.take() {
            self.ai.quick(&mut self.st, ui.ctx(), &t);
        }
        if self.st.ai_open {
            let mut collapse = false;
            self.ai.show(ui, &mut self.st, &mut self.env, full, &mut collapse);
            if collapse {
                self.st.ai_open = false;
                self.st.save_layout();
            }
            self.commit_title();
            self.stage = Rect::NOTHING;
            return;
        }
        self.ai.hidden();
        if self.compact.pane == Pane::Page && self.st.doc.is_none() && self.st.shown_file().is_none() {
            self.compact.pane = Pane::Pages;
        }
        let pane = self.compact.pane;
        let tools_h = match pane {
            Pane::Page if self.st.ribbon_collapsed => ribbon::COMPACT_TABS_H,
            Pane::Page => ribbon::COMPACT_TABS_H + ribbon::BAR_H,
            _ => 0.0,
        };
        let top_r = Rect::from_min_size(full.min, vec2(full.width(), ribbon::COMPACT_TOP_H));
        let tools_r = Rect::from_min_max(pos2(full.left(), full.bottom() - tools_h), full.max);
        let body = Rect::from_min_max(pos2(full.left(), top_r.bottom()), pos2(full.right(), tools_r.top()));
        let mut collapse = false;
        match pane {
            Pane::Notebooks => {
                self.commit_title();
                self.stage = Rect::NOTHING;
                self.rail.show(ui, &mut self.st, &mut self.env, body, &mut collapse);
            }
            Pane::Pages => {
                self.commit_title();
                self.stage = Rect::NOTHING;
                self.pages.show(ui, &mut self.st, &mut self.env, body, &mut collapse);
            }
            Pane::Page => self.page_area(ui, body, false, pen),
        }
        if self.env.drag_page_release {
            self.env.drag_page = None;
            self.env.drag_page_release = false;
        }
        if pane == Pane::Page {
            self.ribbon.compact_tools(ui, &mut self.st, &mut self.env, tools_r);
        }
        let section = self.st.active_section.as_ref().and_then(|s| s.rsplit('/').next()).map(String::from);
        let title = match pane {
            Pane::Notebooks => "Project Notes".to_string(),
            Pane::Pages => crate::i18n::tr("Seiten").into_owned(),
            Pane::Page => section.unwrap_or_default(),
        };
        if self.ribbon.compact_top(ui, &mut self.st, &mut self.env, top_r, &title, pane != Pane::Notebooks) {
            self.commit_title();
            self.st.editing_id = None;
            self.compact.back();
            ui.ctx().request_repaint();
        }
    }

    /// Bildschirmtastatur: beim Tippen (und wenn sie die Seite verkleinert) die Schreibmarke
    /// sichtbar halten. Wer nur verschiebt, wird nicht zurückgezogen.
    fn follow_caret(&mut self, ui: &Ui, stage: Rect) {
        let Some(id) = self.st.editing_id.as_deref().filter(|_| compact::touch()) else {
            self.caret_seen = None;
            return;
        };
        // Ohne Marke (Block ausserhalb des Sichtbaren wird nicht gezeichnet) zählt die Oberkante.
        let fallback = self.st.doc.as_ref().and_then(|d| match d.element(id) {
            Some(pn_core::types::PageElement::Text(t)) => Some(stage.top() + (self.st.viewport.ty + t.y * self.st.viewport.zoom) as f32 + 44.0),
            _ => None,
        });
        let Some(bottom) = ui.ctx().output(|o| o.ime.map(|i| i.cursor_rect.bottom())).or(fallback) else { return };
        let now = (self.st.rev, stage.height());
        if self.caret_seen.replace(now) == Some(now) {
            return;
        }
        let over = bottom + 12.0 - stage.bottom();
        if over > 0.0 {
            let v = self.st.viewport;
            self.st.set_viewport(Viewport { ty: v.ty - over as f64, ..v });
            ui.ctx().request_repaint();
        }
    }

    /// Die Seite selbst (oder der Willkommenstext).
    fn page_area(&mut self, ui: &mut Ui, main_r: Rect, focus: bool, pen: &[PenEvent]) {
        let _ = &focus;
        // Hauptbereich zuerst (unterste Ebene), damit die Spalten darüber liegen.
        if self.st.doc.is_some() {
            // Seitenkopf: belegt oben auf der Seite Platz und scrollt mit (Viewport darf bis head_h).
            let want = if focus { 0.0 } else { PAGE_HEAD_H };
            if want != self.st.head_h {
                let d = (want - self.st.head_h) * self.st.viewport.zoom;
                self.st.head_h = want;
                let v = self.st.viewport;
                self.st.set_viewport(Viewport { ty: v.ty + d, ..v });
            }
            let nh = self.notice(ui, main_r);
            let stage = Rect::from_min_max(pos2(main_r.left(), main_r.top() + nh), main_r.max);
            self.stage = stage;
            // Nur Titel und Datum selbst sperren; daneben darf man im Kopf schreiben und zeichnen.
            let v = self.st.viewport;
            let z = v.zoom as f32;
            self.canvas.blocked = (self.st.head_h > 0.0).then(|| {
                let origin = stage.min + vec2(v.tx as f32, v.ty as f32 - self.st.head_h as f32 * z);
                Rect::from_min_size(origin + vec2(20.0, 12.0) * z, vec2(self.title_w + 16.0, 66.0) * z)
            });
            let v = self.st.viewport;
            self.st.visible_right = self.env.compact.then(|| (stage.width() as f64 - v.tx) / v.zoom);
            self.canvas.show(ui, &mut self.st, &mut self.env, stage, pen);
            self.follow_caret(ui, stage);
            self.page_head(ui, stage);
            self.page_fade(ui, stage);
        } else {
            self.commit_title();
            self.stage = Rect::NOTHING;
            self.welcome(ui, main_r);
        }
    }

    fn shortcuts(&mut self, ui: &Ui) {
        // Die Einrichtung fängt alles ab; im Hintergrund soll nichts reagieren.
        if self.setup.is_some() {
            return;
        }
        let st = &mut self.st;
        let typing = ui.ctx().egui_wants_keyboard_input();
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            let egui::Event::Key { key, pressed: true, modifiers, .. } = ev else { continue };
            let ctrl = modifiers.ctrl || modifiers.command;
            match key {
                Key::Z if ctrl && !typing && st.editing_id.is_none() => {
                    if modifiers.shift {
                        st.redo()
                    } else {
                        st.undo()
                    }
                }
                Key::Y if ctrl && !typing && st.editing_id.is_none() => st.redo(),
                Key::S if ctrl => st.save(),
                Key::P if ctrl => {
                    let inking = matches!(st.tool, Tool::Pen | Tool::Highlighter);
                    st.set_tool(if inking { Tool::Select } else { Tool::Pen });
                }
                Key::Escape => {
                    if st.backstage.is_some() {
                        st.backstage = None;
                    } else if typing || st.editing_id.is_some() {
                        st.editing_id = None;
                        ui.ctx().memory_mut(|m| m.stop_text_input());
                    } else if st.focus {
                        st.focus_toggle = true;
                    } else if st.tool != Tool::Select {
                        st.set_tool(Tool::Select);
                    } else {
                        st.selection.clear();
                        st.selected_strokes.clear();
                    }
                }
                Key::F if ctrl => self.ribbon.search_focus = true,
                Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 if ctrl && !modifiers.alt && !modifiers.shift => {
                    let k = match key {
                        Key::Num1 => "1",
                        Key::Num2 => "2",
                        Key::Num3 => "3",
                        Key::Num4 => "4",
                        _ => "5",
                    };
                    if let Some(t) = ribbon::TAGS.iter().find(|t| t.key == Some(k)) {
                        self.env.format = Some(FormatCmd::Tag(t.id));
                    }
                }
                Key::K if ctrl => st.link_picker = Some(false),
                Key::D if ctrl && !typing && st.editing_id.is_none() => st.duplicate_selected(),
                Key::A if ctrl && !typing && st.backstage.is_none() && st.editing_id.is_none() => st.select_all(),
                Key::F11 => st.focus_toggle = true,
                Key::F1 if ctrl => {
                    st.ribbon_collapsed = !st.ribbon_collapsed;
                    st.save_layout();
                }
                Key::Num0 if ctrl => st.set_viewport(state::Viewport { tx: 0.0, ty: st.head_h, zoom: 1.0 }),
                Key::Delete | Key::Backspace if !typing && st.editing_id.is_none() && (!st.selection.is_empty() || !st.selected_strokes.is_empty()) => {
                    st.remove_selected()
                }
                _ if !typing && !ctrl && !modifiers.alt && st.editing_id.is_none() => {
                    let pick = match key {
                        Key::V => Some((Tool::Select, None)),
                        Key::P => Some((Tool::Pen, Some(state::RibbonTab::Draw))),
                        Key::M => Some((Tool::Highlighter, Some(state::RibbonTab::Draw))),
                        Key::E => Some((Tool::Eraser, Some(state::RibbonTab::Draw))),
                        Key::L => Some((Tool::Lasso, Some(state::RibbonTab::Draw))),
                        Key::F => Some((Tool::Shape, Some(state::RibbonTab::Insert))),
                        _ => None,
                    };
                    if let Some((t, tab)) = pick {
                        st.set_tool(t);
                        if let Some(tab) = tab {
                            st.set_ribbon_tab(tab);
                        }
                    }
                }
                _ => {}
            }
        }
        // Strg+< / Strg+> (Zeichen, nicht Taste — Schweizer Tastatur)
        let texts: Vec<String> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Text(t) if i.modifiers.ctrl => Some(t.clone()),
                    _ => None,
                })
                .collect()
        });
        for t in texts {
            if t == ">" {
                self.env.format = Some(FormatCmd::StepSize(1));
            } else if t == "<" {
                self.env.format = Some(FormatCmd::StepSize(-1));
            }
        }
    }

    fn welcome(&self, ui: &Ui, rect: Rect) {
        let p = &self.env.pal;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.bg);
        let c = rect.center();
        let lines = [
            if compact::touch() { "Tippe auf die Seite, um Text einzugeben." } else { "Klicke auf die Seite, um Text einzugeben." },
            "Der Stift zeichnet immer direkt auf der Seite, unabhängig vom gewählten Werkzeug.",
            "Ein Finger verschiebt die Seite, zwei Finger zoomen.",
        ];
        // Die Seite kommt gleich: erst nach einem Moment etwas dazu sagen, sonst flackert es.
        if self.st.shown_file().is_some() {
            if self.st.pending_since.elapsed() > std::time::Duration::from_millis(250) {
                text(ui, &painter, c, Align2::CENTER_CENTER, "Seite wird geladen …", theme::body(14.0), p.dim);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            }
            return;
        }
        let msg = if self.st.spaces.is_empty() {
            "Wähle zuerst einen Ordner für deine Notizen."
        } else if self.st.loading() {
            "Deine Notizen werden geladen …"
        } else if compact::touch() {
            "Lege ein Notizbuch mit einem Abschnitt an und öffne dann eine Seite."
        } else {
            "Lege links ein Notizbuch mit einem Abschnitt an und öffne dann eine Seite."
        };
        let total = 27.0 + 8.0 + 21.0 + 8.0 + 8.0 + 3.0 * 23.4;
        let mut y = c.y - total / 2.0;
        text(ui, &painter, pos2(c.x, y), Align2::CENTER_TOP, "Project Notes", egui::FontId::new(22.0, egui::FontFamily::Name(theme::BOLD.into())), p.text);
        y += 27.0 + 8.0;
        let g = ui.fonts_mut(|f| {
            let mut job = egui::text::LayoutJob::simple(crate::i18n::tr(msg).into_owned(), theme::body(14.0), p.dim, (rect.width() - 80.0).min(640.0));
            job.halign = egui::Align::Center;
            f.layout_job(job)
        });
        let h = g.size().y;
        painter.galley(pos2(c.x, y), g, p.dim);
        y += h + 16.0;
        for l in lines {
            text(ui, &painter, pos2(c.x, y), Align2::CENTER_TOP, l, theme::body(13.0), p.dim);
            y += 23.4;
        }
    }

    /// Seitenkopf oben auf der Seite wie in OneNote: der Titel ist immer ein Schreibfeld, darunter
    /// stehen Datum und Uhrzeit. Er liegt im Seitenraum über y = 0 und scrollt mit der Seite weg.
    fn page_head(&mut self, ui: &mut Ui, stage: Rect) {
        let v = self.st.viewport;
        let z = v.zoom as f32;
        let h = self.st.head_h as f32 * z;
        let top = stage.top() + v.ty as f32 - h;
        let r = Rect::from_min_size(pos2(stage.left() + v.tx as f32, top), vec2(stage.width() - v.tx as f32, h));
        let visible = h > 0.0 && r.bottom() > stage.top() + 1.0;
        let file = self.st.current_file.clone().unwrap_or_default();
        // Seite gewechselt oder Kopf weggescrollt: Angefangenes noch übernehmen.
        if self.page_title.as_ref().is_some_and(|t| !visible || t.file != file) {
            self.commit_title();
        }
        if !visible {
            if h <= 0.0 {
                self.st.just_created_page = None;
            }
            return;
        }
        let Some(doc) = &self.st.doc else { return };
        let p = self.env.pal.clone();
        // Kein eigener Hintergrund: Linien und Raster der Seite laufen hinter dem Titel durch.
        let painter = ui.painter_at(r.intersect(stage));

        let id = egui::Id::unique("page-title-edit");
        let title = doc.page.title.clone();
        let date = long_date(&doc.page.created);
        let focused = ui.memory(|m| m.has_focus(id));
        if self.page_title.as_ref().map(|t| !focused && t.text == t.orig && t.orig != title).unwrap_or(true) {
            self.page_title = Some(TitleBuf { file: file.clone(), text: title.clone(), orig: title });
        }
        // Neue Seite: gleich den Titel überschreiben können.
        if !file.is_empty() && self.st.just_created_page.as_deref() == Some(file.as_str()) {
            self.st.just_created_page = None;
            let n = self.page_title.as_ref().map(|t| t.text.chars().count()).unwrap_or(0);
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(n))));
            state.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let Some(buf) = self.page_title.as_mut() else { return };
        let font = theme::semibold(24.0 * z);
        let left = r.left() + 28.0 * z;
        let max_w = (stage.width() - 56.0 * z).max(40.0);
        let er = Rect::from_min_size(pos2(left, r.top() + 14.0 * z), vec2(max_w, 36.0 * z));
        let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(er).layout(egui::Layout::left_to_right(egui::Align::Center)));
        cui.set_clip_rect(er.intersect(stage));
        let resp = cui.add(
            egui::TextEdit::singleline(&mut buf.text)
                .id(id)
                .font(font.clone())
                .text_color(p.text)
                .hint_text(egui::RichText::new(crate::i18n::tr("Ohne Titel").into_owned()).font(font.clone()).color(p.dim.gamma_multiply(0.6)))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .desired_width(f32::INFINITY),
        );
        // Linie unter dem Titel: wächst mit ihm und leuchtet beim Schreiben.
        let shown = if buf.text.is_empty() { crate::i18n::tr("Ohne Titel") } else { std::borrow::Cow::Borrowed(buf.text.as_str()) };
        // In Seiteneinheiten rechnen, damit die Linie beim Zoomen nicht nachzieht.
        let want = (galley_raw(ui, &shown, font, Color32::WHITE).size().x / z + 36.0).max(240.0).min(max_w / z);
        let line = widgets::glide(ui.ctx(), egui::Id::unique(("title-line", &file)), want);
        let w = line * z;
        let on = widgets::fade(ui.ctx(), egui::Id::unique("title-line-on"), resp.has_focus());
        let soft = if resp.hovered() { p.control() } else { p.divider };
        hline(&painter, left, left + w, r.top() + 52.0 * z, 1.0, soft);
        if on > 0.0 {
            hline(&painter, left, left + w, r.top() + 52.0 * z - 0.5, 2.0, p.accent.gamma_multiply(on));
        }
        if !date.is_empty() {
            text(ui, &painter, pos2(left, r.top() + 66.0 * z), Align2::LEFT_CENTER, &date, theme::body(12.5 * z), p.dim);
        }
        self.title_w = line;
        if !resp.has_focus() {
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) && resp.lost_focus() {
                buf.text = buf.orig.clone();
            } else if buf.text != buf.orig {
                self.commit_title();
            }
        }
    }

    /// Geänderten Titel als neuen Seitennamen übernehmen.
    fn commit_title(&mut self) {
        let Some(t) = self.page_title.take() else { return };
        let name = t.text.trim();
        if name.is_empty() || name == t.orig || t.file.is_empty() {
            return;
        }
        let current = self.st.current_file.as_deref() == Some(t.file.as_str());
        self.st.rename(&t.file, name);
        if current && self.st.current_file.as_deref() != Some(t.file.as_str()) {
            if let Some(d) = self.st.doc.as_mut() {
                d.page.title = name.to_string();
            }
        }
    }

    /// Neue Seite kurz einblenden.
    fn page_fade(&mut self, ui: &mut Ui, stage: Rect) {
        const TIME: f64 = 0.18;
        let now = ui.input(|i| i.time);
        let file = self.st.doc.as_ref().and_then(|_| self.st.current_file.clone());
        // Umbenennen ändert den Pfad, ist aber kein Seitenwechsel.
        let key = self.st.doc.as_ref().map(|d| d.page.id.clone()).filter(|id| !id.is_empty()).or(file);
        if key != self.shown_page.0 {
            let first = self.shown_page.0.is_none();
            self.shown_page = (key, if first { now - TIME } else { now });
        }
        let t = ((now - self.shown_page.1) / TIME) as f32;
        if t < 1.0 {
            let k = 1.0 - t.max(0.0);
            ui.painter_at(stage).rect_filled(stage, 0.0, self.env.pal.paper.gamma_multiply(k * k));
            ui.ctx().request_repaint();
        }
    }

    /// Hinweiszeile über der Seite (`.notice`). Gibt die belegte Höhe zurück.
    fn notice(&mut self, ui: &mut Ui, rect: Rect) -> f32 {
        let Some(n) = &self.st.notice else { return 0.0 };
        let p = self.env.pal.clone();
        let text_s = crate::i18n::tr(&n.text).into_owned();
        let key = n.key.clone();
        // Wie `.notice span { flex: 1 }`: der Text bricht vor den Knöpfen um.
        let btns = text_width(ui, "ok", theme::body(12.0)) + 16.0 + 10.0 + key.as_ref().map(|_| text_width(ui, "Nicht mehr anzeigen", theme::body(12.0)) + 16.0 + 10.0).unwrap_or(0.0);
        let mut job = egui::text::LayoutJob::single_section(text_s.clone(), egui::TextFormat { font_id: theme::body(13.0), color: p.text, ..Default::default() });
        job.wrap.max_width = (rect.width() - 28.0 - btns).max(80.0);
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let h = g.size().y.max(18.0) + 14.0 + 1.0;
        let r = Rect::from_min_size(rect.min, vec2(rect.width(), h));
        let painter = ui.painter();
        painter.rect_filled(r, theme::R_SM, p.accent_tint);
        hline(painter, r.left(), r.right(), r.bottom() - 1.0, 1.0, p.accent);
        put(painter, g, pos2(r.left() + 14.0, r.center().y), Align2::LEFT_CENTER);
        let mut x = r.right() - 14.0;
        let ghost = |ui: &mut Ui, label: &str, id: &str, x: &mut f32| -> bool {
            let w = text_width(ui, label, theme::body(12.0)) + 16.0;
            let br = Rect::from_min_size(pos2(*x - w, r.center().y - 12.0), vec2(w, 24.0));
            *x -= w + 10.0;
            let resp = hit(ui, br, id);
            if resp.hovered() {
                ui.painter().rect_filled(br, 6.0, p.hover_strong);
            }
            text(ui, ui.painter(), br.center(), Align2::CENTER_CENTER, label, theme::body(12.0), p.text);
            resp.clicked()
        };
        if ghost(ui, "ok", "notice-ok", &mut x) {
            self.st.notice = None;
        }
        if let Some(k) = key {
            if ghost(ui, "Nicht mehr anzeigen", "notice-mute", &mut x) {
                self.st.mute_notice(&k);
            }
        }
        h
    }

    /// Hinweis auf eine neue Version (UpdateBanner.tsx): unten links, schwebend.
    fn update_banner(&mut self, ui: &mut Ui) {
        use crate::updater::Status;
        let Some(status) = self.updates.status() else { return };
        let key = format!("{}:{}", status.kind(), status.version());
        if self.st.settings.ui("updateDismissed").and_then(|v| v.as_str()) == Some(key.as_str()) {
            return;
        }
        let p = self.env.pal.clone();
        let screen = ui.ctx().content_rect();
        let w = 460f32.min(screen.width() - 32.0);
        let mb = |b: f64| if b < 10.0 * 1024.0 * 1024.0 { format!("{:.1}", b / 1024.0 / 1024.0) } else { format!("{:.0}", b / 1024.0 / 1024.0) };
        let done = matches!(status, Status::Installed { .. });
        enum Act {
            Later,
            Install,
            Restart,
            Open(String),
        }
        let mut act = None;
        let small = |ui: &mut Ui, label: &str, ghost: bool| -> bool {
            let g = ui.fonts_mut(|f| f.layout_no_wrap(crate::i18n::tr(label).into_owned(), theme::body(12.5), p.text));
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 26.0), egui::Sense::click());
            let hov = resp.hovered();
            ui.painter().rect_filled(r, 0.0, if hov { p.hover_strong } else if ghost { Color32::TRANSPARENT } else { p.surface });
            if !ghost {
                rect_stroke_inside(ui.painter(), r, 1.0, p.divider);
            }
            let gs = g.size();
            ui.painter().galley(r.center() - gs / 2.0, g, p.text);
            resp.clicked()
        };
        let area = egui::Area::new(egui::Id::unique("update-banner")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos2(screen.left() + 16.0, screen.bottom() - 16.0));
        let resp = area.show(ui.ctx(), |ui| {
            let shadow = egui::Shadow { offset: [0, 3], blur: 10, spread: 0, color: Color32::from_black_alpha(if p.dark_mode() { 90 } else { 36 }) };
            egui::Frame::new().fill(p.paper).stroke(egui::Stroke::new(1.0, p.divider)).shadow(shadow).inner_margin(egui::Margin { left: 16, right: 10, top: 8, bottom: 8 }).show(ui, |ui| {
                ui.set_width(w - 26.0);
                ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                let row = |ui: &mut Ui, text_s: &str, check: bool, buttons: &mut dyn FnMut(&mut Ui)| {
                    let text_s = crate::i18n::tr(text_s);
                    ui.horizontal(|ui| {
                        if check {
                            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                            ui.painter().circle_filled(r.center(), 10.0, Color32::from_rgb(0x1f, 0x7a, 0x44));
                            widgets::text(ui, ui.painter(), r.center(), Align2::CENTER_CENTER, "✓", theme::bold(12.0), Color32::WHITE);
                        }
                        // Knöpfe rechts, Text nimmt den Rest (flex: 1).
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            buttons(ui);
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(egui::RichText::new(text_s).size(13.0).color(p.text)).wrap());
                            });
                        });
                    });
                };
                match &status {
                    Status::Downloading { version, percent, transferred, total, bytes_per_second } => {
                        let pct = percent.clamp(0.0, 100.0);
                        row(ui, &format!("Version {version} wird geladen … {} %", pct.round()), false, &mut |ui| {
                            if small(ui, "Später", true) {
                                act = Some(Act::Later);
                            }
                        });
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, p.divider_soft);
                        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * (pct as f32 / 100.0), 4.0)), 2.0, p.accent);
                        ui.label(egui::RichText::new(crate::i18n::tr(&format!("{} von {} MB · {} MB/s", mb(*transferred as f64), mb(*total as f64), mb(*bytes_per_second))).into_owned()).size(11.0).color(p.dim));
                    }
                    Status::Installing { version, auth } => {
                        row(ui, &if *auth { "Warte auf Passworteingabe …".to_string() } else { format!("Version {version} wird installiert …") }, false, &mut |_| {});
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, p.divider_soft);
                        let t = ui.input(|i| i.time) as f32;
                        let x = ((t * 0.7).fract() * 1.4 - 0.4) * r.width();
                        let bar = Rect::from_min_max(pos2(r.left() + x.max(0.0), r.top()), pos2((r.left() + x + r.width() * 0.4).min(r.right()), r.bottom()));
                        ui.painter().rect_filled(bar, 2.0, p.accent);
                        ui.ctx().request_repaint();
                        let hint = if *auth { "Das System fragt in einem eigenen Fenster nach dem Passwort." } else { "Du kannst währenddessen weiterarbeiten." };
                        ui.label(egui::RichText::new(crate::i18n::tr(hint).into_owned()).size(11.0).color(p.dim));
                    }
                    Status::Installed { version } => {
                        row(ui, &format!("Version {version} ist installiert. Starte die App neu, um sie zu verwenden."), true, &mut |ui| {
                            if small(ui, "Später", true) {
                                act = Some(Act::Later);
                            }
                            if small(ui, "Neu starten", false) {
                                act = Some(Act::Restart);
                            }
                        });
                    }
                    Status::Ready { version, needs_password, error } => {
                        let (t, b) = if *needs_password {
                            (format!("Version {version} wurde heruntergeladen. Für die Installation ist dein Passwort nötig."), if error.is_some() { "Erneut versuchen" } else { "Installieren" })
                        } else {
                            (format!("Version {version} ist bereit und wird beim Beenden installiert."), "Jetzt neu starten")
                        };
                        row(ui, &t, false, &mut |ui| {
                            if small(ui, "Später", true) {
                                act = Some(Act::Later);
                            }
                            if small(ui, b, false) {
                                act = Some(Act::Install);
                            }
                        });
                        if let Some(e) = error {
                            ui.label(egui::RichText::new(crate::i18n::tr(e).into_owned()).size(12.0).color(p.accent));
                        }
                    }
                    Status::Available { version, url, flatpak } => {
                        let (t, b) = if *flatpak {
                            (format!("Version {version} ist verfügbar und wird mit der nächsten Systemaktualisierung installiert."), "Was ist neu?")
                        } else {
                            (format!("Version {version} ist verfügbar."), "Herunterladen")
                        };
                        row(ui, &t, false, &mut |ui| {
                            if small(ui, "Später", true) {
                                act = Some(Act::Later);
                            }
                            if small(ui, b, *flatpak) {
                                act = Some(Act::Open(url.clone()));
                            }
                        });
                    }
                }
            });
        });
        // Linker Farbstreifen (border-left: 3px)
        let r = resp.response.rect;
        ui.ctx().layer_painter(resp.response.layer_id).rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, if done { Color32::from_rgb(0x2e, 0x9d, 0x5b) } else { p.accent });
        match act {
            Some(Act::Later) => self.st.settings.set_ui("updateDismissed", serde_json::json!(key)),
            Some(Act::Install) => {
                // Nichts Ungespeichertes verlieren, bevor die App neu startet.
                self.st.save();
                if self.updates.install_now() {
                    self.st.close_now = true;
                }
            }
            Some(Act::Restart) => {
                self.st.save();
                if self.updates.restart() {
                    self.st.close_now = true;
                }
            }
            Some(Act::Open(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            None => {}
        }
    }

    fn confirm_dialog(&mut self, ui: &mut Ui) {
        let Some(c) = &self.env.confirm else { return };
        let p = self.env.pal.clone();
        let text_s = c.text.clone();
        let ok = c.ok.clone();
        let screen = ui.ctx().content_rect();
        let mut result = None;
        let dark = self.st.dark;
        // Wie der Import-Dialog: Papier, Rahmen in Textfarbe, Schatten.
        egui::Area::new(egui::Id::unique("confirm-shade")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
            let (bg, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            let painter = ui.painter().clone();
            painter.rect_filled(bg, 0.0, if dark { Color32::from_black_alpha(140) } else { Color32::from_rgba_unmultiplied(32, 30, 29, 56) });
            let w = 420f32.min(screen.width() * 0.92);
            let mut job = egui::text::LayoutJob::single_section(crate::i18n::tr(&text_s).into_owned(), egui::TextFormat { font_id: theme::body(14.0), color: p.text, ..Default::default() });
            job.wrap.max_width = w - 40.0;
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let btn_h = 30.0;
            let h = 20.0 + g.size().y + 18.0 + btn_h + 20.0;
            let r = Rect::from_center_size(screen.center(), vec2(w, h));
            widgets::shadow_md(&painter, r, dark);
            painter.rect_filled(r, theme::R_LG, p.paper);
            painter.rect_stroke(r, theme::R_LG, (1.0, p.divider_soft), egui::StrokeKind::Inside);
            painter.galley(r.min + vec2(20.0, 20.0), g, Color32::PLACEHOLDER);
            let by = r.bottom() - 20.0 - btn_h;
            let ok_g = widgets::galley(ui, &ok, theme::semibold(13.0), p.on_btn());
            let ok_w = ok_g.size().x + 28.0;
            let ok_r = Rect::from_min_size(pos2(r.right() - 20.0 - ok_w, by), vec2(ok_w, btn_h));
            let ok_resp = ui.interact(ok_r, egui::Id::unique("confirm-ok"), egui::Sense::click());
            painter.rect_filled(ok_r, theme::R_MD, p.btn_fill(ok_resp.hovered()));
            widgets::focus_ring(ui, &ok_resp, ok_r, theme::R_MD, &p);
            widgets::put(&painter, ok_g, ok_r.center(), egui::Align2::CENTER_CENTER);
            let c_g = widgets::galley(ui, "Abbrechen", theme::semibold(13.0), p.text);
            let c_w = c_g.size().x + 28.0;
            let c_r = Rect::from_min_size(pos2(ok_r.left() - 8.0 - c_w, by), vec2(c_w, btn_h));
            let c_resp = ui.interact(c_r, egui::Id::unique("confirm-cancel"), egui::Sense::click());
            if c_resp.hovered() {
                painter.rect_filled(c_r, 7.0, p.hover);
            }
            painter.rect_stroke(c_r, theme::R_MD, (1.0, p.control()), egui::StrokeKind::Inside);
            widgets::put(&painter, c_g, c_r.center(), egui::Align2::CENTER_CENTER);
            if ok_resp.clicked() {
                result = Some(true);
            }
            if c_resp.clicked() {
                result = Some(false);
            }
        });
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            result = Some(true);
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            result = Some(false);
        }
        if let Some(yes) = result {
            let c = self.env.confirm.take().unwrap();
            if yes {
                (c.action)(&mut self.st);
            }
        }
    }

    /// Dateiwächter an die Speicherorte anpassen und seine Meldungen verarbeiten (App.tsx).
    fn watch_vault(&mut self) {
        let roots = self.st.vault.space_roots();
        // Das Einrichten geht unter Linux durch alle Ordner: auf einem Netzlaufwerk dauert das,
        // deshalb in einem eigenen Thread.
        if let Some(w) = self.watcher_starting.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.watcher = Some(w);
            self.watcher_starting = None;
        }
        if self.watcher_starting.is_none() && self.watcher.as_ref().map(|w| w.targets != roots).unwrap_or(true) {
            let ctx = self.ctx.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            self.watcher_starting = Some(rx);
            std::thread::spawn(move || {
                let wake = ctx.clone();
                let _ = tx.send(crate::watcher::Watcher::start(roots, move || wake.request_repaint()));
                ctx.request_repaint();
            });
        }
        let Some(w) = &self.watcher else { return };
        let changes: Vec<_> = w.rx.try_iter().collect();
        let targets = w.targets.clone();
        let own = |st: &State, p: &std::path::Path| st.own_writes.iter().any(|(q, t)| q == p && t.elapsed() < std::time::Duration::from_secs(2));
        let mut tree = false;
        for c in changes {
            let file = match c {
                crate::watcher::Change::Tree(paths) => {
                    // Nur eigene Schreibvorgänge (atomares Umbenennen beim Speichern)? Dann nichts tun.
                    if paths.is_empty() || paths.iter().any(|p| !own(&self.st, p)) {
                        tree = true;
                    }
                    continue;
                }
                crate::watcher::Change::Page(f) => {
                    match self.st.vault.abs(&f) {
                        Ok(abs) if own(&self.st, &abs) => continue,
                        _ => f,
                    }
                }
                crate::watcher::Change::Chunk(abs) => {
                    if own(&self.st, &abs) {
                        continue;
                    }
                    let Some(page) = self.st.vault.ink.page_for_chunk(&abs) else { continue };
                    let Some(f) = targets.iter().find_map(|(id, root)| crate::watcher::to_vault_path(id, root, &page)) else { continue };
                    f
                }
            };
            if self.st.current_file.as_deref() != Some(file.as_str()) {
                continue;
            }
            if self.st.dirty {
                self.st.set_notice("Diese Seite wurde auf einem anderen Gerät geändert. Beim nächsten Speichern bleibt die andere Fassung als Konfliktkopie erhalten.", None);
            } else {
                if let (Ok(abs), Some(doc)) = (self.st.vault.abs(&file), self.st.doc.as_ref()) {
                    self.st.vault.ink.forget(&abs, &doc.page.id);
                }
                self.canvas.editor = None;
                self.st.editing_id = None;
                self.st.reload_page();
            }
        }
        if self.st.poll_tree() || tree {
            let ctx = self.ctx.clone();
            self.st.refresh_tree_background(move || ctx.request_repaint());
        }
    }

    fn start_recording(&mut self) {
        let (Some(file), Some(section), Some(doc)) = (self.st.current_file.clone(), self.st.section_path(), self.st.doc.as_ref()) else {
            self.st.set_notice("Öffne zuerst eine Seite, dann kannst du eine Aufnahme starten.", None);
            return;
        };
        #[cfg(target_os = "android")]
        if !crate::android::request_microphone() {
            self.st.set_notice("Bitte erlaube das Mikrofon und starte die Aufnahme danach noch einmal.", None);
            return;
        }
        let title = doc.page.title.clone();
        let tmp = std::env::temp_dir().join(format!("project-notes-aufnahme-{}-{}.ogg", std::process::id(), doc::new_id()));
        match crate::audio::Recorder::start(tmp) {
            Ok(r) => {
                self.st.recording = Some(state::RecordingInfo { file, section, page_title: title, started: r.started });
                self.recorder = Some(r);
            }
            Err(e) => self.st.set_notice(&e, None),
        }
    }

    /// Stoppt die Aufnahme und hängt sie an die Seite, auf der sie gestartet wurde.
    fn stop_recording(&mut self) {
        let (Some(rec), Some(info)) = (self.recorder.take(), self.st.recording.take()) else { return };
        let duration = info.started.elapsed().as_secs_f64().round();
        let bytes = match rec.stop() {
            Ok(b) => b,
            Err(_) => {
                self.st.set_notice("Die Aufnahme konnte nicht beendet werden. Der Ton ist verloren.", None);
                return;
            }
        };
        // Nur Kopfseiten, kein Ton?
        if bytes.len() < 200 {
            self.st.set_notice("Die Aufnahme ist leer: Das Mikrofon hat keinen Ton geliefert.", None);
            return;
        }
        let Ok(asset) = self.st.vault.import_asset(&info.section, &bytes, "ogg") else {
            self.st.set_notice("Die Aufnahme konnte nicht gespeichert werden.", None);
            return;
        };
        let mut el = pn_core::types::AudioElement {
            id: doc::new_id(),
            x: 40.0,
            y: 40.0,
            z: 1.0,
            asset,
            duration,
            created: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            extra: Default::default(),
        };
        if self.st.current_file.as_deref() == Some(info.file.as_str()) && self.st.doc.is_some() {
            let d = self.st.doc.as_ref().unwrap();
            el.z = self.st.top_z();
            el.y = doc::bottom_edge(&d.page.elements) + 28.0;
            self.st.add_elements(vec![pn_core::types::PageElement::Audio(el)]);
            return;
        }
        // Inzwischen ist eine andere Seite offen: direkt in der Datei ergänzen.
        let res = (|| -> anyhow::Result<String> {
            let mut loaded = self.st.vault.read_page(&info.file, true)?;
            el.z = loaded.page.elements.iter().map(|e| e.z()).fold(0.0, f64::max) + 1.0;
            el.y = doc::bottom_edge(&loaded.page.elements) + 28.0;
            loaded.page.elements.push(pn_core::types::PageElement::Audio(el));
            let mut written = Vec::new();
            self.st.vault.write_page(&info.file, &loaded.page, Some(loaded.mtime_ms), &mut written)?;
            Ok(loaded.page.title)
        })();
        match res {
            Ok(title) => self.st.set_notice(&format!("Aufnahme zu „{title}“ hinzugefügt."), None),
            Err(_) => self.st.set_notice("Die Aufnahme ist fertig, konnte aber nicht auf der Seite gespeichert werden.", None),
        }
    }

    /// Anlage im Programm des Systems öffnen; ausführbare Dateien erst nach Rückfrage.
    fn open_attachment(&mut self, asset: String, name: String) {
        let Some(section) = self.st.section_path() else { return };
        self.open_attachment_in(section, asset, name);
    }

    fn open_attachment_in(&mut self, section: String, asset: String, name: String) {
        let Ok(path) = self.st.vault.asset_file(&section, &asset) else { return };
        // Fremde Programme können Verschlüsseltes nicht lesen: eine Kopie bereitlegen, die beim
        // Sperren und Beenden wieder verschwindet.
        let path = if self.st.lock_root(&section).is_some() {
            match open_copy(&path, &asset) {
                Ok(copy) => copy,
                Err(e) => {
                    self.st.set_notice(&format!("„{name}“ konnte nicht geöffnet werden: {e}"), None);
                    return;
                }
            }
        } else {
            path
        };
        let tx = self.open_errors.0.clone();
        let ctx = self.ctx.clone();
        let run = move |path: PathBuf, name: String| {
            std::thread::spawn(move || {
                if let Err(e) = pn_core::platform::open_path(&path) {
                    let _ = tx.send(format!("„{name}“ konnte nicht geöffnet werden: {e}"));
                    ctx.request_repaint();
                }
            });
        };
        const RISKY: [&str; 18] = ["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "sh", "bash", "run", "bin", "desktop", "appimage", "jar", "js", "vbs", "py", "pl"];
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
        if RISKY.contains(&ext.as_str()) {
            self.env.confirm = Some(Confirm {
                text: format!("„{name}“ ist eine ausführbare Datei. Trotzdem öffnen?"),
                ok: "Öffnen".into(),
                action: Box::new(move |_st| run(path, name)),
            });
        } else {
            run(path, name);
        }
    }

    /// Dateien auf die Seite bringen — bei PDFs erst nachfragen (wie in OneNote).
    fn insert_files(&mut self, files: Vec<PathBuf>, at: (f64, f64)) {
        let Some(section) = self.st.section_path() else { return };
        if self.st.doc.is_none() || files.is_empty() {
            return;
        }
        let z = self.st.top_z();
        if import::contains_pdf(&files) {
            self.import_prompt = Some(import::ImportPrompt { files, section, x: at.0, y: at.1, z });
            return;
        }
        let els = import::files_to_elements(&self.st.vault, &section, &files, at, z, import::PdfMode::Printout);
        self.add_imported(&section, els);
    }

    /// Ergebnis eines Imports einfügen — sofern noch derselbe Abschnitt offen ist.
    fn add_imported(&mut self, section: &str, mut els: Vec<pn_core::types::PageElement>) {
        // Am Handy (nur dort ist `visible_right` gesetzt) Bilder und PDF-Seiten auf die Breite bringen.
        if let Some(right) = self.st.visible_right {
            fit_width(&mut els, right - 8.0);
        }
        if self.st.section_path().as_deref() == Some(section) && !els.is_empty() {
            self.st.add_elements(els);
        }
    }

    fn pick_folder(&mut self) {
        if self.jobs.iter().any(|j| matches!(j, Job::Folder(_))) {
            return;
        }
        let ctx = self.ctx.clone();
        self.jobs.push(Job::Folder(crate::dialogs::spawn(|| crate::dialogs::pick_directory(&crate::i18n::tr("Ordner für deine Notizen wählen")), move || ctx.request_repaint())));
    }

    /// Einzelinstanz: Startargumente (Doppelklick auf .projectnotes) und spätere Starts.
    pub fn attach_instance(&mut self, inst: crate::instance::Instance, args: &[String]) {
        for f in crate::instance::archives_in(args) {
            self.pending_external.push(f);
        }
        self.instance = Some(inst);
    }

    /// Ergebnisse von Dialogen und Hintergrundarbeit übernehmen.
    /// Gibt der Abschrift im Hintergrund die aktuellen Einstellungen und meldet, ob jemand
    /// gerade arbeitet.
    fn poll_background(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| !i.events.is_empty()) {
            self.background.activity();
        }
        self.background.set_assistant_busy(self.ai.busy());
        if self.background_checked.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(2)) {
            return;
        }
        self.background_checked = Some(std::time::Instant::now());
        let config = self.background_config();
        let bridge = self.ai.bridge(ctx);
        self.background.configure(config, || bridge);
        self.env.ink_status = self.background.status();
        // Ohne Eingaben zeichnet egui nicht neu; Speicherorte und Profile sollen trotzdem ankommen.
        if self.st.settings.ui("inkBackground").and_then(|v| v.as_bool()).unwrap_or(false) {
            ctx.request_repaint_after(std::time::Duration::from_secs(10));
        }
    }

    fn background_config(&self) -> Option<crate::ai::background::Config> {
        let setting = |key| self.st.settings.ui(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if !self.st.settings.ui("inkBackground").and_then(|v| v.as_bool()).unwrap_or(false) {
            return None;
        }
        let chosen = setting("inkProfile");
        let ai = crate::secrets::load_ai(&self.st.settings);
        let profile = crate::ai::background::pick_profile(&ai, &chosen)?.clone();
        // Geschützte Seiten gehen nie an ein Modell im Netz.
        let vault = if crate::ai::provider::is_local(&profile.base_url) { self.st.vault.reader() } else { self.st.vault.reader().without_protected() };
        Some(crate::ai::background::Config {
            vault: std::sync::Arc::new(vault),
            profile,
            model: setting("inkModel"),
            local_only: chosen.is_empty(),
            spaces: self.st.tree.spaces.iter().filter(|s| s.available).map(|s| (s.id.clone(), s.path.clone().into())).collect(),
        })
    }

    /// Nach Sperren, Entsperren oder Schützen Gemerktes verwerfen.
    fn follow_locks(&mut self) {
        if std::mem::take(&mut self.st.forget_assistant) {
            self.ai.forget();
        }
        if self.seen_locks == self.st.locks_changed {
            return;
        }
        self.seen_locks = self.st.locks_changed;
        if let Some(searcher) = &mut self.ribbon.searcher {
            searcher.forget();
        }
        self.tagspanel.forget();
        self.canvas.audio = None;
        // Die Seitenansicht und der Verlauf zeigen Inhalt auch ohne offene Seite.
        if self.split.current().is_some_and(|(section, _, _)| self.st.is_locked(&section)) {
            self.split.close();
        }
        self.history = None;
        // Ein Textfeld der eben geschlossenen Seite darf nicht weiterleben.
        if self.st.editing_id.is_none() {
            self.canvas.editor = None;
        }
        remove_open_copies();
    }

    /// Stündlich nachsehen, ob eine automatische Sicherung fällig ist.
    fn poll_backup(&mut self) {
        if let Some(rx) = &self.backup {
            match rx.try_recv() {
                Ok(Err(e)) => self.st.set_notice(&format!("Automatische Sicherung fehlgeschlagen: {e}"), None),
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                _ => {}
            }
            self.backup = None;
        }
        let days = self.st.settings.ui("backupDays").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if days == 0 {
            return;
        }
        // Auch ohne Eingaben rechtzeitig wieder nachsehen.
        let wait = BACKUP_CHECK.saturating_sub(self.backup_checked.elapsed());
        if !wait.is_zero() {
            self.ctx.request_repaint_after(wait);
            return;
        }
        self.backup_checked = std::time::Instant::now();
        let dir = backup_dir(&self.st.settings);
        let keep = self.st.settings.ui("backupKeep").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
        let vault = self.st.vault.reader();
        let spaces = self.st.tree.spaces.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let now = chrono::Local::now().naive_local();
            let _ = tx.send(pn_core::backup::run_due(&vault, &spaces, &dir, days, keep, now).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.backup = Some(rx);
    }

    fn poll_jobs(&mut self) {
        let jobs = std::mem::take(&mut self.jobs);
        for job in jobs {
            match job {
                Job::Folder(rx) => match rx.try_recv() {
                    Ok(Some(dir)) => {
                        if let Err(e) = self.st.add_space(dir) {
                            if let Some(setup) = &mut self.setup {
                                setup.set_folder_error(&e);
                            } else {
                                self.st.set_notice(&format!("Ordner konnte nicht eingerichtet werden: {e}"), None);
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push(Job::Folder(rx)),
                    Err(_) => {}
                },
                Job::Files(rx) => match rx.try_recv() {
                    Ok(files) => {
                        // Oben links im sichtbaren Ausschnitt einfügen, nicht am Seitenursprung.
                        let v = self.st.viewport;
                        self.insert_files(files, ((-v.tx + 60.0) / v.zoom, (-v.ty + 60.0) / v.zoom));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push(Job::Files(rx)),
                    Err(_) => {}
                },
                Job::Export(rx) => match rx.try_recv() {
                    #[cfg(target_os = "android")]
                    Ok(Ok(Some(path))) => crate::android::save_as(&path),
                    #[cfg(not(target_os = "android"))]
                    Ok(Ok(Some(path))) => self.st.set_notice(&format!("Exportiert: {}", path.display()), None),
                    Ok(Ok(None)) => self.st.notice = None,
                    Ok(Err(e)) => self.st.set_notice(&format!("Export fehlgeschlagen: {e}"), None),
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push(Job::Export(rx)),
                    Err(_) => {}
                },
                Job::Pdf(rx) => match rx.try_recv() {
                    #[cfg(target_os = "android")]
                    Ok(Ok(Some(path))) => crate::android::save_as(&path),
                    #[cfg(not(target_os = "android"))]
                    Ok(Ok(Some(path))) => self.st.set_notice(&format!("PDF gespeichert: {}", path.display()), None),
                    Ok(Ok(None)) => self.st.notice = None,
                    Ok(Err(e)) => self.st.set_notice(&format!("PDF-Export fehlgeschlagen: {e}"), None),
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push(Job::Pdf(rx)),
                    Err(_) => {}
                },
                Job::Import(rx) => match rx.try_recv() {
                    Ok(Ok(Some(nbs))) => {
                        self.st.refresh_tree();
                        if let Some(nb) = nbs.first() {
                            self.st.set_active_notebook(Some(nb.clone()));
                        }
                        if nbs.len() == 1 {
                            let name = nbs[0].rsplit('/').next().unwrap_or("").to_string();
                            self.st.set_notice(&format!("Notizbuch „{name}“ importiert."), None);
                        } else {
                            self.st.set_notice(&format!("{} Notizbücher importiert.", nbs.len()), None);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => self.st.set_notice(&format!("Import fehlgeschlagen: {e}"), None),
                    Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push(Job::Import(rx)),
                    Err(_) => {}
                },
            }
        }
        if let Some(req) = self.env.archive.take() {
            let ctx = self.ctx.clone();
            let vault = self.st.vault.reader();
            match req {
                ArchiveReq::Export(nb) => {
                    self.st.set_notice("Notizbuch wird exportiert …", None);
                    let name = nb.rsplit('/').next().unwrap_or("Notizbuch").to_string();
                    self.jobs.push(Job::Export(crate::dialogs::spawn(
                        move || {
                            let Some(dest) = crate::dialogs::save_file(&crate::i18n::tr("Notizbuch exportieren"), &format!("{name}.projectnotes"), Some((crate::i18n::tr_static("Project-Notes-Notizbuch"), "projectnotes"))) else { return Ok(None) };
                            pn_core::archive::export_notebook(&vault, &nb, &dest).map(|_| Some(dest)).map_err(|e| e.to_string())
                        },
                        move || ctx.request_repaint(),
                    )));
                }
                ArchiveReq::Backup(space, name) => {
                    self.st.set_notice("Sicherung wird geschrieben …", None);
                    let file = format!("{name} {}.projectnotes", chrono::Local::now().format("%Y-%m-%d"));
                    self.jobs.push(Job::Export(crate::dialogs::spawn(
                        move || {
                            let Some(dest) = crate::dialogs::save_file(&crate::i18n::tr("Speicherort sichern"), &file, Some((crate::i18n::tr_static("Project-Notes-Sicherung"), "projectnotes"))) else { return Ok(None) };
                            pn_core::archive::export_space(&vault, &space, &name, &dest).map(|_| Some(dest)).map_err(|e| e.to_string())
                        },
                        move || ctx.request_repaint(),
                    )));
                }
                ArchiveReq::Import(space) => {
                    self.jobs.push(Job::Import(crate::dialogs::spawn(
                        move || {
                            let Some(file) = crate::dialogs::open_files(&crate::i18n::tr("Notizbuch importieren"), Some((crate::i18n::tr_static("Project-Notes-Notizbuch"), "projectnotes")), false).into_iter().next() else { return Ok(None) };
                            pn_core::archive::import_archive(&vault, &file, &space).map(Some).map_err(|e| e.to_string())
                        },
                        move || ctx.request_repaint(),
                    )));
                }
                ArchiveReq::External(file) => {
                    // Doppelklick auf eine .projectnotes-Datei: in den ersten Speicherort.
                    let Some((space, _)) = self.st.vault.reachable_spaces().into_iter().next() else {
                        self.st.set_notice("Richte zuerst einen Speicherort ein, dann kannst du importieren.", None);
                        return;
                    };
                    self.jobs.push(Job::Import(crate::dialogs::spawn(
                        move || pn_core::archive::import_archive(&vault, &file, &space).map(Some).map_err(|e| e.to_string()),
                        move || ctx.request_repaint(),
                    )));
                }
            }
        }
    }
}

impl App {
    /// PDF-Export: starten, Bild für Bild weiterschalten, am Ende speichern lassen.
    fn run_export(&mut self, ui: &mut Ui, out: &mut FrameOutput) {
        if let Some(scope) = self.env.export_pdf.take() {
            if self.export.is_some() {
                self.st.set_notice("Es läuft bereits ein PDF-Export.", None);
            } else {
                self.st.save();
                let files = export_pdf::pages_of(&self.st.tree, &scope);
                if files.is_empty() {
                    self.st.set_notice("Hier gibt es keine Seiten zum Exportieren.", None);
                } else {
                    self.export = Some(export_pdf::Export::new(scope, files));
                }
            }
        }
        let Some(ex) = &mut self.export else { return };
        match ex.step(ui, &mut self.st, &mut self.env, out) {
            export_pdf::Step::Running => ui.ctx().request_repaint(),
            export_pdf::Step::Done => {
                let ex = self.export.take().unwrap();
                if let Some(e) = ex.error {
                    self.st.set_notice(&format!("PDF-Export fehlgeschlagen: {e}"), None);
                } else if ex.images.is_empty() {
                    self.st.set_notice("Alle Seiten sind leer, es gibt nichts zu exportieren.", None);
                } else {
                    let name = export_pdf::file_name(ex.scope.name());
                    let images = ex.images;
                    let ctx = ui.ctx().clone();
                    self.jobs.push(Job::Pdf(crate::dialogs::spawn(
                        move || {
                            let Some(dest) = crate::dialogs::save_file(&crate::i18n::tr("Als PDF exportieren"), &name, Some(("PDF", "pdf"))) else { return Ok(None) };
                            let bytes = export_pdf::build_pdf(&images)?;
                            std::fs::write(&dest, bytes).map(|_| Some(dest)).map_err(|e| e.to_string())
                        },
                        move || ctx.request_repaint(),
                    )));
                }
            }
        }
    }
}

impl ShellApp for App {
    fn on_gpu_reset(&mut self) {
        self.env.icons = icons::Icons::default();
        self.canvas.gpu_lost();
        self.ai.gpu_lost();
        if let Some(e) = &mut self.export {
            e.gpu_lost();
        }
    }

    fn update(&mut self, ui: &mut Ui, pen: &[PenEvent], out: &mut FrameOutput) {
        self.st.poll_loading();
        self.st.poll_pages();
        // Nur Debug-Builds: F12 mit PN_DEBUG_PANIC=1 löst einen Absturz aus, um
        // crash.log und das Notspeichern zu prüfen.
        #[cfg(debug_assertions)]
        if std::env::var_os("PN_DEBUG_PANIC").is_some() && ui.input(|i| i.key_pressed(egui::Key::F12)) {
            panic!("absichtlicher Testabsturz (PN_DEBUG_PANIC)");
        }
        // Klartext-Schlüssel einmal in den Schlüsselbund verschieben, sobald dessen Probe fertig ist.
        if !self.keys_migrated {
            self.keys_migrated = crate::secrets::migrate(&mut self.st.settings);
            if !self.keys_migrated {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        crate::secrets::poll(&mut self.st.settings);
        if self.styled_dark != Some(self.st.dark) {
            self.env.pal = if self.st.dark { Palette::dark() } else { Palette::light() };
            theme::apply_style(ui.ctx(), &self.env.pal);
            #[cfg(target_os = "android")]
            crate::android::set_dark(self.st.dark);
            self.styled_dark = Some(self.st.dark);
        }
        self.tagspanel.show(ui, &mut self.st, &mut self.env);
        self.linkpicker.show(ui, &mut self.st, &mut self.env, self.canvas.editor.as_mut());
        if let Some(prompt) = &self.import_prompt {
            match import::dialog(ui, prompt, &self.env.pal, self.st.dark) {
                Some(import::DialogOut::Pick(mode)) => {
                    let pr = self.import_prompt.take().unwrap();
                    let els = import::files_to_elements(&self.st.vault, &pr.section, &pr.files, (pr.x, pr.y), pr.z, mode);
                    self.add_imported(&pr.section, els);
                }
                Some(import::DialogOut::Cancel) => self.import_prompt = None,
                None => {}
            }
        }
        if let Some(inst) = &self.instance {
            for args in inst.rx.try_iter() {
                out.focus = true;
                self.pending_external.extend(crate::instance::archives_in(&args));
            }
        }
        if self.env.archive.is_none() {
            if let Some(f) = self.pending_external.pop() {
                self.env.archive = Some(ArchiveReq::External(f));
            }
        }
        self.poll_jobs();
        // Geteiltes einfügen, sobald eine Seite zu sehen ist.
        if !self.shared.is_empty() && self.st.doc.is_some() && self.st.section_path().is_some() && self.setup.is_none() && (!self.env.compact || self.compact.pane == compact::Pane::Page) {
            let files = std::mem::take(&mut self.shared);
            let v = self.st.viewport;
            self.insert_files(files, ((-v.tx + 40.0) / v.zoom, (-v.ty + 80.0) / v.zoom));
        }
        self.poll_backup();
        self.follow_locks();
        self.poll_background(ui.ctx());
        self.run_export(ui, out);
        self.ai.poll(ui, &mut self.st, &mut self.env, out, self.stage);
        self.shortcuts(ui);
        if ui.input(|i| i.viewport().focused == Some(false)) && self.st.dirty {
            self.st.save();
        }

        let full = ui.max_rect();
        let p = self.env.pal.clone();
        ui.painter().rect_filled(full, 0.0, p.bg);

        // Tablet-Modus an/aus (Knopf oben rechts, F11, Leiste)
        if std::mem::take(&mut self.st.focus_toggle) {
            self.st.focus = !self.st.focus;
            out.fullscreen = Some(self.st.focus);
        }
        let focus = self.st.focus && self.st.doc.is_some();

        self.env.compact = compact::touch() && full.width() < compact::BREAKPOINT;
        let activated = self.env.activated.take();
        let loading = self.st.loading() || (self.st.shown_file().is_some() && self.st.doc.is_none());
        self.compact.follow(self.st.active_section.as_deref(), self.st.current_file.as_deref(), activated, loading);
        if self.env.compact && !focus {
            self.compact_layout(ui, full, pen);
        } else {
            self.wide_layout(ui, full, focus, pen, out);
        }

        if self.st.backstage.is_some() {
            self.backstage.show(ui, &mut self.st, &mut self.env, full);
        }
        if let Some((file, title)) = self.env.show_history.take() {
            self.history = Some(history::HistoryDialog::open(&mut self.st, file, title));
        }
        if let Some(h) = &mut self.history {
            if !h.show(ui, &mut self.st, &self.env) {
                self.history = None;
            }
        }
        if self.setup.is_none() {
            self.update_banner(ui);
        }
        self.confirm_dialog(ui);
        if let Some(dialog) = &mut self.env.lock {
            if !dialog.show(ui, &mut self.st, &self.env.pal) {
                self.env.lock = None;
            }
        }
        if self.setup.is_some() {
            let picking = self.jobs.iter().any(|j| matches!(j, Job::Folder(_)));
            let done = self.setup.as_mut().is_some_and(|s| s.show(ui, &mut self.st, &mut self.env, picking));
            if done {
                self.setup = None;
            }
        }

        if self.env.pick_space {
            self.env.pick_space = false;
            self.pick_folder();
        }
        if self.env.pick_insert {
            self.env.pick_insert = false;
            if self.st.doc.is_some() && !self.jobs.iter().any(|j| matches!(j, Job::Files(_))) {
                let ctx = self.ctx.clone();
                self.jobs.push(Job::Files(crate::dialogs::spawn(|| crate::dialogs::open_files(&crate::i18n::tr("Datei einfügen"), None, true), move || ctx.request_repaint())));
            }
        }
        // Formatbefehle ohne Editor: Hinweis
        if let Some(cmd) = self.env.format.take() {
            match &mut self.canvas.editor {
                Some(ed) => {
                    ed.format(&cmd);
                    ed.blink_epoch = -1.0;
                }
                None => {
                    if let FormatCmd::Tag(_) = cmd {
                        self.st.set_notice("Klicke zuerst in einen Textblock, um ein Tag zu setzen.", None);
                    }
                }
            }
        }
        self.ribbon.font_size = self.canvas.editor.as_ref().map(|e| e.current_size() as u32);
        self.watch_vault();
        if std::mem::take(&mut self.env.toggle_recording) {
            if self.recorder.is_some() {
                self.stop_recording();
            } else {
                self.start_recording();
            }
        }
        if self.st.recording.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        if self.st.close_now {
            self.st.close_now = false;
            self.recorder = None;
            self.st.recording = None;
            out.close = true;
        }
        if let Some((asset, name)) = self.canvas.open_file.take() {
            self.open_attachment(asset, name);
        }
        if let Some((asset, name)) = self.canvas.open_split.take() {
            if let Some(section) = self.st.section_path() {
                if let Err(e) = self.split.open(&self.ctx, &self.st.vault, &section, &asset, &name) {
                    self.st.set_notice(&e, None);
                }
            }
        }
        if let Ok(msg) = self.open_errors.1.try_recv() {
            self.st.set_notice(&msg, None);
        }
        if let Some(link) = self.canvas.follow_link.take() {
            if link.starts_with("note://") {
                self.st.follow_note_link(&link);
            } else {
                ui.ctx().open_url(egui::OpenUrl::new_tab(link));
            }
        }

        // Autosave und Titel
        if let Some(wait) = self.st.tick() {
            ui.ctx().request_repaint_after(wait);
        }
        let title = match self.st.doc.as_ref() {
            Some(d) => format!("{} – Project Notes", d.page.title),
            None => "Project Notes".to_string(),
        };
        if title != self.title {
            self.title = title.clone();
            out.title = Some(title);
        }
    }

    fn on_close_requested(&mut self) -> bool {
        self.st.save();
        // Eine laufende Aufnahme (Mitschnitt einer Lektion) nicht stillschweigend verwerfen.
        if self.recorder.is_some() {
            self.env.confirm = Some(Confirm {
                text: "Es läuft noch eine Aufnahme.\n\nBeim Schliessen geht sie verloren.".into(),
                ok: "Trotzdem schliessen".into(),
                action: Box::new(|st| st.close_now = true),
            });
            return false;
        }
        true
    }

    fn on_exit(&mut self) {
        self.st.save();
        remove_open_copies();
        if !self.st.loading() {
            self.st.save_tree_cache();
        }
        self.updates.on_quit();
    }

    fn on_shared(&mut self, files: Vec<PathBuf>) {
        let (archives, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("projectnotes")));
        self.pending_external.extend(archives);
        if !files.is_empty() {
            self.shared.extend(files);
            // Am Handy zur offenen Seite wechseln, damit man sieht, wohin es geht.
            if self.st.doc.is_some() {
                self.compact.pane = compact::Pane::Page;
                self.st.backstage = None;
                self.st.ai_open = false;
            }
            if self.st.shown_file().is_none() && !self.st.loading() {
                self.st.set_notice("Öffne eine Seite, dann werden die geteilten Dateien dort eingefügt.", None);
            }
        }
        self.ctx.request_repaint();
    }

    fn on_pause(&mut self) {
        self.commit_title();
        self.st.save();
        if !self.st.loading() {
            self.st.save_tree_cache();
        }
    }

    fn on_back(&mut self) -> bool {
        // Von oben nach unten schliessen, was gerade offen ist.
        if self.setup.is_some() {
            return false;
        }
        // Zuerst offene Menüs (Kontextmenü, ⋮, Auswahllisten).
        if egui::Popup::is_any_open(&self.ctx) {
            egui::Popup::close_all(&self.ctx);
        } else if self.env.confirm.take().is_some()
            || self.env.lock.take().is_some()
            || self.history.take().is_some()
            || self.import_prompt.take().is_some()
            || self.st.link_picker.take().is_some()
            || std::mem::take(&mut self.st.tags_open)
            || self.st.backstage.take().is_some()
        {
        } else if std::mem::take(&mut self.st.ai_open) {
            self.ctx.memory_mut(|m| m.stop_text_input());
        } else if self.st.editing_id.is_some() || self.ctx.egui_wants_keyboard_input() {
            self.commit_title();
            self.st.editing_id = None;
            self.ctx.memory_mut(|m| m.stop_text_input());
        } else if self.st.focus {
            self.st.focus_toggle = true;
        } else if self.split.is_open() {
            self.split.close();
        } else if self.st.tool != Tool::Select {
            self.st.set_tool(Tool::Select);
        } else if self.env.compact && self.ribbon.compact_close_search() {
        } else if !(self.env.compact && self.compact.back()) {
            return false;
        }
        self.ctx.request_repaint();
        true
    }

    fn on_crash(&mut self) {
        let _ = std::fs::write(pn_core::platform::user_data_dir().join("crashed"), pn_core::types::now_iso());
        self.st.save();
    }

    fn on_files_pasted(&mut self, files: Vec<PathBuf>) -> bool {
        if self.st.doc.is_none() || self.st.section_path().is_none() {
            return false;
        }
        let v = self.st.viewport;
        self.insert_files(files, ((-v.tx + 80.0) / v.zoom, (-v.ty + 80.0) / v.zoom));
        true
    }

    fn on_offscreen(&mut self, id: u64, image: Option<egui::ColorImage>) {
        if let Some(e) = &mut self.export {
            e.deliver(id, image.clone());
        }
        self.ai.deliver(id, image);
    }

    fn on_image_pasted(&mut self, w: usize, h: usize, rgba: &[u8]) -> bool {
        if self.st.doc.is_none() || self.st.section_path().is_none() {
            return false;
        }
        let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, rgba.to_vec()) else { return false };
        // Wie Chromium: das Bild kommt als „image.png“.
        let dir = std::env::temp_dir().join(format!("project-notes-paste-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("image.png");
        if img.save(&file).is_err() {
            return false;
        }
        let ok = self.on_files_pasted(vec![file.clone()]);
        let _ = std::fs::remove_file(&file);
        ok
    }

    fn on_files_dropped(&mut self, files: Vec<PathBuf>, pos: Option<egui::Pos2>) {
        // An der Stelle ablegen, wo losgelassen wurde (Seitenkoordinaten).
        let v = self.st.viewport;
        let r = self.canvas.rect.unwrap_or(egui::Rect::NOTHING);
        let at = match pos.filter(|p| r.contains(*p)) {
            Some(p) => v.to_page((p.x - r.left()) as f64, (p.y - r.top()) as f64),
            None => ((-v.tx + 80.0) / v.zoom, (-v.ty + 80.0) / v.zoom),
        };
        self.insert_files(files, at);
    }
}

/// Höhe des Seitenkopfs in Seiteneinheiten.
const PAGE_HEAD_H: f64 = 84.0;

struct TitleBuf {
    file: String,
    text: String,
    orig: String,
}

/// „Montag, 14. Dezember 2026 · 09:30“ aus einem ISO-Zeitstempel.
fn long_date(iso: &str) -> String {
    const M_DE: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    const M_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const W_DE: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
    const W_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let Ok(d) = chrono::DateTime::parse_from_rfc3339(iso) else { return String::new() };
    use chrono::Datelike;
    let d = d.with_timezone(&chrono::Local);
    let wd = d.weekday().num_days_from_monday() as usize;
    let m = d.month0() as usize;
    if crate::i18n::lang() == crate::i18n::Lang::En {
        format!("{}, {} {} {} · {}", W_EN[wd], M_EN[m], d.day(), d.year(), d.format("%H:%M"))
    } else {
        format!("{}, {}. {} {} · {}", W_DE[wd], d.day(), M_DE[m], d.year(), d.format("%H:%M"))
    }
}

/// Zu breite Bilder und PDF-Seiten verkleinern, sodass sie vor `right` enden.
fn fit_width(els: &mut [pn_core::types::PageElement], right: f64) {
    use pn_core::types::PageElement;
    for el in els {
        let (x, w, h) = match el {
            PageElement::Image(e) => (e.x, &mut e.w, &mut e.h),
            PageElement::Pdf(e) => (e.x, &mut e.w, &mut e.h),
            _ => continue,
        };
        let max = (right - x).max(120.0);
        if *w > max {
            *h *= max / *w;
            *w = max;
        }
    }
}
