//! Set Location: a path field plus the server's saved locations (FR-070).

use dioxus::prelude::*;

use crate::persist::settings::SavedLocation;
use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId};

/// The Set Location modal.
#[component]
pub fn LocationDialog(ids: Vec<TorrentId>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let shared = state.shared_location().unwrap_or_default();
    let mut path = use_signal(|| shared);
    let mut error = use_signal(String::new);
    let saved: Vec<SavedLocation> = state
        .active_server
        .read()
        .as_ref()
        .and_then(|id| state.settings.read().server(id).cloned())
        .map(|profile| profile.saved_locations)
        .unwrap_or_default();

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Set Location" }
                div { class: "modal__body",
                    if !error.read().is_empty() {
                        div { class: "modal__error", "{error}" }
                    }
                    div { class: "field",
                        label { class: "field__label", r#for: "set-location-path", "Save path" }
                        input {
                            id: "set-location-path",
                            class: "field__input",
                            r#type: "text",
                            value: "{path}",
                            oninput: move |evt| path.set(evt.value()),
                        }
                    }
                    if !saved.is_empty() {
                        ul { class: "modal__list",
                            for location in saved.iter().cloned() {
                                li { key: "{location.path}",
                                    button {
                                        class: "menu__item",
                                        onclick: {
                                            let value = location.path.clone();
                                            move |_| path.set(value.clone())
                                        },
                                        "{location.path}"
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        onclick: {
                            let ids = ids.clone();
                            move |_| {
                                let target = path().trim().to_string();
                                if target.is_empty() {
                                    error.set("Choose a folder for the torrent data.".to_string());
                                    return;
                                }
                                commands.send(Command::TorrentAction {
                                    action: TorrentAction::SetLocation { location: target.clone() },
                                    ids: ids.clone(),
                                });
                                state.close_modal();
                            }
                        },
                        "Move"
                    }
                }
            }
        }
    }
}
