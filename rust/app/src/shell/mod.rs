//! Fenster, OpenGL und Eingabe — eine schlanke egui-Anbindung direkt auf winit 0.31.
//!
//! Warum nicht eframe: eframe hängt (Stand egui 0.38) an winit 0.30, und das liefert unter Linux
//! keinen Stiftdruck. winit 0.31 meldet Stifte unter Wayland und Windows als `TabletTool` mit
//! Druck, Neigung und Radierer-Ende. Unter X11 ergänzt `pen_x11` die Stiftdaten über XInput2.
//!
//! Die Stift-/Touch-/Maus-Ereignisse gehen zweimal raus: an egui (damit Knöpfe usw. funktionieren)
//! und unverfälscht als [`PenEvent`] an die App, die damit zeichnet.

mod keys;
mod software;
#[cfg(all(unix, not(target_os = "macos")))]
#[cfg(all(unix, not(target_os = "macos")))]
mod pen_x11;

/// Stiftgerät aus den Einstellungen (Namensteil); `None` = automatisch erkennen.
static PEN_DEVICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Gesetzt, wenn sich die Wahl geändert hat: die Shell verbindet den X11-Stift neu.
static PEN_REATTACH: AtomicBool = AtomicBool::new(false);
/// Unter X11 läuft die eigene Stiftanbindung (nur dort ist die Gerätewahl nötig).
static X11_PEN_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_pen_device(name: Option<String>) {
    let name = name.filter(|n| !n.trim().is_empty());
    let mut g = PEN_DEVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if *g != name {
        *g = name;
        PEN_REATTACH.store(true, Ordering::SeqCst);
    }
}

pub fn pen_device() -> Option<String> {
    PEN_DEVICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Zeigegeräte zur Auswahl; `None`, wenn das System den Stift selbst liefert (Wayland, Windows).
pub fn pen_devices() -> Option<Vec<String>> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if X11_PEN_ACTIVE.load(Ordering::SeqCst) {
        return Some(pen_x11::list_devices());
    }
    None
}

use egui::{pos2, vec2, Pos2};
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use egui_glow::glow::{self, HasContext};
use glutin::context::{ContextApi, ContextAttributesBuilder, NotCurrentGlContext, PossiblyCurrentContext, Robustness, Version};
use glutin::display::{Display, DisplayApiPreference, GetGlDisplay, GlDisplay};
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{ButtonSource, ElementState, MouseButton, MouseScrollDelta, PointerKind, PointerSource, TabletToolKind, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

/// Welches Gerät ein Zeigerereignis ausgelöst hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenKind {
    Mouse,
    Pen,
    /// Radierer-Ende des Stifts (oder Stift mit gedrückter Radiertaste).
    Eraser,
    Touch(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenPhase {
    Down,
    Move,
    Up,
    /// Stift schwebt / Maus bewegt sich ohne Taste.
    Hover,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenButton {
    Primary,
    Secondary,
    Middle,
}

/// Ein Zeigerereignis in logischen Punkten, mit Druck (0..1; 0.5 wenn das Gerät keinen liefert).
#[derive(Clone, Copy, Debug)]
pub struct PenEvent {
    pub pos: Pos2,
    pub pressure: f32,
    /// true, wenn der Druck vom Gerät stammt (nicht der 0.5-Ersatzwert).
    /// Ob das Gerät echten Druck meldet (sonst geschätzt); für Diagnose behalten.
    #[allow(dead_code)]
    pub real_pressure: bool,
    pub kind: PenKind,
    pub phase: PenPhase,
    pub button: PenButton,
    pub time: f64,
}

/// Was die App dem Fenster pro Bild mitteilt.
#[derive(Default)]
pub struct FrameOutput {
    pub title: Option<String>,
    pub close: bool,
    /// Fenster nach vorne holen (zweiter Start).
    pub focus: bool,
    /// Vollbild an (true) oder aus (false).
    pub fullscreen: Option<bool>,
    /// Formen, die statt auf den Bildschirm in ein unsichtbares Bild gezeichnet werden sollen
    /// (PDF-Export). Das Ergebnis kommt über `ShellApp::on_offscreen` zurück.
    pub offscreen: Vec<OffscreenReq>,
}

pub struct OffscreenReq {
    pub id: u64,
    /// Bildgrösse in Pixeln; die Formen liegen in Punkten ab (0,0).
    pub size_px: [u32; 2],
    pub shapes: Vec<egui::epaint::ClippedShape>,
}

/// Ohne Grafikkarte rechnet Mesa (llvmpipe) auf allen Kernen, die dabei vor allem aufeinander
/// warten: 12 Threads brauchten gemessen dreimal so viel Rechenzeit wie 4, ohne schneller fertig
/// zu sein. Muss vor allen anderen Threads laufen; mit einer echten Karte ohne Wirkung.
pub fn limit_software_threads() {
    const VAR: &str = "LP_NUM_THREADS";
    if cfg!(target_os = "linux") && std::env::var_os(VAR).is_none() {
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        std::env::set_var(VAR, cores.min(4).to_string());
    }
}

pub trait ShellApp {
    fn update(&mut self, ui: &mut egui::Ui, pen: &[PenEvent], out: &mut FrameOutput);
    /// Fenster soll schliessen; false = abbrechen (z. B. laufende Aufnahme).
    fn on_close_requested(&mut self) -> bool {
        true
    }
    fn on_exit(&mut self) {}
    /// Vor der Probe des ersten Bildes (im App-Thread): kurz auf Daten warten, die gleich da sind,
    /// aber nicht länger, als `hurry` falsch bleibt (das Fenster ist bereit und wartet auf uns).
    fn before_warm_up(&mut self, _hurry: &AtomicBool) {}
    /// Dateien, die auf das Fenster gezogen wurden (Position in Punkten).
    fn on_files_dropped(&mut self, _files: Vec<std::path::PathBuf>, _pos: Option<Pos2>) {}
    /// Dateien oder ein Bild aus der Zwischenablage. true = übernommen (dann kein Text-Einfügen).
    fn on_files_pasted(&mut self, _files: Vec<std::path::PathBuf>) -> bool {
        false
    }
    fn on_image_pasted(&mut self, _w: usize, _h: usize, _rgba: &[u8]) -> bool {
        false
    }
    /// Ergebnis eines `OffscreenReq` (None: konnte nicht gezeichnet werden).
    fn on_offscreen(&mut self, _id: u64, _image: Option<egui::ColorImage>) {}
    /// OpenGL wurde neu aufgebaut: eigene Texturen und GL-Objekte sind weg und müssen beim
    /// nächsten Zeichnen neu entstehen.
    fn on_gpu_reset(&mut self) {}
    /// Die App ist im Haupt-Thread abgestürzt (Panic): so viel wie möglich sichern.
    fn on_crash(&mut self) {}
}

struct Gl {
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    painter: egui_glow::Painter,
    /// Erst nach dem ersten Bild an den Bildschirmtakt gebunden: das soll nicht auf ihn warten.
    vsync: bool,
    /// `glGetGraphicsResetStatus`, wenn der Kontext Resets meldet (Robustness).
    reset_status: Option<unsafe extern "system" fn() -> u32>,
    /// Nur gesetzt, wenn keine Grafikkarte zeichnet.
    software: Option<software::Software>,
}

impl Gl {
    /// true, wenn der Treiber den Kontext verloren hat (GPU-Reset, Treiber neu gestartet).
    fn lost(&self) -> bool {
        // SAFETY: Funktion aus dem aktuellen Kontext, ohne Argumente.
        self.reset_status.map(|f| unsafe { f() } != glow::NO_ERROR).unwrap_or(false)
    }
}

/// Erholung nach einem GPU-Reset (wie `src/main/display.ts` der Electron-Fassung).
///
/// Unter Linux setzt z. B. amdgpu die Karte beim Aufwachen aus dem Standby hart zurück. Danach
/// zeigt ein Fenster eine leere Fläche oder ein eingefrorenes altes Bild, weil es in einen
/// Kontext zeichnet, den es nicht mehr gibt. Drei Auslöser bauen OpenGL deshalb neu auf:
/// der Treiber meldet den Reset (Kontext mit Robustness, Abfrage vor jedem Bild), das System
/// wacht aus dem Standby auf (sofort und nach zwei Sekunden noch einmal, weil der Compositor
/// die Fläche oft erst kurz danach wieder hergibt) und F5 von Hand.
const RESUME_RETRIES_MS: [u64; 2] = [0, 2000];

/// Merkt das Aufwachen aus dem Standby: Die monotone Uhr steht im Standby still, die Systemuhr
/// läuft weiter. Läuft sie in einem Takt deutlich mehr als die monotone, lag ein Standby dazwischen.
fn watch_resume(on_resume: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("standby".into()).spawn(move || {
        let tick = std::time::Duration::from_secs(2);
        let mut mono = Instant::now();
        let mut wall = std::time::SystemTime::now();
        loop {
            std::thread::sleep(tick);
            let (m, w) = (Instant::now(), std::time::SystemTime::now());
            let dm = m.duration_since(mono);
            let dw = w.duration_since(wall).unwrap_or_default();
            if dw > dm + std::time::Duration::from_secs(4) {
                on_resume();
            }
            mono = m;
            wall = w;
        }
    });
}

/// Grösse des neuen Fensters: damit kann der App-Thread das erste Bild vorbereiten.
struct WindowInfo {
    size: winit::dpi::PhysicalSize<u32>,
    scale: f32,
}

/// Gewünschte Fenstergrösse in Punkten.
const WINDOW_SIZE: (u32, u32) = (1440, 920);

/// Das Fenster ist bereit und wartet nur noch auf die App.
static WINDOW_READY: AtomicBool = AtomicBool::new(false);

/// Farbe (0xRRGGBB), die das Fenster zeigt, bis das erste Bild fertig ist.
static BACKDROP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0xf3f2f0);

pub fn set_backdrop(c: egui::Color32) {
    BACKDROP.store(u32::from_be_bytes([0, c.r(), c.g(), c.b()]), Ordering::SeqCst);
}

/// Ergebnis der Vorbereitung: was die Probe hinterlässt und das erste echte Bild noch braucht.
struct Warm {
    textures: egui::TexturesDelta,
    out: FrameOutput,
}

/// Obergrenze für Texturen. Die Probe läuft, bevor OpenGL seine Grenze nennt; stimmt der Wert
/// überein (auf praktisch jeder Karte), bleibt der Schriftatlas der Probe gültig.
const MAX_TEXTURE: usize = 16 * 1024;

/// Baut das erste Bild einmal zur Probe, während der Haupt-Thread OpenGL anlegt: Schriften sind
/// danach gerastert, Symbole gezeichnet und Texte umbrochen. Das erste echte Bild kostet so nur
/// noch einen Bruchteil.
fn warm_up<A: ShellApp>(app: &mut A, ctx: &egui::Context, info: WindowInfo, start: Instant) -> Option<Warm> {
    if info.size.width == 0 || info.size.height == 0 {
        return None;
    }
    let raw = raw_input(ctx, info.size, info.scale, true, start.elapsed().as_secs_f64(), MAX_TEXTURE);
    let mut out = FrameOutput::default();
    let Some(full) = guard_frame(app, |app| ctx.run_ui(raw, |ui| app.update(ui, &[], &mut out)), |app| app.on_crash()) else {
        std::process::exit(101);
    };
    crate::mark("Probebild");
    Some(Warm { textures: full.textures_delta, out })
}

fn raw_input(ctx: &egui::Context, size: winit::dpi::PhysicalSize<u32>, native_ppp: f32, focused: bool, time: f64, max_texture: usize) -> egui::RawInput {
    let px = vec2(size.width as f32, size.height as f32);
    let mut viewport = egui::ViewportInfo::default();
    viewport.native_pixels_per_point = Some(native_ppp);
    viewport.focused = Some(focused);
    viewport.inner_rect = Some(egui::Rect::from_min_size(Pos2::ZERO, px / native_ppp));
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, px / (native_ppp * ctx.zoom_factor()))),
        time: Some(time),
        focused,
        max_texture_side: Some(max_texture),
        ..Default::default()
    };
    raw.viewports.insert(egui::ViewportId::ROOT, viewport);
    raw
}

/// Lädt die OpenGL-Bibliotheken schon, während die Verbindung zum Fenstersystem entsteht: Der
/// Treiber ist gross, und das Laden macht sonst einen guten Teil von `create_gl` aus. Die Abfrage
/// ohne Display öffnet kein Gerät (weckt also auch keine zweite Grafikkarte auf).
#[cfg(all(unix, not(target_os = "macos")))]
fn preload_gl() {
    let _ = std::thread::Builder::new().name("gl-laden".into()).spawn(|| {
        // SAFETY: dieselbe Bibliothek und derselbe Aufruf, mit dem glutin gleich beginnt;
        // eglQueryString ist laut EGL-Spezifikation aus jedem Thread erlaubt.
        unsafe {
            let Ok(lib) = libloading::Library::new("libEGL.so.1") else { return };
            type Query = unsafe extern "C" fn(*mut std::ffi::c_void, i32) -> *const std::ffi::c_char;
            const EGL_EXTENSIONS: i32 = 0x3055;
            if let Ok(query) = lib.get::<Query>(b"eglQueryString\0") {
                query(std::ptr::null_mut(), EGL_EXTENSIONS);
            }
            // Geladen lassen: glutin öffnet sie gleich noch einmal.
            std::mem::forget(lib);
        }
        crate::mark("GL-Bibliotheken");
    });
}

/// Die App entsteht in einem eigenen Thread, während hier Fenster und OpenGL angelegt werden;
/// gebraucht wird sie erst für das erste Bild.
enum AppSlot<A> {
    Pending(Option<std::thread::JoinHandle<(A, Option<Warm>)>>),
    Ready(A),
}

impl<A> AppSlot<A> {
    /// Wartet, falls nötig, auf den App-Thread und gibt die Reste der Probe zurück (nur beim
    /// ersten Mal).
    fn finish(&mut self) -> Option<Warm> {
        let AppSlot::Pending(h) = self else { return None };
        let (app, warm) = h.take().expect("App-Thread").join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        crate::mark("App bereit");
        *self = AppSlot::Ready(app);
        warm
    }

    fn get(&mut self) -> &mut A {
        match self {
            AppSlot::Ready(a) => a,
            AppSlot::Pending(_) => unreachable!(),
        }
    }
}

struct Shell<A: ShellApp> {
    /// Die nächste Zeichenaufforderung haben wir selbst bestellt.
    asked: std::cell::Cell<bool>,
    /// Gezeichnete Bilder (nur für die Startmessung).
    frames: u64,
    /// Von anderen Threads angeforderte Neuzeichnung (ctx.request_repaint aus Hintergrundarbeit).
    repaint_at: Arc<Mutex<Option<Instant>>>,
    app: AppSlot<A>,
    /// Sagt dem App-Thread, wie gross das Fenster ist.
    window_info: Option<std::sync::mpsc::Sender<WindowInfo>>,
    /// Reste der Probe, bis das erste Bild sie übernimmt.
    warm: Option<Warm>,
    title: String,
    window: Option<Box<dyn Window>>,
    gl: Option<Gl>,
    ctx: egui::Context,
    events: Vec<egui::Event>,
    pen: Vec<PenEvent>,
    modifiers: egui::Modifiers,
    pointer: Option<Pos2>,
    /// Finger, der den egui-Zeiger nachahmt (wie egui-winit es tut).
    primary_touch: Option<u64>,
    /// Alle Finger, die gerade aufliegen (mit letzter Position). Endet einer ohne Loslass-Ereignis
    /// (Stift nähert sich, Palm-Rejection, Fokuswechsel), bliebe er sonst für immer als Geisterfinger
    /// in egui und im Canvas hängen — der nächste Finger wäre dann der „zweite" und zoomt.
    touch_pos: std::collections::HashMap<u64, Pos2>,
    start: Instant,
    clipboard: LazyClipboard,
    next_repaint: Option<Instant>,
    focused: bool,
    ime_enabled: bool,
    pen_down: bool,
    #[cfg(all(unix, not(target_os = "macos")))]
    x11_pen: Option<pen_x11::X11Pen>,
    /// Geplante Neuaufbauten von OpenGL (Zeitpunkt, Grund).
    restore_at: Vec<(Instant, &'static str)>,
    /// Vom Standby-Wächter gesetzt.
    resumed: Arc<AtomicBool>,
    /// Wechselt bei jedem Neuaufbau: egui baut seinen Schriftatlas neu, wenn sich die maximale
    /// Texturgrösse ändert, und schickt ihn dann vollständig an den neuen Kontext.
    atlas_flip: bool,
    /// Touchpad-Scrollen der letzten Augenblicke (für die Geschwindigkeit beim Loslassen).
    wheel_hist: std::collections::VecDeque<(Instant, egui::Vec2)>,
    /// Laufendes Ausrollen nach dem Loslassen: Geschwindigkeit in Punkten/s, letzter Schritt.
    fling: Option<(egui::Vec2, Instant)>,
    /// Mausrad: Zeit der letzten Raste und aktueller Beschleunigungsfaktor.
    wheel_accel: (Instant, f32),
}

const SHOW_AFTER_FIRST_FRAME: bool = cfg!(windows);

/// Punkte je Mausradraste ohne Beschleunigung (egui rechnet mit 40 je Zeile).
const WHEEL_LINES: f32 = 2.0;
/// Schnelles Drehen beschleunigt bis auf dieses Vielfache (wie in Browsern).
const WHEEL_ACCEL_MAX: f32 = 5.0;

/// Ausrollen nach dem Loslassen des Touchpads (wie Chromium und GTK unter Wayland; unter Windows
/// liefert das System den Schwung selbst, unter X11 meldet es das Loslassen nicht).
const FLING_WINDOW: std::time::Duration = std::time::Duration::from_millis(80);
/// Zeitkonstante des Abbremsens: nach `FLING_TAU` Sekunden ist noch 1/e der Geschwindigkeit übrig.
const FLING_TAU: f32 = 0.42;
const FLING_MIN_START: f32 = 120.0;
const FLING_MIN_KEEP: f32 = 18.0;

/// Geschwindigkeit (Punkte/s) aus den Scrollschritten der letzten `FLING_WINDOW`.
fn fling_velocity(hist: &std::collections::VecDeque<(Instant, egui::Vec2)>, now: Instant) -> egui::Vec2 {
    let recent: Vec<&(Instant, egui::Vec2)> = hist.iter().filter(|(t, _)| now.duration_since(*t) <= FLING_WINDOW).collect();
    if recent.len() < 2 {
        return egui::Vec2::ZERO;
    }
    let span = recent.last().unwrap().0.duration_since(recent[0].0).as_secs_f32().max(0.008);
    // Der erste Schritt gehört zur Zeit davor: nur die folgenden zählen über die Spanne.
    let sum = recent[1..].iter().fold(egui::Vec2::ZERO, |a, (_, d)| a + *d);
    sum / span
}

/// Die Zwischenablage wird erst beim ersten Kopieren oder Einfügen geöffnet: unter X11 kostet das
/// eine eigene Verbindung samt Thread, die beim Start nur aufhalten würde.
struct LazyClipboard(Option<Option<arboard::Clipboard>>);

impl LazyClipboard {
    fn get(&mut self) -> Option<&mut arboard::Clipboard> {
        self.0.get_or_insert_with(|| arboard::Clipboard::new().ok()).as_mut()
    }
}

/// `make_app` läuft in einem eigenen Thread, parallel zum Anlegen von Fenster und OpenGL.
pub fn run<A: ShellApp + Send + 'static>(title: &str, make_app: impl FnOnce() -> A + Send + 'static, ctx: egui::Context) -> anyhow::Result<()> {
    let start = Instant::now();
    let (window_info, info) = std::sync::mpsc::channel::<WindowInfo>();
    let warm_ctx = ctx.clone();
    let app = AppSlot::Pending(Some(std::thread::Builder::new().name("start".into()).spawn(move || {
        let mut app = make_app();
        // Erst mit der gewünschten Grösse, noch ohne Fenster: danach sind die Schriften fertig, und
        // die Probe in der echten Grösse kostet fast nichts mehr.
        let guess = WindowInfo { size: winit::dpi::PhysicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1), scale: 1.0 };
        let first = warm_up(&mut app, &warm_ctx, guess, start);
        app.before_warm_up(&WINDOW_READY);
        let second = info.recv().ok().and_then(|i| warm_up(&mut app, &warm_ctx, i, start));
        let warm = match (first, second) {
            (Some(a), Some(mut b)) => {
                let mut textures = a.textures;
                textures.append(b.textures);
                b.textures = textures;
                b.out.title = b.out.title.or(a.out.title);
                Some(b)
            }
            (a, b) => b.or(a),
        };
        (app, warm)
    })?));
    #[cfg(all(unix, not(target_os = "macos")))]
    preload_gl();
    let event_loop = EventLoop::new()?;
    crate::mark("Ereignisschleife");
    let shell = Shell {
        asked: std::cell::Cell::new(false),
        frames: 0,
        repaint_at: Arc::new(Mutex::new(None)),
        app,
        window_info: Some(window_info),
        warm: None,
        title: title.to_string(),
        window: None,
        gl: None,
        ctx,
        events: Vec::new(),
        pen: Vec::new(),
        modifiers: egui::Modifiers::default(),
        pointer: None,
        primary_touch: None,
        touch_pos: std::collections::HashMap::new(),
        start,
        clipboard: LazyClipboard(None),
        next_repaint: None,
        focused: true,
        ime_enabled: false,
        pen_down: false,
        #[cfg(all(unix, not(target_os = "macos")))]
        x11_pen: None,
        restore_at: Vec::new(),
        resumed: Arc::new(AtomicBool::new(false)),
        atlas_flip: false,
        wheel_hist: std::collections::VecDeque::new(),
        wheel_accel: (Instant::now(), 1.0),
        fling: None,
    };
    event_loop.run_app(Box::new(shell))?;
    Ok(())
}

/// Der Teil von OpenGL, der unter Wayland noch kein Fenster braucht.
struct GlContext {
    config: glutin::config::Config,
    context: glutin::context::NotCurrentContext,
    robust: bool,
}

/// Ein Zeiger auf die Verbindung zum Fenstersystem, der den Thread wechseln darf.
struct DisplayPtr(raw_window_handle::RawDisplayHandle);
// SAFETY: nur für Wayland benutzt; libwayland und EGL erlauben Aufrufe aus mehreren Threads, und
// der Thread endet, bevor die Ereignisschleife (und damit die Verbindung) verschwindet.
unsafe impl Send for DisplayPtr {}

impl DisplayPtr {
    fn create(self) -> anyhow::Result<GlContext> {
        create_context(self.0, None)
    }
}

/// Unter Wayland: den Treiber schon starten, während das Fenster samt Rahmen entsteht. Beides
/// dauert ähnlich lang (der Rahmen fragt unter GNOME mehrere Hilfsprogramme).
fn early_context(event_loop: &dyn ActiveEventLoop) -> Option<std::thread::JoinHandle<anyhow::Result<GlContext>>> {
    let raw = event_loop.rwh_06_handle().display_handle().ok()?.as_raw();
    if !matches!(raw, raw_window_handle::RawDisplayHandle::Wayland(_)) {
        return None;
    }
    let ptr = DisplayPtr(raw);
    std::thread::Builder::new().name("gl-start".into()).spawn(move || ptr.create()).ok()
}

fn create_context(raw_display: raw_window_handle::RawDisplayHandle, raw_window: Option<raw_window_handle::RawWindowHandle>) -> anyhow::Result<GlContext> {
    #[cfg(target_os = "windows")]
    let pref = DisplayApiPreference::WglThenEgl(raw_window);
    #[cfg(target_os = "macos")]
    let pref = DisplayApiPreference::Cgl;
    #[cfg(all(unix, not(target_os = "macos")))]
    let pref = DisplayApiPreference::Egl;
    let display = unsafe { Display::new(raw_display, pref)? };
    crate::mark("GL-Display");

    // Mit Multisampling, damit Tinte und Formen glatte Kanten haben; ohne, wenn es das nicht gibt.
    let pick = |samples: u8| -> Option<glutin::config::Config> {
        let mut template = ConfigTemplateBuilder::new().with_alpha_size(8).with_multisampling(samples);
        if let Some(w) = raw_window {
            template = template.compatible_with_native_window(w);
        }
        let configs = unsafe { display.find_configs(template.build()).ok()? };
        configs.max_by_key(|c| (c.num_samples() <= samples, c.num_samples()))
    };
    let config = pick(4).or_else(|| pick(0)).ok_or_else(|| anyhow::anyhow!("Keine passende OpenGL-Konfiguration gefunden"))?;

    // Zuerst jeweils mit Robustness, damit der Treiber einen GPU-Reset meldet statt still
    // weiterzumachen; ohne, wo es das nicht gibt.
    let apis = [None, Some(ContextApi::Gles(Some(Version::new(3, 0)))), Some(ContextApi::Gles(Some(Version::new(2, 0))))];
    let mut not_current = None;
    'outer: for api in apis {
        for robust in [Robustness::RobustLoseContextOnReset, Robustness::NotRobust] {
            let mut b = ContextAttributesBuilder::new().with_robustness(robust);
            if let Some(api) = api {
                b = b.with_context_api(api);
            }
            if let Ok(c) = unsafe { display.create_context(&config, &b.build(raw_window)) } {
                not_current = Some((c, robust == Robustness::RobustLoseContextOnReset));
                break 'outer;
            }
        }
    }
    crate::mark("GL-Kontext");
    let (context, robust) = not_current.ok_or_else(|| anyhow::anyhow!("OpenGL-Kontext konnte nicht angelegt werden"))?;
    Ok(GlContext { config, context, robust })
}

/// `backdrop`: das Fenster sofort in dieser Farbe zeigen, noch vor dem ersten Bild.
fn create_gl(window: &dyn Window, early: Option<GlContext>, backdrop: Option<[f32; 3]>) -> anyhow::Result<Gl> {
    let raw_window = window.window_handle()?.as_raw();
    let GlContext { config, context: not_current, robust } = match early {
        Some(c) => c,
        None => create_context(window.display_handle()?.as_raw(), Some(raw_window))?,
    };
    let size = window.surface_size();
    let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
        raw_window,
        NonZeroU32::new(size.width.max(1)).unwrap(),
        NonZeroU32::new(size.height.max(1)).unwrap(),
    );
    let surface = unsafe { config.display().create_window_surface(&config, &attrs)? };
    let context = not_current.make_current(&surface)?;
    let _ = surface.set_swap_interval(&context, SwapInterval::DontWait);

    let gl = unsafe {
        egui_glow::glow::Context::from_loader_function_cstr(|s| config.display().get_proc_address(s) as *const _)
    };
    crate::mark("GL aktiv");
    if let Some([r, g, b]) = backdrop {
        // SAFETY: der Kontext ist in diesem Thread aktiv.
        unsafe {
            gl.clear_color(r, g, b, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
        let _ = surface.swap_buffers(&context);
        crate::mark("Fenster sichtbar");
    }
    // SAFETY: wie oben.
    let software = software::is_software(&unsafe { gl.get_parameter_string(glow::RENDERER) }).then(software::Software::new);
    let reset_status = if robust && has_reset_status(&gl) {
        [c"glGetGraphicsResetStatus", c"glGetGraphicsResetStatusKHR", c"glGetGraphicsResetStatusARB", c"glGetGraphicsResetStatusEXT"]
            .iter()
            .map(|n| config.display().get_proc_address(n))
            .find(|p| !p.is_null())
            // SAFETY: Zeiger auf die GL-Funktion `GLenum glGetGraphicsResetStatus(void)`.
            .map(|p| unsafe { std::mem::transmute::<*const std::ffi::c_void, unsafe extern "system" fn() -> u32>(p) })
    } else {
        None
    };
    let painter = egui_glow::Painter::new(Arc::new(gl), "", None, false)
        .map_err(|e| anyhow::anyhow!("egui-Renderer: {e}"))?;
    crate::mark(if reset_status.is_some() { "Kontext meldet GPU-Resets" } else { "Kontext ohne Reset-Meldung" });
    Ok(Gl { context, surface, painter, vsync: false, reset_status, software })
}

/// Kennt der Kontext `glGetGraphicsResetStatus` (GL 4.5, GLES 3.2 oder eine Robustness-Erweiterung)?
fn has_reset_status(gl: &glow::Context) -> bool {
    let v = gl.version();
    let core = if v.is_embedded { (v.major, v.minor) >= (3, 2) } else { (v.major, v.minor) >= (4, 5) };
    let ext = gl.supported_extensions();
    core || ["GL_KHR_robustness", "GL_ARB_robustness", "GL_EXT_robustness"].iter().any(|e| ext.contains(*e))
}

impl<A: ShellApp> Shell<A> {
    fn ppp(&self) -> f32 {
        let native = self.window.as_ref().map(|w| w.scale_factor() as f32).unwrap_or(1.0);
        native * self.ctx.zoom_factor()
    }

    fn to_points(&self, x: f64, y: f64) -> Pos2 {
        let ppp = self.ppp();
        pos2(x as f32 / ppp, y as f32 / ppp)
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn push_pen(&mut self, pos: Pos2, kind: PenKind, phase: PenPhase, button: PenButton, force: Option<f64>) {
        let (pressure, real) = match force {
            Some(f) if f > 0.0 => (f.clamp(0.0, 1.0) as f32, true),
            _ => (0.5, false),
        };
        let time = self.now();
        self.pen.push(PenEvent { pos, pressure, real_pressure: real, kind, phase, button, time });
    }

    /// Beendet einen Finger, dessen Loslassen nie ankam: egui und der Canvas sehen ihn enden.
    fn cancel_touch(&mut self, id: u64) {
        let Some(pos) = self.touch_pos.remove(&id) else { return };
        self.events.push(egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(id),
            phase: egui::TouchPhase::Cancel,
            pos,
            force: None,
        });
        self.push_pen(pos, PenKind::Touch(id), PenPhase::Cancel, PenButton::Primary, None);
    }

    fn request_redraw(&self) {
        self.asked.set(true);
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn redraw(&mut self) {
        let Some(window) = self.window.as_ref() else { return };
        let size = window.surface_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let native_ppp = window.scale_factor() as f32;

        if self.gl.as_ref().map(|g| g.lost()).unwrap_or(false) {
            self.rebuild_gl("Treiber meldet GPU-Reset");
        }
        if self.window.is_none() {
            return;
        }

        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(x) = &mut self.x11_pen {
            let ppp = native_ppp * self.ctx.zoom_factor();
            let t = self.start.elapsed().as_secs_f64();
            let events = x.poll(ppp, t);
            // Derselbe Stift kommt über winit auch als Maus an: für die Zeichenfläche nur einmal.
            if !events.is_empty() || x.active() {
                self.pen.retain(|e| e.kind != PenKind::Mouse);
            }
            self.pen.extend(events);
        }

        let began = Instant::now();
        if let Some(t) = self.gl.as_ref().and_then(|g| g.software.as_ref()).and_then(|s| s.wait_until(began)) {
            self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
            return;
        }

        self.step_fling();
        if let Some(warm) = self.app.finish() {
            self.warm = Some(warm);
        }
        let warm = self.warm.take();
        let max_texture = self.gl.as_ref().map(|g| g.painter.max_texture_side()).unwrap_or(MAX_TEXTURE).min(MAX_TEXTURE) - self.atlas_flip as usize;
        let mut raw = raw_input(&self.ctx, size, native_ppp, self.focused, self.now(), max_texture);
        raw.events = std::mem::take(&mut self.events);

        let pen = std::mem::take(&mut self.pen);
        let (warm_textures, mut out) = warm.map(|w| (w.textures, w.out)).unwrap_or_default();
        let app = self.app.get();
        let t_build = Instant::now();
        let ctx = self.ctx.clone();
        let Some(full) = guard_frame(app, |app| ctx.run_ui(raw, |ui| app.update(ui, &pen, &mut out)), |app| app.on_crash()) else {
            std::process::exit(101);
        };
        let d_build = t_build.elapsed();
        self.frames += 1;
        if self.frames <= 3 {
            crate::mark(&format!("Bild {} gebaut", self.frames));
        }
        if let Some(t) = out.title {
            if t != self.title {
                if let Some(w) = &self.window {
                    w.set_title(&t);
                }
                self.title = t;
            }
        }

        self.handle_platform_output(full.platform_output);

        let ppp = full.pixels_per_point;
        let t_tess = Instant::now();
        let dims = [size.width, size.height];
        let mut deltas = warm_textures;
        deltas.append(full.textures_delta);
        let mut shapes = full.shapes;
        // Ohne Grafikkarte: nur zeichnen, was sich geändert hat. `partial` ist der Bereich, `skip`
        // heisst, dass das Bild dem letzten gleicht.
        let (mut partial, mut skip) = (None, false);
        if let Some(Gl { software: Some(soft), surface, .. }) = &mut self.gl {
            // Neue Zeichen im Schriftatlas ändern nichts an dem, was schon zu sehen ist.
            let textures_changed = deltas.set.iter().any(|(id, d)| *id != egui::TextureId::default() || d.iter().any(|d| d.pos.is_none()));
            match soft.damage(&shapes, dims, ppp, textures_changed) {
                None => skip = true,
                Some(damage) => partial = soft.repaint(damage, surface.buffer_age()),
            }
            if skip {
                shapes.clear();
            } else if let Some(area) = partial {
                shapes.retain(|s| software::bounds(s).intersects(area));
            }
        }
        let mut prims = self.ctx.tessellate(shapes, ppp);
        if let Some(area) = partial {
            prims.retain_mut(|p| {
                p.clip_rect = p.clip_rect.intersect(area);
                p.clip_rect.is_positive()
            });
        }
        let d_tess = t_tess.elapsed();
        if self.frames <= 3 {
            crate::mark(&format!("Bild {} zerlegt", self.frames));
        }
        let t_paint = Instant::now();
        let mut d_swap = std::time::Duration::ZERO;
        let mut pending_offscreen: Vec<(u64, Option<egui::ColorImage>)> = Vec::new();
        if self.gl.is_none() {
            pending_offscreen.extend(out.offscreen.drain(..).map(|r| (r.id, None)));
        }
        if let Some(gl) = &mut self.gl {
            if partial.is_none() && !skip {
                gl.painter.clear(dims, [0.0, 0.0, 0.0, 1.0]);
            }
            for (id, image_deltas) in deltas.set.drain() {
                for d in image_deltas {
                    gl.painter.set_texture(id, &d);
                }
            }
            if !skip {
                gl.painter.paint_primitives(dims, ppp, &prims);
            }
            for req in std::mem::take(&mut out.offscreen) {
                let prims = self.ctx.tessellate(req.shapes, ppp);
                let image = unsafe { render_offscreen(&mut gl.painter, req.size_px, ppp, &prims) };
                pending_offscreen.push((req.id, image));
            }
            for id in deltas.free.drain() {
                gl.painter.free_texture(id);
            }
            if let Some(w) = self.window.as_ref().filter(|_| !skip) {
                w.pre_present_notify();
            }
            let t_swap = Instant::now();
            if self.frames <= 3 {
                crate::mark(&format!("Bild {} gezeichnet", self.frames));
            }
            let swapped = if skip { Ok(()) } else { gl.surface.swap_buffers(&gl.context) };
            d_swap = t_swap.elapsed();
            if self.frames <= 3 {
                crate::mark(&format!("Bild {} gezeigt", self.frames));
            }
            if let Some(soft) = &mut gl.software {
                // Den Takt gibt hier `finished` vor, nicht der Bildschirm.
                soft.finished(began, Instant::now());
            } else if !gl.vsync {
                gl.vsync = true;
                let _ = gl.surface.set_swap_interval(&gl.context, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));
            }
            if let Err(e) = swapped {
                if e.error_kind() == glutin::error::ErrorKind::ContextLost || gl.lost() {
                    self.schedule_restore(0, "Kontext beim Anzeigen verloren");
                }
            }
        }

        if crate::trace_frames() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            let d_paint = t_paint.elapsed() - d_swap;
            eprintln!("[bild] {:.2} {:.2} {:.2} {:.2}", ms(d_build), ms(d_tess), ms(d_paint), ms(d_swap));
        }
        for (id, image) in pending_offscreen {
            self.app.get().on_offscreen(id, image);
        }

        let delay = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(std::time::Duration::MAX);
        if delay.is_zero() {
            self.request_redraw();
            // Netz für den Fall, dass diese Anforderung verloren geht: sonst bliebe das Ergebnis
            // eines Klicks unsichtbar, bis Maus oder Tooltip-Uhr (0,5 s) wieder wecken.
            self.next_repaint = Some(Instant::now() + std::time::Duration::from_millis(40));
        } else if delay < std::time::Duration::from_secs(3600) {
            self.next_repaint = Some(Instant::now() + delay);
        } else {
            self.next_repaint = None;
        }
        if let (Some(on), Some(w)) = (out.fullscreen, &self.window) {
            w.set_fullscreen(on.then_some(winit::monitor::Fullscreen::Borderless(None)));
        }
        if out.focus {
            if let Some(w) = &self.window {
                w.set_minimized(false);
                w.focus_window();
            }
        }
        if out.close {
            self.close_now();
        }
    }

    /// Ein Schritt des Ausrollens: Weg seit dem letzten Bild als Scroll-Ereignis an egui.
    fn step_fling(&mut self) {
        let Some((v, last)) = self.fling else { return };
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        let decay = (-dt / FLING_TAU).exp();
        // Weg = Integral der abklingenden Geschwindigkeit über dt.
        let delta = v * FLING_TAU * (1.0 - decay);
        let v = v * decay;
        if v.length() < FLING_MIN_KEEP {
            self.fling = None;
        } else {
            self.fling = Some((v, now));
        }
        // Für egui ein eigener Start … Ende-Abschnitt wie die „momentum phase“ unter macOS.
        let phase = if self.fling.is_none() { egui::TouchPhase::End } else { egui::TouchPhase::Move };
        self.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase,
            source: egui::MouseWheelSource::Momentum,
            modifiers: self.modifiers,
        });
        if self.fling.is_some() {
            self.request_redraw();
        }
    }

    fn schedule_restore(&mut self, after_ms: u64, reason: &'static str) {
        self.restore_at.push((Instant::now() + std::time::Duration::from_millis(after_ms), reason));
    }

    /// Legt Kontext, Zeichenfläche und Renderer neu an und lässt egui und die App alles
    /// Grafische neu hochladen. Klappt es nicht (Grafik noch nicht wieder da), folgt ein neuer
    /// Versuch.
    fn rebuild_gl(&mut self, reason: &str) {
        let Some(window) = self.window.as_ref() else { return };
        eprintln!("[display] Fensterinhalt wird neu aufgebaut ({reason})");
        if let Some(mut old) = self.gl.take() {
            if !old.lost() {
                old.painter.destroy();
            }
            // Erst die Zeichenfläche, dann der Kontext.
            drop(old.surface);
            drop(old.context);
        }
        match create_gl(window.as_ref(), None, None) {
            Ok(gl) => {
                self.gl = Some(gl);
                self.atlas_flip = !self.atlas_flip;
                self.app.get().on_gpu_reset();
            }
            Err(e) => {
                eprintln!("[display] OpenGL noch nicht bereit: {e}");
                self.schedule_restore(500, "neuer Versuch");
            }
        }
        self.request_redraw();
    }

    fn handle_platform_output(&mut self, out: egui::PlatformOutput) {
        for cmd in out.commands {
            match cmd {
                egui::OutputCommand::CopyText(t) => {
                    if let Some(c) = self.clipboard.get() {
                        let _ = c.set_text(t);
                    }
                }
                egui::OutputCommand::CopyImage(img) => {
                    if let Some(c) = self.clipboard.get() {
                        let _ = c.set_image(arboard::ImageData {
                            width: img.resolution()[0],
                            height: img.resolution()[1],
                            bytes: std::borrow::Cow::Owned(img.as_raw().to_vec()),
                        });
                    }
                }
                egui::OutputCommand::OpenUrl(u) => {
                    let _ = pn_core::platform::open_url(&u.url);
                }
                _ => {}
            }
        }
        if let Some(w) = &self.window {
            w.set_cursor(keys::cursor(out.cursor_icon).into());
            // set_ime_* sind in winit 0.31 Hüllen um request_ime_update und verhalten sich gleich;
            // bewusst beibehalten, bis die IME-Anbindung auf allen Plattformen neu getestet ist.
            #[allow(deprecated)]
            match out.ime {
                Some(ime) => {
                    let ppp = self.ppp() as f64;
                    let r = ime.cursor_rect;
                    if !self.ime_enabled {
                        w.set_ime_allowed(true);
                        self.ime_enabled = true;
                    }
                    w.set_ime_cursor_area(
                        winit::dpi::PhysicalPosition::new(r.min.x as f64 * ppp, r.min.y as f64 * ppp).into(),
                        winit::dpi::PhysicalSize::new(r.width().max(1.0) as f64 * ppp, r.height().max(1.0) as f64 * ppp).into(),
                    );
                }
                None => {
                    if self.ime_enabled {
                        w.set_ime_allowed(false);
                        self.ime_enabled = false;
                    }
                }
            }
        }
    }

    fn close_now(&mut self) {
        self.app.get().on_exit();
        if let Some(gl) = &mut self.gl {
            gl.painter.destroy();
        }
        self.gl = None;
        self.window = None;
        std::process::exit(0);
    }

    fn paste(&mut self) {
        if let Some(c) = self.clipboard.get() {
            // Wie im Original: Dateien und Bilder aus der Zwischenablage landen auf der Seite.
            if let Ok(files) = c.get().file_list() {
                if !files.is_empty() && self.app.get().on_files_pasted(files) {
                    return;
                }
            }
            if let Ok(t) = c.get_text() {
                if !t.is_empty() {
                    self.events.push(egui::Event::Paste(t.replace("\r\n", "\n")));
                    return;
                }
            }
            if let Ok(img) = c.get_image() {
                if self.app.get().on_image_pasted(img.width, img.height, &img.bytes) {
                    return;
                }
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.bytes);
                self.events.push(egui::Event::PasteImage(Arc::new(ci)));
            }
        }
    }
}

fn pen_kind(k: TabletToolKind) -> PenKind {
    match k {
        TabletToolKind::Eraser => PenKind::Eraser,
        _ => PenKind::Pen,
    }
}

impl<A: ShellApp> ApplicationHandler for Shell<A> {
    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        crate::mark("vor Icon");
        let icon = crate::assets::window_icon();
        let attrs = WindowAttributes::default()
            .with_title(self.title.clone())
            .with_surface_size(winit::dpi::LogicalSize::new(WINDOW_SIZE.0, WINDOW_SIZE.1))
            .with_min_surface_size(winit::dpi::LogicalSize::new(900.0, 600.0))
            // Unter Windows erst zeigen, wenn das erste Bild fertig ist: sonst blitzt eine leere
            // Fläche auf.
            .with_visible(!SHOW_AFTER_FIRST_FRAME)
            .with_window_icon(icon);
        #[cfg(all(unix, not(target_os = "macos")))]
        let attrs = {
            use winit::platform::wayland::WindowAttributesWayland;
            use winit::platform::x11::WindowAttributesX11;
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                attrs.with_platform_attributes(Box::new(WindowAttributesWayland::default().with_name("ch.tim.projectnotes", "")))
            } else {
                attrs.with_platform_attributes(Box::new(WindowAttributesX11::default().with_name("ch.tim.projectnotes", "project-notes")))
            }
        };
        crate::mark("Fensterattribute");
        let early = early_context(event_loop);
        let window = event_loop.create_window(attrs);
        // In jedem Fall abwarten: der Thread benutzt die Verbindung der Ereignisschleife.
        let early = early.and_then(|h| h.join().ok()).and_then(Result::ok);
        let window = match window {
            Ok(w) => w,
            Err(e) => {
                eprintln!("Fenster konnte nicht angelegt werden: {e}");
                event_loop.exit();
                return;
            }
        };
        crate::mark("Fenster");
        if let Some(tx) = self.window_info.take() {
            let _ = tx.send(WindowInfo { size: window.surface_size(), scale: window.scale_factor() as f32 });
        }
        WINDOW_READY.store(true, Ordering::SeqCst);
        // Unter Windows bleibt das Fenster bis zum ersten Bild unsichtbar.
        let backdrop = (!SHOW_AFTER_FIRST_FRAME).then(|| {
            let [_, r, g, b] = BACKDROP.load(Ordering::SeqCst).to_be_bytes();
            [r, g, b].map(|c| c as f32 / 255.0)
        });
        match create_gl(window.as_ref(), early, backdrop) {
            Ok(gl) => {
                self.gl = Some(gl);
                crate::mark("OpenGL");
            }
            Err(e) => {
                eprintln!("OpenGL: {e}");
                event_loop.exit();
                return;
            }
        }
        {
            // Hintergrund-Threads (Suche, PDF, Dateiwächter, Ton) wecken die Schleife.
            let proxy = event_loop.create_proxy();
            let at = self.repaint_at.clone();
            self.ctx.set_request_repaint_callback(move |info| {
                let when = Instant::now() + info.delay;
                let mut g = at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if g.map(|t| when < t).unwrap_or(true) {
                    *g = Some(when);
                }
                drop(g);
                proxy.wake_up();
            });
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let proxy = event_loop.create_proxy();
            self.x11_pen = pen_x11::X11Pen::attach(window.as_ref(), self.start, Box::new(move || proxy.wake_up()));
            X11_PEN_ACTIVE.store(self.x11_pen.is_some(), Ordering::SeqCst);
            PEN_REATTACH.store(false, Ordering::SeqCst);
        }
        {
            let proxy = event_loop.create_proxy();
            let flag = self.resumed.clone();
            watch_resume(move || {
                flag.store(true, Ordering::SeqCst);
                proxy.wake_up();
            });
        }
        self.window = Some(window);
        if SHOW_AFTER_FIRST_FRAME {
            // Ein unsichtbares Fenster bekommt keine Zeichenaufforderung: das erste Bild direkt.
            self.redraw();
            if let Some(w) = &self.window {
                w.set_visible(true);
            }
        }
        self.request_redraw();
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                if self.app.get().on_close_requested() {
                    self.close_now();
                    event_loop.exit();
                }
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                // Vom System verlangt (Fenster war verdeckt): auch ein gleiches Bild zeigen.
                if !self.asked.replace(false) {
                    if let Some(soft) = self.gl.as_mut().and_then(|g| g.software.as_mut()) {
                        soft.reset();
                    }
                }
                self.redraw()
            }
            WindowEvent::SurfaceResized(size) => {
                if let Some(gl) = &self.gl {
                    gl.surface.resize(
                        &gl.context,
                        NonZeroU32::new(size.width.max(1)).unwrap(),
                        NonZeroU32::new(size.height.max(1)).unwrap(),
                    );
                }
                self.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => self.request_redraw(),
            WindowEvent::Focused(f) => {
                self.focused = f;
                if !f {
                    let ids: Vec<u64> = self.touch_pos.keys().copied().collect();
                    for id in ids {
                        self.cancel_touch(id);
                    }
                    self.primary_touch = None;
                }
                self.events.push(egui::Event::WindowFocused(f));
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.modifiers = egui::Modifiers {
                    alt: s.alt_key(),
                    ctrl: s.control_key(),
                    shift: s.shift_key(),
                    mac_cmd: cfg!(target_os = "macos") && s.meta_key(),
                    command: if cfg!(target_os = "macos") { s.meta_key() } else { s.control_key() },
                };
                self.events.push(egui::Event::ModifiersChanged(self.modifiers));
                self.request_redraw();
            }
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                self.fling = None;
                if is_synthetic && event.state == ElementState::Pressed {
                    return;
                }
                let pressed = event.state == ElementState::Pressed;
                let key = keys::translate(&event.logical_key);
                let physical = keys::translate_physical(event.physical_key);
                if pressed {
                    if let Some(k) = key.or(physical) {
                        let m = self.modifiers;
                        if k == egui::Key::F5 && !m.any() {
                            // Notausgang von Hand, falls doch einmal etwas hängen bleibt.
                            self.schedule_restore(0, "F5 gedrückt");
                        } else if m.command && k == egui::Key::V && !m.shift {
                            self.paste();
                        } else if m.command && k == egui::Key::C && !m.alt {
                            self.events.push(egui::Event::Copy);
                        } else if m.command && k == egui::Key::X && !m.alt {
                            self.events.push(egui::Event::Cut);
                        }
                    }
                }
                if let Some(k) = key.or(physical) {
                    self.events.push(egui::Event::Key {
                        key: k,
                        physical_key: physical,
                        pressed,
                        repeat: event.repeat,
                        modifiers: self.modifiers,
                    });
                }
                if pressed {
                    if let Some(text) = &event.text {
                        let t: String = text.chars().filter(|c| !c.is_control()).collect();
                        let ctrl_only = self.modifiers.ctrl && !self.modifiers.alt;
                        if !t.is_empty() && !ctrl_only && !(self.modifiers.mac_cmd) {
                            self.events.push(egui::Event::Text(t));
                        }
                    }
                }
                self.request_redraw();
            }
            WindowEvent::Ime(ime) => {
                use winit::event::Ime;
                match ime {
                    Ime::Preedit(text, _) => self.events.push(egui::Event::Ime(egui::ImeEvent::Preedit {
                        text,
                        active_range_chars: None,
                    })),
                    Ime::Commit(text) => self.events.push(egui::Event::Ime(egui::ImeEvent::Commit(text))),
                    // Eingabemethode aus: eine halb getippte Vorschau verwerfen.
                    Ime::Disabled => self.events.push(egui::Event::Ime(egui::ImeEvent::Preedit { text: String::new(), active_range_chars: None })),
                    _ => {}
                }
                self.request_redraw();
            }
            WindowEvent::PointerMoved { position, source, primary, .. } => {
                let pos = self.to_points(position.x, position.y);
                match source {
                    PointerSource::Mouse => {
                        self.pointer = Some(pos);
                        self.events.push(egui::Event::PointerMoved(pos));
                        let phase = if self.ctx.input(|i| i.pointer.any_down()) { PenPhase::Move } else { PenPhase::Hover };
                        self.push_pen(pos, PenKind::Mouse, phase, PenButton::Primary, None);
                    }
                    PointerSource::TabletTool { kind, data } => {
                        self.pointer = Some(pos);
                        self.events.push(egui::Event::PointerMoved(pos));
                        let force = data.force.map(|f| f.normalized(None));
                        let phase = if self.pen_down { PenPhase::Move } else { PenPhase::Hover };
                        self.push_pen(pos, pen_kind(kind), phase, PenButton::Primary, force);
                    }
                    PointerSource::Touch { finger_id, force } => {
                        let id = finger_hash(&finger_id);
                        self.events.push(egui::Event::Touch {
                            device_id: egui::TouchDeviceId(0),
                            id: egui::TouchId(id),
                            phase: egui::TouchPhase::Move,
                            pos,
                            force: force.map(|f| f.normalized(None) as f32),
                        });
                        if self.primary_touch == Some(id) || (primary && self.primary_touch.is_none()) {
                            self.events.push(egui::Event::PointerMoved(pos));
                        }
                        self.touch_pos.insert(id, pos);
                        self.push_pen(pos, PenKind::Touch(id), PenPhase::Move, PenButton::Primary, None);
                    }
                    _ => {}
                }
                self.request_redraw();
            }
            WindowEvent::PointerButton { state, position, button, primary, .. } => {
                // Ein Klick oder Antippen hält das Ausrollen an.
                self.fling = None;
                let pos = self.to_points(position.x, position.y);
                let pressed = state == ElementState::Pressed;
                let phase = if pressed { PenPhase::Down } else { PenPhase::Up };
                match button {
                    ButtonSource::Mouse(b) => {
                        let (eb, pb) = match b {
                            MouseButton::Left => (Some(egui::PointerButton::Primary), PenButton::Primary),
                            MouseButton::Right => (Some(egui::PointerButton::Secondary), PenButton::Secondary),
                            MouseButton::Middle => (Some(egui::PointerButton::Middle), PenButton::Middle),
                            MouseButton::Back => (Some(egui::PointerButton::Extra1), PenButton::Secondary),
                            MouseButton::Forward => (Some(egui::PointerButton::Extra2), PenButton::Secondary),
                            _ => (None, PenButton::Secondary),
                        };
                        if let Some(eb) = eb {
                            self.events.push(egui::Event::PointerButton { pos, button: eb, pressed, modifiers: self.modifiers });
                        }
                        self.push_pen(pos, PenKind::Mouse, phase, pb, None);
                    }
                    ButtonSource::TabletTool { kind, button, data } => {
                        use winit::event::TabletToolButton;
                        let force = data.force.map(|f| f.normalized(None));
                        let (eb, pb, kind) = match button {
                            TabletToolButton::Contact => (egui::PointerButton::Primary, PenButton::Primary, pen_kind(kind)),
                            // Seitentaste: wie ein Rechtsklick (Kontextmenü). Die zweite Taste
                            // vieler Stifte ist als Radierer belegt.
                            TabletToolButton::Barrel => (egui::PointerButton::Secondary, PenButton::Secondary, pen_kind(kind)),
                            TabletToolButton::Other(_) => (egui::PointerButton::Secondary, PenButton::Secondary, PenKind::Eraser),
                        };
                        if pb == PenButton::Primary {
                            self.pen_down = pressed;
                        }
                        self.events.push(egui::Event::PointerButton { pos, button: eb, pressed, modifiers: self.modifiers });
                        self.push_pen(pos, kind, phase, pb, force);
                    }
                    ButtonSource::Touch { finger_id, force } => {
                        let id = finger_hash(&finger_id);
                        self.events.push(egui::Event::Touch {
                            device_id: egui::TouchDeviceId(0),
                            id: egui::TouchId(id),
                            phase: if pressed { egui::TouchPhase::Start } else { egui::TouchPhase::End },
                            pos,
                            force: force.map(|f| f.normalized(None) as f32),
                        });
                        if pressed && (primary || self.primary_touch.is_none()) && self.primary_touch.is_none() {
                            self.primary_touch = Some(id);
                            self.events.push(egui::Event::PointerMoved(pos));
                            self.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: self.modifiers });
                        } else if !pressed && self.primary_touch == Some(id) {
                            self.primary_touch = None;
                            self.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: self.modifiers });
                            self.events.push(egui::Event::PointerGone);
                        }
                        if pressed {
                            self.touch_pos.insert(id, pos);
                        } else {
                            self.touch_pos.remove(&id);
                        }
                        self.push_pen(pos, PenKind::Touch(id), phase, PenButton::Primary, None);
                    }
                    _ => {}
                }
                self.request_redraw();
            }
            WindowEvent::PointerLeft { kind, .. } => {
                match kind {
                    PointerKind::Touch(f) => {
                        let id = finger_hash(&f);
                        if self.primary_touch == Some(id) {
                            self.primary_touch = None;
                            self.events.push(egui::Event::PointerGone);
                        }
                        // Der Finger ist weg, ohne dass ein Loslassen kam (z. B. Touch-Abbruch).
                        self.cancel_touch(id);
                    }
                    _ => {
                        self.pointer = None;
                        self.events.push(egui::Event::PointerGone);
                    }
                }
                self.request_redraw();
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (unit, d) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (egui::MouseWheelUnit::Line, vec2(x, y)),
                    MouseScrollDelta::PixelDelta(p) => {
                        let ppp = self.ppp();
                        (egui::MouseWheelUnit::Point, vec2(p.x as f32, p.y as f32) / ppp)
                    }
                    _ => return,
                };
                let now = Instant::now();
                let mut fling_start = false;
                // Ganze Rasten eines Mausrads: schneller drehen = weiter scrollen. Feine
                // Teilzeilen (Präzisions-Touchpads unter Windows) bleiben unverändert.
                let (mut unit, mut d) = (unit, d);
                let zooming = self.modifiers.ctrl || self.modifiers.command;
                // Touchpad ohne eigene Phasen (Teilzeilen unter Windows und X11): direkt in
                // Punkte umrechnen und als Fingerbewegung melden. Sonst glättet egui jeden
                // Schritt über eine Zehntelsekunde nach, und schnelles Wischen wirkt gebremst.
                let mut synth_start = false;
                if unit == egui::MouseWheelUnit::Line && !zooming {
                    if d.x.abs().max(d.y.abs()) >= 0.99 && d.x.fract() == 0.0 && d.y.fract() == 0.0 {
                        let gap = now.duration_since(self.wheel_accel.0).as_secs_f32();
                        let k = if gap < 0.09 { (self.wheel_accel.1 * 1.3).min(WHEEL_ACCEL_MAX) } else if gap < 0.25 { self.wheel_accel.1 } else { 1.0 };
                        self.wheel_accel = (now, k);
                        d *= WHEEL_LINES * k;
                    } else {
                        unit = egui::MouseWheelUnit::Point;
                        d *= WHEEL_LINES * 40.0;
                        let idle = self.wheel_hist.back().is_none_or(|(t, _)| now.duration_since(*t).as_secs_f64() > 0.15);
                        if idle {
                            self.wheel_hist.clear();
                            synth_start = true;
                        }
                        self.wheel_hist.push_back((now, d));
                    }
                }
                // Jede echte Scrollbewegung beendet ein laufendes Ausrollen.
                if self.fling.take().is_some() {
                    self.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::Vec2::ZERO,
                        phase: egui::TouchPhase::End,
                        source: egui::MouseWheelSource::Momentum,
                        modifiers: self.modifiers,
                    });
                }
                if unit == egui::MouseWheelUnit::Point && !matches!(delta, MouseScrollDelta::LineDelta(..)) {
                    match phase {
                        winit::event::TouchPhase::Started => {
                            self.wheel_hist.clear();
                            self.wheel_hist.push_back((now, d));
                        }
                        winit::event::TouchPhase::Moved => {
                            // Ohne gemeldeten Anfang selbst einen setzen: sonst glättet egui
                            // grössere Schritte nach und das Scrollen hinkt hinterher.
                            if !zooming && self.wheel_hist.back().is_none_or(|(t, _)| now.duration_since(*t).as_secs_f64() > 0.15) {
                                synth_start = true;
                            }
                            self.wheel_hist.push_back((now, d));
                            while self.wheel_hist.front().is_some_and(|(t, _)| now.duration_since(*t) > FLING_WINDOW * 2) {
                                self.wheel_hist.pop_front();
                            }
                        }
                        winit::event::TouchPhase::Ended => {
                            let v = fling_velocity(&self.wheel_hist, now);
                            self.wheel_hist.clear();
                            // Mit Strg ist es ein Zoom, kein Scrollen.
                            if v.length() >= FLING_MIN_START && !self.modifiers.ctrl && !self.modifiers.command {
                                self.fling = Some((v, now));
                                fling_start = true;
                            }
                        }
                        _ => self.wheel_hist.clear(),
                    }
                }
                if synth_start {
                    self.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::Vec2::ZERO,
                        phase: egui::TouchPhase::Start,
                        source: egui::MouseWheelSource::Trackpad,
                        modifiers: self.modifiers,
                    });
                }
                let phase = match phase {
                    winit::event::TouchPhase::Started => egui::TouchPhase::Start,
                    winit::event::TouchPhase::Moved => egui::TouchPhase::Move,
                    winit::event::TouchPhase::Ended => egui::TouchPhase::End,
                    winit::event::TouchPhase::Cancelled => egui::TouchPhase::Cancel,
                };
                self.events.push(egui::Event::MouseWheel {
                    unit,
                    delta: d,
                    phase,
                    source: if unit == egui::MouseWheelUnit::Point { egui::MouseWheelSource::Trackpad } else { egui::MouseWheelSource::Wheel },
                    modifiers: self.modifiers,
                });
                if fling_start {
                    self.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::Vec2::ZERO,
                        phase: egui::TouchPhase::Start,
                        source: egui::MouseWheelSource::Momentum,
                        modifiers: self.modifiers,
                    });
                }
                self.request_redraw();
            }
            WindowEvent::PinchGesture { delta, .. } => {
                self.events.push(egui::Event::Zoom((delta as f32).exp()));
                self.request_redraw();
            }
            WindowEvent::DragEntered { .. } | WindowEvent::DragPosition { .. } | WindowEvent::DragDropped { .. } => {
                self.handle_drag(event_loop, event);
            }
            WindowEvent::DataTransferReceived { value, .. } => {
                if let Ok(uris) = value.try_as_uris() {
                    let files: Vec<std::path::PathBuf> = uris
                        .iter()
                        .filter_map(|u| uri_to_path(u))
                        .collect();
                    if !files.is_empty() {
                        let pos = self.pointer;
                        self.app.get().on_files_dropped(files, pos);
                    }
                }
                self.request_redraw();
            }
            _ => {}
        }
    }

    /// Der X11-Stift-Thread weckt die Schleife, sobald Ereignisse da sind.
    fn proxy_wake_up(&mut self, _event_loop: &dyn ActiveEventLoop) {
        if self.resumed.swap(false, Ordering::SeqCst) {
            for ms in RESUME_RETRIES_MS {
                self.schedule_restore(ms, "Standby beendet");
            }
        }
        if let Some(t) = self.repaint_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
            if t <= Instant::now() + std::time::Duration::from_millis(1) {
                self.request_redraw();
            } else if self.next_repaint.map(|n| t < n).unwrap_or(true) {
                self.next_repaint = Some(t);
            }
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        if self.x11_pen.as_ref().map(|x| x.has_pending()).unwrap_or(false) {
            self.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        // Anderes Stiftgerät gewählt: neu verbinden (der alte Thread endet beim nächsten Ereignis).
        #[cfg(all(unix, not(target_os = "macos")))]
        if PEN_REATTACH.swap(false, Ordering::SeqCst) && self.x11_pen.is_some() {
            if let Some(window) = &self.window {
                let proxy = event_loop.create_proxy();
                self.x11_pen = pen_x11::X11Pen::attach(window.as_ref(), self.start, Box::new(move || proxy.wake_up()));
            }
        }
        use winit::event_loop::ControlFlow;
        let now = Instant::now();
        if let Some(i) = self.restore_at.iter().position(|(t, _)| *t <= now) {
            let (_, reason) = self.restore_at.remove(i);
            // Mehrere fällige Anlässe zugleich: einmal neu aufbauen reicht.
            self.restore_at.retain(|(t, _)| *t > now);
            self.rebuild_gl(reason);
        }
        let next_restore = self.restore_at.iter().map(|(t, _)| *t).min();
        let next = match (self.next_repaint, next_restore) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if next_restore.is_some() && next == next_restore {
            event_loop.set_control_flow(ControlFlow::WaitUntil(next.unwrap()));
            return;
        }
        match self.next_repaint {
            Some(t) if t <= Instant::now() => {
                self.next_repaint = None;
                self.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

impl<A: ShellApp> Shell<A> {
    fn handle_drag(&mut self, event_loop: &dyn ActiveEventLoop, event: WindowEvent) {
        use winit::data_transfer::TypeHint;
        use winit::event_loop::DndAction;
        match event {
            WindowEvent::DragEntered { id, .. } => {
                let ok = event_loop.data_transfer(id).map(|dt| dt.has_type(&TypeHint::UriList)).unwrap_or(false);
                let _ = event_loop.set_valid_dnd_actions(id, if ok { &[DndAction::Copy] } else { &[] });
            }
            WindowEvent::DragDropped { id, .. } => {
                let _ = event_loop.fetch_data_transfer(id, &TypeHint::UriList);
            }
            _ => {}
        }
    }
}

/// `file:///home/x/a%20b.pdf` → Pfad.
fn uri_to_path(u: &str) -> Option<std::path::PathBuf> {
    let rest = u.trim().strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 0 && i + 2 <= bytes.len() - 1 {
            if let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let s = String::from_utf8(out).ok()?;
    #[cfg(windows)]
    let s = s.trim_start_matches('/').to_string();
    Some(std::path::PathBuf::from(s))
}

fn finger_hash(f: &winit::event::FingerId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f.hash(&mut h);
    h.finish()
}

/// Zeichnet Grundformen in ein eigenes Framebuffer-Objekt (weiss grundiert) und liest es zurück.
unsafe fn render_offscreen(
    painter: &mut egui_glow::Painter,
    [w, h]: [u32; 2],
    ppp: f32,
    prims: &[egui::ClippedPrimitive],
) -> Option<egui::ColorImage> {
    use egui_glow::glow::{self, HasContext};
    let max = painter.max_texture_side() as u32;
    if w == 0 || h == 0 || w > max || h > max {
        return None;
    }
    let gl = painter.gl().clone();
    unsafe {
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w as i32,
            h as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        let fbo = match gl.create_framebuffer() {
            Ok(f) => f,
            Err(_) => {
                gl.delete_texture(tex);
                return None;
            }
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
        let image = if ok {
            egui_glow::painter::clear(&gl, [w, h], [1.0, 1.0, 1.0, 1.0]);
            painter.paint_primitives([w, h], ppp, prims);
            let mut img = painter.read_screen_rgba([w, h]);
            // Deckend machen: das PDF kennt keine Transparenz.
            for p in img.pixels_mut().iter_mut() {
                *p = egui::Color32::from_rgb(p.r(), p.g(), p.b());
            }
            Some(img)
        } else {
            None
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.delete_framebuffer(fbo);
        gl.delete_texture(tex);
        image
    }
}

/// Ein Bild bauen. Stürzt das ab, steht der Panic schon in crash.log (main::install_crash_log);
/// hier werden offene Änderungen gesichert. Danach (`None`) soll sich die App beenden – ein halb
/// aktualisierter Zustand soll nicht weiterlaufen.
pub fn guard_frame<A: ?Sized, T>(app: &mut A, frame: impl FnOnce(&mut A) -> T, on_crash: impl FnOnce(&mut A)) -> Option<T> {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    match catch_unwind(AssertUnwindSafe(|| frame(app))) {
        Ok(v) => Some(v),
        Err(_) => {
            eprintln!("Project Notes ist abgestürzt; offene Änderungen werden gesichert.");
            let _ = catch_unwind(AssertUnwindSafe(|| on_crash(app)));
            None
        }
    }
}

#[cfg(test)]
mod fling_tests {
    use super::*;

    #[test]
    fn velocity_from_recent_steps_only() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + std::time::Duration::from_millis(m);
        let mut h = std::collections::VecDeque::new();
        // alter Schritt ausserhalb des Fensters, dann 5 Schritte à 10 pt alle 10 ms
        h.push_back((ms(0), egui::vec2(0.0, 500.0)));
        for i in 0..5 {
            h.push_back((ms(200 + i * 10), egui::vec2(0.0, 10.0)));
        }
        let v = fling_velocity(&h, ms(240));
        assert!((v.y - 1000.0).abs() < 1.0, "{v:?}");
        assert_eq!(fling_velocity(&h, ms(1000)), egui::Vec2::ZERO);
    }
}

#[cfg(test)]
mod momentum_tests {
    /// egui muss das Ausrollen (Quelle `Momentum`) als Scrollen durchreichen.
    #[test]
    fn egui_scrolls_on_momentum_events() {
        let ctx = egui::Context::default();
        let mut total = egui::Vec2::ZERO;
        let ev = |phase, dy: f32| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, dy),
            phase,
            source: egui::MouseWheelSource::Momentum,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = [
            vec![egui::Event::PointerMoved(egui::pos2(50.0, 50.0)), ev(egui::TouchPhase::Start, 0.0)],
            vec![ev(egui::TouchPhase::Move, 30.0)],
            vec![ev(egui::TouchPhase::Move, 20.0)],
            vec![ev(egui::TouchPhase::End, 5.0)],
            vec![],
            vec![],
        ];
        for (i, events) in frames.into_iter().enumerate() {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0))),
                time: Some(i as f64 / 60.0),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| total += ui.input(|i| i.smooth_scroll_delta));
            out.textures_delta.clear();
        }
        assert!(total.y > 40.0, "{total:?}");
    }
}
