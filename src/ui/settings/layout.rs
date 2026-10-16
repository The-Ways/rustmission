//! The Layout settings tab (T078, FR-107).
//!
//! The thirty torrent-table columns as a reorderable list: the order of this
//! list is the order the table draws its columns in, and each checkbox is that
//! column's enabled flag. Both live on the server profile, so a saved server is
//! required and the tab says so when there is none (ui-contract.md §9).

use dioxus::prelude::*;

use crate::persist::settings::{Column, ColumnKey, SettingsStore};
use crate::state::{persist, AppState};

/// Move a column one slot up or down, in place (FR-107).
fn shift(columns: &mut [Column], name: ColumnKey, up: bool) {
    let Some(index) = columns.iter().position(|column| column.name == name) else {
        return;
    };
    let target = if up {
        index.checked_sub(1)
    } else if index + 1 < columns.len() {
        Some(index + 1)
    } else {
        None
    };
    if let Some(target) = target {
        columns.swap(index, target);
    }
}

/// Move `from` to the slot `onto` currently occupies (FR-107).
fn relocate(columns: &mut Vec<Column>, from: ColumnKey, onto: ColumnKey) {
    if from == onto {
        return;
    }
    let (Some(from_index), Some(onto_index)) = (
        columns.iter().position(|column| column.name == from),
        columns.iter().position(|column| column.name == onto),
    ) else {
        return;
    };
    let column = columns.remove(from_index);
    columns.insert(onto_index, column);
}

/// Apply one edit to one server's column list and save it immediately, exactly
/// like the other settings tabs (ui-contract.md §9).
///
/// The resolved list is materialised first: it is the full thirty columns in
/// the profile's own order, with the documented defaults when nothing is
/// stored and new columns appended disabled (settings-schema §4), so an edit
/// can never drop an entry.
fn edit_columns(
    state: &mut AppState,
    store: &SettingsStore,
    id: &str,
    edit: impl FnOnce(&mut Vec<Column>),
) {
    let mut settings = state.settings.read().clone();
    let Some(profile) = settings.server_mut(id) else {
        return;
    };
    let mut columns = profile.resolved_columns();
    edit(&mut columns);
    profile.columns = columns;
    persist(state, store, settings);
}

/// Flip one column's enabled flag (FR-107).
fn set_enabled(
    state: &mut AppState,
    store: &SettingsStore,
    id: &str,
    name: ColumnKey,
    enabled: bool,
) {
    edit_columns(state, store, id, move |columns| {
        if let Some(column) = columns.iter_mut().find(|column| column.name == name) {
            column.enabled = enabled;
        }
    });
}

/// The Layout tab: the table columns in table order, with enable toggles
/// (FR-107).
#[component]
pub fn LayoutTab() -> Element {
    let mut state = use_context::<AppState>();
    let store = use_context::<SettingsStore>();

    let active = state.active_server.read().clone();
    let profile = active
        .as_deref()
        .and_then(|id| state.settings.read().server(id).cloned());

    let Some(profile) = profile else {
        // No server, no per-server column layout; say so (FR-107).
        return rsx! {
            div { class: "settings__panel",
                div { class: "settings__group",
                    div { class: "settings__group-title", "Table Columns" }
                    div { class: "settings__empty", "Connect to a server to choose the columns." }
                }
            }
        };
    };

    let columns = profile.resolved_columns();
    let id = profile.id.clone();
    let last = columns.len().saturating_sub(1);
    // The column the pointer picked up, and the row it is over; only an
    // internal drag sets these, so file drops pass through untouched.
    let mut drag_from = use_signal(|| None::<ColumnKey>);
    let mut drag_over = use_signal(|| None::<ColumnKey>);

    rsx! {
        div { class: "settings__panel",
            div { class: "settings__group",
                div { class: "settings__group-title", "Table Columns" }
                div { class: "settings__columns",
                    for (index, column) in columns.iter().copied().enumerate() {
                        div {
                            key: "{column.name.label()}",
                            class: "settings__column-row",
                            style: if drag_over() == Some(column.name) { "background: var(--selection-bg);" } else { "" },
                            ondragover: {
                                move |evt| {
                                    if drag_from().is_some() {
                                        evt.prevent_default();
                                        drag_over.set(Some(column.name));
                                    }
                                }
                            },
                            ondrop: {
                                let store = store.clone();
                                let id = id.clone();
                                move |evt| {
                                    let source = drag_from();
                                    if let Some(source) = source {
                                        evt.prevent_default();
                                        drag_from.set(None);
                                        drag_over.set(None);
                                        edit_columns(&mut state, &store, &id, move |columns| {
                                            relocate(columns, source, column.name);
                                        });
                                    }
                                }
                            },
                            span {
                                class: "settings__drag-handle",
                                draggable: "true",
                                style: "cursor: grab; color: var(--fg-subtle); user-select: none; text-align: center;",
                                "aria-hidden": "true",
                                ondragstart: move |_| {
                                    drag_from.set(Some(column.name));
                                    drag_over.set(None);
                                },
                                ondragend: move |_| {
                                    drag_from.set(None);
                                    drag_over.set(None);
                                },
                                "⋮⋮"
                            }
                            label {
                                class: "checkbox",
                                input {
                                    r#type: "checkbox",
                                    checked: column.enabled,
                                    title: "Show this column in the torrent table.",
                                    "aria-label": "Show {column.name.label()}",
                                    onchange: {
                                        let store = store.clone();
                                        let id = id.clone();
                                        move |evt| {
                                            let enabled = evt.checked();
                                            set_enabled(&mut state, &store, &id, column.name, enabled);
                                        }
                                    },
                                }
                            }
                            div {
                                style: "display: flex; align-items: center; gap: var(--space-2); min-width: 0;",
                                span {
                                    class: "truncate",
                                    style: "flex: 1 1 auto; min-width: 0;",
                                    "{column.name.label()}"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn--icon btn--small",
                                    disabled: index == 0,
                                    title: "Move up",
                                    "aria-label": "Move {column.name.label()} up",
                                    onclick: {
                                        let store = store.clone();
                                        let id = id.clone();
                                        move |_| {
                                            edit_columns(&mut state, &store, &id, move |columns| {
                                                shift(columns, column.name, true);
                                            });
                                        }
                                    },
                                    "↑"
                                }
                                button {
                                    r#type: "button",
                                    class: "btn btn--icon btn--small",
                                    disabled: index == last,
                                    title: "Move down",
                                    "aria-label": "Move {column.name.label()} down",
                                    onclick: {
                                        let store = store.clone();
                                        let id = id.clone();
                                        move |_| {
                                            edit_columns(&mut state, &store, &id, move |columns| {
                                                shift(columns, column.name, false);
                                            });
                                        }
                                    },
                                    "↓"
                                }
                            }
                        }
                    }
                }
                div {
                    class: "settings__note",
                    style: "padding: var(--space-3) var(--space-5) var(--space-4); border-top: 1px solid var(--border);",
                    "The order here is the table column order. Drag a handle, or use the arrows, to change it."
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{relocate, shift};
    use crate::persist::settings::{Column, ColumnKey};

    /// The documented thirty columns with the documented defaults.
    fn default_columns() -> Vec<Column> {
        ColumnKey::ALL
            .into_iter()
            .map(|name| Column {
                name,
                enabled: name.default_enabled(),
            })
            .collect()
    }

    /// The buttons swap neighbours and stop at the ends (FR-107).
    #[test]
    fn shift_swaps_neighbours_and_stops_at_the_ends() {
        let mut columns = default_columns();
        shift(&mut columns, ColumnKey::Size, true);
        assert_eq!(columns[0].name, ColumnKey::Size);
        assert_eq!(columns[1].name, ColumnKey::Name);
        shift(&mut columns, ColumnKey::Size, false);
        assert_eq!(columns[0].name, ColumnKey::Name);
        // The first column stays first, the last stays last.
        shift(&mut columns, ColumnKey::Name, true);
        assert_eq!(columns[0].name, ColumnKey::Name);
        shift(&mut columns, ColumnKey::Stalled, false);
        assert_eq!(columns[29].name, ColumnKey::Stalled);
        assert_eq!(columns.len(), 30);
    }

    /// Dropping a column takes the target slot and keeps all thirty (FR-107).
    #[test]
    fn relocate_places_the_dragged_column_in_the_target_slot() {
        let mut columns = default_columns();
        relocate(&mut columns, ColumnKey::Name, ColumnKey::Stalled);
        assert_eq!(columns.len(), 30);
        assert_eq!(columns[29].name, ColumnKey::Name);
        assert_eq!(columns[0].name, ColumnKey::Size);
        relocate(&mut columns, ColumnKey::Name, ColumnKey::Size);
        assert_eq!(columns[0].name, ColumnKey::Name);
        // A missing or identical target changes nothing.
        relocate(&mut columns, ColumnKey::Name, ColumnKey::Name);
        assert_eq!(columns[0].name, ColumnKey::Name);
    }
}
