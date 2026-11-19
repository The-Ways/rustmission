//! The add-torrent dialog (T062, FR-076, FR-141).
//!
//! The dialog shows what was parsed, then lets the user narrow the upload
//! before anything reaches the daemon. It deliberately offers no rename, no
//! skip-hash-check, and no first/last-piece priority (FR-141).

use dioxus::prelude::*;

use crate::domain::magnet::parse_magnet;
use crate::domain::metainfo::{decode_metainfo_base64, parse_torrent_bytes, MetainfoView};
use crate::domain::tree::{file_tree, FileTreeRow};
use crate::format;
use crate::persist::settings::{SavedLocation, ServerProfile};
use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentSource, UploadOptions};

/// The Add Torrent dialog.
#[component]
pub fn AddDialog(source: Option<TorrentSource>, advanced: bool) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<crate::persist::settings::SettingsStore>();

    let profile: Option<ServerProfile> = state
        .active_server
        .read()
        .as_ref()
        .and_then(|id| state.settings.read().server(id).cloned());
    let saved_locations: Vec<SavedLocation> = profile
        .as_ref()
        .map(|profile| profile.saved_locations.clone())
        .unwrap_or_default();
    let known_labels = state.labels();

    // Parsing never touches the network: a magnet carries only what the link
    // itself said, a file is read and decoded here (FR-075).
    let parsed: Result<MetainfoView, String> = match source.as_ref() {
        Some(TorrentSource::Magnet(link)) => parse_magnet(link),
        Some(TorrentSource::Url(_)) => Err(String::new()),
        Some(TorrentSource::File {
            metainfo_base64, ..
        }) => match decode_metainfo_base64(metainfo_base64) {
            Ok(bytes) => parse_torrent_bytes(&bytes),
            Err(error) => Err(error),
        },
        None => Err(String::new()),
    };
    let view = parsed.as_ref().ok().cloned();
    let parse_error = parsed.as_ref().err().cloned().unwrap_or_default();

    let rows: Vec<FileTreeRow> = view
        .as_ref()
        .map(|view| file_tree(&view.files))
        .unwrap_or_default();
    let leaf_count = view.as_ref().map(|view| view.files.len()).unwrap_or(0);

    let wanted = use_signal(|| vec![true; leaf_count]);
    let mut location = use_signal(String::new);
    let mut label = use_signal(String::new);
    let mut start_torrent = use_signal(|| true);
    let mut sequential = use_signal(|| false);
    let mut download_limit = use_signal(String::new);
    let mut upload_limit = use_signal(String::new);
    let mut peer_limit = use_signal(String::new);
    let mut saving_location = use_signal(|| false);
    let mut new_location_path = use_signal(String::new);
    let mut new_location_icon = use_signal(String::new);
    let mut error = use_signal(String::new);

    let close = move |_| state.close_modal();
    let title = if advanced {
        "Add Torrent (Advanced)"
    } else {
        "Add Torrent"
    };
    let source_text = match source.as_ref() {
        Some(TorrentSource::Magnet(link)) => link.clone(),
        Some(TorrentSource::Url(url)) => url.clone(),
        Some(TorrentSource::File { path, .. }) => path.display().to_string(),
        None => String::new(),
    };
    let summary_name = view
        .as_ref()
        .map(|view| {
            if view.display_name.is_empty() {
                "(no name in the link)".to_string()
            } else {
                view.display_name.clone()
            }
        })
        .unwrap_or_default();
    let summary_hash = view
        .as_ref()
        .map(|view| view.info_hash.clone())
        .unwrap_or_default();
    let summary_size = view.as_ref().map(|view| view.total_size).unwrap_or(0);
    let announce: Vec<String> = view
        .as_ref()
        .map(|view| view.announce_urls.clone())
        .unwrap_or_default();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal modal--wide",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "{title}" }
                div { class: "modal__body",
                    div { class: "add-dialog",
                        if !error.read().is_empty() {
                            div { class: "modal__error", "{error}" }
                        }
                        if !parse_error.is_empty() {
                            div { class: "modal__error", "{parse_error}" }
                        }
                        div { class: "add-dialog__source",
                            span { class: "add-dialog__source-name", "{summary_name}" }
                            if !summary_hash.is_empty() {
                                span { "{summary_hash}" }
                            }
                            if summary_size > 0 {
                                span { "{format::format_bytes(summary_size)}" }
                            }
                        }
                        if !source_text.is_empty() {
                            div { class: "field",
                                label { class: "field__label", "Source" }
                                input {
                                    class: "field__input",
                                    r#type: "text",
                                    readonly: true,
                                    value: "{source_text}",
                                }
                            }
                        }
                        if !announce.is_empty() {
                            div { class: "field",
                                label { class: "field__label", "Trackers" }
                                ul { class: "modal__list",
                                    for url in announce.iter().cloned() {
                                        li { key: "{url}", class: "add-dialog__tracker", "{url}" }
                                    }
                                }
                            }
                        }
                        // The file tree only exists once the metadata is known.
                        if !rows.is_empty() {
                            div { class: "field",
                                label { class: "field__label", "Files" }
                                div { class: "add-dialog__files",
                                    div { class: "filetree",
                                        for row in rows.iter().cloned() {
                                            {file_row(row.clone(), branch_indexes(&row, &rows), wanted)}
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "field",
                            label { class: "field__label", r#for: "add-location", "Save location" }
                            select {
                                id: "add-location",
                                class: "field__select",
                                value: "{location}",
                                onchange: move |evt| location.set(evt.value()),
                                option { value: "", "Default location" }
                                for saved in saved_locations.iter().cloned() {
                                    option { key: "{saved.path}", value: "{saved.path}", "{saved.path}" }
                                }
                            }
                            div { class: "field__row",
                                if saving_location() {
                                    input {
                                        class: "field__input",
                                        r#type: "text",
                                        placeholder: "Folder path",
                                        value: "{new_location_path}",
                                        oninput: move |evt| new_location_path.set(evt.value()),
                                    }
                                    input {
                                        class: "field__input",
                                        r#type: "text",
                                        placeholder: "Icon name",
                                        value: "{new_location_icon}",
                                        oninput: move |evt| new_location_icon.set(evt.value()),
                                    }
                                    button {
                                        class: "btn btn--small",
                                        onclick: {
                                            let profile = profile.clone();
                                            move |_| {
                                                let path = new_location_path().trim().to_string();
                                                if path.is_empty() {
                                                    error.set("Give the location a folder path.".to_string());
                                                    return;
                                                }
                                                let icon = new_location_icon().trim().to_string();
                                                let Some(profile) = profile.clone() else {
                                                    error.set("No server is selected.".to_string());
                                                    return;
                                                };
                                                crate::state::save_location(&store, &mut state, &profile.id, &path, &icon);
                                                location.set(path);
                                                saving_location.set(false);
                                            }
                                        },
                                        "Save"
                                    }
                                } else {
                                    button {
                                        class: "btn btn--small btn--ghost",
                                        onclick: move |_| saving_location.set(true),
                                        "Save current path as location…"
                                    }
                                }
                            }
                        }
                        div { class: "field",
                            label { class: "field__label", r#for: "add-label", "Label" }
                            select {
                                id: "add-label",
                                class: "field__select",
                                value: "{label}",
                                onchange: move |evt| label.set(evt.value()),
                                option { value: "", "None" }
                                for name in known_labels.iter().cloned() {
                                    option { key: "{name}", value: "{name}", "{name}" }
                                }
                            }
                        }
                        div { class: "add-dialog__advanced",
                            label { class: "modal__checkline",
                                input {
                                    r#type: "checkbox",
                                    checked: start_torrent(),
                                    onchange: move |evt| start_torrent.set(evt.checked()),
                                }
                                "Start torrent"
                            }
                            label { class: "modal__checkline",
                                input {
                                    r#type: "checkbox",
                                    checked: sequential(),
                                    onchange: move |evt| sequential.set(evt.checked()),
                                }
                                "Sequential download"
                            }
                            div { class: "field",
                                label { class: "field__label", "Download limit (KB/s)" }
                                input {
                                    class: "field__input",
                                    r#type: "number",
                                    min: "0",
                                    value: "{download_limit}",
                                    oninput: move |evt| download_limit.set(evt.value()),
                                }
                            }
                            div { class: "field",
                                label { class: "field__label", "Upload limit (KB/s)" }
                                input {
                                    class: "field__input",
                                    r#type: "number",
                                    min: "0",
                                    value: "{upload_limit}",
                                    oninput: move |evt| upload_limit.set(evt.value()),
                                }
                            }
                            div { class: "field",
                                label { class: "field__label", "Peer limit" }
                                input {
                                    class: "field__input",
                                    r#type: "number",
                                    min: "0",
                                    value: "{peer_limit}",
                                    oninput: move |evt| peer_limit.set(evt.value()),
                                }
                            }
                        }
                    }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        disabled: source.is_none(),
                        onclick: {
                            let source = source.clone();
                            let rows = rows.clone();
                            let commands = commands.clone();
                            move |_| {
                                let Some(source) = source.clone() else {
                                    return;
                                };
                                let flags = wanted.read().clone();
                                let unwanted: Vec<usize> = rows
                                    .iter()
                                    .filter_map(|row| row.index)
                                    .filter(|index| !flags.get(*index).copied().unwrap_or(true))
                                    .collect();
                                let options = UploadOptions {
                                    location: non_empty(location()),
                                    label: non_empty(label()),
                                    start_torrent: start_torrent(),
                                    sequential: sequential(),
                                    download_limit_kbps: parse_kbps(&download_limit()),
                                    upload_limit_kbps: parse_kbps(&upload_limit()),
                                    peer_limit: parse_kbps(&peer_limit()),
                                    unwanted_indexes: unwanted,
                                };
                                commands.send(Command::AddTorrent { source, options });
                                state.close_modal();
                            }
                        },
                        "Add"
                    }
                }
            }
        }
    }
}

/// Every leaf a row's checkbox governs: itself for a leaf, the whole branch for
/// a folder.
fn branch_indexes(row: &FileTreeRow, rows: &[FileTreeRow]) -> Vec<usize> {
    if let Some(index) = row.index {
        return vec![index];
    }
    let prefix = format!("{}/", row.path);
    let backslash = format!("{}\\", row.path);
    rows.iter()
        .filter_map(|candidate| {
            let index = candidate.index?;
            let under =
                candidate.path.starts_with(&prefix) || candidate.path.starts_with(&backslash);
            under.then_some(index)
        })
        .collect()
}

/// One tree row: a folder toggles its whole branch, a leaf toggles itself.
fn file_row(row: FileTreeRow, indexes: Vec<usize>, mut wanted: Signal<Vec<bool>>) -> Element {
    let checked = if indexes.is_empty() {
        row.wanted
    } else {
        let flags = wanted.read();
        indexes
            .iter()
            .all(|index| flags.get(*index).copied().unwrap_or(true))
    };
    let depth = row.depth;
    let name = row.name.clone();
    let size = format::format_bytes(row.size);
    let progress = format::format_percent(row.progress);
    rsx! {
        div {
            class: "filetree__row",
            style: "padding-left: {depth * 16}px",
            input {
                class: "filetree__select",
                r#type: "checkbox",
                checked: "{checked}",
                onchange: move |evt| {
                    let value = evt.checked();
                    let mut flags = wanted.write();
                    for index in &indexes {
                        if let Some(slot) = flags.get_mut(*index) {
                            *slot = value;
                        }
                    }
                },
            }
            span { class: "filetree__name", "{name}" }
            span { class: "filetree__progress", "{progress}" }
            span { class: "filetree__size", "{size}" }
        }
    }
}

/// A blank field means "leave it alone", so it never travels as an empty string.
fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Parse a KB/s field; a blank or unparsable field means "no limit".
fn parse_kbps(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    match trimmed.parse::<u32>() {
        Ok(0) => None,
        Ok(number) => Some(number),
        Err(_) => None,
    }
}
