//! Kern von Project Notes: Datenmodell, Vault, Suche, Tags — ohne Oberfläche.

pub mod fsutil;
pub mod inkstore;
pub mod placeholders;
pub mod archive;
pub mod search;
pub mod platform;
pub mod settings;
pub mod tags;
pub mod types;
pub mod vault;

pub use types::*;
