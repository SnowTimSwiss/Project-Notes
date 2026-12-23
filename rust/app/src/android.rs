//! Android-Seite der Anwendung: Start, Brücke zu `MainActivity` (Java) und die Ereignisse, die
//! von dort kommen. Die Oberfläche selbst ist dieselbe wie am Desktop.

use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jfloat, jint};
use jni::{JNIEnv, JavaVM};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};

pub use winit::platform::android::activity::AndroidApp;

/// Eine Eingabe aus Java. Koordinaten in Pixeln der Zeichenfläche.
#[derive(Debug, Clone)]
pub enum Input {
    Motion { action: i32, pointer: i32, tool: i32, x: f32, y: f32, pressure: f32, buttons: i32 },
    Scroll { x: f32, y: f32, dx: f32, dy: f32 },
    /// Marke um `move_by` Zeichen bewegen, `delete` davor löschen, `insert` einfügen.
    Text { move_by: i32, delete: i32, insert: String },
    Key { code: i32, meta: i32, down: bool },
    Back,
    Pause,
    /// Aus einer anderen App geteilte Dateien (Kopien im Cache).
    Shared(Vec<PathBuf>),
}

struct Bridge {
    vm: JavaVM,
    app: AndroidApp,
}

static BRIDGE: OnceLock<Bridge> = OnceLock::new();
static QUEUE: Mutex<Vec<Input>> = Mutex::new(Vec::new());
type Waker = Box<dyn Fn() + Send>;
static WAKER: Mutex<Option<Waker>> = Mutex::new(None);
static REQUEST: AtomicU32 = AtomicU32::new(1);
static WAITING: Mutex<Option<HashMap<u32, Sender<Vec<PathBuf>>>>> = Mutex::new(None);
static PHONE: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Weckt die Ereignisschleife, sobald Java etwas meldet.
pub fn set_waker(waker: impl Fn() + Send + 'static) {
    *lock(&WAKER) = Some(Box::new(waker));
}

fn push(input: Input) {
    lock(&QUEUE).push(input);
    if let Some(w) = lock(&WAKER).as_ref() {
        w();
    }
}

pub fn drain() -> Vec<Input> {
    std::mem::take(&mut *lock(&QUEUE))
}

/// Schmaler Bildschirm (Handy): die Oberfläche zeigt dann eine Ansicht nach der anderen.
pub fn set_phone(phone: bool) {
    PHONE.store(phone, Ordering::Relaxed);
}

/* ---------- Aufrufe nach Java ---------- */

fn call<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let b = BRIDGE.get()?;
    let mut env = b.vm.attach_current_thread().ok()?;
    // SAFETY: Zeiger auf die lebende Activity, solange der Prozess läuft.
    let activity = unsafe { JObject::from_raw(b.app.activity_as_ptr().cast()) };
    let r = env.with_local_frame(16, |env| f(env, &activity));
    if r.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    r.ok()
}

fn call_void(name: &str) {
    call(|env, a| env.call_method(a, name, "()V", &[]).map(|_| ()));
}

fn call_bool(name: &str) -> bool {
    call(|env, a| env.call_method(a, name, "()Z", &[]).and_then(|v| v.z())).unwrap_or(false)
}

fn string(env: &mut JNIEnv, o: JObject) -> jni::errors::Result<String> {
    if o.is_null() {
        return Ok(String::new());
    }
    env.get_string(&JString::from(o)).map(Into::into)
}

pub fn show_keyboard() {
    call_void("showKeyboard");
}

pub fn hide_keyboard() {
    call_void("hideKeyboard");
}

pub fn reset_keyboard() {
    call_void("resetKeyboard");
}

pub fn leave() {
    call_void("leave");
}

pub fn set_clipboard(text: &str) {
    call(|env, a| {
        let t = env.new_string(text)?;
        env.call_method(a, "setClipboard", "(Ljava/lang/String;)V", &[JValue::Object(&t)]).map(|_| ())
    });
}

pub fn clipboard_text() -> String {
    call(|env, a| {
        let o = env.call_method(a, "getClipboard", "()Ljava/lang/String;", &[])?.l()?;
        string(env, o)
    })
    .unwrap_or_default()
}

/// Bild aus der Zwischenablage als Datei.
pub fn clipboard_image() -> Option<PathBuf> {
    let s = call(|env, a| {
        let o = env.call_method(a, "getClipboardImage", "()Ljava/lang/String;", &[])?.l()?;
        string(env, o)
    })?;
    (!s.is_empty()).then(|| PathBuf::from(s))
}

pub fn system_dark() -> bool {
    call_bool("isSystemDark")
}

pub fn set_dark(on: bool) {
    call(|env, a| env.call_method(a, "setDark", "(Z)V", &[JValue::Bool(on as jboolean)]).map(|_| ()));
}

pub fn set_fullscreen(on: bool) {
    call(|env, a| env.call_method(a, "setFullscreen", "(Z)V", &[JValue::Bool(on as jboolean)]).map(|_| ()));
}

/// `true`, wenn aufgenommen werden darf; sonst fragt Android jetzt nach.
pub fn request_microphone() -> bool {
    call_bool("requestMicrophone")
}

/// `true`, wenn Ordner ausserhalb der App gelesen werden dürfen; sonst öffnet sich die Freigabe.
pub fn request_all_files() -> bool {
    call_bool("requestAllFiles")
}

/// Datei oder Adresse in der passenden App öffnen.
pub fn open(target: &str) -> Result<(), String> {
    let err = call(|env, a| {
        let t = env.new_string(target)?;
        let o = env.call_method(a, "open", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&t)])?.l()?;
        string(env, o)
    })
    .ok_or_else(|| "Konnte nicht geöffnet werden".to_string())?;
    if err.is_empty() {
        Ok(())
    } else {
        Err(err)
    }
}

/// Fertige Datei an einem Ort speichern, den man selbst wählt.
pub fn save_as(path: &Path) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    call(|env, a| {
        let p = env.new_string(path.to_string_lossy())?;
        let n = env.new_string(&name)?;
        env.call_method(a, "saveAs", "(Ljava/lang/String;Ljava/lang/String;)V", &[JValue::Object(&p), JValue::Object(&n)]).map(|_| ())
    });
}

/// Wartet auf die Antwort der Auswahl; nur aus einem Hintergrund-Thread aufrufen.
fn ask(start: impl FnOnce(&mut JNIEnv, &JObject, jint) -> jni::errors::Result<()>) -> Vec<PathBuf> {
    let id = REQUEST.fetch_add(1, Ordering::Relaxed) & 0xfff;
    let (tx, rx) = channel();
    lock(&WAITING).get_or_insert_with(HashMap::new).insert(id, tx);
    if call(|env, a| start(env, a, id as jint)).is_none() {
        return Vec::new();
    }
    rx.recv().unwrap_or_default()
}

pub fn pick_files(multiple: bool, mime: &str) -> Vec<PathBuf> {
    ask(|env, a, id| {
        let m = env.new_string(mime)?;
        env.call_method(a, "pickFiles", "(IZLjava/lang/String;)V", &[JValue::Int(id), JValue::Bool(multiple as jboolean), JValue::Object(&m)]).map(|_| ())
    })
}

pub fn pick_folder() -> Option<PathBuf> {
    ask(|env, a, id| env.call_method(a, "pickFolder", "(I)V", &[JValue::Int(id)]).map(|_| ())).into_iter().next()
}

/* ---------- Aufrufe aus Java ---------- */

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeMotion(_env: JNIEnv, _class: JClass, action: jint, pointer: jint, tool: jint, x: jfloat, y: jfloat, pressure: jfloat, buttons: jint) {
    push(Input::Motion { action, pointer, tool, x, y, pressure, buttons });
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeScroll(_env: JNIEnv, _class: JClass, x: jfloat, y: jfloat, dx: jfloat, dy: jfloat) {
    push(Input::Scroll { x, y, dx, dy });
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeText(mut env: JNIEnv, _class: JClass, move_by: jint, delete: jint, insert: JString) {
    let insert: String = env.get_string(&insert).map(Into::into).unwrap_or_default();
    push(Input::Text { move_by, delete, insert });
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeKey(_env: JNIEnv, _class: JClass, code: jint, meta: jint, down: jboolean) {
    push(Input::Key { code, meta, down: down != 0 });
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeBack(_env: JNIEnv, _class: JClass) {
    push(Input::Back);
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativePause(_env: JNIEnv, _class: JClass) {
    push(Input::Pause);
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeFiles(mut env: JNIEnv, _class: JClass, request: jint, paths: JObjectArray) {
    let out = paths_of(&mut env, &paths);
    if let Some(tx) = lock(&WAITING).as_mut().and_then(|w| w.remove(&(request as u32))) {
        let _ = tx.send(out);
    }
}

/* ---------- Start ---------- */

#[link(name = "log")]
extern "C" {
    fn __android_log_write(priority: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32;
}

/// Meldung ins Systemprotokoll (`adb logcat`).
pub fn log(text: &str) {
    let text = std::ffi::CString::new(text.replace('\0', " ")).unwrap_or_default();
    // SAFETY: beide Zeiger sind nullterminiert.
    unsafe {
        __android_log_write(4, c"ProjectNotes".as_ptr(), text.as_ptr());
    }
}

/// Einstieg aus der Android-Bibliothek (`android_main`).
pub fn run(app: AndroidApp) {
    // SAFETY: Der Zeiger kommt von android-activity und gilt für den ganzen Prozess.
    let vm = match unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) } {
        Ok(vm) => vm,
        Err(e) => return log(&format!("Keine Java-Umgebung: {e}")),
    };
    let _ = BRIDGE.set(Bridge { vm, app: app.clone() });
    let data = app.internal_data_path().unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    // SAFETY: Noch läuft kein weiterer eigener Thread, der die Umgebung liest.
    unsafe {
        std::env::set_var("HOME", &data);
        std::env::set_var("XDG_CONFIG_HOME", data.join("config"));
        std::env::set_var("PROJECT_NOTES_USER_DATA", data.join("config/Project Notes"));
        std::env::set_var("TMPDIR", data.parent().map(|p| p.join("cache")).unwrap_or_else(|| data.clone()));
    }
    let _ = pn_core::platform::OPENER.set(open);
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join("picked"));
    if let Err(e) = crate::run_android(app) {
        log(&format!("Ende mit Fehler: {e}"));
    }
}

#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_nativeShared(mut env: JNIEnv, _class: JClass, paths: JObjectArray) {
    let out = paths_of(&mut env, &paths);
    if !out.is_empty() {
        push(Input::Shared(out));
    }
}

fn paths_of(env: &mut JNIEnv, paths: &JObjectArray) -> Vec<PathBuf> {
    let n = env.get_array_length(paths).unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..n {
        let Ok(o) = env.get_object_array_element(paths, i) else { continue };
        if let Ok(s) = string(env, o) {
            out.push(PathBuf::from(s));
        }
    }
    out
}
