//! The Advanced Settings tab (T080, FR-109, FR-110).
//!
//! The watch folder is global; the default upload options, label colors, and
//! saved locations belong to the active server. Every control writes straight
//! through to the settings document; there is no Save button (ui-contract.md
//! §9).

use std::path::Path;

use dioxus::prelude::*;

use crate::format;
use crate::persist::settings::{SavedLocation, ServerProfile, Settings, SettingsStore};
use crate::platform;
use crate::state::{persist, save_location, AppState};

/// The icon names a saved location may carry (settings-schema.md §3).
const LOCATION_ICONS: [(&str, &str); 5] = [
    ("folder", "Folder"),
    ("download", "Download"),
    ("film", "Film"),
    ("music", "Music"),
    ("server", "Server"),
];

/// The friendly name of a saved-location icon.
fn icon_name(icon: &str) -> &str {
    LOCATION_ICONS
        .iter()
        .find(|(key, _)| *key == icon)
        .map(|(_, name)| *name)
        .unwrap_or(icon)
}

/// Apply one change and save it (FR-104); text saves are debounced by the
/// store.
fn change(state: &mut AppState, store: &SettingsStore, edit: impl FnOnce(&mut Settings)) {
    let mut settings = state.settings.read().clone();
    edit(&mut settings);
    persist(state, store, settings);
}

/// Apply one change to a server profile.
fn change_server(
    state: &mut AppState,
    store: &SettingsStore,
    id: &str,
    edit: impl FnOnce(&mut ServerProfile),
) {
    let mut settings = state.settings.read().clone();
    let Some(profile) = settings.server_mut(id) else {
        return;
    };
    edit(profile);
    persist(state, store, settings);
}

/// Parse a KB/s or peer field; a blank or zero field means "no limit", the
/// same rule the add dialog uses.
fn parse_limit(value: &str) -> Option<u32> {
    match value.trim() {
        "" => None,
        trimmed => trimmed.parse::<u32>().ok().filter(|number| *number > 0),
    }
}

/// The text a limit field shows for a stored value.
fn limit_text(value: Option<u32>) -> String {
    value.map(|number| number.to_string()).unwrap_or_default()
}

/// One labelled settings row, like the General tab's.
#[component]
fn Row(label: String, #[props(default)] hint: Option<String>, children: Element) -> Element {
    rsx! {
        div { class: "settings__row",
            div { class: "settings__row-label",
                "{label}"
                if let Some(hint) = hint {
                    div { class: "settings__row-hint", "{hint}" }
                }
            }
            div { class: "settings__row-control", {children} }
        }
    }
}

/// The Advanced tab: watch folder, default upload options, label colors, and
/// saved locations (FR-109, FR-110).
#[component]
pub fn AdvancedTab() -> Element {
    let mut state = use_context::<AppState>();
    let store = use_context::<SettingsStore>();

    let settings = state.settings.read().clone();
    let profile: Option<ServerProfile> = state
        .active_server
        .read()
        .as_ref()
        .and_then(|id| settings.server(id).cloned());
    let profile_id = profile.as_ref().map(|profile| profile.id.clone());
    let has_server = profile_id.is_some();
    let known_labels = state.labels();

    let watch_directory = settings.watch_directory.clone();
    let defaults = profile
        .as_ref()
        .map(|profile| profile.default_upload_options.clone())
        .unwrap_or_default();
    let defaults_enabled = profile
        .as_ref()
        .map(|profile| profile.default_upload_options_enabled)
        .unwrap_or(false);
    let saved_locations = profile
        .as_ref()
        .map(|profile| profile.saved_locations.clone())
        .unwrap_or_default();
    let label_colors = profile
        .as_ref()
        .map(|profile| profile.label_colors.clone())
        .unwrap_or_default();

    // The stored choice may have left its list (a saved location was removed,
    // a label disappeared); keep it selectable so the picker never silently
    // drops it.
    let location_value = defaults.location.clone().unwrap_or_default();
    let label_value = defaults.label.clone().unwrap_or_default();
    let mut location_options = saved_locations.clone();
    if !location_value.is_empty()
        && !location_options
            .iter()
            .any(|location| location.path == location_value)
    {
        location_options.push(SavedLocation {
            path: location_value.clone(),
            icon: "folder".to_string(),
        });
    }
    let mut label_options = known_labels.clone();
    if !label_value.is_empty() && !label_options.iter().any(|name| name == &label_value) {
        label_options.push(label_value.clone());
    }

    // The number fields keep local drafts so a typed "0" is not rewritten
    // while it is being typed; pickers and toggles bind to the settings.
    let mut download_limit = use_signal(|| limit_text(defaults.download_limit_kbps));
    let mut upload_limit = use_signal(|| limit_text(defaults.upload_limit_kbps));
    let mut peer_limit = use_signal(|| limit_text(defaults.peer_limit));
    let mut adding_location = use_signal(|| false);
    let mut new_location_path = use_signal(String::new);
    let mut new_location_icon = use_signal(|| "folder".to_string());
    let mut editing_label = use_signal(|| None::<String>);

    let label_rows: Vec<Element> = known_labels
        .iter()
        .map(|label| {
            let hue = label_colors
                .get(label)
                .copied()
                .unwrap_or_else(|| format::stable_hue(label));
            let overridden = label_colors.contains_key(label);
            let editing = editing_label.read().as_deref() == Some(label.as_str());
            let label = label.clone();
            rsx! {
                div { key: "{label}", class: "settings__row",
                    div { class: "settings__row-label",
                        span {
                            class: "ttable__label-chip",
                            style: "--chip-hue: {hue}",
                            "{label}"
                        }
                    }
                    div { class: "settings__row-control",
                        button {
                            class: "btn btn--small btn--ghost",
                            onclick: {
                                let label = label.clone();
                                move |_| {
                                    if editing_label.read().as_deref() == Some(label.as_str()) {
                                        editing_label.set(None);
                                    } else {
                                        editing_label.set(Some(label.clone()));
                                    }
                                }
                            },
                            "Change"
                        }
                        button {
                            class: "btn btn--small btn--ghost",
                            disabled: !overridden,
                            title: "Use the automatic color",
                            onclick: {
                                let store = store.clone();
                                let id = profile_id.clone();
                                let label = label.clone();
                                move |_| {
                                    let Some(id) = id.as_deref() else {
                                        return;
                                    };
                                    change_server(&mut state, &store, id, |profile| {
                                        profile.label_colors.remove(&label);
                                    });
                                }
                            },
                            "Reset"
                        }
                        if editing {
                            input {
                                r#type: "range",
                                min: "0",
                                max: "359",
                                value: "{hue}",
                                title: "Hue {hue}",
                                style: "width: 140px; accent-color: hsl({hue} var(--chip-sat) var(--chip-bg-lightness));",
                                oninput: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    let label = label.clone();
                                    move |evt| {
                                        let Some(id) = id.as_deref() else {
                                            return;
                                        };
                                        let hue = evt.value().parse::<u16>().unwrap_or(0).min(359);
                                        change_server(&mut state, &store, id, |profile| {
                                            profile.label_colors.insert(label.clone(), hue);
                                        });
                                    }
                                },
                            }
                            span {
                                style: "min-width: 34px; text-align: right; font-size: var(--fs-meta); color: var(--fg-subtle); font-variant-numeric: tabular-nums;",
                                "{hue}°"
                            }
                        }
                    }
                }
            }
        })
        .collect();

    let location_rows: Vec<Element> = saved_locations
        .iter()
        .map(|saved| {
            let path = saved.path.clone();
            rsx! {
                div { key: "{path}", class: "settings__row",
                    div { class: "settings__row-label",
                        div { title: "{path}", "{path}" }
                        div { class: "settings__row-hint", "{icon_name(&saved.icon)}" }
                    }
                    div { class: "settings__row-control",
                        button {
                            class: "btn btn--small btn--ghost",
                            title: "Remove saved location",
                            onclick: {
                                let store = store.clone();
                                let id = profile_id.clone();
                                let path = path.clone();
                                move |_| {
                                    let Some(id) = id.as_deref() else {
                                        return;
                                    };
                                    change_server(&mut state, &store, id, |profile| {
                                        profile
                                            .saved_locations
                                            .retain(|location| location.path != path);
                                    });
                                }
                            },
                            "Remove"
                        }
                    }
                }
            }
        })
        .collect();

    rsx! {
        div { class: "settings__panel",
            div { class: "settings__group",
                div { class: "settings__group-title", "Watch Folder" }
                Row {
                    label: "Folder",
                    hint: "Watch a folder for new .torrent files. Leave this empty to disable automatic torrent uploads.",
                    input {
                        class: "field__input",
                        style: "width: 260px",
                        r#type: "text",
                        placeholder: "Disabled",
                        value: "{watch_directory}",
                        oninput: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |settings| {
                                settings.watch_directory = evt.value()
                            })
                        },
                    }
                    button {
                        class: "btn btn--small btn--ghost",
                        onclick: {
                            let store = store.clone();
                            move |_| {
                                let current = state.settings.read().watch_directory.clone();
                                let start =
                                    (!current.trim().is_empty()).then_some(Path::new(&current));
                                if let Some(path) = platform::files::pick_folder(start) {
                                    change(&mut state, &store, |settings| {
                                        settings.watch_directory = path.display().to_string()
                                    });
                                }
                            }
                        },
                        "Browse"
                    }
                    button {
                        class: "btn btn--small btn--ghost",
                        disabled: watch_directory.is_empty(),
                        onclick: {
                            let store = store.clone();
                            move |_| change(&mut state, &store, |settings| {
                                settings.watch_directory = String::new()
                            })
                        },
                        "Clear"
                    }
                }
            }

            div { class: "settings__group",
                div { class: "settings__group-title", "Default Upload Options" }
                if let Some(profile_id) = profile_id.clone() {
                    Row {
                        label: "Use default upload options",
                        hint: "Choose initial values for the Add Torrent dialog. They are also used when a torrent is uploaded without prompting.",
                        input {
                            r#type: "checkbox",
                            checked: defaults_enabled,
                            onchange: {
                                let store = store.clone();
                                let id = profile_id.clone();
                                move |evt| {
                                    let on = evt.checked();
                                    change_server(&mut state, &store, &id, |profile| {
                                        profile.default_upload_options_enabled = on
                                    })
                                }
                            },
                        }
                    }
                    if defaults_enabled {
                        Row {
                            label: "Save location",
                            select {
                                class: "field__input",
                                style: "width: 260px",
                                value: "{location_value}",
                                onchange: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let value = evt.value().trim().to_string();
                                        let value = (!value.is_empty()).then_some(value);
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.location = value
                                        })
                                    }
                                },
                                option { value: "", "Default location" }
                                for saved in location_options.iter().cloned() {
                                    option {
                                        key: "{saved.path}",
                                        value: "{saved.path}",
                                        selected: location_value == saved.path,
                                        "{saved.path}"
                                    }
                                }
                            }
                        }
                        Row {
                            label: "Label",
                            select {
                                class: "field__input",
                                style: "width: 200px",
                                value: "{label_value}",
                                onchange: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let value = evt.value().trim().to_string();
                                        let value = (!value.is_empty()).then_some(value);
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.label = value
                                        })
                                    }
                                },
                                option { value: "", "None" }
                                for name in label_options.iter().cloned() {
                                    option {
                                        key: "{name}",
                                        value: "{name}",
                                        selected: label_value == name,
                                        "{name}"
                                    }
                                }
                            }
                        }
                        Row {
                            label: "Start torrent",
                            input {
                                r#type: "checkbox",
                                checked: defaults.start_torrent,
                                onchange: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let on = evt.checked();
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.start_torrent = on
                                        })
                                    }
                                },
                            }
                        }
                        Row {
                            label: "Sequential download",
                            input {
                                r#type: "checkbox",
                                checked: defaults.sequential,
                                onchange: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let on = evt.checked();
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.sequential = on
                                        })
                                    }
                                },
                            }
                        }
                        Row {
                            label: "Download limit (KB/s)",
                            input {
                                class: "field__input",
                                style: "width: 120px",
                                r#type: "number",
                                min: "0",
                                value: "{download_limit}",
                                oninput: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let value = evt.value();
                                        download_limit.set(value.clone());
                                        let limit = parse_limit(&value);
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.download_limit_kbps =
                                                limit
                                        });
                                    }
                                },
                            }
                        }
                        Row {
                            label: "Upload limit (KB/s)",
                            input {
                                class: "field__input",
                                style: "width: 120px",
                                r#type: "number",
                                min: "0",
                                value: "{upload_limit}",
                                oninput: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let value = evt.value();
                                        upload_limit.set(value.clone());
                                        let limit = parse_limit(&value);
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.upload_limit_kbps = limit
                                        });
                                    }
                                },
                            }
                        }
                        Row {
                            label: "Peer limit",
                            input {
                                class: "field__input",
                                style: "width: 120px",
                                r#type: "number",
                                min: "0",
                                value: "{peer_limit}",
                                oninput: {
                                    let store = store.clone();
                                    let id = profile_id.clone();
                                    move |evt| {
                                        let value = evt.value();
                                        peer_limit.set(value.clone());
                                        let limit = parse_limit(&value);
                                        change_server(&mut state, &store, &id, |profile| {
                                            profile.default_upload_options.peer_limit = limit
                                        });
                                    }
                                },
                            }
                        }
                    }
                } else {
                    div {
                        class: "settings__empty",
                        "Connect to a server to set default upload options."
                    }
                }
            }

            div { class: "settings__group",
                div { class: "settings__group-title", "Label Colors" }
                if !has_server {
                    div {
                        class: "settings__empty",
                        "Connect to a server to manage label colors."
                    }
                } else {
                    div { class: "settings__row",
                        div {
                            class: "settings__row-hint",
                            "Override colors for each label. By default, label colors are chosen automatically."
                        }
                    }
                    if known_labels.is_empty() {
                        div { class: "settings__empty", "No labels found for this server yet." }
                    } else {
                        div { {label_rows.into_iter()} }
                    }
                }
            }

            div { class: "settings__group",
                div { class: "settings__group-title", "Saved Locations" }
                if let Some(profile_id) = profile_id.clone() {
                    div { class: "settings__row",
                        div {
                            class: "settings__row-hint",
                            "Save reusable upload locations. These locations appear in the upload modal for this server."
                        }
                    }
                    if saved_locations.is_empty() && !adding_location() {
                        div {
                            class: "settings__empty",
                            "No saved locations configured for this server yet."
                        }
                    }
                    if !saved_locations.is_empty() {
                        div { {location_rows.into_iter()} }
                    }
                    if adding_location() {
                        div { class: "settings__row",
                            div { class: "settings__row-label",
                                "New location"
                                div { class: "settings__row-hint", "The folder and the icon it appears with." }
                            }
                            div { class: "settings__row-control",
                                input {
                                    class: "field__input",
                                    style: "width: 240px",
                                    r#type: "text",
                                    placeholder: "Folder path",
                                    value: "{new_location_path}",
                                    oninput: move |evt| new_location_path.set(evt.value()),
                                }
                                select {
                                    class: "field__input",
                                    style: "width: 120px",
                                    value: "{new_location_icon}",
                                    onchange: move |evt| new_location_icon.set(evt.value()),
                                    for (key, name) in LOCATION_ICONS.iter().copied() {
                                        option {
                                            key: "{key}",
                                            value: "{key}",
                                            selected: new_location_icon() == key,
                                            "{name}"
                                        }
                                    }
                                }
                                button {
                                    class: "btn btn--small btn--primary",
                                    disabled: new_location_path().trim().is_empty(),
                                    onclick: {
                                        let store = store.clone();
                                        let id = profile_id.clone();
                                        move |_| {
                                            let path = new_location_path().trim().to_string();
                                            if path.is_empty() {
                                                return;
                                            }
                                            save_location(
                                                &store,
                                                &mut state,
                                                &id,
                                                &path,
                                                &new_location_icon(),
                                            );
                                            new_location_path.set(String::new());
                                            new_location_icon.set("folder".to_string());
                                            adding_location.set(false);
                                        }
                                    },
                                    "Save"
                                }
                                button {
                                    class: "btn btn--small btn--ghost",
                                    onclick: move |_| adding_location.set(false),
                                    "Cancel"
                                }
                            }
                        }
                    } else {
                        div { class: "settings__row",
                            div { class: "settings__row-label" }
                            div { class: "settings__row-control",
                                button {
                                    class: "btn btn--small",
                                    onclick: move |_| adding_location.set(true),
                                    "Add saved location"
                                }
                            }
                        }
                    }
                } else {
                    div {
                        class: "settings__empty",
                        "Connect to a server to manage its saved locations."
                    }
                }
            }
        }
    }
}
