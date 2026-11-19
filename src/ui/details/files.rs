//! The Files tab: the torrent's file tree with per-file selection and priority
//! (FR-092, FR-093).
//!
//! The tree itself is built by `domain::tree::file_tree`; this module only
//! decides how a row is drawn and what a checkbox or a priority dropdown sends.
//! Edits are recorded locally first so a control does not snap back before the
//! next poll arrives.

use std::collections::{BTreeSet, HashMap};

use dioxus::prelude::*;

use crate::domain::metainfo::{FilePriority, TorrentFileEntry};
use crate::domain::tree::{file_tree, FileTreeRow};
use crate::format;
use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, DetailsPayload, TorrentAction, TorrentId};

/// The four priorities, in the order the dropdown lists them.
const PRIORITIES: [FilePriority; 4] = [
    FilePriority::Skip,
    FilePriority::Low,
    FilePriority::Normal,
    FilePriority::High,
];

/// The sortable columns of the Files table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileSortKey {
    /// File or folder name, the default.
    Name,
    /// Size in bytes.
    Size,
    /// Completion.
    Progress,
    /// Per-file priority.
    Priority,
}

impl FileSortKey {
    /// The header label.
    const fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Progress => "Progress",
            Self::Priority => "Priority",
        }
    }
}

/// One row of the rendered tree: a folder or a single file.
#[derive(Debug, Clone, PartialEq)]
struct RowView {
    depth: usize,
    name: String,
    path: String,
    size: u64,
    progress: f64,
    /// The file's array index, absent for a folder.
    index: Option<usize>,
    /// Every leaf index this row stands for (one for a file, all descendants
    /// for a folder).
    indexes: Vec<usize>,
    wanted: bool,
    mixed: bool,
    priority: FilePriority,
    is_folder: bool,
    collapsed: bool,
}

/// The Files view of the open torrent.
#[component]
pub fn FilesTab() -> Element {
    let state = use_context::<AppState>();

    let entries: Vec<TorrentFileEntry> = match state.details.read().current() {
        Some(DetailsPayload::Files(entries)) => entries.clone(),
        _ => Vec::new(),
    };
    let torrent = state.details.read().open.clone();

    let mut sort_key = use_signal(|| FileSortKey::Name);
    let mut sort_desc = use_signal(|| false);
    let collapsed = use_signal(BTreeSet::<String>::new);
    // Edits are kept locally until the next payload confirms them.
    let wanted_overrides = use_signal(HashMap::<usize, bool>::new);
    let priority_overrides = use_signal(HashMap::<usize, FilePriority>::new);

    let tree = file_tree(&entries);
    let views = build_views(
        &tree,
        &entries,
        &wanted_overrides.read(),
        &priority_overrides.read(),
        &collapsed.read(),
        sort_key(),
        sort_desc(),
    );

    let has_rows = !views.is_empty();

    rsx! {
        div { class: "dtable", style: "--dtable-cols: 26px minmax(0, 1fr) 92px 150px 104px",
            div { class: "dtable__head",
                span { class: "dtable__cell" }
                for key in [FileSortKey::Name, FileSortKey::Size, FileSortKey::Progress, FileSortKey::Priority] {
                    button {
                        key: "{key.label()}",
                        class: if key == sort_key() { "dtable__head-cell dtable__head-cell--sorted" } else { "dtable__head-cell" },
                        onclick: move |_| {
                            if sort_key() == key {
                                sort_desc.set(!sort_desc());
                            } else {
                                sort_key.set(key);
                                // Name reads naturally ascending; numbers are
                                // more useful largest-first (FR-092).
                                sort_desc.set(key != FileSortKey::Name);
                            }
                        },
                        "{key.label()}"
                        if key == sort_key() {
                            span { class: "dtable__sort", if sort_desc() { "v" } else { "^" } }
                        }
                    }
                }
            }
            if !has_rows {
                div { class: "dtable__empty", "This torrent reports no files yet." }
            }
            for row in views {
                FileRowView {
                    key: "{row.path}",
                    row,
                    torrent: torrent.clone(),
                    collapsed,
                    wanted_overrides,
                    priority_overrides,
                }
            }
        }
    }
}

/// One row of the tree, with its checkbox and priority dropdown.
#[component]
fn FileRowView(
    row: RowView,
    torrent: Option<TorrentId>,
    mut collapsed: Signal<BTreeSet<String>>,
    mut wanted_overrides: Signal<HashMap<usize, bool>>,
    mut priority_overrides: Signal<HashMap<usize, FilePriority>>,
) -> Element {
    let commands = use_context::<CommandSender>();

    let indent = row.depth * 16;
    let size = format::format_bytes(row.size);
    let percent = format::format_percent(row.progress * 100.0);
    let pct = format!("{:.1}", (row.progress * 100.0).clamp(0.0, 100.0));
    let name = row.name.clone();
    let priority_label = row.priority.label();
    let is_folder = row.is_folder;
    let collapsed_now = row.collapsed;
    let path = row.path.clone();
    let wanted = row.wanted;
    let indexes = row.indexes.clone();
    let row_priority = row.priority;

    let change_indexes = indexes.clone();
    let priority_indexes = indexes;

    rsx! {
        div {
            class: if row.mixed { "dtable__row dtable__row--mixed" } else { "dtable__row" },
            div { class: "dtable__cell",
                input {
                    r#type: "checkbox",
                    class: "filetree__select",
                    checked: wanted,
                    title: if wanted { "Uncheck to skip this file" } else { "Check to download this file" },
                    onchange: {
                        let commands = commands.clone();
                        let torrent = torrent.clone();
                        let change_indexes = change_indexes.clone();
                        move |evt| {
                            let wanted = evt.checked();
                            for index in change_indexes.iter() {
                                wanted_overrides.write().insert(*index, wanted);
                            }
                            if let Some(id) = torrent.clone() {
                                send_wanted(&commands, &id, &change_indexes, wanted);
                            }
                        }
                    }
                }
            }
            div { class: "dtable__cell dtable__name", style: "padding-left: {indent}px",
                if is_folder {
                    button {
                        class: "filetree__toggle",
                        title: if collapsed_now { "Expand" } else { "Collapse" },
                        onclick: move |_| {
                            if collapsed.read().contains(&path) {
                                collapsed.write().remove(&path);
                            } else {
                                collapsed.write().insert(path.clone());
                            }
                        },
                        if collapsed_now { "+" } else { "-" }
                    }
                }
                span { class: "truncate", title: "{name}", "{name}" }
            }
            div { class: "dtable__cell dtable__cell--num", "{size}" }
            div { class: "dtable__cell",
                div { class: "progress-line",
                    div { class: "progress-bar", style: "--pct: {pct}%" }
                    span { class: "progress-text", "{percent}" }
                }
            }
            div { class: "dtable__cell",
                select {
                    class: "filetree__priority",
                    value: "{priority_label}",
                    onchange: {
                        let commands = commands.clone();
                        let torrent = torrent.clone();
                        move |evt| {
                            let priority = parse_priority(&evt.value());
                            for index in priority_indexes.iter() {
                                priority_overrides.write().insert(*index, priority);
                            }
                            if let Some(id) = torrent.clone() {
                                send_priority(&commands, &id, &priority_indexes, priority);
                            }
                        }
                    },
                    for option in PRIORITIES {
                        option {
                            key: "{option.label()}",
                            value: "{option.label()}",
                            selected: option == row_priority,
                            "{option.label()}"
                        }
                    }
                }
            }
        }
    }
}

/// Map a dropdown value back to a priority.
fn parse_priority(value: &str) -> FilePriority {
    PRIORITIES
        .into_iter()
        .find(|priority| priority.label() == value)
        .unwrap_or(FilePriority::Normal)
}

/// Want or skip a set of files (FR-092).
fn send_wanted(commands: &CommandSender, id: &TorrentId, indexes: &[usize], wanted: bool) {
    if indexes.is_empty() {
        return;
    }
    let (wanted_indexes, unwanted) = if wanted {
        (indexes.to_vec(), Vec::new())
    } else {
        (Vec::new(), indexes.to_vec())
    };
    commands.send(Command::TorrentAction {
        action: TorrentAction::SetFilePriorities {
            wanted: wanted_indexes,
            unwanted,
            low: Vec::new(),
            normal: Vec::new(),
            high: Vec::new(),
        },
        ids: vec![id.clone()],
    });
}

/// Set the priority of a set of files; Skip sends no priority value (FR-093).
fn send_priority(
    commands: &CommandSender,
    id: &TorrentId,
    indexes: &[usize],
    priority: FilePriority,
) {
    if indexes.is_empty() {
        return;
    }
    let mut wanted = Vec::new();
    let mut unwanted = Vec::new();
    let mut low = Vec::new();
    let mut normal = Vec::new();
    let mut high = Vec::new();
    match priority {
        FilePriority::Skip => unwanted.extend_from_slice(indexes),
        FilePriority::Low => {
            wanted.extend_from_slice(indexes);
            low.extend_from_slice(indexes);
        }
        FilePriority::Normal => {
            wanted.extend_from_slice(indexes);
            normal.extend_from_slice(indexes);
        }
        FilePriority::High => {
            wanted.extend_from_slice(indexes);
            high.extend_from_slice(indexes);
        }
    }
    commands.send(Command::TorrentAction {
        action: TorrentAction::SetFilePriorities {
            wanted,
            unwanted,
            low,
            normal,
            high,
        },
        ids: vec![id.clone()],
    });
}

/// The file's effective wanted flag: the local edit first, then the payload.
fn wanted_of(index: usize, entries: &[TorrentFileEntry], overrides: &HashMap<usize, bool>) -> bool {
    overrides
        .get(&index)
        .copied()
        .unwrap_or_else(|| entries.get(index).map(|entry| entry.wanted).unwrap_or(true))
}

/// The file's effective priority: the local edit first, then the payload.
fn priority_of(
    index: usize,
    entries: &[TorrentFileEntry],
    overrides: &HashMap<usize, FilePriority>,
) -> FilePriority {
    overrides
        .get(&index)
        .copied()
        .or_else(|| entries.get(index).map(|entry| entry.priority))
        .unwrap_or(FilePriority::Normal)
}

/// Every leaf index a row stands for.
fn leaf_indexes(row: &FileTreeRow, rows: &[FileTreeRow]) -> Vec<usize> {
    if let Some(index) = row.index {
        return vec![index];
    }
    let forward = format!("{}/", row.path);
    let backward = format!("{}\\", row.path);
    rows.iter()
        .filter(|other| other.index.is_some())
        .filter(|other| other.path.starts_with(&forward) || other.path.starts_with(&backward))
        .filter_map(|other| other.index)
        .collect()
}

/// The rolled-up wanted state of a row: (all wanted, some wanted).
fn wanted_state(
    indexes: &[usize],
    entries: &[TorrentFileEntry],
    overrides: &HashMap<usize, bool>,
) -> (bool, bool) {
    if indexes.is_empty() {
        return (true, false);
    }
    let wanted = indexes
        .iter()
        .filter(|index| wanted_of(**index, entries, overrides))
        .count();
    (
        wanted == indexes.len(),
        wanted != 0 && wanted != indexes.len(),
    )
}

/// Sort rank of a priority, lowest first.
const fn priority_rank(priority: FilePriority) -> u8 {
    match priority {
        FilePriority::Skip => 0,
        FilePriority::Low => 1,
        FilePriority::Normal => 2,
        FilePriority::High => 3,
    }
}

/// Build the rendered rows: roll up each folder, order the siblings, and drop
/// the contents of a collapsed folder.
fn build_views(
    rows: &[FileTreeRow],
    entries: &[TorrentFileEntry],
    wanted_overrides: &HashMap<usize, bool>,
    priority_overrides: &HashMap<usize, FilePriority>,
    collapsed: &BTreeSet<String>,
    key: FileSortKey,
    desc: bool,
) -> Vec<RowView> {
    // Rebuild the tree from the pre-order flat list: a row's parent is the
    // nearest preceding row one level shallower.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    let mut roots: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (position, row) in rows.iter().enumerate() {
        while let Some(&top) = stack.last() {
            if rows[top].depth >= row.depth {
                stack.pop();
            } else {
                break;
            }
        }
        match stack.last() {
            Some(&parent) => children[parent].push(position),
            None => roots.push(position),
        }
        stack.push(position);
    }

    let view_of = |position: usize| -> RowView {
        let row = &rows[position];
        let indexes = leaf_indexes(row, rows);
        let (wanted, mixed) = wanted_state(&indexes, entries, wanted_overrides);
        let priority = indexes
            .first()
            .map(|index| priority_of(*index, entries, priority_overrides))
            .unwrap_or(FilePriority::Normal);
        RowView {
            depth: row.depth,
            name: row.name.clone(),
            path: row.path.clone(),
            size: row.size,
            progress: row.progress,
            index: row.index,
            indexes,
            wanted,
            mixed,
            priority,
            is_folder: row.index.is_none(),
            collapsed: collapsed.contains(&row.path),
        }
    };

    let order = |list: &mut Vec<usize>| {
        list.sort_by(|left, right| {
            let a = view_of(*left);
            let b = view_of(*right);
            // Folders lead their siblings, then the chosen column decides.
            if a.is_folder != b.is_folder {
                return b.is_folder.cmp(&a.is_folder);
            }
            let ordering = match key {
                FileSortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                FileSortKey::Size => a.size.cmp(&b.size),
                FileSortKey::Progress => a
                    .progress
                    .partial_cmp(&b.progress)
                    .unwrap_or(std::cmp::Ordering::Equal),
                FileSortKey::Priority => priority_rank(a.priority).cmp(&priority_rank(b.priority)),
            };
            let ordering = if desc { ordering.reverse() } else { ordering };
            ordering.then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    };
    for list in children.iter_mut() {
        order(list);
    }
    order(&mut roots);

    let mut out = Vec::new();
    let mut pending: Vec<usize> = roots.into_iter().rev().collect();
    while let Some(position) = pending.pop() {
        let view = view_of(position);
        let descend = !view.collapsed;
        out.push(view);
        if descend {
            for child in children[position].iter().rev() {
                pending.push(*child);
            }
        }
    }
    out
}
