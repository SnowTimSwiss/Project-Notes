//! Android: Die KI-Schlüssel bleiben in `settings.json` im privaten Ordner der App, den andere
//! Apps nicht lesen können.

use pn_core::settings::{AiSettings, Settings};

pub fn init(_settings: &Settings) {}

pub fn load_ai(settings: &Settings) -> AiSettings {
    settings.ai()
}

pub fn save_ai(settings: &mut Settings, ai: &AiSettings) {
    settings.set_ai(ai);
}

pub fn migrate(_settings: &mut Settings) -> bool {
    true
}

pub fn poll(_settings: &mut Settings) {}
