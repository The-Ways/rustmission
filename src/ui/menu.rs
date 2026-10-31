//! The application menu (T056; FR-055 - FR-057).
//!
//! The menu is native, so it is built once in `main` and handed to the desktop
//! configuration; this module owns the item ids, the structure, and the
//! dispatch of a menu event into the same commands the buttons send.

use std::cell::RefCell;
use std::str::FromStr;

use dioxus::desktop::muda::accelerator::Accelerator;
use dioxus::desktop::muda::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use dioxus::desktop::use_muda_event_handler;
use dioxus::prelude::*;

use crate::persist::settings::Settings;
use crate::state::{AppState, Modal};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId};

/// The Actions menu title while there is nothing to act on (FR-057).
pub const NO_ACTIONS: &str = "No actions available";

/// Every menu item id the application dispatches on.
pub mod id {
    pub const SETTINGS: &str = "app.settings";
    pub const ADD: &str = "file.add";
    pub const ADD_ADVANCED: &str = "file.add-advanced";
    pub const PASTE_URL: &str = "file.paste-url";
    pub const PASTE_URL_ADVANCED: &str = "file.paste-url-advanced";
    /// Quit on Windows and Linux, where the File menu owns Exit. macOS keeps
    /// the native application-menu Quit instead.
    pub const QUIT: &str = "file.quit";
    pub const FIND: &str = "edit.find";
    pub const SELECT_ALL: &str = "edit.select-all";
    pub const DETAILS: &str = "action.details";
    pub const START: &str = "action.start";
    pub const PAUSE: &str = "action.pause";
    pub const VERIFY: &str = "action.verify";
    pub const QUEUE_UP: &str = "action.queue-up";
    pub const QUEUE_DOWN: &str = "action.queue-down";
    pub const LOCATION: &str = "action.location";
    pub const LABEL: &str = "action.label";
    pub const LIMITS: &str = "action.limits";
    pub const RATIO: &str = "action.ratio";
    pub const REMOVE: &str = "action.remove";
    pub const REMOVE_DATA: &str = "action.remove-data";
    pub const PAUSE_ALL: &str = "action.pause-all";
    pub const RESUME_ALL: &str = "action.resume-all";
    pub const TRACKERS_SEARCH: &str = "trackers.search";
    pub const TRACKERS_INDEXERS: &str = "trackers.indexers";
    pub const FULL_SCREEN: &str = "view.full-screen";
    pub const RELOAD: &str = "view.reload";
    pub const SERVER_SELECTION: &str = "server.selection";
    pub const SERVER_ADD: &str = "server.add";
    pub const SERVER_DEFAULT: &str = "server.set-default";
    pub const LEARN_MORE: &str = "help.learn-more";
    pub const CHECK_UPDATES: &str = "help.check-updates";
    /// A per-server switch item is `server.switch:<id>`.
    pub const SERVER_SWITCH_PREFIX: &str = "server.switch:";
}

/// The project page the Help menu points at.
const PROJECT_URL: &str = "https://github.com/The-Ways/rustmission";

thread_local! {
    /// The live menu, so the interface can re-sync its enabled state.
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
    /// The items whose enabled state follows the connection and the selection.
    static ACTION_ITEMS: RefCell<Vec<MenuItem>> = const { RefCell::new(Vec::new()) };
    /// The Actions submenu, whose title changes while disconnected.
    static ACTIONS_SUBMENU: RefCell<Option<Submenu>> = const { RefCell::new(None) };
    /// The per-server radio items, so the current server can be ticked.
    static SERVER_ITEMS: RefCell<Vec<(String, CheckMenuItem)>> = const { RefCell::new(Vec::new()) };
}

/// Build the whole application menu for the current settings (FR-055).
pub fn build_menu(settings: &Settings, connected: bool) -> Menu {
    let menu = Menu::new();

    if cfg!(target_os = "macos") {
        append_app_menu(&menu, settings);
    }
    append_file_menu(&menu);
    append_edit_menu(&menu);
    append_actions_menu(&menu, connected);
    append_trackers_menu(&menu);
    append_view_menu(&menu, settings);
    append_servers_menu(&menu, settings);
    append_window_menu(&menu);
    append_help_menu(&menu);

    install(menu.clone());
    menu
}

/// Keep a handle on the menu so the interface can re-sync it.
pub fn install(menu: Menu) {
    MENU.with(|slot| *slot.borrow_mut() = Some(menu));
}

/// The menu built by `main`, if it has been built yet.
pub fn current() -> Option<Menu> {
    MENU.with(|slot| slot.borrow().clone())
}

fn accel(text: &str) -> Option<Accelerator> {
    Accelerator::from_str(text).ok()
}

fn item(id: &str, text: &str, enabled: bool, accelerator: Option<&str>) -> MenuItem {
    MenuItem::with_id(id, text, enabled, accelerator.and_then(accel))
}

fn submenu(title: &str) -> Submenu {
    Submenu::new(title, true)
}

/// macOS owns the application submenu, including About, Services and Quit.
fn append_app_menu(menu: &Menu, settings: &Settings) {
    let _ = settings;
    let app = submenu("rustmission");
    let _ = app.append(&PredefinedMenuItem::about(Some("About rustmission"), None));
    let _ = app.append(&PredefinedMenuItem::separator());
    let _ = app.append(&item(id::SETTINGS, "Preferences…", true, Some("Cmd+,")));
    let _ = app.append(&PredefinedMenuItem::separator());
    let _ = app.append(&PredefinedMenuItem::services(Some("Services")));
    let _ = app.append(&PredefinedMenuItem::separator());
    let _ = app.append(&PredefinedMenuItem::hide(Some("Hide rustmission")));
    let _ = app.append(&PredefinedMenuItem::hide_others(Some("Hide Others")));
    let _ = app.append(&PredefinedMenuItem::show_all(Some("Show All")));
    let _ = app.append(&PredefinedMenuItem::separator());
    let _ = app.append(&PredefinedMenuItem::quit(Some("Quit rustmission")));
    let _ = menu.append(&app);
}

fn append_file_menu(menu: &Menu) {
    let file = submenu("File");
    let advanced = if cfg!(target_os = "macos") {
        "Cmd+Alt+O"
    } else {
        "CmdOrCtrl+Shift+O"
    };
    let _ = file.append(&item(id::ADD, "Add Torrent…", true, Some("CmdOrCtrl+O")));
    let _ = file.append(&item(
        id::ADD_ADVANCED,
        "Add Torrent (Advanced)…",
        true,
        Some(advanced),
    ));
    let _ = file.append(&PredefinedMenuItem::separator());
    let _ = file.append(&item(
        id::PASTE_URL,
        "Paste Torrent URL",
        true,
        Some("CmdOrCtrl+I"),
    ));
    let _ = file.append(&item(
        id::PASTE_URL_ADVANCED,
        "Paste Torrent URL (Advanced)",
        true,
        Some("CmdOrCtrl+Shift+I"),
    ));
    if !cfg!(target_os = "macos") {
        let _ = file.append(&PredefinedMenuItem::separator());
        let _ = file.append(&item(id::SETTINGS, "Settings…", true, Some("Ctrl+,")));
        let _ = file.append(&PredefinedMenuItem::separator());
        // `PredefinedMenuItem::quit` is handled natively only on macOS; muda
        // leaves it unsupported on Linux and its Windows fallback is a bare
        // quit message that never reaches this application's own exit path.
        // Exit is therefore a real item here and dispatches to the same window
        // close `platform::tray::quit` uses, so Quit always exits, close-to-tray
        // or not (FR-123, docs/ui.md §Menus).
        let _ = file.append(&item(id::QUIT, "Exit", true, Some("CmdOrCtrl+Q")));
    }
    let _ = menu.append(&file);
}

fn append_edit_menu(menu: &Menu) {
    let edit = submenu("Edit");
    let _ = edit.append(&PredefinedMenuItem::undo(Some("Undo")));
    let _ = edit.append(&PredefinedMenuItem::redo(Some("Redo")));
    let _ = edit.append(&PredefinedMenuItem::separator());
    let _ = edit.append(&PredefinedMenuItem::cut(Some("Cut")));
    let _ = edit.append(&PredefinedMenuItem::copy(Some("Copy")));
    let _ = edit.append(&PredefinedMenuItem::paste(Some("Paste")));
    let _ = edit.append(&PredefinedMenuItem::select_all(Some("Select All")));
    let _ = edit.append(&PredefinedMenuItem::separator());
    let _ = edit.append(&item(id::FIND, "Find…", true, Some("CmdOrCtrl+F")));
    let _ = menu.append(&edit);
}

/// The Actions menu; while disconnected it is disabled and says so (FR-057).
fn append_actions_menu(menu: &Menu, connected: bool) {
    let title = if connected { "Actions" } else { NO_ACTIONS };
    let actions = submenu(title);
    let mut items = Vec::new();
    let mut add = |id: &str, text: &str, accelerator: Option<&str>| {
        let entry = item(id, text, connected, accelerator);
        let _ = actions.append(&entry);
        items.push(entry);
    };
    add(id::DETAILS, "Torrent Details", Some("CmdOrCtrl+D"));
    let _ = actions.append(&PredefinedMenuItem::separator());
    add(id::START, "Start", None);
    add(id::PAUSE, "Pause", None);
    add(id::VERIFY, "Verify Local Data", None);
    let _ = actions.append(&PredefinedMenuItem::separator());
    add(id::QUEUE_UP, "Move Up Queue", None);
    add(id::QUEUE_DOWN, "Move Queue Down", None);
    let _ = actions.append(&PredefinedMenuItem::separator());
    add(id::LOCATION, "Set Location…", None);
    add(id::LABEL, "Set Label…", None);
    add(id::LIMITS, "Set Speed Limits…", None);
    add(id::RATIO, "Set Ratio…", None);
    let _ = actions.append(&PredefinedMenuItem::separator());
    add(id::REMOVE, "Remove Torrent", None);
    add(id::REMOVE_DATA, "Remove Torrent and Local Data", None);
    let _ = actions.append(&PredefinedMenuItem::separator());
    add(id::PAUSE_ALL, "Pause All", None);
    add(id::RESUME_ALL, "Resume All", None);
    let _ = menu.append(&actions);

    ACTION_ITEMS.with(|slot| *slot.borrow_mut() = items);
    ACTIONS_SUBMENU.with(|slot| *slot.borrow_mut() = Some(actions));
}

/// The Trackers menu: the two ways into the tracker feature.
fn append_trackers_menu(menu: &Menu) {
    let trackers = submenu("Trackers");
    let _ = trackers.append(&item(
        id::TRACKERS_SEARCH,
        "Search Trackers…",
        true,
        Some("CmdOrCtrl+K"),
    ));
    let _ = trackers.append(&item(
        id::TRACKERS_INDEXERS,
        "Indexer Manager…",
        true,
        Some("CmdOrCtrl+Shift+K"),
    ));
    let _ = menu.append(&trackers);
}

fn append_view_menu(menu: &Menu, settings: &Settings) {
    let view = submenu("View");
    let full_screen = if cfg!(target_os = "macos") {
        "Ctrl+Cmd+F"
    } else {
        "F11"
    };
    let _ = view.append(&item(
        id::FULL_SCREEN,
        "Toggle Full Screen",
        true,
        Some(full_screen),
    ));
    // Reloading is a development affordance, so it only exists in debug mode
    // (FR-056).
    if settings.debug_mode {
        let _ = view.append(&PredefinedMenuItem::separator());
        let _ = view.append(&item(id::RELOAD, "Reload", true, Some("CmdOrCtrl+R")));
    }
    let _ = menu.append(&view);
}

/// The Servers menu: the fixed entries, then a radio item per saved server.
fn append_servers_menu(menu: &Menu, settings: &Settings) {
    let servers = submenu("Servers");
    let _ = servers.append(&item(id::SERVER_SELECTION, "Server selection…", true, None));
    let _ = servers.append(&item(
        id::SERVER_ADD,
        "Add new server…",
        true,
        Some("CmdOrCtrl+N"),
    ));
    let _ = servers.append(&item(
        id::SERVER_DEFAULT,
        "Set current as default",
        true,
        None,
    ));
    let _ = servers.append(&PredefinedMenuItem::separator());

    let mut items = Vec::new();
    for (index, profile) in settings.servers.iter().enumerate() {
        let accelerator = crate::state::profile_accelerator(index);
        let entry = CheckMenuItem::with_id(
            format!("{}{}", id::SERVER_SWITCH_PREFIX, profile.id),
            profile.display_name(),
            true,
            profile.is_default,
            accelerator.as_deref().and_then(accel),
        );
        let _ = servers.append(&entry);
        items.push((profile.id.clone(), entry));
    }
    let _ = menu.append(&servers);
    SERVER_ITEMS.with(|slot| *slot.borrow_mut() = items);
}

fn append_window_menu(menu: &Menu) {
    let window = submenu("Window");
    let _ = window.append(&PredefinedMenuItem::minimize(Some("Minimize")));
    let _ = window.append(&PredefinedMenuItem::close_window(Some("Close")));
    if cfg!(target_os = "macos") {
        let _ = window.append(&PredefinedMenuItem::maximize(Some("Zoom")));
        let _ = window.append(&PredefinedMenuItem::separator());
        let _ = window.append(&PredefinedMenuItem::bring_all_to_front(Some(
            "Bring All to Front",
        )));
    }
    let _ = menu.append(&window);
}

fn append_help_menu(menu: &Menu) {
    let help = submenu("Help");
    let _ = help.append(&item(id::LEARN_MORE, "Learn More", true, None));
    let _ = help.append(&item(id::CHECK_UPDATES, "Check For Updates", true, None));
    let _ = menu.append(&help);
}

/// Re-apply the state-dependent parts of the menu: the Actions submenu's title
/// and enabled state, and the server radio ticks (FR-057).
pub fn refresh(settings: &Settings, connected: bool) {
    ACTIONS_SUBMENU.with(|slot| {
        if let Some(submenu) = slot.borrow().as_ref() {
            submenu.set_text(if connected { "Actions" } else { NO_ACTIONS });
        }
    });
    ACTION_ITEMS.with(|slot| {
        for entry in slot.borrow().iter() {
            entry.set_enabled(connected);
        }
    });
    SERVER_ITEMS.with(|slot| {
        for (id, entry) in slot.borrow().iter() {
            let is_default = settings
                .servers
                .iter()
                .any(|profile| profile.id == *id && profile.is_default);
            entry.set_checked(is_default);
        }
    });
}

/// What a menu item asked the application to do.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuCommand {
    Settings,
    Add { advanced: bool },
    PasteUrl { advanced: bool },
    Quit,
    Find,
    SelectAll,
    Details,
    Action(TorrentAction),
    PauseAll,
    ResumeAll,
    TrackerSearch,
    Indexers,
    FullScreen,
    Reload,
    ServerSelection,
    AddServer,
    SetDefaultServer,
    SwitchServer(String),
    LearnMore,
    CheckUpdates,
}

/// Turn a menu id back into the command it stands for.
pub fn command_for(raw: &str) -> Option<MenuCommand> {
    use id::*;
    if let Some(server) = raw.strip_prefix(SERVER_SWITCH_PREFIX) {
        return Some(MenuCommand::SwitchServer(server.to_string()));
    }
    Some(match raw {
        SETTINGS => MenuCommand::Settings,
        ADD => MenuCommand::Add { advanced: false },
        ADD_ADVANCED => MenuCommand::Add { advanced: true },
        PASTE_URL => MenuCommand::PasteUrl { advanced: false },
        PASTE_URL_ADVANCED => MenuCommand::PasteUrl { advanced: true },
        QUIT => MenuCommand::Quit,
        FIND => MenuCommand::Find,
        SELECT_ALL => MenuCommand::SelectAll,
        DETAILS => MenuCommand::Details,
        START => MenuCommand::Action(TorrentAction::Start),
        PAUSE => MenuCommand::Action(TorrentAction::Stop),
        VERIFY => MenuCommand::Action(TorrentAction::Verify),
        QUEUE_UP => MenuCommand::Action(TorrentAction::QueueUp),
        QUEUE_DOWN => MenuCommand::Action(TorrentAction::QueueDown),
        LOCATION => MenuCommand::Action(TorrentAction::SetLocation {
            location: String::new(),
        }),
        LABEL => MenuCommand::Action(TorrentAction::SetLabel { label: None }),
        LIMITS => MenuCommand::Action(TorrentAction::SetSpeedLimits {
            download_kbps: None,
            upload_kbps: None,
        }),
        RATIO => MenuCommand::Action(TorrentAction::SetRatio { limit: 0.0 }),
        REMOVE => MenuCommand::Action(TorrentAction::Remove),
        REMOVE_DATA => MenuCommand::Action(TorrentAction::RemoveWithData),
        PAUSE_ALL => MenuCommand::PauseAll,
        RESUME_ALL => MenuCommand::ResumeAll,
        TRACKERS_SEARCH => MenuCommand::TrackerSearch,
        TRACKERS_INDEXERS => MenuCommand::Indexers,
        FULL_SCREEN => MenuCommand::FullScreen,
        RELOAD => MenuCommand::Reload,
        SERVER_SELECTION => MenuCommand::ServerSelection,
        SERVER_ADD => MenuCommand::AddServer,
        SERVER_DEFAULT => MenuCommand::SetDefaultServer,
        LEARN_MORE => MenuCommand::LearnMore,
        CHECK_UPDATES => MenuCommand::CheckUpdates,
        _ => return None,
    })
}

/// Whether a command needs a selection before it can run.
pub fn needs_selection(command: &MenuCommand) -> bool {
    matches!(
        command,
        MenuCommand::Details
            | MenuCommand::Action(TorrentAction::Start)
            | MenuCommand::Action(TorrentAction::Stop)
            | MenuCommand::Action(TorrentAction::Verify)
            | MenuCommand::Action(TorrentAction::QueueUp)
            | MenuCommand::Action(TorrentAction::QueueDown)
            | MenuCommand::Action(TorrentAction::Remove)
            | MenuCommand::Action(TorrentAction::RemoveWithData)
    )
}

/// The four dialogs the Actions menu opens share the selection as their target.
fn modal_for(command: &MenuCommand, ids: Vec<TorrentId>) -> Option<Modal> {
    match command {
        MenuCommand::Action(TorrentAction::SetLocation { .. }) => Some(Modal::Location { ids }),
        MenuCommand::Action(TorrentAction::SetLabel { .. }) => Some(Modal::Label { ids }),
        MenuCommand::Action(TorrentAction::SetSpeedLimits { .. }) => {
            Some(Modal::SpeedLimits { ids })
        }
        MenuCommand::Action(TorrentAction::SetRatio { .. }) => Some(Modal::Ratio { ids }),
        _ => None,
    }
}

/// Run a menu command against the application state.
pub fn run(command: MenuCommand, mut state: AppState, commands: &CommandSender) {
    let connected = state.connection.read().is_connected();
    let ids = state.selection.read().ordered();
    let has_selection = !ids.is_empty();

    if needs_selection(&command) && (!has_selection || !connected) {
        return;
    }

    if let Some(modal) = modal_for(&command, ids.clone()) {
        state.open_modal(modal);
        return;
    }

    match command {
        MenuCommand::Settings => state.settings_open.set(true),
        // Exit/Quit leaves the process through the same window close the tray
        // uses, which works with close-to-tray on and off on every platform
        // (FR-123).
        MenuCommand::Quit => crate::platform::tray::quit(),
        MenuCommand::Add { advanced } => add_from_picker(state, commands, advanced),
        MenuCommand::PasteUrl { advanced } => paste_url(state, commands, advanced),
        MenuCommand::Find => state.focus_search.set(true),
        MenuCommand::SelectAll => {
            let order = state.visible_ids();
            state.selection.write().select_all(&order);
        }
        MenuCommand::Details => {
            if let Some(id) = ids.first().cloned() {
                state.open_details(commands, id);
            }
        }
        MenuCommand::Action(action) => {
            commands.send(Command::TorrentAction { action, ids });
        }
        MenuCommand::PauseAll => {
            commands.send(Command::TorrentAction {
                action: TorrentAction::Stop,
                ids: Vec::new(),
            });
        }
        MenuCommand::ResumeAll => {
            commands.send(Command::TorrentAction {
                action: TorrentAction::Start,
                ids: Vec::new(),
            });
        }
        MenuCommand::TrackerSearch => state.search_open.set(true),
        // The menu is a sibling of `Router`, so `use_navigator()` panics on the
        // first frame. `root_router` is the context the router stores on the
        // virtual-dom root, and a click only happens after that mount.
        MenuCommand::Indexers => {
            if let Some(router) = dioxus::router::root_router() {
                router.push(crate::route::Route::Indexers {});
            }
        }
        MenuCommand::FullScreen => toggle_full_screen(),
        MenuCommand::Reload => {
            let _ = document::eval("window.location.reload();");
        }
        MenuCommand::ServerSelection => {
            state.settings_tab.set("servers".to_string());
            state.settings_open.set(true);
        }
        MenuCommand::AddServer => {
            state.settings_tab.set("servers".to_string());
            state.settings_open.set(true);
        }
        MenuCommand::SetDefaultServer => {
            let active = state.active_server.read().clone();
            if let Some(id) = active {
                let mut settings = state.settings.read().clone();
                if crate::state::set_default_profile(&mut settings, &id) {
                    state.settings.set(settings);
                }
            }
        }
        MenuCommand::SwitchServer(id) => {
            let profile = state.settings.read().server(&id).cloned();
            if let Some(profile) = profile {
                commands.send(Command::Connect {
                    server: profile,
                    password: None,
                });
            }
        }
        MenuCommand::LearnMore => {
            if let Err(message) = crate::platform::open_url(PROJECT_URL) {
                tracing::warn!("{message}");
            }
        }
        MenuCommand::CheckUpdates => {
            commands.send(Command::CheckForUpdates);
        }
    }
}

/// The Add Torrent command: pick one or more `.torrent` files and route each
/// one through the shared add path (FR-074, FR-084).
fn add_from_picker(mut state: AppState, commands: &CommandSender, advanced: bool) {
    for path in crate::platform::files::pick_torrent_files() {
        let Some(source) = crate::platform::torrent_source_from(&path.to_string_lossy()) else {
            state.notify(
                crate::transmission::types::NoticeKind::Warning,
                "Nothing to add",
                "The selected file could not be read.",
            );
            continue;
        };
        crate::state::begin_add(&mut state, commands, source, advanced);
    }
}

/// Paste a magnet or URL from the clipboard, or warn that it held nothing
/// usable (FR-083).
fn paste_url(mut state: AppState, commands: &CommandSender, advanced: bool) {
    let text = arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_text())
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());

    match text {
        Some(text) if crate::platform::magnet::is_magnet(&text) => {
            crate::state::begin_add(
                &mut state,
                commands,
                crate::transmission::types::TorrentSource::Magnet(text),
                advanced,
            );
        }
        Some(text) if text.starts_with("http://") || text.starts_with("https://") => {
            crate::state::begin_add(
                &mut state,
                commands,
                crate::transmission::types::TorrentSource::Url(text),
                advanced,
            );
        }
        Some(_) => state.notify(
            crate::transmission::types::NoticeKind::Warning,
            "Nothing to add",
            "The clipboard does not hold a magnet link or torrent URL.",
        ),
        None => state.notify(
            crate::transmission::types::NoticeKind::Warning,
            "Nothing to add",
            "The clipboard is empty.",
        ),
    }
}

/// Flip the window between full screen and its previous size.
fn toggle_full_screen() {
    let window = dioxus::desktop::window();
    let next = if window.window.fullscreen().is_some() {
        None
    } else {
        Some(dioxus::desktop::tao::window::Fullscreen::Borderless(None))
    };
    window.window.set_fullscreen(next);
}

/// Installs the native menu event handler and keeps the menu in step with the
/// connection and the settings; renders nothing itself (FR-055 - FR-057).
#[component]
pub fn MenuBar() -> Element {
    let state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    use_muda_event_handler(move |event: &dioxus::desktop::muda::MenuEvent| {
        let raw = event.id().0.clone();
        if let Some(command) = command_for(&raw) {
            run(command, state, &commands);
        }
    });

    use_effect(move || {
        let settings = state.settings.read().clone();
        let connected = state.connection.read().is_connected();
        refresh(&settings, connected);
    });

    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::IndexerCommands;
    use crate::persist::settings::{Settings, SettingsStore};
    use crate::route::Route;
    use crate::state::AppState;

    /// The File menu's Exit is a real item, not a predefined one: it reaches
    /// `run` and quits through the tray's window close (FR-123).
    #[test]
    fn exit_maps_to_quit_without_a_selection() {
        assert_eq!(command_for(id::QUIT), Some(MenuCommand::Quit));
        assert!(!needs_selection(&MenuCommand::Quit));
    }

    /// The predefined Quit on macOS never carries our id, so no command is
    /// built for it; AppKit handles it.
    #[test]
    fn quit_ids_are_the_ones_the_menu_builds() {
        assert_eq!(id::QUIT, "file.quit");
        assert!(command_for("quit").is_none());
    }

    /// Overlays sit beside `Router`, where `use_navigator` panics. Navigating
    /// through `root_router` from that sibling must mount and change the route.
    #[component]
    fn RouterSibling() -> Element {
        use_hook(|| {
            if let Some(router) = dioxus::router::root_router() {
                router.push(Route::Indexers {});
            }
        });
        rsx! {}
    }

    fn router_shell() -> Element {
        // The worker checks for updates on start when this is on, and this
        // test only cares that the shell mounts.
        let settings = Settings {
            automatic_updates: false,
            ..Settings::default()
        };
        let path =
            std::env::temp_dir().join(format!("rustmission-router-sibling-{}", std::process::id()));
        let store = SettingsStore::new(path, settings.clone());
        let state = AppState::new(settings);
        let (commands, _events) = crate::transmission::session::start(store.clone());
        let (indexer_commands, _indexer_events) = crate::indexer::session::start(store.clone());
        use_context_provider(|| store);
        use_context_provider(|| state);
        use_context_provider(|| commands);
        use_context_provider(|| IndexerCommands(indexer_commands));
        rsx! {
            Router::<Route> {}
            RouterSibling {}
        }
    }

    #[test]
    fn a_router_sibling_can_navigate_with_root_router() {
        let mut vdom = VirtualDom::new(router_shell);
        vdom.rebuild_in_place();
        // The push dirties the router; apply that before reading the route.
        let _ = vdom.render_immediate_to_vec();
        // `current()` reads history through the scope stack. `in_runtime` leaves
        // that stack empty, so the read has to run inside the root scope.
        let route = vdom.in_scope(ScopeId::ROOT, || {
            dioxus::router::root_router()
                .expect("the router is mounted")
                .current::<Route>()
        });
        assert_eq!(route, Route::Indexers {});
    }
}
