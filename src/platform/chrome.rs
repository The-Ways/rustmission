//! The window chrome (docs/ui.md §Window chrome).
//!
//! macOS draws the window without a title bar for this application: the web
//! view fills the whole frame and the traffic lights float over the
//! interface's own top row, so that row reserves their corner and hands a
//! mouse drag back to the window. Every other target keeps the system title
//! bar, reserves nothing, and installs no bridge.
//!
//! The two window calls run on the event loop thread (`drag_window` is handed
//! the mouse event the loop is dispatching), which is why the interface makes
//! them from an effect rather than from the task that received them.

use dioxus::prelude::*;

/// How often a full-screen change is noticed, in milliseconds.
///
/// Dioxus hands raw window events to no component, so the full-screen state is
/// polled instead of being pushed. Only the window's own state is read.
#[cfg(target_os = "macos")]
const FULLSCREEN_POLL_MS: u64 = 250;

/// Whether the traffic lights float over the top row.
///
/// True only on macOS, and only while the window is not full screen: full
/// screen takes the lights away with the rest of the chrome (FR-056), so the
/// row stops reserving their corner. Kept pure so it is testable without a
/// window.
fn overlay_for(fullscreen: bool) -> bool {
    cfg!(target_os = "macos") && !fullscreen
}

/// Whether the traffic lights float over the interface's own top row.
pub fn titlebar_overlay() -> bool {
    overlay_for(fullscreen())
}

/// Whether the window is full screen.
pub fn fullscreen() -> bool {
    dioxus::desktop::window().window.fullscreen().is_some()
}

/// Start the drag a mouse held on the title row performs.
///
/// Must be called on the event loop thread; tao hands the window the mouse
/// event it is currently dispatching, so there is nothing to pass in.
pub fn drag_window() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        dioxus::desktop::window()
            .window
            .drag_window()
            .map_err(|error| format!("Could not drag the window: {error}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(())
    }
}

/// Zoom the window, which is what a double click on a macOS title bar does.
pub fn toggle_zoom() {
    let window = dioxus::desktop::window();
    let zoomed = window.window.is_maximized();
    window.window.set_maximized(!zoomed);
}

/// Report whether the top row must reserve the traffic lights' corner.
///
/// The state is read once for the first render and then polled, because a
/// green-button full screen or the View menu's toggle changes it without an
/// interface event to hook (FR-056).
pub fn use_titlebar_overlay() -> Signal<bool> {
    let initial = titlebar_overlay();

    #[cfg(target_os = "macos")]
    let overlay = {
        let mut overlay = use_signal(|| initial);
        let handle = dioxus::desktop::window().window.clone();
        use_future(move || {
            let handle = handle.clone();
            async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(FULLSCREEN_POLL_MS)).await;
                    let next = handle.fullscreen().is_none();
                    if *overlay.peek() != next {
                        overlay.set(next);
                    }
                }
            }
        });
        overlay
    };

    #[cfg(not(target_os = "macos"))]
    let overlay = use_signal(|| initial);

    overlay
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a macOS window that is not full screen has traffic lights over its
    /// content; every other target reserves nothing.
    #[test]
    fn only_a_macos_titlebar_reserves_the_corner() {
        assert!(!overlay_for(true), "full screen has no traffic lights");
        assert_eq!(
            overlay_for(false),
            cfg!(target_os = "macos"),
            "a windowed macOS window is the only one with lights over the content"
        );
    }
}
