use dioxus::prelude::*;

/// Placeholder for the LayoutTab surface; the owning task fills this in.
#[component]
pub fn LayoutTab() -> Element {
    rsx! { div { class: "settings__tab" } }
}
