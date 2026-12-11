//! The root component: state provider, event pump, theme, window title,
//! notices (T017, T082).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use dioxus::prelude::*;

use crate::indexer::session::{
    CommandSender as IndexerCommandsSender, EventStream as IndexerStream,
};
use crate::indexer::types::Event as IndexerEvent;
use crate::persist::settings::{ServerProfile, SettingsStore};
use crate::platform;
use crate::platform::magnet::{Inbox, Incoming};
use crate::route::Route;
use crate::state::{
    add_notice, begin_add, resolve_startup, size_attribute, theme_attribute, AppState, Modal, Sort,
    StartupDecision,
};
use crate::transmission::session::{CommandSender, EventStream};
use crate::transmission::types::{
    ActionResult, AddOutcome, Command, ConnectionState, ErrorKind, Event, Notice, NoticeKind,
    TorrentId, UPDATE_NOTICE_TITLE,
};
use crate::ui::menu::MenuBar;
use crate::ui::modals::ModalHost;
use crate::ui::search::SearchOverlay;
use crate::ui::settings::SettingsLayer;
use crate::ui::titlebar::use_titlebar_bridge;

/// The application name, as the window title and menus spell it (FR-114).
pub const APP_NAME: &str = "rustmission";

/// The single stylesheet, compiled into the binary (T003).
///
/// The dioxus asset pipeline resolves \`asset!()\` through the CLI's asset
/// manifest, which is absent when the application is built with plain
/// \`cargo build\`; embedding the file keeps the stylesheet identical in both.
const APP_CSS: &str = include_str!("../assets/app.css");

/// The worker's event stream, taken exactly once by the root component.
#[derive(Clone)]
pub struct EventStreamContext(pub Arc<Mutex<Option<EventStream>>>);

impl EventStreamContext {
    /// Wrap a fresh stream for the root component.
    pub fn new(stream: EventStream) -> Self {
        Self(Arc::new(Mutex::new(Some(stream))))
    }
}

/// The tracker worker's command channel, held as a context.
#[derive(Clone)]
pub struct IndexerCommands(pub IndexerCommandsSender);

/// The tracker worker's event stream, taken exactly once by the root component.
#[derive(Clone)]
pub struct IndexerEventStreamContext(pub Arc<Mutex<Option<IndexerStream>>>);

impl IndexerEventStreamContext {
    /// Wrap a fresh stream for the root component.
    pub fn new(stream: IndexerStream) -> Self {
        Self(Arc::new(Mutex::new(Some(stream))))
    }
}

/// The one-time startup notice the root component raises, if any (FR-102).
///
/// A corrupt document is already preserved as `settings.json.bak` and replaced
/// by defaults before the interface exists, so the fact of the reset is
/// carried to the root component here; `None` means the document loaded
/// cleanly and nothing is raised.
#[derive(Clone)]
pub struct StartupNotice(pub Option<Notice>);

/// The server the startup preference resolved to, decided once before the
/// first render.
///
/// `Start` reads this to choose between the full torrent page and the welcome
/// form without asking the worker for a connection state that has not arrived
/// yet. `None` means the preference resolved to the welcome form.
#[derive(Clone, Debug, PartialEq)]
pub struct StartupConnection(pub Option<ServerProfile>);

/// The notice for a corrupt document that was moved to `settings.json.bak`
/// and replaced by defaults (FR-102).
///
/// The id is a placeholder: `AppState::notify` assigns its own when the toast
/// is pushed.
pub fn reset_notice() -> Notice {
    Notice {
        id: 0,
        kind: NoticeKind::Warning,
        title: "Settings were reset".to_string(),
        body: "The settings document could not be read, so it was kept as settings.json.bak and defaults are in effect"
            .to_string(),
    }
}

/// The root component.
#[component]
pub fn App() -> Element {
    let store = use_context::<SettingsStore>();
    let mut state = use_context_provider(|| AppState::new(store.latest()));
    let stream = use_context::<EventStreamContext>();
    let commands = use_context::<CommandSender>();
    let inbox = use_context::<Inbox>();
    let startup_notice = use_context::<StartupNotice>();
    let slot = use_hook(move || stream.0.clone());

    // The startup preference picks what the window opens against (FR-012): a
    // default or latest server is connected to as soon as the interface
    // exists, and a preference that resolves to nothing leaves the welcome
    // form up. A background start (FR-124) connects the same way - its window
    // is hidden, not inert - so a handoff that arrived with the launch finds a
    // session to be added to.
    let startup = use_hook(|| resolve_startup(&state.settings.peek()));
    let startup_profile = match startup {
        StartupDecision::Connect(profile) => Some(*profile),
        StartupDecision::Welcome => None,
    };
    use_context_provider(|| StartupConnection(startup_profile.clone()));
    let startup_commands = commands.clone();
    use_hook(move || {
        if let Some(server) = startup_profile {
            state.last_server_id.set(Some(server.id.clone()));
            startup_commands.send(Command::Connect {
                server,
                password: None,
            });
        }
    });

    // A corrupt document was already moved to settings.json.bak and replaced
    // by defaults before the interface existed (FR-102), so the interface
    // raises that one-time notice here, on its first render.
    use_hook(move || {
        let mut state = state;
        if let Some(notice) = &startup_notice.0 {
            state.notify(notice.kind, notice.title.clone(), notice.body.clone());
        }
    });

    // The tray: built once on targets that offer one, and it is what offers
    // Show and Quit while the window is hidden (FR-121 - FR-123).
    platform::tray::use_tray();

    // The title row is the window's drag handle where the system title bar is
    // gone (macOS), and this reports whether it has to reserve the traffic
    // lights' corner (docs/ui.md §Window chrome).
    use_titlebar_bridge();
    let titlebar_overlay = platform::chrome::use_titlebar_overlay();

    // Closing hides the window while close-to-tray is on and quits when it is
    // off. `src/main.rs` starts the application with the same behaviour; this
    // keeps the open window coherent when the setting is changed (FR-122).
    use_effect(move || {
        let close_to_tray = state.settings.read().close_to_tray;
        platform::tray::set_close_to_tray(close_to_tray);
    });

    // The second worker answers tracker questions. It is a separate stream
    // because a slow tracker must never delay a list refresh (SPEC.md
    // §Indexers and tracker search).
    let indexer_stream = use_context::<IndexerEventStreamContext>();
    let indexer_slot = use_hook(move || indexer_stream.0.clone());
    use_future(move || {
        let slot = indexer_slot.clone();
        async move {
            let Some(mut stream) = slot.lock().ok().and_then(|mut slot| slot.take()) else {
                return;
            };
            while let Some(event) = stream.recv().await {
                apply_indexer_event(state, event);
            }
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

    // Every handoff that arrived outside the interface - the launch argument,
    // a URL the operating system opened, a second launch's forwarding - waits
    // here for a connection (FR-125 - FR-127). One magnet is parked at a time,
    // so a second one queues behind it instead of replacing it, and
    // `send_pending_magnet` adds each one as soon as a server is connected.
    let mut raise = use_signal(|| false);
    let inbox_commands = commands.clone();
    use_future(move || {
        let inbox = inbox.clone();
        let commands = inbox_commands.clone();
        let mut raise = raise;
        async move {
            let mut state = state;
            let mut queue: VecDeque<String> = VecDeque::new();
            loop {
                for incoming in inbox.drain() {
                    match incoming {
                        Incoming::Add(argument) => {
                            tracing::debug!("holding a handed-over source until a server is up");
                            queue.push_back(argument);
                        }
                        // The window call itself belongs on the event loop
                        // thread, so it is asked for through an effect.
                        Incoming::Show => raise.set(true),
                    }
                }
                if state.pending_magnet.peek().is_none() {
                    if let Some(argument) = queue.pop_front() {
                        state.pending_magnet.set(Some(argument));
                    }
                }
                send_pending_magnet(state, &commands);
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
    });

    // A second launch with nothing to add raises the window (FR-127); the
    // request comes off the inbox thread, so the window call happens here, in
    // an effect that runs on the event loop thread.
    use_effect(move || {
        if raise() {
            raise.set(false);
            platform::tray::show_window();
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

    // The shell's state attributes and the window title (FR-114 - FR-117).
    let (theme, size, sidebar, title) = {
        let settings = state.settings.read();
        let connection = state.connection.read();
        let profile = state
            .active_server
            .read()
            .clone()
            .and_then(|id| settings.server(&id).cloned());
        (
            theme_attribute(settings.ui.theme),
            size_attribute(settings.ui.display_size, settings.ui.display_compact),
            if settings.ui.sidebar_collapsed {
                "collapsed"
            } else {
                "expanded"
            },
            window_title(&connection, profile.as_ref()),
        )
    };

    rsx! {
        // On desktop `document::Title` sets the native window title (FR-114).
        document::Title { "{title}" }
        style { dangerous_inner_html: APP_CSS }
        div {
            // `.app-root` is the shell the stylesheet lays out; the data
            // attributes drive the theme, the metric switches, and the space
            // the traffic lights take out of the title row on macOS; the
            // overlays live inside it so they inherit all of them.
            class: if state.modal.read().is_some() || *state.search_open.read() {
                "app-root app-root--modal-open"
            } else {
                "app-root"
            },
            "data-theme": theme,
            "data-size": size,
            "data-sidebar": sidebar,
            "data-titlebar": if *titlebar_overlay.read() { "overlay" } else { "plain" },
            Router::<Route> {}
            MenuBar {}
            ModalHost {}
            NoticesHost {}
            if *state.settings_open.read() {
                SettingsLayer {}
            }
            if *state.search_open.read() {
                SearchOverlay {}
            }
        }
    }
}

/// The window title: the application name alone while nothing is connected,
/// and the application name plus the active profile's name - or its host when
/// the name is empty - while connected (FR-114).
pub fn window_title(connection: &ConnectionState, profile: Option<&ServerProfile>) -> String {
    if !connection.is_connected() {
        return APP_NAME.to_string();
    }
    match profile.map(profile_label) {
        Some(label) if !label.is_empty() => format!("{APP_NAME} — {label}"),
        _ => APP_NAME.to_string(),
    }
}

/// The profile's custom name, or its host when the name is empty (FR-114).
fn profile_label(profile: &ServerProfile) -> &str {
    let name = profile.name.trim();
    if name.is_empty() {
        profile.host.trim()
    } else {
        name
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
            if let Some(server_id) = connection.server_id() {
                state.last_server_id.set(Some(server_id.to_string()));
            }
            if let ConnectionState::Connected { server_id, .. } = &connection {
                state.active_server.set(Some(server_id.clone()));
                if let Some(profile) = state.settings.read().server(server_id).cloned() {
                    state.sort.set(Sort::from_profile(&profile));
                }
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
        Event::FileCounts { values, .. } => {
            let mut rows = state.rows.write();
            for (id, value) in values {
                if let Some(row) = rows.iter_mut().find(|row| row.id == id) {
                    row.file_count = value;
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
        } => {
            // The local file is a deletion candidate only after a real upload
            // and only when auto-remove is on (FR-082).
            if matches!(outcome, AddOutcome::Added) {
                let remove = state.settings.write().auto_remove_torrents;
                if let Some(path) = &source_path {
                    if remove {
                        if let Err(message) = platform::files::delete_file(path) {
                            tracing::warn!("{message}");
                        }
                    }
                }
            }
            // Every other outcome is a toast; the daemon's own words carry the
            // reason and a duplicate is never styled as a failure (FR-080).
            if let Some((kind, title, body)) = add_notice(&outcome) {
                state.notify(kind, title, body);
            }
        }
        Event::FreeSpace(bytes) => state.free_space.set(Some(bytes)),
        Event::CertificateRejected {
            server_id,
            description,
        } => {
            // The connection is not up and is not treated as one; the user
            // alone decides whether to trust the certificate (FR-017).
            state.open_modal(Modal::CertificateTrust {
                server_id,
                description,
            });
        }
        Event::UpdateAvailable { version, url } => {
            state.notify(
                NoticeKind::Success,
                UPDATE_NOTICE_TITLE,
                format!("{APP_NAME} {version} is available: {url}"),
            );
        }
        Event::Notice(notice) => {
            state.notify(notice.kind, notice.title, notice.body);
        }
    }
}

/// Apply one tracker worker event to the interface state.
pub fn apply_indexer_event(mut state: AppState, event: IndexerEvent) {
    match event {
        IndexerEvent::Indexers(indexers) => {
            state.indexers.set(indexers);
        }
        IndexerEvent::SearchDone(outcome) => {
            // One sentence only when every tracker failed: a release list from
            // one tracker means "no releases matched" is the honest answer for
            // the others, and each failure is already on its own line.
            let failure = if outcome.all_failed() {
                outcome.first_error()
            } else {
                None
            };
            let mut search = state.search.write();
            search.running = false;
            search.indexers = outcome.indexers;
            search.results = outcome.results;
            search.truncated = outcome.truncated;
            search.error = failure;
        }
        IndexerEvent::KeyFailed { message, .. } => {
            tracing::warn!(%message, "the tracker key could not be stored");
            state.notify(
                NoticeKind::Warning,
                "Could not save the tracker key",
                "The key was not written to the system keychain, so searches will keep asking for it."
                    .to_string(),
            );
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
        div { class: "toast-host",
            for notice in notices {
                Toast { key: "{notice.id}", notice: notice.clone() }
            }
        }
    }
}

/// One toast: dismisses on click or automatically after six seconds (FR-058).
///
/// An update notice also offers its release page in the browser (FR-129).
#[component]
fn Toast(notice: Notice) -> Element {
    let mut state = use_context::<AppState>();
    let id = notice.id;
    let action_url = notice.action_url().map(str::to_string);
    use_future(move || async move {
        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
        state.dismiss(id);
    });
    rsx! {
        div {
            class: "toast toast--{notice.kind.css()}",
            role: "status",
            onclick: move |_| state.dismiss(id),
            div { class: "toast__content",
                div { class: "toast__title", "{notice.title}" }
                div { class: "toast__body", "{notice.body}" }
            }
            if let Some(url) = action_url {
                button {
                    class: "toast__action",
                    onclick: move |evt: dioxus::prelude::Event<MouseData>| {
                        // Opening the page must not be the click that dismisses
                        // the notice.
                        evt.stop_propagation();
                        if let Err(message) = platform::open_url(&url) {
                            tracing::warn!("{message}");
                        }
                    },
                    "Open release page"
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, host: &str) -> ServerProfile {
        ServerProfile {
            name: name.to_string(),
            host: host.to_string(),
            ..Default::default()
        }
    }

    fn connected() -> ConnectionState {
        ConnectionState::Connected {
            server_id: "s1".to_string(),
            version: "4.0.6".to_string(),
            free_disk_space: None,
        }
    }

    #[test]
    fn title_names_the_profile_only_while_connected() {
        assert_eq!(
            window_title(&connected(), Some(&profile("Seedbox", "10.0.0.5"))),
            "rustmission — Seedbox"
        );
        // An empty custom name falls back to the host.
        assert_eq!(
            window_title(&connected(), Some(&profile("  ", "10.0.0.5"))),
            "rustmission — 10.0.0.5"
        );
        assert_eq!(window_title(&connected(), None), "rustmission");
        assert_eq!(
            window_title(
                &ConnectionState::Connecting {
                    server_id: "s1".to_string(),
                },
                Some(&profile("Seedbox", "10.0.0.5")),
            ),
            "rustmission"
        );
        assert_eq!(
            window_title(
                &ConnectionState::Lost {
                    server_id: "s1".to_string(),
                    since: 0,
                },
                Some(&profile("Seedbox", "10.0.0.5")),
            ),
            "rustmission"
        );
        assert_eq!(
            window_title(&ConnectionState::Disconnected, None),
            "rustmission"
        );
    }

    #[test]
    fn notice_actions_only_follow_update_notices() {
        let update = Notice {
            id: 1,
            kind: NoticeKind::Success,
            title: UPDATE_NOTICE_TITLE.to_string(),
            body: format!(
                "rustmission 0.2.0 is available: {}",
                "https://example.test/rel"
            ),
        };
        assert_eq!(update.action_url(), Some("https://example.test/rel"));
        let other = Notice {
            title: "Torrent added".to_string(),
            ..update.clone()
        };
        assert_eq!(other.action_url(), None);
        let no_url = Notice {
            body: "rustmission 0.2.0 is available".to_string(),
            ..update.clone()
        };
        assert_eq!(no_url.action_url(), None);
    }

    #[test]
    fn a_reset_notice_warns_and_names_the_backup() {
        let notice = reset_notice();
        assert_eq!(notice.kind, NoticeKind::Warning);
        assert!(
            notice.body.contains("settings.json.bak"),
            "the body must name the preserved document: {}",
            notice.body
        );
    }
}
