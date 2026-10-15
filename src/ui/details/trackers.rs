//! The Trackers tab: the announce list with add, edit, and remove (FR-095, FR-096).

use dioxus::prelude::*;

use crate::format;
use crate::state::{AppState, Modal};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, DetailsPayload, NoticeKind, TorrentId, Tracker};

/// The Trackers view of the open torrent.
#[component]
pub fn TrackersTab() -> Element {
    let state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    let trackers: Vec<Tracker> = match state.details.read().current() {
        Some(DetailsPayload::Trackers(trackers)) => trackers.clone(),
        _ => Vec::new(),
    };
    let torrent = state.details.read().open.clone();

    let mut adding = use_signal(String::new);
    // The URL being edited and its draft text, keyed by the announce URL.
    let editing = use_signal(|| None::<(String, String)>);

    let has_rows = !trackers.is_empty();
    let draft = adding();
    let can_add = !draft.trim().is_empty() && torrent.is_some();

    rsx! {
        div { class: "trackers",
            div { class: "trackers__toolbar",
                input {
                    class: "field__input trackers__add",
                    r#type: "text",
                    placeholder: "Add tracker URL",
                    value: "{draft}",
                    oninput: move |evt| adding.set(evt.value()),
                    onkeydown: {
                        let commands = commands.clone();
                        let torrent = torrent.clone();
                        move |evt| {
                            if evt.key() != Key::Enter {
                                return;
                            }
                            let url = adding().trim().to_string();
                            if url.is_empty() {
                                return;
                            }
                            if let Some(id) = torrent.clone() {
                                commands.send(Command::TrackerAdd { id, url });
                                adding.set(String::new());
                            }
                        }
                    }
                }
                button {
                    class: "btn btn--primary",
                    disabled: !can_add,
                    onclick: {
                        let commands = commands.clone();
                        let torrent = torrent.clone();
                        move |_| {
                            let url = adding().trim().to_string();
                            if url.is_empty() {
                                return;
                            }
                            if let Some(id) = torrent.clone() {
                                commands.send(Command::TrackerAdd { id, url });
                                adding.set(String::new());
                            }
                        }
                    },
                    "Add tracker"
                }
            }
            div { class: "dtable", style: "--dtable-cols: minmax(0, 1fr) 190px 48px 62px 62px 62px 74px 118px 118px minmax(0, 1fr) 110px",
                div { class: "dtable__head",
                    for label in [
                        "URL",
                        "Status",
                        "Tier",
                        "Peers",
                        "Seeds",
                        "Leeches",
                        "Downloaded",
                        "Last Announce",
                        "Next Announce",
                        "Message",
                        "Actions",
                    ] {
                        span { key: "{label}", class: "dtable__cell", "{label}" }
                    }
                }
                if !has_rows {
                    div { class: "dtable__empty", "No trackers are configured for this torrent." }
                }
                for tracker in trackers {
                    TrackerRow {
                        key: "{tracker.url}",
                        tracker,
                        torrent: torrent.clone(),
                        editing,
                    }
                }
            }
        }
    }
}

/// One announce URL, with its inline editor.
#[component]
fn TrackerRow(
    tracker: Tracker,
    torrent: Option<TorrentId>,
    mut editing: Signal<Option<(String, String)>>,
) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    let url = tracker.url.clone();
    let draft = editing
        .read()
        .as_ref()
        .filter(|(editing_url, _)| *editing_url == url)
        .map(|(_, draft)| draft.clone());

    let status = tracker.status.clone();
    let status_class = status_class(&status);
    let tier = optional(tracker.tier.map(|value| value.to_string()));
    let peers = optional(tracker.peers.map(|value| value.to_string()));
    let seeds = optional(tracker.seeds.map(|value| value.to_string()));
    let leeches = optional(tracker.leeches.map(|value| value.to_string()));
    let downloaded = optional(tracker.downloaded.map(|value| value.to_string()));
    let last_announce = optional(tracker.last_announce.map(format::format_date_local));
    let next_announce = optional(tracker.next_announce.map(format::format_date_local));
    let message = optional(tracker.message.clone().filter(|text| !text.is_empty()));
    let editing_url = url.clone();

    rsx! {
        div { class: "dtable__row trackers__row",
            if let Some(draft) = draft {
                div { class: "dtable__cell",
                    input {
                        class: "field__input",
                        r#type: "text",
                        value: "{draft}",
                        oninput: move |evt| editing.set(Some((editing_url.clone(), evt.value()))),
                    }
                }
            } else {
                div { class: "dtable__cell truncate", title: "{url}", "{url}" }
            }
            div { class: "dtable__cell truncate", title: "{status}",
                span { class: "{status_class}", "{status}" }
            }
            div { class: "dtable__cell dtable__cell--num", "{tier}" }
            div { class: "dtable__cell dtable__cell--num", "{peers}" }
            div { class: "dtable__cell dtable__cell--num", "{seeds}" }
            div { class: "dtable__cell dtable__cell--num", "{leeches}" }
            div { class: "dtable__cell dtable__cell--num", "{downloaded}" }
            div { class: "dtable__cell", "{last_announce}" }
            div { class: "dtable__cell", "{next_announce}" }
            div { class: "dtable__cell truncate", title: "{message}", "{message}" }
            div { class: "dtable__cell dtable__cell--end",
                if editing.read().as_ref().is_some_and(|(editing_url, _)| *editing_url == url) {
                    button {
                        class: "btn btn--small btn--primary",
                        onclick: {
                            let commands = commands.clone();
                            let torrent = torrent.clone();
                            let url = url.clone();
                            move |_| {
                                let new_url = editing
                                    .read()
                                    .as_ref()
                                    .map(|(_, draft)| draft.trim().to_string())
                                    .unwrap_or_default();
                                if new_url.is_empty() {
                                    return;
                                }
                                if let Some(id) = torrent.clone() {
                                    commands.send(Command::TrackerEdit {
                                        id,
                                        url: url.clone(),
                                        new_url,
                                    });
                                }
                                editing.set(None);
                            }
                        },
                        "Save"
                    }
                    button {
                        class: "btn btn--small btn--ghost",
                        onclick: move |_| editing.set(None),
                        "Cancel"
                    }
                } else {
                    button {
                        class: "btn btn--small",
                        onclick: {
                            let url = url.clone();
                            move |_| editing.set(Some((url.clone(), url.clone())))
                        },
                        "Edit"
                    }
                    button {
                        class: "btn btn--small btn--danger",
                        onclick: {
                            let url = url.clone();
                            move |_| match torrent.clone() {
                                Some(id) => state.open_modal(Modal::TrackerRemove {
                                    id,
                                    url: url.clone(),
                                }),
                                None => state.notify(
                                    NoticeKind::Warning,
                                    "Nothing to remove",
                                    "No torrent is open.".to_string(),
                                ),
                            }
                        },
                        "Remove"
                    }
                }
            }
        }
    }
}

/// A blank cell for a value the daemon did not report.
fn optional(value: Option<String>) -> String {
    value.unwrap_or_default()
}

/// "Success" is the only result the daemon reports for a working tracker.
fn status_class(status: &str) -> &'static str {
    let lower = status.to_lowercase();
    if lower.is_empty() {
        "trackers__status"
    } else if lower.contains("success") {
        "trackers__status trackers__status--working"
    } else {
        "trackers__status trackers__status--error"
    }
}
