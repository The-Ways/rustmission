//! The indexer manager: one page, reachable from the torrent page.
//!
//! The list shows what the browser holds - name, address, priority, whether a
//! key is stored - and the form in `form.rs` edits one indexer at a time. The
//! last test result is kept beside each row, because the question "does this
//! tracker accept my key" is answerable only by asking it.

pub mod form;

use dioxus::prelude::*;

use crate::app::IndexerCommands;
use crate::indexer::types::{Command as IndexerCommand, IndexerCaps, IndexerState, Secret};
use crate::persist::settings::{
    IndexerProfile, SettingsStore, MAX_INDEXER_PRIORITY, MIN_INDEXER_PRIORITY,
};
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

    // The page lists the order searches run in, which is the priority order,
    // not the order the document happens to hold. Each row is given the ids
    // above and below it so it can offer a move in that direction.
    let mut ordered: Vec<IndexerProfile> = profiles.clone();
    ordered.sort_by_key(|indexer| (indexer.priority, indexer.display_name()));
    let rows: Vec<(IndexerProfile, Option<String>, Option<String>)> = ordered
        .iter()
        .enumerate()
        .map(|(position, profile)| {
            (
                profile.clone(),
                position
                    .checked_sub(1)
                    .and_then(|above| ordered.get(above))
                    .map(|above| above.id.clone()),
                ordered.get(position + 1).map(|below| below.id.clone()),
            )
        })
        .collect();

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
                        for (profile, up, down) in rows.iter().cloned() {
                            IndexerRow {
                                key: "{profile.id}",
                                profile: profile.clone(),
                                state: reported.iter().find(|state| state.id == profile.id).cloned().unwrap_or_default(),
                                up,
                                down,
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
                                api_key: Secret::none(),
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
    /// The indexer one step above this one in the priority order, if any.
    up: Option<String>,
    /// The indexer one step below, if any.
    down: Option<String>,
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
    let testing = state.testing;

    // What the worker last heard from this tracker, if anything. A test in
    // flight is a state of its own: the row says so rather than showing the
    // answer to the previous question.
    let health = if testing {
        Some(("Testing…".to_string(), false))
    } else {
        match (&state.error, &state.caps) {
            (Some(error), _) => Some((error.clone(), true)),
            (None, Some(caps)) => Some((caps_line(caps), false)),
            (None, None) => None,
        }
    };

    let can_move_up = up.is_some();
    let can_move_down = down.is_some();
    let raise = {
        let store = store.clone();
        let indexer_id = id.clone();
        let neighbour = up.clone();
        let mut app = app;
        move |_| {
            let Some(neighbour) = neighbour.clone() else {
                return;
            };
            move_indexer(&mut app, &store, &indexer_id, &neighbour, -1);
        }
    };
    let lower = {
        let store = store.clone();
        let indexer_id = id.clone();
        let neighbour = down.clone();
        let mut app = app;
        move |_| {
            let Some(neighbour) = neighbour.clone() else {
                return;
            };
            move_indexer(&mut app, &store, &indexer_id, &neighbour, 1);
        }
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
                div { class: "indexers__order",
                    button {
                        class: "btn btn--ghost btn--small",
                        title: "Move up",
                        "aria-label": "Move up",
                        disabled: !can_move_up,
                        onclick: raise,
                        "↑"
                    }
                    button {
                        class: "btn btn--ghost btn--small",
                        title: "Move down",
                        "aria-label": "Move down",
                        disabled: !can_move_down,
                        onclick: lower,
                        "↓"
                    }
                }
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
                    disabled: testing,
                    onclick: move |_| {
                        test_sender.send(IndexerCommand::Test {
                            profile: test_profile.clone(),
                            api_key: Secret::none(),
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

/// What the row says about a good answer: the caps summary followed by the
/// first categories the tracker advertises, because the names are what the user
/// recognises and the count alone says nothing about them.
fn caps_line(caps: &IndexerCaps) -> String {
    match caps.category_names() {
        Some(names) => format!("{} · {names}", caps.summary()),
        None => caps.summary(),
    }
}

/// Move one indexer past the row above or below it and save.
///
/// The list is ordered by priority, so moving up means taking a number below the
/// neighbour's. Exchanging the two numbers does that in the usual case. Two rows
/// may also carry the same number, since a new indexer keeps the default of 25,
/// and there an exchange would change nothing; the moved row steps one past the
/// neighbour instead. Both edits stay inside 1..=50, the range the settings keep.
fn move_indexer(
    app: &mut AppState,
    store: &SettingsStore,
    moved: &str,
    neighbour: &str,
    direction: i8,
) {
    let mut settings = app.settings.read().clone();
    reorder(&mut settings.indexers, moved, neighbour, direction);
    persist(app, store, settings);
}

/// Put `moved` on the other side of `neighbour` in the priority order.
fn reorder(indexers: &mut [IndexerProfile], moved: &str, neighbour: &str, direction: i8) {
    let moved_at = indexers.iter().position(|indexer| indexer.id == moved);
    let neighbour_at = indexers.iter().position(|indexer| indexer.id == neighbour);
    let (Some(moved_at), Some(neighbour_at)) = (moved_at, neighbour_at) else {
        return;
    };
    let moved_priority = indexers[moved_at].priority;
    let neighbour_priority = indexers[neighbour_at].priority;
    if moved_priority != neighbour_priority {
        indexers[moved_at].priority = neighbour_priority;
        indexers[neighbour_at].priority = moved_priority;
    } else if direction < 0 {
        indexers[moved_at].priority = neighbour_priority
            .saturating_sub(1)
            .max(MIN_INDEXER_PRIORITY);
    } else {
        indexers[moved_at].priority = (neighbour_priority + 1).min(MAX_INDEXER_PRIORITY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn indexer(id: &str, priority: u32) -> IndexerProfile {
        IndexerProfile {
            id: id.to_string(),
            name: id.to_string(),
            base_url: "https://tracker.example.org".to_string(),
            api_path: "/api".to_string(),
            enabled: true,
            priority,
            categories: Vec::new(),
            tls_security: Default::default(),
        }
    }

    fn priorities(indexers: &[IndexerProfile]) -> Vec<(&str, u32)> {
        indexers
            .iter()
            .map(|indexer| (indexer.id.as_str(), indexer.priority))
            .collect()
    }

    #[test]
    fn moving_a_row_exchanges_its_priority_with_the_neighbours() {
        let mut indexers = vec![indexer("first", 10), indexer("second", 20)];
        reorder(&mut indexers, "second", "first", -1);
        assert_eq!(priorities(&indexers), vec![("first", 20), ("second", 10)]);
    }

    #[test]
    fn two_rows_sharing_a_priority_step_past_each_other() {
        let mut indexers = vec![indexer("first", 25), indexer("second", 25)];
        reorder(&mut indexers, "second", "first", -1);
        assert_eq!(priorities(&indexers), vec![("first", 25), ("second", 24)]);

        let mut indexers = vec![indexer("first", 25), indexer("second", 25)];
        reorder(&mut indexers, "first", "second", 1);
        assert_eq!(priorities(&indexers), vec![("first", 26), ("second", 25)]);
    }

    #[test]
    fn a_move_stays_inside_the_range_the_settings_keep() {
        let mut indexers = vec![indexer("first", 1), indexer("second", 1)];
        reorder(&mut indexers, "second", "first", -1);
        assert_eq!(priorities(&indexers), vec![("first", 1), ("second", 1)]);

        let mut indexers = vec![indexer("first", 50), indexer("second", 50)];
        reorder(&mut indexers, "first", "second", 1);
        assert_eq!(priorities(&indexers), vec![("first", 50), ("second", 50)]);
    }

    #[test]
    fn the_first_few_advertised_categories_are_named() {
        let caps = IndexerCaps {
            limits: Some(crate::indexer::types::CapsLimits {
                max: 100,
                default: 50,
            }),
            categories: vec![
                crate::indexer::types::IndexerCategory {
                    id: 2000,
                    name: "Movies".to_string(),
                },
                crate::indexer::types::IndexerCategory {
                    id: 5000,
                    name: "TV".to_string(),
                },
            ],
            ..IndexerCaps::default()
        };
        assert_eq!(
            caps_line(&caps),
            "Unnamed tracker - up to 100 results, 0 search modes, 2 categories · Movies, TV"
        );
        // With no categories names to show, the summary's count is the answer.
        assert_eq!(
            caps_line(&IndexerCaps::default()),
            "Unnamed tracker - 0 search modes, 0 categories"
        );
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
