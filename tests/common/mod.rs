//! Shared helpers for the integration tests.
//!
//! The recorded daemon replies in `tests/fixtures/` are the only legitimate
//! source of a body that claims to be "what Transmission sends". A test may
//! parse a fixture and adjust it, but it may not retype one.
#![allow(dead_code)]

pub mod repo;

use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Point the settings layer at a private temporary directory for this process.
///
/// A test that needs `config_dir()` (for example to write a trusted PEM) calls
/// this first. The directory is created once per process and deliberately kept
/// alive until the process exits, so parallel tests in the same binary share it
/// and nothing is ever written under the real per-user configuration directory.
/// Repeated calls are cheap and safe: the first call wins.
pub fn hermetic_config() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!(
            "rustmission-hermetic-config-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the hermetic config directory can be made");
        rustmission::persist::settings::override_config_dir(dir.clone());
        dir
    })
    .clone()
}

/// Load a recorded daemon reply from `tests/fixtures/`.
///
/// `name` is a file name such as `session-get.json`.
pub fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("could not read fixture {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("fixture {} is not JSON: {error}", path.display()))
}

/// The `arguments` object of a recorded reply.
pub fn fixture_arguments(name: &str) -> Value {
    fixture(name)["arguments"].clone()
}
