//! Set Label: known labels plus a free-text field (FR-073).

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId};

/// The Set Label modal.
#[component]
pub fn LabelDialog(ids: Vec<TorrentId>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let shared = state.shared_label().unwrap_or_default();
    let mut label = use_signal(|| shared);
    let known = state.labels();

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Set Label" }
                div { class: "modal__body",
                    if !known.is_empty() {
                        ul { class: "modal__list",
                            for known_label in known.iter().cloned() {
                                li { key: "{known_label}",
                                    button {
                                        class: "menu__item",
                                        onclick: {
                                            let value = known_label.clone();
                                            move |_| label.set(value.clone())
                                        },
                                        "{known_label}"
                                    }
                                }
                            }
                        }
                    }
                    div { class: "field",
                        label { class: "field__label", r#for: "set-label-name", "Label" }
                        input {
                            id: "set-label-name",
                            class: "field__input",
                            r#type: "text",
                            placeholder: "Leave blank to clear",
                            value: "{label}",
                            oninput: move |evt| label.set(evt.value()),
                        }
                        p { class: "field__hint", "An empty label removes every label from the selection." }
                    }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        onclick: {
                            let ids = ids.clone();
                            move |_| {
                                let trimmed = label().trim().to_string();
                                commands.send(Command::TorrentAction {
                                    action: TorrentAction::SetLabel {
                                        label: if trimmed.is_empty() { None } else { Some(trimmed.clone()) },
                                    },
                                    ids: ids.clone(),
                                });
                                state.close_modal();
                            }
                        },
                        "Apply"
                    }
                }
            }
        }
    }
}
