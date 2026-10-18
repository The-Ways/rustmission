//! The tray icon (FR-121, FR-122, FR-123).
//!
//! The icon, its menu, and its events are Dioxus desktop APIs
//! (`dioxus::desktop::trayicon`, `dioxus::desktop::use_tray_menu_event_handler`,
//! `Config::with_tray_icon_show_window_on_click`). They live behind this module
//! so `src/ui/` never names a tray: the root component calls [`use_tray`], and
//! every window action the menu offers stays in here.

/// True when the platform offers a tray icon.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        // AppIndicator is optional on Linux; the window is the only surface there.
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// The tray menu command identifiers, shared with the window menu.
pub mod command {
    /// Bring the window to the front.
    pub const SHOW: &str = "tray-show";
    /// Hide the window, leaving the process running.
    pub const HIDE: &str = "tray-hide";
    /// Pause every torrent.
    pub const PAUSE_ALL: &str = "tray-pause-all";
    /// Resume every torrent.
    pub const RESUME_ALL: &str = "tray-resume-all";
    /// Quit the application.
    pub const QUIT: &str = "tray-quit";
}

/// The tray menu's items as `(id, label)`, in order (FR-122, FR-123).
///
/// Kept as data so the menu contents are testable without a GUI, and so the
/// one place that spells the menu out is the one place that builds it.
pub const MENU_ITEMS: [(&str, &str); 2] = [(command::SHOW, "Show"), (command::QUIT, "Quit")];

/// The tray menu: Show and Quit.
///
/// The menu keeps its own handle to every item, so the local `MenuItem` values
/// can drop as soon as they are appended.
pub fn menu() -> dioxus::desktop::trayicon::DioxusTrayMenu {
    use dioxus::desktop::trayicon::menu::{Menu, MenuItem};
    let menu = Menu::new();
    for (id, label) in MENU_ITEMS {
        let _ = menu.append(&MenuItem::with_id(id, label, true, None));
    }
    menu
}

/// Install the tray icon and register its Show/Quit handling (FR-121 - FR-123).
///
/// Must be called from the root component: `init_tray_icon` provides the icon
/// as a context, and a Dioxus hook only exists inside a component scope. The
/// menu handler is registered on every target - without an icon it simply
/// never fires - and a target without a tray (Linux) never builds one.
///
/// Clicking the icon shows the window through Dioxus' own tray event handling,
/// which `src/main.rs` turns on with
/// `Config::with_tray_icon_show_window_on_click(true)`; the menu is opened with
/// the secondary button (`init_tray_icon` builds the icon with
/// `with_menu_on_left_click(false)`).
pub fn use_tray() {
    use dioxus::prelude::use_hook;
    use_hook(|| {
        if supported() {
            // `None` asks dioxus-desktop for its bundled fallback icon; the
            // repository ships only `assets/icon.svg` and the `image` decoder
            // behind `icon_from_path` cannot read SVG (see docs/DECISIONS.md).
            dioxus::desktop::trayicon::init_tray_icon(menu(), None);
            tracing::debug!("the tray icon is installed");
        }
    });
    dioxus::desktop::use_tray_menu_event_handler(|event| match event.id().as_ref() {
        command::SHOW => show_window(),
        command::QUIT => quit(),
        _ => {}
    });
}

/// Bring the window back to the front (FR-122).
///
/// The window is only hidden while close-to-tray is on, never destroyed, so
/// making it visible again is the whole of "Show".
pub fn show_window() {
    tracing::debug!("showing the window");
    let window = dioxus::desktop::window();
    window.set_visible(true);
    window.set_focus();
}

/// Quit for real, close-to-tray or not (FR-123).
///
/// Closing the window normally only hides it while close-to-tray is on, so the
/// behaviour is switched to a true close first; the application leaves the
/// event loop when its last window closes, which `src/main.rs` keeps on for
/// exactly this reason. Leaving through the event loop drops the tray icon and
/// the webview instead of pulling the process out from under them.
pub fn quit() {
    tracing::debug!("quitting from the tray");
    let window = dioxus::desktop::window();
    window.set_close_behavior(dioxus::desktop::WindowCloseBehaviour::WindowCloses);
    window.close();
}

/// Apply the close-to-tray preference to the open window (FR-122).
///
/// `src/main.rs` configures the same behaviour for the first frame; the root
/// component re-applies it so toggling the setting takes effect immediately.
pub fn set_close_to_tray(enabled: bool) {
    dioxus::desktop::window().set_close_behavior(if enabled {
        dioxus::desktop::WindowCloseBehaviour::WindowHides
    } else {
        dioxus::desktop::WindowCloseBehaviour::WindowCloses
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_offers_show_then_quit() {
        let ids: Vec<&str> = MENU_ITEMS.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [command::SHOW, command::QUIT]);
        let labels: Vec<&str> = MENU_ITEMS.iter().map(|(_, label)| *label).collect();
        assert_eq!(labels, ["Show", "Quit"]);
    }

    #[test]
    fn every_command_identifier_is_distinct() {
        let mut ids = vec![
            command::SHOW,
            command::HIDE,
            command::PAUSE_ALL,
            command::RESUME_ALL,
            command::QUIT,
        ];
        ids.sort_unstable();
        let unique = {
            let mut sorted = ids.clone();
            sorted.dedup();
            sorted
        };
        assert_eq!(unique.len(), ids.len());
        // The ids are the wire values of the window menu as well; renaming one
        // silently would break the handler that compares against it.
        assert!(ids.iter().all(|id| id.starts_with("tray-")));
    }

    #[test]
    fn linux_is_the_only_target_without_a_tray() {
        assert_eq!(supported(), !cfg!(target_os = "linux"));
    }
}
