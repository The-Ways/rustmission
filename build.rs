//! Build metadata rendered by the About tab (T081, FR-111).
//!
//! Emits `RUSTMISSION_TARGET_TRIPLE` and `RUSTMISSION_DIOXUS_VERSION` as
//! compile-time environment variables. Both have fallbacks in
//! `src/ui/settings/about.rs`, so a missing or unreadable manifest never fails
//! a build.

use std::env;
use std::fs;
use std::path::Path;

fn main() {
    println!(
        "cargo:rustc-env=RUSTMISSION_TARGET_TRIPLE={}",
        env::var("TARGET").unwrap_or_default()
    );

    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let lock_path = Path::new(&manifest_dir).join("Cargo.lock");
    let manifest_path = Path::new(&manifest_dir).join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    println!("cargo:rerun-if-changed={}", manifest_path.display());

    let dioxus = fs::read_to_string(&lock_path)
        .ok()
        .and_then(|lock| dioxus_version_from_lock(&lock))
        .or_else(|| {
            fs::read_to_string(&manifest_path)
                .ok()
                .and_then(|manifest| dioxus_version_from_manifest(&manifest))
        })
        .unwrap_or_else(|| "0.7".to_string());

    println!("cargo:rustc-env=RUSTMISSION_DIOXUS_VERSION={dioxus}");
}

/// The version of the one `[[package]] name = "dioxus"` entry in a Cargo.lock.
fn dioxus_version_from_lock(lock: &str) -> Option<String> {
    let mut is_dioxus = false;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            is_dioxus = false;
        } else if line == "name = \"dioxus\"" {
            is_dioxus = true;
        } else if is_dioxus {
            if let Some(version) = line.strip_prefix("version = \"") {
                return version.strip_suffix('"').map(str::to_string);
            }
        }
    }
    None
}

/// The version requirement of the `dioxus` dependency in a Cargo.toml.
fn dioxus_version_from_manifest(manifest: &str) -> Option<String> {
    for line in manifest.lines() {
        let Some(rest) = line.trim().strip_prefix("dioxus") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        // `dioxus = "0.7"` and `dioxus = { version = "0.7.10", ... }` both spell
        // the requirement as the first quoted string after the `=`.
        let rest = rest.trim_start();
        let Some(open) = rest.find('"') else {
            continue;
        };
        let rest = &rest[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        if close > 0 {
            return Some(rest[..close].to_string());
        }
    }
    None
}
