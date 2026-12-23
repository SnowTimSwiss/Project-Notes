//! Alles, was nur unter Android geht: Start, Tastatur, Stifterkennung, Ränder.

use crate::{ime, App, Keyboard};
use android_activity::input::{ImeOptions, InputType, TextInputAction, TextInputState, TextSpan};
use android_activity::AndroidApp;
use std::sync::atomic::{AtomicI32, Ordering};

static TOOL: AtomicI32 = AtomicI32::new(0);

/// Aus `MainActivity.dispatchTouchEvent`: winit verrät nicht, ob Finger oder Stift.
#[no_mangle]
pub extern "system" fn Java_ch_tim_projectnotes_MainActivity_toolType(_env: *mut std::ffi::c_void, _class: *mut std::ffi::c_void, tool: i32) {
    TOOL.store(tool, Ordering::Relaxed);
}

struct GameTextInput(AndroidApp);

impl Keyboard for GameTextInput {
    fn read(&self) -> ime::Field {
        let s = self.0.text_input_state();
        let start = ime::to_chars(&s.text, s.selection.start);
        let end = ime::to_chars(&s.text, s.selection.end);
        ime::Field { start: start.min(end), end: start.max(end), text: s.text }
    }

    fn write(&self, f: &ime::Field) {
        let selection = TextSpan { start: ime::to_utf16(&f.text, f.start), end: ime::to_utf16(&f.text, f.end) };
        self.0.set_text_input_state(TextInputState { text: f.text.clone(), selection, compose_region: None });
    }

    fn tool_type(&self) -> i32 {
        TOOL.load(Ordering::Relaxed)
    }
}

struct Shell {
    app: App,
    android: AndroidApp,
}

impl eframe::App for Shell {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Statusleiste und Navigationsleiste frei lassen.
        let content = self.android.content_rect();
        if let Some(window) = self.android.native_window() {
            let ppp = ui.ctx().pixels_per_point();
            let top = content.top.max(0) as f32 / ppp;
            let bottom = (window.height() - content.bottom).max(0) as f32 / ppp;
            self.app.insets = (top, bottom);
        }
        self.app.show(ui);
    }
}

/// eguis Schriften haben keine chinesischen, japanischen und koreanischen Zeichen.
fn add_cjk_font(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let Ok(file) = std::fs::File::open("/system/fonts/NotoSansCJK-Regular.ttc") else { return };
    // SAFETY: Systemschriften ändern sich nicht zur Laufzeit; die Einblendung bleibt bis zum Ende.
    let Ok(map) = (unsafe { memmap2::Mmap::map(&file) }) else { return };
    let data = egui::FontData::from_static(Box::leak(Box::new(map)));
    ctx.add_font(FontInsert::new("cjk", data, vec![InsertFontFamily { family: egui::FontFamily::Proportional, priority: FontPriority::Lowest }]));
}

#[no_mangle]
fn android_main(android: AndroidApp) {
    // Mehrzeilig, mit Vorschlägen, und im Querformat nicht den ganzen Schirm verdecken.
    let kind = InputType::TYPE_CLASS_TEXT | InputType::TYPE_TEXT_FLAG_MULTI_LINE | InputType::TYPE_TEXT_FLAG_AUTO_CORRECT;
    android.set_ime_editor_info(kind, TextInputAction::None, ImeOptions::IME_FLAG_NO_FULLSCREEN);
    let Some(dir) = android.internal_data_path() else { return };
    let vault = match crate::store::open(&dir) {
        Ok(v) => v,
        Err(e) => panic!("Notizen lassen sich nicht öffnen: {e}"),
    };
    let app = App::new(vault, Some(Box::new(GameTextInput(android.clone()))));
    let mut options = crate::options();
    options.android_app = Some(android.clone());
    if let Err(e) = eframe::run_native("Project Notes", options, Box::new(|cc| {
        add_cjk_font(&cc.egui_ctx);
        Ok(Box::new(Shell { app, android }))
    })) {
        panic!("{e}");
    }
}
