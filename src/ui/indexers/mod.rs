//! The indexer manager: one page, reachable from the torrent page.
//!
//! The list shows what the browser holds - name, address, priority, whether a
//! key is stored - and the form in `form.rs` edits one indexer at a time. The
//! last test result is kept beside each row, because the question "does this
//! tracker accept my key" is answerable only by asking it.

pub mod form;

use dioxus::prelude::*;

use crate::app::IndexerCommands;
use crate::indexer::types::{Command as IndexerCommand, IndexerState};
use crate::persist::settings::{IndexerProfile, SettingsStore};
use crate::route::Route;
use crate::state::{persist, AppState};
use crate::ui::indexers::form::{Draft, IndexerForm};
use crate::ui::titlebar::TitleBar;

/// The indexer manager page.
#[component]
pub fn Indexers() -> Element {
    let mut state = use_context::<AppState>();
    let indexer_commands = use_context::<IndexerCommands>();
    let store = use_context::<SettingsStore>();
    let navigator = use_navigator();

    let mut editing = use_signal(|| None::<Draft>);
    let mut deleting = use_signal(|| None::<String>);

    // The list on this page comes from the settings document, but whether a key
    // is stored and what the last test said come from the worker, so the page
    // asks for a fresh report whenever it appears.
    let refresh = indexer_commands.0.clone();
    use_hook(move || {
        refresh.send(IndexerCommand::Refresh);
    });

    let profiles = state.settings.read().indexers.clone();
    let reported = state.indexers.read().clone();

    rsx! {
        div { class: "indexers",
            TitleBar {
                header { class: "indexers__header", "data-drag-region": "true",
                    h2 { class: "indexers__title", "Indexers" }
                    div { class: "indexers__actions",
                        button {
                            class: "btn btn--primary",
                            onclick: move |_| editing.set(Some(Draft::new())),
                            "Add indexer"
                        }
                        button {
                            class: "btn btn--ghost",
                            onclick: move |_| {
                                navigator.push(Route::Torrents {});
                            },
                            "Back"
                        }
                    }
                }
            }

            div { class: "indexers__body",
                if profiles.is_empty() {
                    div { class: "indexers__empty",
                        p { "No indexers are configured yet. Add one to search trackers." }
                        button {
                            class: "btn btn--primary",
                            onclick: move |_| editing.set(Some(Draft::new())),
                            "Add indexer"
                        }
                    }
                } else {
                    p { class: "indexers__hint",
                        "A Torznab tracker is a search source. Every torrent is downloaded by Transmission."
                    }
                    div { class: "indexers__list",
                        for profile in profiles.iter().cloned() {
                            IndexerRow {
                                key: "{profile.id}",
                                profile: profile.clone(),
                                state: reported.iter().find(|state| state.id == profile.id).cloned().unwrap_or_default(),
                                on_edit: move |profile: IndexerProfile| editing.set(Some(Draft::from_profile(&profile))),
                                on_delete: move |id: String| deleting.set(Some(id)),
                            }
                        }
                    }
                }
            }

            if let Some(draft) = editing.read().clone() {
                IndexerForm {
                    key: "{draft.id}",
                    draft,
                    on_done: move |_| editing.set(None),
                }
            }

            if let Some(id) = deleting.read().clone() {
                ConfirmRemove {
                    indexer_id: id,
                    on_cancel: move |_| deleting.set(None),
                    on_remove: move |id: String| {
                        let mut settings = state.settings.read().clone();
                        settings.indexers.retain(|indexer| indexer.id != id);
                        persist(&mut state, &store, settings);
                        indexer_commands
                            .0
                            .send(IndexerCommand::SetApiKey {
                                indexer_id: id,
                                api_key: None,
                            });
                        deleting.set(None);
                    },
                }
            }
        }
    }
}

/// One configured indexer.
#[component]
fn IndexerRow(
    profile: IndexerProfile,
    state: IndexerState,
    on_edit: EventHandler<IndexerProfile>,
    on_delete: EventHandler<String>,
) -> Element {
    let mut app = use_context::<AppState>();
    let indexer_commands = use_context::<IndexerCommands>();
    let store = use_context::<SettingsStore>();

    let id = profile.id.clone();
    let enabled = profile.enabled;
    let name = profile.display_name();
    let address = format!("{}{}", profile.base_url, profile.api_path);
    let priority = profile.priority;
    let categories = if profile.categories.is_empty() {
        "Every category".to_string()
    } else {
        format!("{} categories", profile.categories.len())
    };
    let has_key = state.has_api_key;

    // What the worker last heard from this tracker, if anything.
    let health = match (&state.error, &state.caps) {
        (Some(error), _) => Some((error.clone(), true)),
        (None, Some(caps)) => Some((caps.summary(), false)),
        (None, None) => None,
    };

    let edit_profile = profile.clone();
    let delete_id = id.clone();
    let test_profile = profile.clone();
    let refresh_sender = indexer_commands.0.clone();
    let test_sender = indexer_commands.0.clone();

    rsx! {
        div { class: "indexers__row",
            div { class: "indexers__main",
                span { class: "indexers__name", "{name}" }
                span { class: "indexers__address", "{address}" }
                span { class: "indexers__meta", "Priority {priority} · {categories}" }
                span {
                    class: if has_key { "indexers__key" } else { "indexers__key indexers__key--missing" },
                    if has_key { "API key stored" } else { "No API key" }
                }
                if let Some((text, bad)) = health {
                    span {
                        class: if bad { "indexers__status indexers__status--bad" } else { "indexers__status" },
                        "{text}"
                    }
                } else {
                    span { class: "indexers__status indexers__status--none", "Not tested yet" }
                }
            }
            div { class: "indexers__row-actions",
                label { class: "indexers__toggle",
                    input {
                        r#type: "checkbox",
                        checked: enabled,
                        onchange: move |event| {
                            let enabled = event.checked();
                            let mut settings = app.settings.read().clone();
                            if let Some(indexer) = settings.indexers.iter_mut().find(|indexer| indexer.id == id) {
                                indexer.enabled = enabled;
                            }
                            persist(&mut app, &store, settings);
                            refresh_sender.send(IndexerCommand::Refresh);
                        },
                    }
                    "Enabled"
                }
                button {
                    class: "btn btn--ghost btn--small",
                    onclick: move |_| on_edit.call(edit_profile.clone()),
                    "Edit"
                }
                button {
                    class: "btn btn--ghost btn--small",
                    onclick: move |_| {
                        test_sender.send(IndexerCommand::Test {
                            profile: test_profile.clone(),
                            api_key: None,
                        });
                    },
                    "Test"
                }
                button {
                    class: "btn btn--ghost btn--small btn--danger",
                    onclick: move |_| on_delete.call(delete_id.clone()),
                    "Delete"
                }
            }
        }
    }
}

/// The confirmation shown before an indexer and its key are removed.
#[component]
fn ConfirmRemove(
    indexer_id: String,
    on_cancel: EventHandler<()>,
    on_remove: EventHandler<String>,
) -> Element {
    let state = use_context::<AppState>();
    let name = state
        .settings
        .read()
        .indexer(&indexer_id)
        .map(IndexerProfile::display_name)
        .unwrap_or_else(|| indexer_id.clone());
    let remove_id = indexer_id.clone();

    rsx! {
        div { class: "modal-backdrop",
            div { class: "modal modal--confirm", role: "dialog", "aria-modal": "true",
                div { class: "modal__body",
                    p { "Remove \"{name}\"?" }
                    p { class: "modal__note", "Its API key is deleted from the keychain." }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: move |_| on_cancel.call(()), "Cancel" }
                    button {
                        class: "btn btn--danger",
                        onclick: move |_| on_remove.call(remove_id.clone()),
                        "Remove"
                    }
                }
            }
        }
    }
}
