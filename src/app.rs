//! The root component: state provider, event pump, theme, notices (T017).

use std::sync::{Arc, Mutex};

use dioxus::prelude::*;

use crate::persist::settings::{DisplaySize, SettingsStore, Theme};
use crate::platform;
use crate::route::Route;
use crate::state::{begin_add, AppState};
use crate::transmission::session::{CommandSender, EventStream};
use crate::transmission::types::{
    ActionResult, AddOutcome, ConnectionState, ErrorKind, Event, Notice, NoticeKind, TorrentId,
};
use crate::ui::menu::MenuBar;
use crate::ui::modals::ModalHost;
use crate::ui::settings::SettingsLayer;

/// The single stylesheet, compiled into the binary (T003).
///
/// The dioxus asset pipeline resolves \`asset!()\` through the CLI's asset
/// manifest, which is absent when the application is built with plain
/// \`cargo build\`; embedding the file keeps the stylesheet identical in both.
const APP_CSS: &str = include_str!("../assets/app.css");

/// The magnet link or .torrent path the application was launched with (FR-126).
#[derive(Clone, PartialEq, Debug)]
pub struct StartupArgument(pub Option<String>);

/// The worker's event stream, taken exactly once by the root component.
#[derive(Clone)]
pub struct EventStreamContext(pub Arc<Mutex<Option<EventStream>>>);

impl EventStreamContext {
    /// Wrap a fresh stream for the root component.
    pub fn new(stream: EventStream) -> Self {
        Self(Arc::new(Mutex::new(Some(stream))))
    }
}

/// The root component.
#[component]
pub fn App() -> Element {
    let store = use_context::<SettingsStore>();
    let mut state = use_context_provider(|| AppState::new(store.latest()));
    let stream = use_context::<EventStreamContext>();
    let commands = use_context::<CommandSender>();
    let startup = use_context::<StartupArgument>();
    let slot = use_hook(move || stream.0.clone());
    use_hook(move || {
        if let Some(argument) = startup.0.clone() {
            state.pending_magnet.set(Some(argument));
        }
    });

    let event_commands = commands.clone();
    use_future(move || {
        let slot = slot.clone();
        let commands = event_commands.clone();
        async move {
            let Some(mut stream) = slot.lock().ok().and_then(|mut slot| slot.take()) else {
                return;
            };
            while let Some(event) = stream.recv().await {
                apply_event(state, event);
                send_pending_magnet(state, &commands);
            }
        }
    });

    // The watched folder (FR-085, FR-086). The watcher is rebuilt whenever the
    // configured path changes, and polling it on the same event loop keeps the
    // add path identical to a manual one.
    let mut watcher = use_signal(|| None::<platform::startup::watch::Watcher>);
    let mut watch_dir = use_signal(String::new);
    use_effect(move || {
        let dir = state.settings.read().watch_directory.trim().to_string();
        if *watch_dir.peek() == dir {
            return;
        }
        watch_dir.set(dir.clone());
        if dir.is_empty() {
            watcher.set(None);
        } else {
            watcher.set(Some(platform::startup::watch::start(std::path::Path::new(
                &dir,
            ))));
        }
    });
    use_future(move || {
        let commands = commands.clone();
        async move {
            let mut state = state;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                let finished = match watcher.read().as_ref() {
                    Some(watcher) => watcher.poll(),
                    None => Vec::new(),
                };
                for path in finished {
                    if let Some(source) = platform::torrent_source_from(&path.to_string_lossy()) {
                        begin_add(&mut state, &commands, source, false);
                    }
                }
            }
        }
    });

    let (theme, size, sidebar) = {
        let settings = state.settings.read();
        (
            theme_name(settings.ui.theme),
            size_name(settings.ui.display_size, settings.ui.display_compact),
            if settings.ui.sidebar_collapsed {
                "collapsed"
            } else {
                "expanded"
            },
        )
    };

    rsx! {
        document::Title { "rustmission" }
        style { dangerous_inner_html: APP_CSS }
        div {
            // `.app-root` is the shell the stylesheet lays out; `data-compact`
            // and the other data attributes drive the metric switches.
            class: if state.modal.read().is_some() { "app-root app-root--modal-open" } else { "app-root" },
            "data-theme": theme,
            "data-size": size,
            "data-sidebar": sidebar,
            Router::<Route> {}
        }
        MenuBar {}
        ModalHost {}
        NoticesHost {}
        if *state.settings_open.read() {
            SettingsLayer {}
        }
    }
}

/// The \`data-theme\` value for the root element (FR-115).
fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

/// The \`data-size\` value for the root element (FR-116).
fn size_name(size: DisplaySize, compact: bool) -> &'static str {
    if compact {
        return "small";
    }
    match size {
        DisplaySize::Small => "small",
        DisplaySize::Normal => "normal",
        DisplaySize::Large => "large",
    }
}

/// Apply one worker event to the interface state (worker-protocol.md §4).
pub fn apply_event(mut state: AppState, event: Event) {
    match event {
        Event::ConnectionStateChanged(connection) => {
            let leaving = !matches!(
                connection,
                ConnectionState::Connected { .. } | ConnectionState::Lost { .. }
            );
            if leaving {
                state.rows.write().clear();
                state.selection.write().clear();
                state.details.write().close();
                state.free_space.set(None);
            }
            if let ConnectionState::Connected { server_id, .. } = &connection {
                state.active_server.set(Some(server_id.clone()));
            }
            // A lost connection means the next poll is still outstanding, which
            // is what the status area reports (FR-029).
            state.syncing.set(matches!(
                connection,
                ConnectionState::Connecting { .. } | ConnectionState::Lost { .. }
            ));
            state.connection.set(connection);
        }
        Event::ListSnapshot(snapshot) => {
            state.apply_snapshot(&snapshot);
            state.syncing.set(false);
        }
        Event::DetailsPayload {
            id,
            generation,
            payload,
        } => {
            let _ = generation;
            let mut details = state.details.write();
            if details.open.as_ref() == Some(&id) {
                details.payload = Some((id, payload));
                details.loading = false;
                details.error = None;
            }
        }
        Event::DetailsFailed { id, message } => {
            let mut details = state.details.write();
            if details.open.as_ref() == Some(&id) {
                details.loading = false;
                details.error = Some(message);
            }
        }
        Event::Availability { values, .. } => {
            let mut rows = state.rows.write();
            for (id, value) in values {
                if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
                    row.availability_percent = value;
                }
            }
        }
        Event::ActionFinished {
            action: _,
            ids: _,
            outcome,
        } => {
            if let ActionResult::Failed(kind) = outcome {
                state.notify(
                    NoticeKind::Error,
                    "Invalid action",
                    "The action could not be performed because the server responded with a faulty reply",
                );
                tracing::warn!("an action failed: {}", kind.sentence());
            }
        }
        Event::AddFinished {
            outcome,
            source_path,
        } => match &outcome {
            AddOutcome::Added => {
                let mut settings = state.settings.write();
                let remove = settings.auto_remove_torrents;
                if let Some(path) = &source_path {
                    if remove {
                        if let Err(message) = platform::files::delete_file(path) {
                            tracing::warn!("{message}");
                        }
                    }
                }
                let _ = &mut settings;
            }
            AddOutcome::Duplicate => state.notify(
                NoticeKind::Error,
                "Could not add torrent",
                "Could not add duplicate torrent to transmission",
            ),
            AddOutcome::MissingId => state.notify(
                NoticeKind::Error,
                "Could not add torrent",
                "Transmission did not return the added torrent id",
            ),
            AddOutcome::Failed(kind) => {
                state.notify(NoticeKind::Error, "Could not add torrent", kind.sentence());
            }
        },
        Event::FreeSpace(bytes) => state.free_space.set(Some(bytes)),
        Event::UpdateAvailable { version, url } => {
            state.notify(
                NoticeKind::Success,
                "Update available",
                format!("rustmission {version} is available: {url}"),
            );
        }
        Event::Notice(notice) => {
            state.notify(notice.kind, notice.title, notice.body);
        }
    }
}

/// Send a magnet that arrived before the connection came up (FR-126).
pub fn send_pending_magnet(mut state: AppState, commands: &CommandSender) {
    let pending = state.pending_magnet.read().clone();
    let Some(argument) = pending else {
        return;
    };
    if !state.connection.read().is_connected() {
        return;
    }
    let Some(source) = platform::torrent_source_from(&argument) else {
        state.pending_magnet.set(None);
        return;
    };
    state.pending_magnet.set(None);
    begin_add(&mut state, commands, source, false);
}

/// The toast host, stacked top-right (FR-058).
#[component]
fn NoticesHost() -> Element {
    let state = use_context::<AppState>();
    let notices: Vec<Notice> = state.notices.read().clone();
    rsx! {
        div { class: "toasts",
            for notice in notices {
                Toast { key: "{notice.id}", notice: notice.clone() }
            }
        }
    }
}

/// One toast: dismisses on click or automatically after six seconds (FR-058).
#[component]
fn Toast(notice: Notice) -> Element {
    let mut state = use_context::<AppState>();
    let id = notice.id;
    use_future(move || async move {
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        state.dismiss(id);
    });
    rsx! {
        div {
            class: "toast toast--{notice.kind.css()}",
            role: "status",
            onclick: move |_| state.dismiss(id),
            div { class: "toast__title", "{notice.title}" }
            div { class: "toast__body", "{notice.body}" }
        }
    }
}

/// The kind of a failed add, for callers that only have the kind.
pub fn add_failure_message(kind: ErrorKind) -> String {
    kind.sentence().to_string()
}

/// The id of a torrent whose details were requested, for callers that need it.
pub fn details_target(state: AppState) -> Option<TorrentId> {
    state.details.read().open.clone()
}
