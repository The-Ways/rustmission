//! The Info tab: the five documented sections (FR-091, FR-099).
//!
//! Every row is rendered from the payload the worker sent, so this module never
//! touches the daemon and never formats a number: `map::info_details` already
//! turned the response into strings, and a `None` value means the row is hidden.

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::types::{DetailsPayload, InfoRow, InfoSection, NoticeKind};

/// The Info view of the open torrent.
#[component]
pub fn InfoTab() -> Element {
    let state = use_context::<AppState>();
    let sections = {
        let details = state.details.read();
        match details.current() {
            Some(DetailsPayload::Info(info)) => info.sections.clone(),
            _ => Vec::new(),
        }
    };

    rsx! {
        // A plain block container: the sections stack and each grid takes the
        // full width of `.details__body`. This root used the `details__tab`
        // class - the 28px tall tab-*button* style - so the whole tab was one
        // inline-flex row: the sections sat side by side, the value columns
        // collapsed to zero width and wrapped one character per line, and the
        // rows overlapped (docs/DECISIONS.md, 2026-10-19).
        div {
            for section in sections {
                InfoSectionView { key: "{section.title}", section }
            }
        }
    }
}

/// One titled group of rows.
#[component]
fn InfoSectionView(section: InfoSection) -> Element {
    let InfoSection { title, rows } = section;
    // A null value hides the row entirely (FR-091).
    let rows: Vec<InfoRow> = rows.into_iter().filter(|row| row.value.is_some()).collect();

    rsx! {
        div { class: "details__section",
            div { class: "details__section-title", "{title}" }
            div { class: "details__grid",
                for row in rows {
                    InfoRowView { key: "{row.label}", row }
                }
            }
        }
    }
}

/// One label/value pair, plus its copy affordance.
#[component]
fn InfoRowView(row: InfoRow) -> Element {
    let mut state = use_context::<AppState>();

    let value = row.value.clone().unwrap_or_default();
    // A magnet link and the comment are the two values that run long and wrap
    // instead of sitting on one line (FR-091).
    let multiline = row.is_magnet || row.label == "Comment";
    let mut value_class = String::from("details__value");
    if multiline {
        value_class.push_str(" details__value--multiline");
    } else if row.is_path {
        value_class.push_str(" details__value--path");
    }
    let copy_label = row.label.clone();
    let copy_value = value.clone();
    let copyable = row.copyable;

    rsx! {
        div { class: "details__row",
            span { class: "details__label", "{row.label}" }
            div { class: "{value_class}",
                // The tooltip always carries the full string, which is what a
                // truncated path needs (FR-099).
                span { class: "details__text", title: "{value}", "{value}" }
                if copyable {
                    button {
                        class: "details__copy",
                        title: "Copy {copy_label}",
                        onclick: move |_| {
                            match arboard::Clipboard::new()
                                .and_then(|mut clipboard| clipboard.set_text(copy_value.clone()))
                            {
                                Ok(()) => state.notify(
                                    NoticeKind::Success,
                                    "Copied",
                                    format!("{copy_label} copied to the clipboard."),
                                ),
                                Err(error) => state.notify(
                                    NoticeKind::Error,
                                    "Could not copy",
                                    error.to_string(),
                                ),
                            }
                        },
                        "Copy"
                    }
                }
            }
        }
    }
}
