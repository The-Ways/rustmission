use dioxus::prelude::*;

/// Placeholder for the AboutTab surface; the owning task fills this in.
#[component]
pub fn AboutTab() -> Element {
    rsx! { div { class: "settings__tab" } }
}
