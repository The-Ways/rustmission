use dioxus::prelude::*;

/// Placeholder for the CertificateDialog surface; the owning task fills this in.
#[component]
pub fn CertificateDialog() -> Element {
    rsx! { div { class: "modal" } }
}
