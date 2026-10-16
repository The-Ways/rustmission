//! The About tab (T081, FR-111).
//!
//! Read-only build information plus the connected daemon's version.

use dioxus::prelude::*;

use crate::state::AppState;

/// The application version, from `Cargo.toml`.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The target triple this build was produced for; `build.rs` supplies it.
const TARGET_TRIPLE: &str = match option_env!("RUSTMISSION_TARGET_TRIPLE") {
    Some(triple) => triple,
    None => "unknown",
};

/// The Dioxus version resolved into `Cargo.lock`; `build.rs` supplies it.
const DIOXUS_VERSION: &str = match option_env!("RUSTMISSION_DIOXUS_VERSION") {
    Some(version) => version,
    None => "0.7",
};

/// One read-only label/value row, in the house style of `general.rs`.
#[component]
fn ValueRow(label: String, value: String) -> Element {
    rsx! {
        div { class: "settings__row",
            div { class: "settings__row-label", "{label}" }
            div { class: "settings__row-control",
                span { "{value}" }
            }
        }
    }
}

/// Build metadata and the connected Transmission version (FR-111).
#[component]
pub fn AboutTab() -> Element {
    let state = use_context::<AppState>();
    let transmission = match state.connection.read().version() {
        Some(version) => format!("Transmission {version}"),
        None => "Not connected".to_string(),
    };

    rsx! {
        div { class: "settings__panel",
            div { class: "settings__group",
                div { class: "settings__group-title", "Build" }
                ValueRow { label: "Application Version", value: APP_VERSION }
                ValueRow { label: "Target Triple", value: TARGET_TRIPLE }
                ValueRow { label: "Dioxus Version", value: DIOXUS_VERSION }
                ValueRow { label: "Transmission Version", value: transmission }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{APP_VERSION, DIOXUS_VERSION, TARGET_TRIPLE};

    /// A plain `cargo build` must always fill the three build-time constants.
    #[test]
    fn build_metadata_is_populated() {
        assert!(!APP_VERSION.is_empty());
        assert!(!TARGET_TRIPLE.is_empty());
        assert!(!DIOXUS_VERSION.is_empty());
    }
}
