//! The delete-with-data confirmation (FR-067, FR-068).

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId};

/// Ask before removing a torrent together with its local data.
#[component]
pub fn ConfirmDialog(ids: Vec<TorrentId>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let rows = state.selected_rows();
    let phrase = selection_phrase(&rows);

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Delete Torrent and Data" }
                div { class: "modal__body",
                    p { "This removes {phrase} from Transmission and deletes the downloaded data from disk." }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--danger",
                        onclick: {
                            let ids = ids.clone();
                            move |_| {
                                commands.send(Command::TorrentAction {
                                    action: TorrentAction::RemoveWithData,
                                    ids: ids.clone(),
                                });
                                state.close_modal();
                            }
                        },
                        "Delete"
                    }
                }
            }
        }
    }
}

/// "one torrent uses its display name in quotes, many use 'these N torrents'".
pub fn selection_phrase(rows: &[crate::transmission::types::TorrentRow]) -> String {
    match rows {
        [] => "these torrents".to_string(),
        [only] => format!("\"{}\"", only.display_name),
        many => format!("these {} torrents", many.len()),
    }
}
