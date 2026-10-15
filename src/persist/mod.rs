//! Persistence: the settings document, the keychain, and window bounds.
//!
//! This module owns every byte written to disk. No other module serializes
//! application state (constitution principle IV).

pub mod secrets;
pub mod settings;
pub mod window;

pub use settings::{certs_dir, config_dir, log_dir, settings_path, Settings, SettingsStore};
