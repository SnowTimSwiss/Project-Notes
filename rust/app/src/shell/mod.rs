//! Fenster, OpenGL und Eingabe — eine schlanke egui-Anbindung direkt auf winit 0.31.
//!
//! Warum nicht eframe: eframe hängt (Stand egui 0.38) an winit 0.30, und das liefert unter Linux
//! keinen Stiftdruck. winit 0.31 meldet Stifte unter Wayland und Windows als `TabletTool` mit
//! Druck, Neigung und Radierer-Ende. Unter X11 ergänzt `pen_x11` die Stiftdaten über XInput2.
//!
//! Die Stift-/Touch-/Maus-Ereignisse gehen zweimal raus: an egui (damit Knöpfe usw. funktionieren)
//! und unverfälscht als [`PenEvent`] an die App, die damit zeichnet.

#[cfg(target_os = "android")]
mod android_input;
mod keys;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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

pub trait ShellApp {
    fn update(&mut self, ui: &mut egui::Ui, pen: &[PenEvent], out: &mut FrameOutput);
    /// Fenster soll schliessen; false = abbrechen (z. B. laufende Aufnahme).
    fn on_close_requested(&mut self) -> bool {
        true
    }
    fn on_exit(&mut self) {}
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
    /// Zurück-Taste (Android): `true`, wenn die App etwas geschlossen hat.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn on_back(&mut self) -> bool {
        false
    }
    /// Die App verschwindet vom Bildschirm (Android): sofort speichern.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    /// Aus einer anderen App geteilte Dateien (Android).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn on_shared(&mut self, _files: Vec<std::path::PathBuf>) {}
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn on_pause(&mut self) {}
    /// Die App ist im Haupt-Thread abgestürzt (Panic): so viel wie möglich sichern.
    fn on_crash(&mut self) {}
}

struct Gl {
    context: PossiblyCurrentContext,
    surface: Surface<WindowSurface>,
    painter: egui_glow::Painter,
    /// `glGetGraphicsResetStatus`, wenn der Kontext Resets meldet (Robustness).
    reset_status: Option<unsafe extern "system" fn() -> u32>,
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

/// Die App entsteht in einem eigenen Thread, während hier Fenster und OpenGL angelegt werden;
/// gebraucht wird sie erst für das erste Bild.
enum AppSlot<A> {
    Pending(Option<std::thread::JoinHandle<A>>),
    Ready(A),
}

impl<A> AppSlot<A> {
    fn get(&mut self) -> &mut A {
        if let AppSlot::Pending(h) = self {
            let app = h.take().expect("App-Thread").join().unwrap_or_else(|e| std::panic::resume_unwind(e));
            crate::mark("App bereit");
            *self = AppSlot::Ready(app);
        }
        match self {
            AppSlot::Ready(a) => a,
            AppSlot::Pending(_) => unreachable!(),
        }
    }
}

struct Shell<A: ShellApp> {
    /// Gezeichnete Bilder (nur für die Startmessung).
    frames: u64,
    /// Von anderen Threads angeforderte Neuzeichnung (ctx.request_repaint aus Hintergrundarbeit).
    repaint_at: Arc<Mutex<Option<Instant>>>,
    app: AppSlot<A>,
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
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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
    /// Welche Taste der aufgesetzte Stift (bzw. die Maus) meldet.
    #[cfg(target_os = "android")]
    pen_button: (egui::PointerButton, PenButton),
    /// Nach dem nächsten Bild die Bildschirmtastatur neu anfangen lassen.
    #[cfg(target_os = "android")]
    reset_ime: bool,
    /// Wo zuletzt abgehoben wurde: nur ein Tipp an die Schreibmarke holt die Tastatur zurück.
    #[cfg(target_os = "android")]
    last_up: egui::Pos2,
}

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
#[cfg(not(target_os = "android"))]
struct LazyClipboard(Option<Option<arboard::Clipboard>>);
#[cfg(target_os = "android")]
struct LazyClipboard;

#[cfg(not(target_os = "android"))]
impl LazyClipboard {
    fn get(&mut self) -> Option<&mut arboard::Clipboard> {
        self.0.get_or_insert_with(|| arboard::Clipboard::new().ok()).as_mut()
    }
}

/// `make_app` läuft in einem eigenen Thread, parallel zum Anlegen von Fenster und OpenGL.
#[cfg(not(target_os = "android"))]
pub fn run<A: ShellApp + Send + 'static>(title: &str, make_app: impl FnOnce() -> A + Send + 'static, ctx: egui::Context) -> anyhow::Result<()> {
    let event_loop = EventLoop::new()?;
    run_loop(title, make_app, ctx, event_loop)
}

#[cfg(target_os = "android")]
pub fn run_android<A: ShellApp + Send + 'static>(title: &str, make_app: impl FnOnce() -> A + Send + 'static, ctx: egui::Context, android: crate::android::AndroidApp) -> anyhow::Result<()> {
    use winit::platform::android::EventLoopBuilderExtAndroid;
    let event_loop = EventLoop::builder().with_android_app(android).build()?;
    run_loop(title, make_app, ctx, event_loop)
}

fn run_loop<A: ShellApp + Send + 'static>(title: &str, make_app: impl FnOnce() -> A + Send + 'static, ctx: egui::Context, event_loop: EventLoop) -> anyhow::Result<()> {
    let app = AppSlot::Pending(Some(std::thread::Builder::new().name("start".into()).spawn(make_app)?));
    let shell = Shell {
        frames: 0,
        repaint_at: Arc::new(Mutex::new(None)),
        app,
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
        start: Instant::now(),
        #[cfg(not(target_os = "android"))]
        clipboard: LazyClipboard(None),
        #[cfg(target_os = "android")]
        clipboard: LazyClipboard,
        #[cfg(target_os = "android")]
        pen_button: (egui::PointerButton::Primary, PenButton::Primary),
        #[cfg(target_os = "android")]
        reset_ime: false,
        #[cfg(target_os = "android")]
        last_up: egui::Pos2::ZERO,
        next_repaint: None,
        focused: true,
        ime_enabled: false,
        pen_down: false,
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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

fn create_gl(window: &dyn Window) -> anyhow::Result<Gl> {
    let raw_display = window.display_handle()?.as_raw();
    let raw_window = window.window_handle()?.as_raw();
    #[cfg(target_os = "windows")]
    let pref = DisplayApiPreference::WglThenEgl(Some(raw_window));
    #[cfg(target_os = "macos")]
    let pref = DisplayApiPreference::Cgl;
    #[cfg(all(unix, not(target_os = "macos")))]
    let pref = DisplayApiPreference::Egl;
    let display = unsafe { Display::new(raw_display, pref)? };

    // Mit Multisampling, damit Tinte und Formen glatte Kanten haben; ohne, wenn es das nicht gibt.
    let pick = |samples: u8| -> Option<glutin::config::Config> {
        let template = ConfigTemplateBuilder::new()
            .compatible_with_native_window(raw_window)
            .with_alpha_size(8)
            .with_multisampling(samples)
            .build();
        let configs = unsafe { display.find_configs(template).ok()? };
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
            if let Ok(c) = unsafe { display.create_context(&config, &b.build(Some(raw_window))) } {
                not_current = Some((c, robust == Robustness::RobustLoseContextOnReset));
                break 'outer;
            }
        }
    }
    let (not_current, robust) = not_current.ok_or_else(|| anyhow::anyhow!("OpenGL-Kontext konnte nicht angelegt werden"))?;

    let size = window.surface_size();
    let attrs = SurfaceAttributesBuilder::<WindowSurface>::new().build(
        raw_window,
        NonZeroU32::new(size.width.max(1)).unwrap(),
        NonZeroU32::new(size.height.max(1)).unwrap(),
    );
    let surface = unsafe { config.display().create_window_surface(&config, &attrs)? };
    let context = not_current.make_current(&surface)?;
    let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));

    let gl = unsafe {
        egui_glow::glow::Context::from_loader_function_cstr(|s| config.display().get_proc_address(s) as *const _)
    };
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
    Ok(Gl { context, surface, painter, reset_status })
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

        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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

        self.step_fling();
        let ppp = native_ppp * self.ctx.zoom_factor();
        let mut viewport = egui::ViewportInfo::default();
        viewport.native_pixels_per_point = Some(native_ppp);
        viewport.focused = Some(self.focused);
        viewport.inner_rect = Some(egui::Rect::from_min_size(
            Pos2::ZERO,
            vec2(size.width as f32, size.height as f32) / native_ppp,
        ));
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                vec2(size.width as f32, size.height as f32) / ppp,
            )),
            time: Some(self.now()),
            events: std::mem::take(&mut self.events),
            focused: self.focused,
            max_texture_side: Some(self.gl.as_ref().map(|g| g.painter.max_texture_side()).unwrap_or(2048) - self.atlas_flip as usize),
            ..Default::default()
        };
        raw.viewports.insert(egui::ViewportId::ROOT, viewport);

        let pen = std::mem::take(&mut self.pen);
        let mut out = FrameOutput::default();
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
        let prims = self.ctx.tessellate(full.shapes, ppp);
        let d_tess = t_tess.elapsed();
        let t_paint = Instant::now();
        let mut d_swap = std::time::Duration::ZERO;
        let mut pending_offscreen: Vec<(u64, Option<egui::ColorImage>)> = Vec::new();
        if self.gl.is_none() {
            pending_offscreen.extend(out.offscreen.drain(..).map(|r| (r.id, None)));
        }
        if let Some(gl) = &mut self.gl {
            let dims = [size.width, size.height];
            gl.painter.clear(dims, [0.0, 0.0, 0.0, 1.0]);
            let mut deltas = full.textures_delta;
            for (id, image_deltas) in deltas.set.drain() {
                for d in image_deltas {
                    gl.painter.set_texture(id, &d);
                }
            }
            gl.painter.paint_primitives(dims, ppp, &prims);
            for req in std::mem::take(&mut out.offscreen) {
                let prims = self.ctx.tessellate(req.shapes, ppp);
                let image = unsafe { render_offscreen(&mut gl.painter, req.size_px, ppp, &prims) };
                pending_offscreen.push((req.id, image));
            }
            for id in deltas.free.drain() {
                gl.painter.free_texture(id);
            }
            if let Some(w) = &self.window {
                w.pre_present_notify();
            }
            let t_swap = Instant::now();
            let swapped = gl.surface.swap_buffers(&gl.context);
            d_swap = t_swap.elapsed();
            if self.frames <= 3 {
                crate::mark(&format!("Bild {} gezeigt", self.frames));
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
            #[cfg(target_os = "android")]
            crate::android::set_fullscreen(on);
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
        match create_gl(window.as_ref()) {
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

    #[cfg(not(target_os = "android"))]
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

    #[cfg(not(target_os = "android"))]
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

    #[cfg(target_os = "android")]
    fn handle_platform_output(&mut self, out: egui::PlatformOutput) {
        for cmd in out.commands {
            match cmd {
                egui::OutputCommand::CopyText(t) => crate::android::set_clipboard(&t),
                egui::OutputCommand::OpenUrl(u) => {
                    let _ = pn_core::platform::open_url(&u.url);
                }
                _ => {}
            }
        }
        match out.ime {
            Some(ime) => {
                if !self.ime_enabled {
                    crate::android::reset_keyboard();
                    crate::android::show_keyboard();
                    self.ime_enabled = true;
                    self.reset_ime = false;
                } else if std::mem::take(&mut self.reset_ime) {
                    crate::android::reset_keyboard();
                    // Weggewischte Tastatur bleibt weg, ausser man tippt wieder an die Marke.
                    if ime.rect.expand(28.0).contains(self.last_up) {
                        crate::android::show_keyboard();
                    }
                }
            }
            None => {
                self.reset_ime = false;
                if std::mem::take(&mut self.ime_enabled) {
                    crate::android::hide_keyboard();
                }
            }
        }
    }

    #[cfg(target_os = "android")]
    fn paste(&mut self) {
        if let Some(file) = crate::android::clipboard_image() {
            if self.app.get().on_files_pasted(vec![file]) {
                return;
            }
        }
        let t = crate::android::clipboard_text();
        if !t.is_empty() {
            self.events.push(egui::Event::Paste(t.replace("\r\n", "\n")));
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
    /// Android nimmt die Zeichenfläche weg, sobald die App im Hintergrund ist.
    fn destroy_surfaces(&mut self, _event_loop: &dyn ActiveEventLoop) {
        #[cfg(target_os = "android")]
        if let Some(mut old) = self.gl.take() {
            old.painter.destroy();
            drop(old.surface);
            drop(old.context);
        }
    }

    fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
        if self.window.is_some() {
            #[cfg(target_os = "android")]
            if self.gl.is_none() {
                self.rebuild_gl("wieder sichtbar");
            }
            return;
        }
        let icon = crate::assets::window_icon();
        let attrs = WindowAttributes::default()
            .with_title(self.title.clone())
            .with_surface_size(winit::dpi::LogicalSize::new(1440.0, 920.0))
            .with_min_surface_size(winit::dpi::LogicalSize::new(900.0, 600.0))
            .with_window_icon(icon);
        // Zum Ausprobieren der Handy-Ansicht am Desktop: PN_TOUCH=360x780.
        let test_size = std::env::var("PN_TOUCH").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse::<f64>().ok()?, h.parse::<f64>().ok()?))));
        let attrs = match test_size {
            Some((w, h)) => attrs.with_surface_size(winit::dpi::LogicalSize::new(w, h)).with_min_surface_size(winit::dpi::LogicalSize::new(w, h)),
            None => attrs,
        };
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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
        let window = match event_loop.create_window(attrs) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("Fenster konnte nicht angelegt werden: {e}");
                event_loop.exit();
                return;
            }
        };
        crate::mark("Fenster");
        match create_gl(window.as_ref()) {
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
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
        {
            let proxy = event_loop.create_proxy();
            self.x11_pen = pen_x11::X11Pen::attach(window.as_ref(), self.start, Box::new(move || proxy.wake_up()));
            X11_PEN_ACTIVE.store(self.x11_pen.is_some(), Ordering::SeqCst);
            PEN_REATTACH.store(false, Ordering::SeqCst);
        }
        #[cfg(target_os = "android")]
        {
            let proxy = event_loop.create_proxy();
            crate::android::set_waker(move || proxy.wake_up());
        }
        #[cfg(not(target_os = "android"))]
        {
            let proxy = event_loop.create_proxy();
            let flag = self.resumed.clone();
            watch_resume(move || {
                flag.store(true, Ordering::SeqCst);
                proxy.wake_up();
            });
        }
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, event_loop: &dyn ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Zeiger und Tasten kommen unter Android vollständiger über `android_input`.
        #[cfg(target_os = "android")]
        if matches!(
            event,
            WindowEvent::PointerMoved { .. } | WindowEvent::PointerButton { .. } | WindowEvent::PointerLeft { .. } | WindowEvent::PointerEntered { .. } | WindowEvent::KeyboardInput { .. }
        ) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.app.get().on_close_requested() {
                    self.close_now();
                    event_loop.exit();
                }
                self.request_redraw();
            }
            WindowEvent::RedrawRequested => self.redraw(),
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
        #[cfg(target_os = "android")]
        self.android_inputs();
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
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
        if self.x11_pen.as_ref().map(|x| x.has_pending()).unwrap_or(false) {
            self.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &dyn ActiveEventLoop) {
        // Anderes Stiftgerät gewählt: neu verbinden (der alte Thread endet beim nächsten Ereignis).
        #[cfg(all(unix, not(any(target_os = "macos", target_os = "android"))))]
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
