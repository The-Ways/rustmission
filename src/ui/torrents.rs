//! The torrents page layout (T031, T045, FR-038, FR-059).
//!
//! Composition, top to bottom: the window's title row (the action header),
//! then sidebar and main column side by side - table, docked details panel,
//! status footer. The action header belongs to US3 and the details body to
//! US5; this module owns the frame they dock into.

use dioxus::html::{HasFileData, ModifiersInteraction};
use dioxus::prelude::*;

use crate::format;
use crate::platform;
use crate::route::Route;
use crate::state::{advanced_modifier, begin_add, AppState, SEARCH_DEBOUNCE};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, ConnectionState, TorrentAction};
use crate::ui::details::DetailsPanel;
use crate::ui::sidebar::Sidebar;
use crate::ui::table::TorrentTable;
use crate::ui::titlebar::TitleBar;

/// The connected torrent list.
#[component]
pub fn Torrents() -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    let connection = state.connection.read().clone();
    let version = connection.version().map(|version| version.to_string());
    let lost = matches!(connection, ConnectionState::Lost { .. });
    let offline = matches!(connection, ConnectionState::Disconnected);
    let connected = connection.is_connected();
    let syncing = *state.syncing.read();
    let retry_server = state
        .last_server_id
        .read()
        .clone()
        .and_then(|id| state.settings.read().server(&id).cloned());
    let retry_commands = commands.clone();

    // Totals cover the filtered rows, never the whole list (FR-038).
    let rows = state.visible();
    let (down, up) = state.footer_totals();
    let downloaded: u64 = rows.iter().map(|row| row.downloaded_ever).sum();
    let uploaded: u64 = rows.iter().map(|row| row.uploaded_ever).sum();
    let empty = connected && rows.is_empty();
    let unit = state.settings.read().ui.speed_unit;
    let free = *state.free_space.read();
    let details_open = state.details.read().is_open();

    let down_text = format::format_speed(down, unit);
    let up_text = format::format_speed(up, unit);
    let downloaded_text = format::format_bytes(downloaded);
    let uploaded_text = format::format_bytes(uploaded);
    let free_text = free.map(format::format_bytes);

    rsx! {
        div {
            class: "torrents",
            // Files dropped on the window join the same add path as every other
            // entry point, with the platform's advanced modifier deciding
            // whether the dialog opens (FR-074, FR-078, FR-084).
            ondragover: move |evt| {
                evt.prevent_default();
            },
            ondrop: move |evt| {
                evt.prevent_default();
                let modifiers = evt.data().modifiers();
                let advanced = advanced_modifier(modifiers.shift(), modifiers.alt());
                for file in evt.data().files() {
                    let path = file.path();
                    if !platform::files::is_torrent_file(&path) {
                        continue;
                    }
                    if let Some(source) = platform::torrent_source_from(&path.to_string_lossy()) {
                        begin_add(&mut state, &commands, source, advanced);
                    }
                }
            },
            // The window's own top row: the action header sits on the
            // traffic-light line where macOS hides the system title bar
            // (docs/ui.md §Window chrome).
            TitleBar {
                ActionHeader {}
            }
            div { class: "torrents__body",
                div { class: "torrents__sidebar",
                    Sidebar {}
                }
                div { class: "torrents__main",
                    if offline {
                        div { class: "torrents__banner torrents__banner--offline", role: "alert",
                            span { "Connection problem: the server could not be reached." }
                            if let Some(server) = retry_server.clone() {
                                button {
                                    class: "btn btn--ghost torrents__retry",
                                    r#type: "button",
                                    onclick: move |_| {
                                        retry_commands.send(Command::Connect {
                                            server: server.clone(),
                                            password: None,
                                        });
                                    },
                                    "Retry"
                                }
                            }
                        }
                    } else if lost {
                        div { class: "torrents__banner torrents__banner--lost", role: "status",
                            "Connection lost!"
                        }
                    } else if syncing {
                        div { class: "torrents__banner torrents__banner--syncing", role: "status",
                            "Synchronizing…"
                        }
                    }
                    div { class: "torrents__table-wrap",
                        if empty {
                            div { class: "torrents__empty", "No torrents yet." }
                        }
                        TorrentTable {}
                    }
                    if details_open {
                        DetailsPanel {}
                    }
                    footer { class: "torrents__footer",
                        if let Some(version) = version {
                            span { class: "torrents__version", "Transmission {version}" }
                        }
                        span { class: "torrents__totals torrents__totals--down",
                            "↓ "
                            b { "{down_text}" }
                            if downloaded > 0 {
                                " ({downloaded_text})"
                            }
                        }
                        span { class: "torrents__totals torrents__totals--up",
                            "↑ "
                            b { "{up_text}" }
                            if uploaded > 0 {
                                " ({uploaded_text})"
                            }
                        }
                        if let Some(free_text) = free_text {
                            span { class: "torrents__free",
                                "Free: "
                                b { "{free_text}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The action header: the selection-dependent controls on the left and the
/// search field with the Settings button on the right (FR-060 - FR-062).
#[component]
fn ActionHeader() -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let navigator = use_navigator();
    let mut more_open = use_signal(|| false);
    let mut labels_open = use_signal(|| false);
    let mut new_label = use_signal(String::new);
    let mut search_text = use_signal(String::new);
    let mut debounce = use_signal(|| 0_u64);

    let ids = state.selection.read().ordered();
    let has_selection = !ids.is_empty();
    let labels = state.labels();

    rsx! {
        div { class: "torrents__actionbar",
            div { class: "toolbar-group",
                button {
                    class: "btn btn--start",
                    disabled: !has_selection,
                    onclick: {
                        let commands = commands.clone();
                        let ids = ids.clone();
                        move |_| {
                            commands.send(Command::TorrentAction {
                                action: TorrentAction::Start,
                                ids: ids.clone(),
                            });
                        }
                    },
                    "Start"
                }
                button {
                    class: "btn btn--stop",
                    disabled: !has_selection,
                    onclick: {
                        let commands = commands.clone();
                        let ids = ids.clone();
                        move |_| {
                            commands.send(Command::TorrentAction {
                                action: TorrentAction::Stop,
                                ids: ids.clone(),
                            });
                        }
                    },
                    "Pause"
                }
            }
            div { class: "toolbar-sep" }
            // Pause All and Resume All ignore the selection entirely (FR-062).
            div { class: "toolbar-group",
                button {
                    class: "menu-button",
                    "aria-expanded": "{more_open}",
                    onclick: move |_| more_open.set(!more_open()),
                    "More ▾"
                }
                if more_open() {
                    div { class: "menu",
                        button {
                            class: "menu__item",
                            onclick: {
                                let commands = commands.clone();
                                move |_| {
                                    more_open.set(false);
                                    commands.send(Command::TorrentAction {
                                        action: TorrentAction::Stop,
                                        ids: Vec::new(),
                                    });
                                }
                            },
                            "Pause All"
                        }
                        button {
                            class: "menu__item",
                            onclick: {
                                let commands = commands.clone();
                                move |_| {
                                    more_open.set(false);
                                    commands.send(Command::TorrentAction {
                                        action: TorrentAction::Start,
                                        ids: Vec::new(),
                                    });
                                }
                            },
                            "Resume All"
                        }
                    }
                }
            }
            div { class: "toolbar-group",
                button {
                    class: "menu-button",
                    disabled: !has_selection,
                    "aria-expanded": "{labels_open}",
                    onclick: move |_| labels_open.set(!labels_open()),
                    "Labels ▾"
                }
                if labels_open() {
                    div { class: "menu",
                        for label in labels.iter().cloned() {
                            button {
                                key: "{label}",
                                class: "menu__item",
                                onclick: {
                                    let commands = commands.clone();
                                    let label = label.clone();
                                    let ids = ids.clone();
                                    move |_| {
                                        labels_open.set(false);
                                        commands.send(Command::TorrentAction {
                                            action: TorrentAction::SetLabel {
                                                label: Some(label.clone()),
                                            },
                                            ids: ids.clone(),
                                        });
                                    }
                                },
                                "{label}"
                            }
                        }
                        div { class: "menu__separator" }
                        div { class: "menu__label", "New label" }
                        input {
                            class: "field__input",
                            r#type: "text",
                            placeholder: "Label name",
                            value: "{new_label}",
                            oninput: move |evt| new_label.set(evt.value()),
                        }
                        button {
                            class: "menu__item",
                            onclick: {
                                let commands = commands.clone();
                                let ids = ids.clone();
                                move |_| {
                                    let label = new_label().trim().to_string();
                                    labels_open.set(false);
                                    commands.send(Command::TorrentAction {
                                        action: TorrentAction::SetLabel {
                                            label: if label.is_empty() { None } else { Some(label.clone()) },
                                        },
                                        ids: ids.clone(),
                                    });
                                }
                            },
                            "Apply label"
                        }
                        button {
                            class: "menu__item",
                            onclick: {
                                let commands = commands.clone();
                                let ids = ids.clone();
                                move |_| {
                                    labels_open.set(false);
                                    commands.send(Command::TorrentAction {
                                        action: TorrentAction::SetLabel { label: None },
                                        ids: ids.clone(),
                                    });
                                }
                            },
                            "Clear"
                        }
                    }
                }
            }
            div { class: "torrents__actionbar-spacer" }
            div { class: "search",
                input {
                    class: "search__input",
                    r#type: "text",
                    placeholder: "Search torrents…",
                    value: "{search_text}",
                    oninput: move |evt| {
                        // Filtering is debounced 150 ms so typing never re-sorts
                        // the list on every keystroke (FR-048).
                        let value = evt.value();
                        search_text.set(value.clone());
                        let generation = debounce.peek().wrapping_add(1);
                        debounce.set(generation);
                        spawn(async move {
                            tokio::time::sleep(SEARCH_DEBOUNCE).await;
                            if *debounce.peek() == generation {
                                state.set_search(value);
                            }
                        });
                    },
                }
                if !search_text.read().is_empty() {
                    button {
                        class: "search__clear",
                        title: "Clear search",
                        onclick: move |_| {
                            search_text.set(String::new());
                            let generation = debounce.peek().wrapping_add(1);
                            debounce.set(generation);
                            state.set_search("");
                        },
                        "×"
                    }
                }
            }
            button {
                class: "btn btn--ghost",
                title: "Search the configured trackers",
                onclick: move |_| state.search_open.set(true),
                "Search trackers"
            }
            button {
                class: "btn btn--ghost",
                title: "Manage trackers",
                onclick: move |_| {
                    navigator.push(Route::Indexers {});
                },
                "Indexers"
            }
            button {
                class: "btn btn--ghost",
                onclick: move |_| state.settings_open.set(true),
                "Settings"
            }
        }
    }
}
