use dioxus::prelude::*;

/// Placeholder for the AdvancedTab surface; the owning task fills this in.
#[component]
pub fn AdvancedTab() -> Element {
    rsx! { div { class: "settings__tab" } }
}
