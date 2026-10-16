//! The certificate trust prompt: a TLS failure's peer certificate, with Cancel
//! and Trust and connect (FR-017, FR-018).

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{CertificateDescription, Command};

/// Show the rejected peer certificate and offer the two documented actions.
///
/// Trusting writes the PEM, records the fingerprint, and retries once with
/// verification still on; the modal never touches `tls_security`, because
/// insecure TLS stays a separate explicit action (docs/desktop.md §Certificates).
#[component]
pub fn CertificateDialog(server_id: String, description: CertificateDescription) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal modal--wide",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Certificate Not Trusted" }
                div { class: "modal__body",
                    p {
                        "The server's certificate could not be verified. Trusting it adds this certificate as a root for this server only, with verification still on."
                    }
                    div { class: "field",
                        div { class: "field__label", "Subject common name" }
                        div { id: "certificate-subject", "{description.subject_common_name}" }
                    }
                    div { class: "field",
                        div { class: "field__label", "Issuer common name" }
                        div { id: "certificate-issuer", "{description.issuer_common_name}" }
                    }
                    div { class: "field",
                        div { class: "field__label", "SHA-256 fingerprint" }
                        input {
                            id: "certificate-fingerprint",
                            class: "field__input",
                            r#type: "text",
                            readonly: true,
                            value: "{description.fingerprint_sha256}",
                        }
                    }
                    div { class: "field",
                        div { class: "field__label", "Valid from" }
                        div { id: "certificate-valid-from", "{description.valid_from}" }
                    }
                    div { class: "field",
                        div { class: "field__label", "Valid to" }
                        div { id: "certificate-valid-to", "{description.valid_to}" }
                    }
                    div { class: "field",
                        div { class: "field__label", "Self-signed" }
                        div { id: "certificate-self-signed",
                            if description.self_signed { "Yes" } else { "No" }
                        }
                    }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        onclick: move |_| {
                            commands.send(Command::TrustCertificate {
                                server_id: server_id.clone(),
                            });
                            state.close_modal();
                        },
                        "Trust and connect"
                    }
                }
            }
        }
    }
}
