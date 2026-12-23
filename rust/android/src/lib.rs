//! Einstieg der Android-App. `android-activity` ruft `android_main` in einem eigenen Thread.

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    project_notes::android::run(app);
}
