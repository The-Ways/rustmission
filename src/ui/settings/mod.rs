//! The settings layer, drawn over whichever route is active (FR-104 - FR-110).

use dioxus::prelude::*;

use crate::state::AppState;

pub mod about;
pub mod advanced;
pub mod connection;
pub mod general;
pub mod layout;
pub mod servers;

/// The settings tabs, in the order the sidebar draws them (ui-contract.md §9).
const TABS: &[(&str, &str)] = &[
    ("general", "General Settings"),
    ("connection", "Connection"),
    ("layout", "Layout"),
    ("servers", "Servers"),
    ("advanced", "Advanced"),
    ("about", "About"),
];

/// The settings shell: sidebar tabs over the selected tab, and a footer that
/// returns to the screen underneath.
///
/// There is no Save button because every control writes straight through to the
/// settings document (ui-contract.md §9).
#[component]
pub fn SettingsLayer() -> Element {
    let mut state = use_context::<AppState>();
    let current = state.settings_tab.read().clone();

    let leave = move |_| state.settings_open.set(false);

    rsx! {
        div { class: "settings", role: "dialog", "aria-modal": "true", "aria-label": "Settings",
            // The layer covers the window, title row included, so its own
            // header is the drag handle while it is open (docs/ui.md
            // §Window chrome).
            header { class: "settings__header", "data-drag-region": "true",
                h2 { class: "settings__title", "Settings" }
                button {
                    class: "btn btn--ghost settings__close",
                    "aria-label": "Close settings",
                    onclick: leave,
                    "Close"
                }
            }
            div { class: "settings__main",
                nav { class: "settings__tabs", "aria-label": "Settings sections",
                    for (key, label) in TABS.iter().copied() {
                        button {
                            key: "{key}",
                            class: if current == key { "settings__tab settings__tab--active" } else { "settings__tab" },
                            "aria-current": if current == key { "true" } else { "false" },
                            onclick: move |_| state.settings_tab.set(key.to_string()),
                            "{label}"
                        }
                    }
                }
                section { class: "settings__body",
                    match current.as_str() {
                        "connection" => rsx! { connection::ConnectionTab {} },
                        "layout" => rsx! { layout::LayoutTab {} },
                        "servers" => rsx! { servers::ServersTab {} },
                        "advanced" => rsx! { advanced::AdvancedTab {} },
                        "about" => rsx! { about::AboutTab {} },
                        _ => rsx! { general::GeneralTab {} },
                    }
                }
            }
            footer { class: "settings__footer",
                span { class: "settings__note", "Changes are saved as you make them." }
                button { class: "btn btn--primary", onclick: leave, "Back" }
            }
        }
    }
}
