//! The window's own top row (docs/ui.md §Window chrome, FR-114).
//!
//! On macOS the system title bar is transparent and its text hidden, so this
//! row is the title bar: it spans the window, reserves the traffic lights'
//! corner, and is the handle a mouse drag moves the window by. The web view
//! cannot hand its mouse down to the window by itself (wry implements neither
//! `-webkit-app-region: drag` nor a draggable web view), so a mouse down on a
//! `data-drag-region` element is forwarded here and the window is driven from
//! the event loop thread (docs/DECISIONS.md, 2026-10-19).

use dioxus::prelude::*;

use crate::platform::chrome;

/// The page side of the drag bridge.
///
/// Marks every press on a `[data-drag-region]` element as a window drag and
/// every double click on one as a zoom, the way the system title bar behaves.
/// Controls inside the row keep their own presses, so the buttons and the
/// search field stay usable. The promise it awaits never resolves: the
/// listener has to stay installed for the life of the page.
const DRAG_BRIDGE_JS: &str = r#"
if (!window.__rustmissionTitlebar) {
    window.__rustmissionTitlebar = true;
    const control = "button, input, select, textarea, a, label, [data-no-drag]";
    document.addEventListener("mousedown", function (event) {
        if (event.button !== 0 || event.detail !== 1) return;
        const target = event.target;
        if (!target.closest || target.closest(control)) return;
        if (!target.closest("[data-drag-region]")) return;
        event.preventDefault();
        dioxus.send("drag");
    }, true);
    document.addEventListener("dblclick", function (event) {
        const target = event.target;
        if (!target.closest || target.closest(control)) return;
        if (!target.closest("[data-drag-region]")) return;
        dioxus.send("zoom");
    }, true);
    await new Promise(function () {});
}
"#;

/// What the page asked the window to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TitlebarAction {
    /// Follow the mouse, the drag a system title bar performs.
    Drag,
    /// Zoom, the action a double click on a system title bar performs.
    Zoom,
}

impl TitlebarAction {
    /// The action a bridge message stands for.
    fn parse(message: &str) -> Option<Self> {
        match message {
            "drag" => Some(Self::Drag),
            "zoom" => Some(Self::Zoom),
            _ => None,
        }
    }
}

/// The top row of the window: the action header on the torrents page, the
/// application name on the welcome page, and the settings header while that
/// layer is open.
#[component]
pub fn TitleBar(children: Element) -> Element {
    rsx! {
        div { class: "titlebar", "data-drag-region": "true",
            {children}
        }
    }
}

/// Follow the mouse: install the page side of the drag bridge once and carry
/// what it reports to the window (docs/ui.md §Window chrome).
///
/// A message arrives on a task, which may run on any worker thread, and the
/// window may only be driven from the event loop thread, so the message is
/// parked in a signal and the window is driven from an effect.
pub fn use_titlebar_bridge() {
    let mut request = use_signal(|| None::<String>);

    use_hook(move || {
        let mut bridge = document::eval(DRAG_BRIDGE_JS);
        spawn(async move {
            while let Ok(message) = bridge.recv::<String>().await {
                request.set(Some(message));
            }
        });
    });

    use_effect(move || {
        let Some(message) = request() else {
            return;
        };
        request.set(None);
        match TitlebarAction::parse(&message) {
            Some(TitlebarAction::Drag) => {
                if let Err(message) = chrome::drag_window() {
                    tracing::warn!("{message}");
                }
            }
            Some(TitlebarAction::Zoom) => chrome::toggle_zoom(),
            None => tracing::warn!("the title bar sent an unknown action: {message}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the two title bar gestures reach the window.
    #[test]
    fn the_bridge_understands_drag_and_zoom() {
        assert_eq!(TitlebarAction::parse("drag"), Some(TitlebarAction::Drag));
        assert_eq!(TitlebarAction::parse("zoom"), Some(TitlebarAction::Zoom));
        assert_eq!(TitlebarAction::parse("quit"), None);
    }
}
