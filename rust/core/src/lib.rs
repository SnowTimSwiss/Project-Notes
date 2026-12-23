//! Kern von Project Notes: Datenmodell, Vault, Suche, Tags — ohne Oberfläche.

pub mod fsutil;
pub mod history;
pub mod inkstore;
pub mod lock;
pub mod localstorage;
pub mod placeholders;
pub mod ai;
pub mod archive;
pub mod backup;
pub mod office;
pub mod search;
pub mod platform;
pub mod settings;
pub mod tags;
pub mod types;
pub mod vault;

pub use types::*;
