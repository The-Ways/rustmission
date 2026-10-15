use dioxus::prelude::*;

/// Placeholder for the ServersTab surface; the owning task fills this in.
#[component]
pub fn ServersTab() -> Element {
    rsx! { div { class: "settings__tab" } }
}
