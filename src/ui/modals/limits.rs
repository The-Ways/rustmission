//! Set Speed Limits (FR-065) and Set Ratio (FR-066).

use dioxus::prelude::*;

use crate::state::AppState;
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, TorrentAction, TorrentId};

/// The Set Speed Limits modal: download and upload in KB/s.
///
/// A blank field leaves that direction alone; a zero clears its limit.
#[component]
pub fn LimitsDialog(ids: Vec<TorrentId>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let shared_download = state.shared_download_limit_kbps();
    let shared_upload = state.shared_upload_limit_kbps();
    let mut download = use_signal(|| {
        shared_download
            .map(|value| value.to_string())
            .unwrap_or_default()
    });
    let mut upload = use_signal(|| {
        shared_upload
            .map(|value| value.to_string())
            .unwrap_or_default()
    });
    let mut error = use_signal(String::new);

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Set Speed Limits" }
                div { class: "modal__body",
                    if !error.read().is_empty() {
                        div { class: "modal__error", "{error}" }
                    }
                    div { class: "field__row",
                        div { class: "field",
                            label { class: "field__label", r#for: "limit-down", "Download (KB/s)" }
                            input {
                                id: "limit-down",
                                class: "field__input",
                                r#type: "number",
                                min: "0",
                                step: "1",
                                value: "{download}",
                                oninput: move |evt| download.set(evt.value()),
                            }
                        }
                        div { class: "field",
                            label { class: "field__label", r#for: "limit-up", "Upload (KB/s)" }
                            input {
                                id: "limit-up",
                                class: "field__input",
                                r#type: "number",
                                min: "0",
                                step: "1",
                                value: "{upload}",
                                oninput: move |evt| upload.set(evt.value()),
                            }
                        }
                    }
                    p { class: "field__hint", "Leave a field blank to keep its current limit; enter 0 to remove it." }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        onclick: {
                            let ids = ids.clone();
                            move |_| {
                                let download_value = match parse_kbps(&download()) {
                                    Ok(value) => value,
                                    Err(message) => {
                                        error.set(message);
                                        return;
                                    }
                                };
                                let upload_value = match parse_kbps(&upload()) {
                                    Ok(value) => value,
                                    Err(message) => {
                                        error.set(message);
                                        return;
                                    }
                                };
                                if download_value.is_none() && upload_value.is_none() {
                                    error.set("Enter at least one speed limit.".to_string());
                                    return;
                                }
                                commands.send(Command::TorrentAction {
                                    action: TorrentAction::SetSpeedLimits {
                                        download_kbps: download_value,
                                        upload_kbps: upload_value,
                                    },
                                    ids: ids.clone(),
                                });
                                state.close_modal();
                            }
                        },
                        "Apply"
                    }
                }
            }
        }
    }
}

/// Parse one speed field: blank is None, anything else is a KB/s cap (FR-065).
fn parse_kbps(raw: &str) -> Result<Option<u32>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<u32>() {
        Ok(value) => Ok(Some(value)),
        Err(_) => Err("Speed limits are whole numbers of KB/s.".to_string()),
    }
}

/// The Set Ratio modal.
#[component]
pub fn RatioDialog(ids: Vec<TorrentId>) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let shared = state.shared_ratio_limit();
    let mut ratio = use_signal(|| {
        shared
            .map(|value| format!("{value:.2}"))
            .unwrap_or_default()
    });
    let mut error = use_signal(String::new);

    let close = move |_| state.close_modal();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: close,
            div {
                class: "modal",
                onclick: move |evt| evt.stop_propagation(),
                div { class: "modal__title", "Set Ratio" }
                div { class: "modal__body",
                    if !error.read().is_empty() {
                        div { class: "modal__error", "{error}" }
                    }
                    div { class: "field",
                        label { class: "field__label", r#for: "set-ratio", "Seed ratio limit" }
                        input {
                            id: "set-ratio",
                            class: "field__input",
                            r#type: "number",
                            min: "0",
                            step: "0.01",
                            value: "{ratio}",
                            oninput: move |evt| ratio.set(evt.value()),
                        }
                        p { class: "field__hint", "Seeding stops once the share ratio reaches this limit." }
                    }
                }
                div { class: "modal__footer",
                    button { class: "btn btn--ghost", onclick: close, "Cancel" }
                    button {
                        class: "btn btn--primary",
                        onclick: {
                            let ids = ids.clone();
                            move |_| {
                                let raw = ratio().trim().to_string();
                                let limit = match raw.parse::<f64>() {
                                    Ok(value) if value.is_finite() && value >= 0.0 => value,
                                    _ => {
                                        error.set("Enter a ratio limit of 0 or more.".to_string());
                                        return;
                                    }
                                };
                                commands.send(Command::TorrentAction {
                                    action: TorrentAction::SetRatio { limit },
                                    ids: ids.clone(),
                                });
                                state.close_modal();
                            }
                        },
                        "Apply"
                    }
                }
            }
        }
    }
}
