//! The Connection settings tab (T028, FR-106).

use dioxus::prelude::*;

use crate::persist::settings::{
    normalize_rpc_path, split_server_url, ServerProfile, SettingsStore, DEFAULT_RPC_PATH,
};
use crate::state::{add_profile, set_default_profile, AppState};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, ConnectionState};

/// Edits the active server, or a new unsaved one.
#[component]
pub fn ConnectionTab() -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<SettingsStore>();

    let active = state.active_server.read().clone();
    let profile = active
        .as_deref()
        .and_then(|id| state.settings.read().server(id).cloned());

    let mut host = use_signal(|| profile.as_ref().map(|p| p.host.clone()).unwrap_or_default());
    let mut protocol = use_signal(|| {
        profile
            .as_ref()
            .map(|p| p.protocol.clone())
            .unwrap_or_else(|| "http".to_string())
    });
    let mut port = use_signal(|| {
        profile
            .as_ref()
            .map(|p| p.port.to_string())
            .unwrap_or_else(|| "9091".to_string())
    });
    let mut username = use_signal(|| {
        profile
            .as_ref()
            .map(|p| p.username.clone())
            .unwrap_or_default()
    });
    let mut password = use_signal(String::new);
    let mut path = use_signal(|| {
        profile
            .as_ref()
            .map(|p| p.path.clone())
            .unwrap_or_else(|| DEFAULT_RPC_PATH.to_string())
    });
    let mut locked = use_signal(|| false);
    let mut selected = use_signal(|| profile.as_ref().map(|p| p.id.clone()));

    let mut connect = move |_: ()| {
        let host_value = host.read().trim().to_string();
        if host_value.is_empty() {
            state.connect_error.set(Some(
                "Enter the host of your Transmission client.".to_string(),
            ));
            return;
        }
        let port_value: u16 = match port.read().trim().parse() {
            Ok(value) if value > 0 => value,
            _ => {
                state
                    .connect_error
                    .set(Some("Enter a port between 1 and 65535.".to_string()));
                return;
            }
        };
        let password_value = password.read().clone();

        let mut settings = store.latest();
        let is_first = settings.servers.is_empty();
        let existing = selected
            .read()
            .clone()
            .filter(|id| settings.server(id).is_some());
        let mut edited = match existing.as_deref().and_then(|id| settings.server(id)) {
            Some(stored) => stored.clone(),
            None => ServerProfile::default(),
        };
        edited.host = host_value;
        edited.protocol = protocol.read().clone();
        edited.port = port_value;
        edited.path = normalize_rpc_path(&path.read());
        edited.username = username.read().clone();

        match existing {
            Some(id) => {
                if let Some(stored) = settings.server_mut(&id) {
                    stored.clone_from(&edited);
                }
            }
            None => {
                add_profile(&mut settings, edited.clone());
                if is_first {
                    set_default_profile(&mut settings, &edited.id);
                }
                selected.set(Some(edited.id.clone()));
            }
        }
        state.settings.set(settings.clone());
        store.save(settings);
        state.connect_error.set(None);
        // Connecting records last_used_unix_ms on success (FR-010).
        commands.send(Command::Connect {
            server: edited,
            password: Some(password_value).filter(|value| !value.is_empty()),
        });
    };

    let connecting = matches!(*state.connection.read(), ConnectionState::Connecting { .. });

    rsx! {
        div { class: "settings-connection",
            div { class: "field",
                label { class: "field__label", r#for: "connection-host", "Host" }
                input {
                    id: "connection-host",
                    class: "field__input",
                    r#type: "text",
                    autocomplete: "off",
                    value: "{host}",
                    oninput: move |event| {
                        let value = event.value();
                        match split_server_url(value.trim()) {
                            Some(parts) => {
                                host.set(parts.host);
                                protocol.set(parts.protocol);
                                port.set(parts.port.to_string());
                                path.set(parts.path);
                                locked.set(true);
                            }
                            None => {
                                host.set(value);
                                locked.set(false);
                            }
                        }
                    },
                }
            }
            div { class: "field__row",
                div { class: "field", style: "flex: 1 1 0; margin-bottom: 0;",
                    label { class: "field__label", r#for: "connection-protocol", "Protocol" }
                    select {
                        id: "connection-protocol",
                        class: "field__select",
                        disabled: *locked.read(),
                        value: "{protocol}",
                        onchange: move |event| protocol.set(event.value()),
                        option { value: "http", "http" }
                        option { value: "https", "https" }
                    }
                }
                div { class: "field", style: "flex: 1 1 0; margin-bottom: 0;",
                    label { class: "field__label", r#for: "connection-port", "Port" }
                    input {
                        id: "connection-port",
                        class: "field__input",
                        r#type: "text",
                        inputmode: "numeric",
                        disabled: *locked.read(),
                        value: "{port}",
                        oninput: move |event| port.set(event.value()),
                    }
                }
            }
            div { class: "field", style: "margin-top: var(--space-5);",
                label { class: "field__label", r#for: "connection-username", "Username" }
                input {
                    id: "connection-username",
                    class: "field__input",
                    r#type: "text",
                    autocomplete: "username",
                    value: "{username}",
                    oninput: move |event| username.set(event.value()),
                }
            }
            div { class: "field",
                label { class: "field__label", r#for: "connection-password", "Password" }
                input {
                    id: "connection-password",
                    class: "field__input",
                    r#type: "password",
                    autocomplete: "current-password",
                    placeholder: "Stored in the keychain",
                    value: "{password}",
                    oninput: move |event| password.set(event.value()),
                }
                div { class: "field__hint", "Leave blank to keep the stored password." }
            }
            div { class: "field",
                label { class: "field__label", r#for: "connection-path", "Path" }
                div { class: "field__row",
                    input {
                        id: "connection-path",
                        class: "field__input",
                        r#type: "text",
                        value: "{path}",
                        oninput: move |event| path.set(event.value()),
                    }
                    button {
                        r#type: "button",
                        class: "btn btn--ghost",
                        onclick: move |_| path.set(DEFAULT_RPC_PATH.to_string()),
                        "Reset"
                    }
                }
            }
            div { class: "welcome__actions",
                button {
                    r#type: "button",
                    class: "btn btn--primary",
                    disabled: connecting,
                    onclick: move |_| connect(()),
                    "Connect"
                }
            }
        }
    }
}
