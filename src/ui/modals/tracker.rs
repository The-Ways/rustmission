//! The tracker removal confirmation (FR-096).

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentId};

/// Ask before dropping an announce URL from a torrent.
#[component]
pub fn TrackerRemoveDialog(id: TorrentId, url: String) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let shown = url.clone();
    let target = id.clone();

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Remove Tracker" }
                div { class: "modal__body",
                    p { "This removes the following announce URL from the torrent:" }
                    p { class: "mono truncate", title: "{shown}", "{shown}" }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--danger",
                        onclick: move |_| {
                            commands.send(Command::TrackerRemove {
                                id: target.clone(),
                                url: shown.clone(),
                            });
                            state.close_modal();
                        },
                        "Remove"
                    }
                }
            }
        }
    }
}
