//! The docked details panel and its four tabs (FR-087 - FR-092, FR-097, FR-098).
//!
//! The panel is docked under the table whenever a torrent is open. It owns the
//! frame, the resizable top edge, the tab strip, and the empty, loading, and
//! error states; the tab bodies live in the sibling modules.

pub mod files;
pub mod info;
pub mod peers;
pub mod trackers;

use dioxus::prelude::*;

use crate::persist::settings::SettingsStore;
use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, DetailsView};
use crate::ui::details::files::FilesTab;
use crate::ui::details::info::InfoTab;
use crate::ui::details::peers::PeersTab;
use crate::ui::details::trackers::TrackersTab;

/// The shortest the panel may be dragged to (FR-087, and the same number the
/// stylesheet clamps with `--details-min-height`).
pub const MIN_HEIGHT: u32 = 160;

/// The tallest the panel may be dragged to, as a fraction of the window.
pub const MAX_HEIGHT_FRACTION: f64 = 0.70;

/// The window's logical height, so the 70% limit is the real one rather than a
/// viewport unit that a scrollbar could shrink.
fn window_height() -> f64 {
    let context = dioxus::desktop::window();
    let size = context.window.inner_size();
    let scale = context.window.scale_factor();
    (size.height as f64 / scale).max(f64::from(MIN_HEIGHT))
}

/// Clamp a dragged height into the documented range (FR-087).
fn clamp_height(height: f64) -> u32 {
    let max = (window_height() * MAX_HEIGHT_FRACTION).max(f64::from(MIN_HEIGHT));
    let clamped = height.round().clamp(f64::from(MIN_HEIGHT), max.round());
    clamped as u32
}

/// Write the dragged height back to the settings document (FR-087).
fn persist_height(state: &mut AppState, store: &SettingsStore, height: u32) {
    let mut settings = state.settings.read().clone();
    settings.ui.details_height_px = height;
    settings.normalize();
    state.settings.set(settings.clone());
    store.save(settings);
}

/// The docked details panel.
#[component]
pub fn DetailsPanel() -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<SettingsStore>();

    // The pointer origin and the height it started from, while the top edge is
    // being dragged; `None` the rest of the time.
    let mut dragging = use_signal(|| None::<(f64, u32)>);
    // The height being dragged to, which is only committed on release so a drag
    // does not rewrite settings.json on every mouse move.
    let mut live = use_signal(|| None::<u32>);

    let details = state.details.read().clone();
    let view = details.view();
    let open = details.is_open();
    let error = details.error.clone();
    let loading = details.loading;
    let has_payload = details.current().is_some();
    let height = live().unwrap_or(state.settings.read().ui.details_height_px);

    let store_up = store.clone();
    let store_leave = store.clone();
    let commands_close = commands.clone();

    rsx! {
        section {
            class: if dragging().is_some() { "details details--resizing" } else { "details" },
            style: "--details-height: {height}px",
            onpointermove: move |evt: Event<PointerData>| {
                if let Some((origin_y, origin_height)) = dragging() {
                    let moved = origin_y - evt.client_coordinates().y;
                    live.set(Some(clamp_height(f64::from(origin_height) + moved)));
                }
            },
            onpointerup: move |_| {
                if dragging().is_some() {
                    dragging.set(None);
                    if let Some(height) = live() {
                        live.set(None);
                        persist_height(&mut state, &store_up, height);
                    }
                }
            },
            div {
                class: "details__grip",
                title: "Drag to resize",
                onpointerdown: move |evt: Event<PointerData>| {
                    evt.prevent_default();
                    dragging.set(Some((evt.client_coordinates().y, height)));
                },
                // A release outside the window still ends the drag.
                onpointerleave: move |_| {
                    if dragging().is_some() {
                        dragging.set(None);
                        if let Some(height) = live() {
                            live.set(None);
                            persist_height(&mut state, &store_leave, height);
                        }
                    }
                },
            }
            div { class: "details__tabs",
                for tab in DetailsView::ALL {
                    // A child component, because an rsx `for` body is an FnMut
                    // and may not move a non-Copy context out of itself.
                    DetailsTabButton { key: "{tab.key()}", tab, active: tab == view }
                }
                div { class: "details__actions",
                    button {
                        class: "btn btn--ghost btn--icon",
                        title: "Close details",
                        onclick: move |_| {
                            state.details.write().close();
                            commands_close.send(Command::DetailsClose);
                        },
                        "×"
                    }
                }
            }
            div { class: "details__body",
                if !open {
                    // The open torrent left the list, or nothing was opened yet.
                    div { class: "details__empty", "Select a torrent to view its details." }
                } else {
                    if let Some(message) = error {
                        div { class: "details__error", "{message}" }
                    }
                    if loading && !has_payload {
                        div { class: "details__loading", div { class: "spin spinner" } }
                    } else {
                        match view {
                            DetailsView::Info => rsx! { InfoTab {} },
                            DetailsView::Files => rsx! { FilesTab {} },
                            DetailsView::Peers => rsx! { PeersTab {} },
                            DetailsView::Trackers => rsx! { TrackersTab {} },
                        }
                    }
                }
            }
        }
    }
}

/// One tab in the details strip: switches the view, remembers it for the
/// session, and tells the worker which field set to fetch (FR-088, FR-090).
#[component]
fn DetailsTabButton(tab: DetailsView, active: bool) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<SettingsStore>();

    rsx! {
        button {
            class: if active { "details__tab details__tab--active" } else { "details__tab" },
            onclick: move |_| {
                let mut details = state.details.write();
                // A different view means a different field set, so the payload
                // in hand is stale (FR-090, FR-097).
                if details.view() != tab {
                    details.payload = None;
                    details.loading = true;
                    details.error = None;
                }
                details.view = Some(tab);
                drop(details);
                let mut settings = state.settings.read().clone();
                settings.ui.details_tab = tab.key().to_string();
                state.settings.set(settings.clone());
                store.save(settings);
                commands.send(Command::DetailsViewChanged { view: tab });
            },
            "{tab.label()}"
        }
    }
}
