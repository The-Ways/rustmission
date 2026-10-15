//! The sidebar: status filters, labels and tracker hosts (T041; FR-049 - FR-052).

use dioxus::prelude::*;

use crate::format;
use crate::persist::settings::SettingsStore;
use crate::state::AppState;
use crate::transmission::types::{Bucket, TorrentRow};

/// The sidebar.
#[component]
pub fn Sidebar() -> Element {
    let state = use_context::<AppState>();
    let store = use_context::<SettingsStore>();

    let settings = state.settings.read().clone();
    let collapsed = settings.ui.sidebar_collapsed;
    let filters = state.filters.read().clone();
    let counts = state.bucket_counts();
    let labels = state.labels();
    let trackers = state.tracker_hosts();
    let rows = state.rows.read();

    let status_items: Vec<Element> = counts
        .into_iter()
        .map(|(bucket, count)| {
            let active = filters.bucket == bucket;
            let mut state_item = state;
            let class = if active {
                "sidebar__item sidebar__item--active"
            } else {
                "sidebar__item"
            };
            let dot_style = format!("color: var({})", bucket_token(bucket));
            rsx! {
                button {
                    key: "{bucket:?}",
                    class: "{class}",
                    title: "{bucket.label()}",
                    onclick: move |_| state_item.set_bucket(bucket),
                    span { class: "sidebar__dot", style: "{dot_style}" }
                    span { class: "sidebar__label", "{bucket.label()}" }
                    span { class: "sidebar__count", "{count}" }
                }
            }
        })
        .collect();

    let has_labels = !labels.is_empty();
    let mut label_entries: Vec<(String, String)> = vec![(String::new(), String::from("No label"))];
    label_entries.extend(labels.into_iter().map(|label| (label.clone(), label)));
    let label_items: Vec<Element> = label_entries
        .into_iter()
        .map(|(value, text)| {
            let active = filters.label.as_deref() == Some(value.as_str());
            let count = if value.is_empty() {
                rows.iter().filter(|row| row.labels.is_empty()).count()
            } else {
                rows.iter()
                    .filter(|row| row.labels.iter().any(|candidate| candidate == &value))
                    .count()
            };
            let hue = format::stable_hue(&text);
            let mut state_item = state;
            let selected = value.clone();
            let class = if active {
                "sidebar__item sidebar__item--active"
            } else {
                "sidebar__item"
            };
            rsx! {
                button {
                    key: "{text}",
                    class: "{class}",
                    title: "{text}",
                    onclick: move |_| {
                        if active {
                            state_item.set_label(None);
                        } else {
                            state_item.set_label(Some(selected.clone()));
                        }
                    },
                    span {
                        class: "sidebar__dot",
                        style: "color: hsl({hue} var(--chip-sat) var(--chip-fg-lightness))",
                    }
                    span { class: "sidebar__label", "{text}" }
                    span { class: "sidebar__count", "{count}" }
                }
            }
        })
        .collect();

    let tracker_items: Vec<Element> = trackers
        .into_iter()
        .map(|host| {
            let active = filters.tracker.as_deref() == Some(host.as_str());
            let count = rows
                .iter()
                .filter(|row| tracker_matches(row, &host))
                .count();
            let mut state_item = state;
            let text = host.clone();
            let class = if active {
                "sidebar__item sidebar__item--active"
            } else {
                "sidebar__item"
            };
            rsx! {
                button {
                    key: "{host}",
                    class: "{class}",
                    title: "{host}",
                    onclick: move |_| {
                        if active {
                            state_item.set_tracker(None);
                        } else {
                            state_item.set_tracker(Some(text.clone()));
                        }
                    },
                    span { class: "sidebar__dot", style: "color: var(--fg-subtle)" }
                    span { class: "sidebar__label", "{host}" }
                    span { class: "sidebar__count", "{count}" }
                }
            }
        })
        .collect();

    let mut state_toggle = state;
    let store_toggle = store.clone();
    let class = if collapsed {
        "sidebar sidebar--collapsed"
    } else {
        "sidebar"
    };
    let chevron = if collapsed { "\u{00bb}" } else { "\u{00ab}" };

    rsx! {
        div { class: "{class}",
            button {
                class: "sidebar__toggle",
                title: if collapsed { "Expand the sidebar" } else { "Collapse the sidebar" },
                onclick: move |_| {
                    let mut settings = store_toggle.latest();
                    settings.ui.sidebar_collapsed = !settings.ui.sidebar_collapsed;
                    state_toggle.settings.set(settings.clone());
                    store_toggle.save(settings);
                },
                if collapsed {
                    span { class: "sidebar__toggle-icon", "{chevron}" }
                } else {
                    span { class: "sidebar__label", "Filters" }
                    span { class: "sidebar__toggle-icon", "{chevron}" }
                }
            }
            div { class: "sidebar__scroll",
                section { class: "sidebar__section",
                    h3 { class: "sidebar__title", span { "Status" } }
                    div { class: "sidebar__list", {status_items.into_iter()} }
                }
                if has_labels {
                    section { class: "sidebar__section",
                        h3 { class: "sidebar__title", span { "Labels" } }
                        div { class: "sidebar__list", {label_items.into_iter()} }
                    }
                }
                if !tracker_items.is_empty() {
                    section { class: "sidebar__section",
                        h3 { class: "sidebar__title", span { "Trackers" } }
                        div { class: "sidebar__list", {tracker_items.into_iter()} }
                    }
                }
            }
        }
    }
}

/// The status colour token that matches a bucket.
fn bucket_token(bucket: Bucket) -> &'static str {
    match bucket {
        Bucket::All => "--status-stopped",
        Bucket::Downloading => "--status-downloading",
        Bucket::Finished => "--status-complete",
        Bucket::Seeding => "--status-seeding",
        Bucket::Stopped => "--status-stopped",
        Bucket::Error => "--status-error",
    }
}

/// Whether a row belongs to a tracker host section.
fn tracker_matches(row: &TorrentRow, host: &str) -> bool {
    row.trackers
        .iter()
        .any(|tracker| crate::state::tracker_host_label(tracker) == host)
}
