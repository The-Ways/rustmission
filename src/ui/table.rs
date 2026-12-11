//! The virtualized torrent table (T042, T043, T044; FR-040 - FR-048).
//!
//! Only the rows inside the scroll window plus an overscan of eight are in the
//! DOM, the header lives inside the scroll container so it can stick, and every
//! sort, filter and selection decision is made in Rust before rendering.

use std::collections::BTreeMap;
use std::ops::Range;

use dioxus::prelude::*;

use crate::format::{self, SpeedUnit};
use crate::persist::settings::{Column, ColumnKey, ResizeMode, SettingsStore};
use crate::state::{row_window, AppState, Modal};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId, TorrentRow, TorrentStatus};

/// One body row; kept in step with --row-height.
const ROW_HEIGHT: f64 = 28.0;
/// The sticky header; kept in step with --header-height.
const HEADER_HEIGHT: f64 = 32.0;
/// The narrowest a column may be dragged; kept in step with --col-min-width.
const COLUMN_MIN_WIDTH: f64 = 48.0;
/// The viewport height assumed until the first measurement arrives.
const FALLBACK_VIEWPORT: f64 = 480.0;
/// Measured once the table is on screen; avoids depending on web-sys.
const MEASURE_SCRIPT: &str = r#"
const el = document.querySelector('.ttable__body');
dioxus.send(el ? [el.clientHeight, el.clientWidth] : [0, 0]);
"#;
/// Measured once the context menu is on screen so it can be kept in the
/// window; the same `dioxus.send` handshake as `MEASURE_SCRIPT`.
const MENU_MEASURE_SCRIPT: &str = r#"
const el = document.querySelector('.menu--context');
dioxus.send(el ? [el.clientHeight, el.clientWidth] : [0, 0]);
"#;
/// The gap kept between a popup and the window edge (FR-054).
const MENU_MARGIN: f64 = 8.0;
/// The context menu's size before — or without — the `DOM` measurement: what
/// the stylesheet gives this fixed item list, a 220x397 border box, the same
/// in debug and release builds. The first paint is placed with it, so a
/// right-click always opens a visible menu inside the window even when the
/// measurement never lands; a landed measurement only refines the placement
/// (FR-054).
const DEFAULT_MENU_SIZE: (f64, f64) = (220.0, 397.0);

/// An in-flight column resize.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    /// The column being dragged.
    key: ColumnKey,
    /// Where the pointer went down.
    start_x: f64,
    /// The width the column had when the drag started.
    start_width: f64,
}

/// The table.
#[component]
pub fn TorrentTable() -> Element {
    let state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<SettingsStore>();

    let mut scroll_top = use_signal(|| 0.0_f64);
    let mut viewport = use_signal(|| (FALLBACK_VIEWPORT, 900.0_f64));
    let dragging = use_signal(|| None::<Drag>);
    let pending_width = use_signal(|| None::<(ColumnKey, u32)>);
    // The right-click menu, held at the pointer position where it opened (FR-054).
    let mut context_menu = use_signal(|| None::<(f64, f64)>);

    // The filtered, sorted list is memoized so scrolling never re-sorts 2,000 rows.
    let visible = use_memo(move || state.visible());

    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(MEASURE_SCRIPT);
            if let Ok(size) = eval.recv::<[f64; 2]>().await {
                if size[0] > 0.0 {
                    viewport.set((size[0], size[1]));
                }
            }
        });
    });

    let rows = visible.read();
    let order: Vec<TorrentId> = rows.iter().map(|row| row.id.clone()).collect();
    let sort = state.sort.read().clone();
    let settings = state.settings.read().clone();
    let profile = state
        .active_server
        .read()
        .clone()
        .and_then(|id| settings.server(&id).cloned())
        .unwrap_or_default();
    let columns: Vec<Column> = profile
        .resolved_columns()
        .into_iter()
        .filter(|column| column.enabled)
        .collect();
    let widths: Vec<f64> = columns
        .iter()
        .map(|column| {
            let stored = profile
                .column_width(column.name)
                .unwrap_or_else(|| default_width(column.name)) as f64;
            stored.max(COLUMN_MIN_WIDTH)
        })
        .collect();
    let total_width: f64 = widths.iter().sum();
    let total_height = rows.len() as f64 * ROW_HEIGHT;
    let (viewport_height, viewport_width) = *viewport.read();
    let window: Range<usize> = window_range(rows.len(), *scroll_top.read(), viewport_height);
    let unit = settings.ui.speed_unit;
    let resize_mode = settings.ui.resize_mode;
    let label_colors = profile.label_colors.clone();
    let selected = state.selection.read().clone();
    let focused = selected.anchor.clone();

    let scale = if resize_mode == ResizeMode::Relative && total_width > 0.0 {
        (viewport_width / total_width).max(0.05)
    } else {
        1.0
    };
    let scaled: Vec<f64> = widths
        .iter()
        .map(|width| (width * scale).max(COLUMN_MIN_WIDTH))
        .collect();
    let rendered_width: f64 = scaled.iter().sum();

    // Request availability only for the rows in the window that still lack it (FR-026).
    let availability_column = columns
        .iter()
        .any(|column| column.name == ColumnKey::Availability);
    let availability_commands = commands.clone();
    use_effect(move || {
        if !availability_column {
            return;
        }
        let rows = visible.read();
        let window = window_range(rows.len(), *scroll_top.read(), viewport.read().0);
        let missing: Vec<TorrentId> = window
            .filter_map(|index| rows.get(index))
            .filter(|row| row.availability_percent.is_none())
            .map(|row| row.id.clone())
            .collect();
        if !missing.is_empty() {
            availability_commands.send(Command::Availability { ids: missing });
        }
    });

    // Request file counts only for the rows in the window that still lack them
    // (FR-033). `files` is a heavy array, so it is never on a list poll; the
    // count comes from a real `files` array fetched here for visible rows only.
    let files_column = columns.iter().any(|column| column.name == ColumnKey::Files);
    let file_count_commands = commands.clone();
    use_effect(move || {
        if !files_column {
            return;
        }
        let rows = visible.read();
        let window = window_range(rows.len(), *scroll_top.read(), viewport.read().0);
        let missing: Vec<TorrentId> = window
            .filter_map(|index| rows.get(index))
            .filter(|row| row.file_count.is_none())
            .map(|row| row.id.clone())
            .collect();
        if !missing.is_empty() {
            file_count_commands.send(Command::FileCounts { ids: missing });
        }
    });

    let head_cells: Vec<Element> = columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let key = column.name;
            let label = key.label().to_string();
            let width = pending_width
                .read()
                .filter(|(pending, _)| *pending == key)
                .map(|(_, value)| value as f64)
                .unwrap_or(scaled[index]);
            let sorted = sort.key == key;
            let arrow = if sorted {
                if sort.desc {
                    "\u{25be}"
                } else {
                    "\u{25b4}"
                }
            } else {
                ""
            };
            let mut state_sort = state;
            let store_sort = store.clone();
            let mut drag_signal = dragging;
            let overflow = resize_mode == ResizeMode::Overflow;
            rsx! {
                div {
                    key: "{key:?}",
                    class: if sorted { "ttable__head-cell ttable__head-cell--sorted" } else { "ttable__head-cell" },
                    style: "width: {width}px",
                    onclick: move |_| toggle_sort(&mut state_sort, &store_sort, key),
                    span { class: "ttable__head-label", "{label}" }
                    if sorted {
                        span { class: "ttable__sort-arrow", "{arrow}" }
                    }
                    if overflow {
                        div {
                            class: "ttable__resize",
                            onclick: move |evt: Event<MouseData>| evt.stop_propagation(),
                            onmousedown: move |evt: Event<MouseData>| {
                                evt.prevent_default();
                                evt.stop_propagation();
                                drag_signal.set(Some(Drag { key, start_x: evt.client_coordinates().x, start_width: width }));
                            },
                        }
                    }
                }
            }
        })
        .collect();

    let row_elements: Vec<Element> = window
        .filter_map(|index| rows.get(index).map(|row| (index, row)))
        .map(|(index, row)| {
            row_element(
                row,
                index,
                &columns,
                &scaled,
                selected.contains(&row.id),
                focused.as_ref() == Some(&row.id),
                unit,
                state,
                commands.clone(),
                order.clone(),
                &label_colors,
                context_menu,
            )
        })
        .collect();

    let table_class = match (settings.ui.fixed_header, settings.ui.display_compact) {
        (true, true) => "ttable ttable--fixed-head ttable--compact",
        (true, false) => "ttable ttable--fixed-head",
        (false, true) => "ttable ttable--compact",
        (false, false) => "ttable",
    };

    let mut state_key = state;
    let mut key_scroll = scroll_top;
    let key_viewport = viewport;
    let key_order = order.clone();
    let mut state_motion = state;
    let store_motion = store.clone();
    let mut drag_motion = dragging;
    let mut pending_motion = pending_width;

    rsx! {
        div {
            class: "{table_class}",
            onmousemove: move |evt: Event<MouseData>| {
                if let Some(drag) = drag_motion() {
                    let delta = evt.client_coordinates().x - drag.start_x;
                    let width = (drag.start_width + delta).max(COLUMN_MIN_WIDTH).round() as u32;
                    pending_motion.set(Some((drag.key, width)));
                }
            },
            onmouseup: move |_| {
                if drag_motion().is_some() {
                    if let Some((key, width)) = pending_motion() {
                        persist_width(&mut state_motion, &store_motion, key, width);
                    }
                    drag_motion.set(None);
                }
            },
            onmouseleave: move |_| drag_motion.set(None),
            div {
                class: "ttable__body",
                tabindex: "0",
                onscroll: move |evt: Event<ScrollData>| {
                    scroll_top.set(evt.scroll_top());
                    let height = evt.client_height();
                    if height > 0 {
                        let width = viewport.read().1;
                        viewport.set((height as f64, width));
                    }
                },
                onkeydown: move |evt: Event<KeyboardData>| {
                    handle_key(&mut state_key, &key_order, &mut key_scroll, &key_viewport, evt);
                },
                div { class: "ttable__head", {head_cells.into_iter()} }
                div {
                    class: "ttable__spacer",
                    style: "height: {total_height}px; width: {rendered_width}px; min-width: 100%",
                    {row_elements.into_iter()}
                }
            }
            if let Some((x, y)) = context_menu() {
                div {
                    class: "menu-scrim",
                    onclick: move |_| context_menu.set(None),
                    oncontextmenu: move |evt: Event<MouseData>| {
                        evt.prevent_default();
                        context_menu.set(None);
                    },
                }
                RowContextMenu { x, y, close: EventHandler::new(move |_| context_menu.set(None)) }
            }
        }
    }
}

/// The window's logical size, the coordinate space `position: fixed` uses.
fn window_size() -> (f64, f64) {
    let context = dioxus::desktop::window();
    let size = context.window.inner_size();
    let scale = context.window.scale_factor();
    (size.width as f64 / scale, size.height as f64 / scale)
}

/// The top-left corner for a `menu`-sized popup opened at `click`.
///
/// The menu opens below and to the right of the pointer. It flips above the
/// pointer when the bottom edge would be cut off, then both axes are clamped
/// inside `viewport` with a `MENU_MARGIN` gap. A viewport smaller than the menu
/// pins the corner at the margin instead of pushing it negative, so the
/// stylesheet's height cap plus scrollbar can reach every item (FR-054).
fn menu_placement(click: (f64, f64), menu: (f64, f64), viewport: (f64, f64)) -> (f64, f64) {
    let (click_x, click_y) = click;
    let (menu_width, menu_height) = menu;
    let (view_width, view_height) = viewport;

    // Flip above the pointer when the menu would run past the bottom edge.
    let top = if click_y + menu_height + MENU_MARGIN > view_height {
        click_y - menu_height
    } else {
        click_y
    };

    // Clamp into the margins; `max(.., MENU_MARGIN)` keeps the corner pinned
    // when the menu is larger than the viewport on that axis.
    let max_left = (view_width - menu_width - MENU_MARGIN).max(MENU_MARGIN);
    let max_top = (view_height - menu_height - MENU_MARGIN).max(MENU_MARGIN);
    (
        click_x.clamp(MENU_MARGIN, max_left),
        top.clamp(MENU_MARGIN, max_top),
    )
}

/// The right-click menu for a torrent row (FR-054).
#[component]
fn RowContextMenu(x: f64, y: f64, close: EventHandler<()>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let connected = state.connection.read().is_connected();
    let ids = state.selection.read().ordered();
    let has_selection = !ids.is_empty() && connected;
    let only = state.selection.read().ordered().first().cloned();

    // The menu's size: the stylesheet's size until a measurement refines it.
    // Whether the menu paints never depends on that measurement — the menu
    // opens visible on the first paint, already clamped into the window with
    // `DEFAULT_MENU_SIZE` (FR-054).
    let mut menu_size = use_signal(|| DEFAULT_MENU_SIZE);
    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(MENU_MEASURE_SCRIPT);
            if let Ok(size) = eval.recv::<[f64; 2]>().await {
                if size[0] > 0.0 && size[1] > 0.0 {
                    menu_size.set((size[1], size[0]));
                }
            }
        });
    });
    let (left, top) = menu_placement((x, y), menu_size(), window_size());

    let send = {
        let commands = commands.clone();
        let ids = ids.clone();
        move |action: TorrentAction| {
            commands.send(Command::TorrentAction {
                action,
                ids: ids.clone(),
            });
            close.call(());
        }
    };
    let start = send.clone();
    let stop = send.clone();
    let verify = send.clone();
    let queue_up = send.clone();
    let queue_down = send.clone();
    let remove = send.clone();

    rsx! {
        div {
            class: "menu menu--context",
            style: "left: {left}px; top: {top}px;",
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: {
                    let commands = commands.clone();
                    move |_| {
                        if let Some(id) = only.clone() {
                            state.open_details(&commands, id);
                        }
                        close.call(());
                    }
                },
                "Details"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| start(TorrentAction::Start),
                "Start"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| stop(TorrentAction::Stop),
                "Pause"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| verify(TorrentAction::Verify),
                "Verify"
            }
            div { class: "menu__separator" }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| queue_up(TorrentAction::QueueUp),
                "Move Up Queue"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| queue_down(TorrentAction::QueueDown),
                "Move Queue Down"
            }
            div { class: "menu__separator" }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: {
                    let ids = ids.clone();
                    move |_| {
                        state.open_modal(Modal::Location { ids: ids.clone() });
                        close.call(());
                    }
                },
                "Set Location"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: {
                    let ids = ids.clone();
                    move |_| {
                        state.open_modal(Modal::Label { ids: ids.clone() });
                        close.call(());
                    }
                },
                "Set Label"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: {
                    let ids = ids.clone();
                    move |_| {
                        state.open_modal(Modal::SpeedLimits { ids: ids.clone() });
                        close.call(());
                    }
                },
                "Set Speed Limits"
            }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: {
                    let ids = ids.clone();
                    move |_| {
                        state.open_modal(Modal::Ratio { ids: ids.clone() });
                        close.call(());
                    }
                },
                "Set Ratio"
            }
            div { class: "menu__separator" }
            button {
                class: "menu__item",
                disabled: !has_selection,
                onclick: move |_| remove(TorrentAction::Remove),
                "Remove Torrent"
            }
            button {
                class: "menu__item menu__item--danger",
                disabled: !has_selection,
                onclick: {
                    let ids = ids.clone();
                    move |_| {
                        // Removing the data is the only removal that asks first,
                        // and only when the setting is on (FR-067, FR-068).
                        if state.settings.read().confirm_torrent_deletion {
                            state.open_modal(Modal::RemoveWithData { ids: ids.clone() });
                        } else {
                            commands.send(Command::TorrentAction {
                                action: TorrentAction::RemoveWithData,
                                ids: ids.clone(),
                            });
                        }
                        close.call(());
                    }
                },
                "Remove Torrent and Local Data"
            }
        }
    }
}

/// The scroll window for the current offset, measured below the sticky header.
fn window_range(total: usize, scroll_top: f64, viewport_height: f64) -> Range<usize> {
    row_window(
        total,
        ROW_HEIGHT,
        (scroll_top - HEADER_HEIGHT).max(0.0),
        viewport_height,
    )
}

/// One row of the table.
#[expect(
    clippy::too_many_arguments,
    reason = "a table row genuinely renders from twelve independent slices of view state and signals; bundling them in a struct would only rename the same parameters and rebuild it for every row"
)]
fn row_element(
    row: &TorrentRow,
    index: usize,
    columns: &[Column],
    widths: &[f64],
    selected: bool,
    focused: bool,
    unit: SpeedUnit,
    state: AppState,
    commands: CommandSender,
    order: Vec<TorrentId>,
    label_colors: &BTreeMap<String, u16>,
    mut context_menu: Signal<Option<(f64, f64)>>,
) -> Element {
    let id = row.id.clone();
    let top = index as f64 * ROW_HEIGHT;
    let status = status_class(row);
    let percent = (row.percent_done.clamp(0.0, 1.0) * 100.0).round();

    let cells: Vec<Element> = columns
        .iter()
        .enumerate()
        .map(|(column_index, column)| {
            let key = column.name;
            let width = widths.get(column_index).copied().unwrap_or(COLUMN_MIN_WIDTH);
            let value = cell_value(row, key, unit);
            match key {
                ColumnKey::Progress => rsx! {
                    div {
                        key: "{key:?}",
                        class: "ttable__cell ttable__cell--progress",
                        style: "width: {width}px",
                        div { class: "ttable__progress",
                            div { class: "ttable__progress-bar", style: "--pct: {percent}%" }
                            span { class: "ttable__progress-text", "{value}" }
                        }
                    }
                },
                ColumnKey::Label => match row.primary_label() {
                    Some(label) => {
                        let hue = label_colors
                            .get(label)
                            .copied()
                            .unwrap_or_else(|| format::stable_hue(label));
                        let text = label.to_string();
                        rsx! {
                            div {
                                key: "{key:?}",
                                class: "ttable__cell ttable__cell--label",
                                style: "width: {width}px",
                                span { class: "ttable__label-chip", style: "--chip-hue: {hue}", "{text}" }
                            }
                        }
                    }
                    None => rsx! {
                        div { key: "{key:?}", class: "ttable__cell", style: "width: {width}px" }
                    },
                },
                _ => {
                    let class = if is_numeric_column(key) {
                        "ttable__cell ttable__cell--num"
                    } else {
                        "ttable__cell ttable__cell--truncate"
                    };
                    rsx! {
                        div {
                            key: "{key:?}",
                            class: "{class}",
                            style: "width: {width}px",
                            title: "{value}",
                            "{value}"
                        }
                    }
                }
            }
        })
        .collect();

    let mut class = String::from("ttable__row");
    if selected {
        class.push_str(" ttable__row--selected");
    }
    if focused {
        class.push_str(" ttable__row--active");
    }

    let mut state_click = state;
    let mut state_double = state;
    let mut state_menu = state;
    let commands_double = commands;
    let id_double = id.clone();
    let id_menu = id.clone();
    let id_click = id.clone();
    let order_click = order;

    rsx! {
        div {
            class: "{class}",
            style: "top: {top}px",
            "data-status": "{status}",
            "data-id": "{id}",
            onclick: move |evt: Event<MouseData>| {
                let modifiers = evt.modifiers();
                let mut selection = state_click.selection.write();
                if modifiers.contains(Modifiers::SHIFT) {
                    selection.extend_to(&id_click, &order_click);
                } else if modifiers.contains(Modifiers::META) || modifiers.contains(Modifiers::CONTROL) {
                    selection.toggle(&id_click);
                } else {
                    selection.select_only(&id_click);
                }
            },
            ondoubleclick: move |_| {
                state_double.open_details(&commands_double, id_double.clone());
            },
            oncontextmenu: move |evt: Event<MouseData>| {
                evt.prevent_default();
                evt.stop_propagation();
                // A row that is not already selected becomes the only selection
                // before the menu opens (FR-054).
                if !state_menu.selection.read().contains(&id_menu) {
                    state_menu.selection.write().select_only(&id_menu);
                }
                let point = evt.client_coordinates();
                context_menu.set(Some((point.x, point.y)));
            },
            {cells.into_iter()}
        }
    }
}

/// The rendered value of a column, before the special progress and label cells.
fn cell_value(row: &TorrentRow, key: ColumnKey, unit: SpeedUnit) -> String {
    match key {
        ColumnKey::Name => row.display_name.clone(),
        ColumnKey::Size => format::format_bytes(row.total_size),
        ColumnKey::Down => {
            if row.status == TorrentStatus::Download || row.is_verifying() {
                format::format_speed(row.rate_download, unit)
            } else {
                String::new()
            }
        }
        ColumnKey::Up => format::format_speed(row.rate_upload, unit),
        ColumnKey::UploadTotal => format::format_bytes(row.uploaded_ever),
        ColumnKey::Progress => format::format_percent(row.percent_done),
        ColumnKey::Label => row.primary_label().unwrap_or_default().to_string(),
        ColumnKey::DateAdded => format::format_date_local(row.added_date),
        ColumnKey::DateCompleted => format::format_date_local(row.done_date),
        ColumnKey::Peers => format::format_count_pair(row.peers_sending_to_us, row.peers_connected),
        ColumnKey::Seeds => {
            format::format_count_pair(row.peers_getting_from_us, row.peers_connected)
        }
        ColumnKey::Queue => {
            if row.queue_position >= 0 {
                row.queue_position.to_string()
            } else {
                String::new()
            }
        }
        ColumnKey::Eta => format::format_eta(row.eta),
        ColumnKey::Ratio => format::format_ratio(row.upload_ratio),
        ColumnKey::RatioLimit => row
            .seed_ratio_limit
            .map(format::format_ratio)
            .unwrap_or_default(),
        ColumnKey::DownLimit => row
            .download_limit
            .map(|limit| format::format_speed(limit, unit))
            .unwrap_or_default(),
        ColumnKey::UpLimit => row
            .upload_limit
            .map(|limit| format::format_speed(limit, unit))
            .unwrap_or_default(),
        ColumnKey::Availability => format::format_availability(row.availability_percent),
        ColumnKey::Remaining => format::format_bytes(row.left_until_done),
        ColumnKey::Files => row
            .file_count
            .map(|count| count.to_string())
            .unwrap_or_default(),
        ColumnKey::ActiveTime => {
            format::format_duration(row.seconds_downloading.saturating_add(row.seconds_seeding))
        }
        ColumnKey::SeedingTime => format::format_duration(row.seconds_seeding),
        ColumnKey::LastActivity => format::format_date_local(row.activity_date),
        ColumnKey::StartedOn => format::format_date_local(row.start_date),
        ColumnKey::Group => row.group.clone(),
        ColumnKey::Tracker => row.trackers.first().map(tracker_label).unwrap_or_default(),
        ColumnKey::Wasted => format::format_bytes(row.corrupt_ever),
        ColumnKey::BandwidthPriority => format::format_priority(row.bandwidth_priority).to_string(),
        ColumnKey::Private => format::format_bool(row.is_private).to_string(),
        ColumnKey::Stalled => format::format_bool(row.is_stalled).to_string(),
    }
}

/// The tracker column shows the site name when the daemon supplies one.
fn tracker_label(tracker: &crate::transmission::types::TrackerSummary) -> String {
    if let Some(sitename) = tracker.sitename.as_deref() {
        if !sitename.is_empty() {
            return sitename.to_string();
        }
    }
    format::tracker_host(&tracker.announce).unwrap_or_default()
}

/// Right-aligned columns.
fn is_numeric_column(key: ColumnKey) -> bool {
    !matches!(
        key,
        ColumnKey::Name
            | ColumnKey::Label
            | ColumnKey::DateAdded
            | ColumnKey::DateCompleted
            | ColumnKey::LastActivity
            | ColumnKey::StartedOn
            | ColumnKey::Group
            | ColumnKey::Tracker
            | ColumnKey::BandwidthPriority
            | ColumnKey::Private
            | ColumnKey::Stalled
    )
}

/// The data-status value that colours the row.
fn status_class(row: &TorrentRow) -> &'static str {
    if row.is_failed() {
        return "error";
    }
    match row.status {
        TorrentStatus::Check => "verifying",
        TorrentStatus::Download => "downloading",
        TorrentStatus::Seed => "seeding",
        TorrentStatus::CheckWait | TorrentStatus::DownloadWait | TorrentStatus::SeedWait => {
            "queued"
        }
        TorrentStatus::Stopped if row.is_complete() => "complete",
        TorrentStatus::Stopped => "stopped",
    }
}

/// The width a column starts at before the user drags it.
fn default_width(key: ColumnKey) -> u32 {
    match key {
        ColumnKey::Name => 320,
        ColumnKey::Size => 90,
        ColumnKey::Down | ColumnKey::Up => 90,
        ColumnKey::UploadTotal => 100,
        ColumnKey::Progress => 130,
        ColumnKey::Label => 110,
        ColumnKey::DateAdded | ColumnKey::DateCompleted => 150,
        ColumnKey::Peers | ColumnKey::Seeds => 90,
        ColumnKey::Queue => 70,
        ColumnKey::Eta => 110,
        ColumnKey::Ratio => 70,
        ColumnKey::RatioLimit | ColumnKey::DownLimit | ColumnKey::UpLimit => 90,
        ColumnKey::Availability | ColumnKey::Remaining | ColumnKey::ActiveTime => 100,
        ColumnKey::SeedingTime => 110,
        ColumnKey::LastActivity | ColumnKey::StartedOn => 150,
        ColumnKey::Files => 60,
        ColumnKey::Group => 100,
        ColumnKey::Tracker => 140,
        ColumnKey::Wasted => 90,
        ColumnKey::BandwidthPriority => 130,
        ColumnKey::Private | ColumnKey::Stalled => 70,
    }
}

/// Clicking a header sorts by it and remembers the choice on the server profile.
pub fn toggle_sort(state: &mut AppState, store: &SettingsStore, key: ColumnKey) {
    let sort = state.sort.read().toggled(key);
    state.sort.set(sort.clone());
    let Some(server_id) = state.active_server.read().clone() else {
        return;
    };
    let mut settings = store.latest();
    if let Some(profile) = settings.server_mut(&server_id) {
        profile.sort_key = Some(sort.key);
        profile.sort_desc = sort.desc;
    }
    state.settings.set(settings.clone());
    store.save(settings);
}

/// Persist a dragged column width on the server profile.
fn persist_width(state: &mut AppState, store: &SettingsStore, key: ColumnKey, width: u32) {
    let Some(server_id) = state.active_server.read().clone() else {
        return;
    };
    let mut settings = store.latest();
    if let Some(profile) = settings.server_mut(&server_id) {
        profile.column_widths.insert(key, width);
    }
    state.settings.set(settings.clone());
    store.save(settings);
}

/// Arrow keys move the current row, shift extends, Cmd/Ctrl+A selects everything.
fn handle_key(
    state: &mut AppState,
    order: &[TorrentId],
    scroll_top: &mut Signal<f64>,
    viewport: &Signal<(f64, f64)>,
    evt: Event<KeyboardData>,
) {
    let key = evt.key();
    let modifiers = evt.modifiers();
    let command = modifiers.contains(Modifiers::META) || modifiers.contains(Modifiers::CONTROL);
    let down = matches!(key, Key::ArrowDown);
    let extend = modifiers.contains(Modifiers::SHIFT);
    let delta = match key {
        Key::ArrowDown => Some(1_i64),
        Key::ArrowUp => Some(-1_i64),
        _ => None,
    };
    if let Some(delta) = delta {
        evt.prevent_default();
        let moved = state.selection.write().move_by(order, delta, extend);
        if let Some(id) = moved {
            if let Some(index) = order.iter().position(|candidate| candidate == &id) {
                scroll_into_view(index, scroll_top, viewport);
            }
        }
        return;
    }
    match key {
        Key::Character(ref character) if command && character.eq_ignore_ascii_case("a") => {
            evt.prevent_default();
            state.selection.write().select_all(order);
        }
        Key::Home if !order.is_empty() => {
            evt.prevent_default();
            let moved = state
                .selection
                .write()
                .move_by(order, -(order.len() as i64), extend);
            if moved.is_some() {
                scroll_into_view(0, scroll_top, viewport);
            }
        }
        Key::End if !order.is_empty() => {
            evt.prevent_default();
            let moved = state
                .selection
                .write()
                .move_by(order, order.len() as i64, extend);
            if moved.is_some() {
                scroll_into_view(order.len() - 1, scroll_top, viewport);
            }
        }
        _ => {
            let _ = down;
        }
    }
}

/// Keep the moved row inside the scroll viewport.
fn scroll_into_view(index: usize, scroll_top: &mut Signal<f64>, viewport: &Signal<(f64, f64)>) {
    let row_top = index as f64 * ROW_HEIGHT;
    let current = *scroll_top.read();
    let visible = (viewport.read().0 - HEADER_HEIGHT).max(ROW_HEIGHT);
    let content_top = (current - HEADER_HEIGHT).max(0.0);
    let target = if row_top < content_top {
        row_top
    } else if row_top + ROW_HEIGHT > content_top + visible {
        row_top + ROW_HEIGHT - visible
    } else {
        return;
    };
    let next = (target + HEADER_HEIGHT).max(0.0);
    scroll_top.set(next);
    spawn(async move {
        let script = format!(
            "const el = document.querySelector('.ttable__body'); if (el) {{ el.scrollTop = {next}; }}"
        );
        let _ = document::eval(&script);
    });
}

#[cfg(test)]
mod tests {
    use super::{cell_value, menu_placement, DEFAULT_MENU_SIZE, MENU_MARGIN};
    use crate::format::SpeedUnit;
    use crate::persist::settings::ColumnKey;
    use crate::transmission::map::torrent_row;
    use serde_json::json;

    /// The Files cell is blank - never `0` - until a real `files` array says
    /// how many files there are (FR-033).
    #[test]
    fn the_files_cell_is_blank_when_the_count_is_unknown() {
        let unknown = torrent_row(&json!({ "hashString": "aa" }), false).expect("row");
        assert_eq!(cell_value(&unknown, ColumnKey::Files, SpeedUnit::Bytes), "");

        let known = torrent_row(
            &json!({ "hashString": "aa", "files": [ { "name": "a" }, { "name": "b" } ] }),
            false,
        )
        .expect("row");
        assert_eq!(cell_value(&known, ColumnKey::Files, SpeedUnit::Bytes), "2");
    }

    /// The menu and the window the placement cases share, unless a case says
    /// otherwise: a 220x400 menu in a 1000x800 window.
    const MENU: (f64, f64) = (220.0, 400.0);
    const VIEWPORT: (f64, f64) = (1000.0, 800.0);

    /// A click with room below and to the right is not moved.
    #[test]
    fn fits_below_and_to_the_right() {
        assert_eq!(
            menu_placement((100.0, 100.0), MENU, VIEWPORT),
            (100.0, 100.0)
        );
    }

    /// A click near the bottom flips the menu above the pointer.
    #[test]
    fn flips_above_when_it_would_overflow_the_bottom() {
        assert_eq!(
            menu_placement((100.0, 600.0), MENU, VIEWPORT),
            (100.0, 600.0 - MENU.1)
        );
    }

    /// A click near the right edge is pulled left, keeping the margin.
    #[test]
    fn clamps_against_the_right_edge() {
        assert_eq!(
            menu_placement((950.0, 100.0), MENU, VIEWPORT),
            (VIEWPORT.0 - MENU.0 - MENU_MARGIN, 100.0)
        );
    }

    /// A click inside the top-left margin is pushed out to it.
    #[test]
    fn clamps_against_the_left_and_top_margins() {
        assert_eq!(
            menu_placement((2.0, 3.0), MENU, VIEWPORT),
            (MENU_MARGIN, MENU_MARGIN)
        );
    }

    /// A window smaller than the menu on both axes pins the top-left corner,
    /// leaving the overflow to the stylesheet's height cap and scrollbar.
    #[test]
    fn pins_the_corner_when_the_viewport_is_smaller_than_the_menu() {
        assert_eq!(
            menu_placement((50.0, 50.0), (500.0, 600.0), (400.0, 300.0)),
            (MENU_MARGIN, MENU_MARGIN)
        );
    }

    /// A click exactly on the bottom-right corner still lands fully inside,
    /// with the margin on every edge it can keep.
    #[test]
    fn click_on_the_bottom_right_corner_stays_inside() {
        let (left, top) = menu_placement((1000.0, 800.0), MENU, VIEWPORT);
        assert_eq!(left, VIEWPORT.0 - MENU.0 - MENU_MARGIN);
        assert_eq!(top, VIEWPORT.1 - MENU.1 - MENU_MARGIN);
        assert!(left >= MENU_MARGIN);
        assert!(left + MENU.0 + MENU_MARGIN <= VIEWPORT.0);
        assert!(top >= MENU_MARGIN);
        assert!(top + MENU.1 + MENU_MARGIN <= VIEWPORT.1);
    }

    /// The flipped position still respects the top margin when the pointer is
    /// high but the menu is too tall to fit below it.
    #[test]
    fn flipped_menu_respects_the_top_margin() {
        assert_eq!(
            menu_placement((100.0, 300.0), MENU, (1000.0, 500.0)),
            (100.0, MENU_MARGIN)
        );
    }

    /// The fallback size has to place the menu like a measured one, because it
    /// is the size the first paint — the paint that decides visibility — uses.
    #[test]
    fn the_default_size_places_the_first_paint_inside_the_window() {
        let (left, top) = menu_placement((900.0, 700.0), DEFAULT_MENU_SIZE, VIEWPORT);
        assert!(left >= MENU_MARGIN);
        assert!(top >= MENU_MARGIN);
        assert!(left + DEFAULT_MENU_SIZE.0 <= VIEWPORT.0 - MENU_MARGIN);
        assert!(top + DEFAULT_MENU_SIZE.1 <= VIEWPORT.1 - MENU_MARGIN);
    }

    /// A window that has no size yet still gets a menu at the margin instead of
    /// a negative or non-finite position.
    #[test]
    fn an_unmeasured_window_pins_the_menu_to_the_margin() {
        assert_eq!(
            menu_placement((100.0, 200.0), DEFAULT_MENU_SIZE, (0.0, 0.0)),
            (MENU_MARGIN, MENU_MARGIN)
        );
    }
}
