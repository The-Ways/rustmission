//! Shared helpers for the integration tests.
//!
//! The recorded daemon replies in `tests/fixtures/` are the only legitimate
//! source of a body that claims to be "what Transmission sends". A test may
//! parse a fixture and adjust it, but it may not retype one.
#![allow(dead_code)]

use serde_json::Value;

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
