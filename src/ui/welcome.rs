//! The welcome screen: one form, no client picker (T027, FR-001, FR-012, FR-119).

use dioxus::prelude::*;
use uuid::Uuid;

use crate::app::StartupConnection;
use crate::persist::settings::{
    normalize_rpc_path, split_server_url, ServerProfile, SettingsStore, StartupMode,
    DEFAULT_RPC_PATH,
};
use crate::route::Route;
use crate::state::{add_profile, set_default_profile, AppState};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{Command, ConnectionState};
use crate::ui::titlebar::TitleBar;
use crate::ui::torrents::Torrents;

/// The placeholder shown for the connection path.
const PATH_HINT: &str = "The Transmission RPC path, /transmission/rpc by default.";

/// The launch screen.
///
/// A startup preference that resolved to a server means the full torrent page,
/// even if the first attempt fails: a lost connection is a banner on the page,
/// not a reason to ask for the address again. Only a preference that resolved
/// to nothing shows the welcome form on the first frame.
#[component]
pub fn Start() -> Element {
    let startup = use_context::<StartupConnection>();
    let navigator = use_navigator();
    let showing_torrents = startup.0.is_some();
    use_effect(move || {
        if showing_torrents {
            navigator.push(Route::Torrents {});
        }
    });
    if showing_torrents {
        rsx! { Torrents {} }
    } else {
        rsx! { Welcome {} }
    }
}

/// A connection form for a single Transmission server.
#[component]
pub fn Welcome() -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();
    let store = use_context::<SettingsStore>();
    let navigator = use_navigator();

    let mut host = use_signal(String::new);
    let mut protocol = use_signal(|| "http".to_string());
    let mut port = use_signal(|| "9091".to_string());
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut path = use_signal(|| DEFAULT_RPC_PATH.to_string());
    let mut locked = use_signal(|| false);
    let mut selected = use_signal(|| Option::<String>::None);
    let mut reveal_password = use_signal(|| false);

    // A successful connection leaves this screen (FR-001).
    let connection = state.connection;
    use_effect(move || {
        if connection.read().is_connected() {
            navigator.push(Route::Torrents {});
        }
    });

    let saved_servers = {
        let settings = state.settings.read();
        if settings.startup == StartupMode::Ask {
            settings.servers.clone()
        } else {
            Vec::new()
        }
    };

    let error = state.connect_error.read().clone();

    let mut fill_from = move |profile: &ServerProfile| {
        host.set(profile.host.clone());
        protocol.set(profile.protocol.clone());
        port.set(profile.port.to_string());
        username.set(profile.username.clone());
        path.set(profile.path.clone());
        selected.set(Some(profile.id.clone()));
        locked.set(false);
        state.connect_error.set(None);
    };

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
        let protocol_value = protocol.read().clone();
        let path_value = normalize_rpc_path(&path.read());
        let username_value = username.read().clone();
        let password_value = password.read().clone();

        let mut settings = store.latest();
        let existing = selected
            .read()
            .clone()
            .filter(|id| settings.server(id).is_some());
        let is_first = settings.servers.is_empty();
        let mut profile = match existing.as_deref().and_then(|id| settings.server(id)) {
            Some(stored) => stored.clone(),
            None => ServerProfile::default(),
        };
        profile.host = host_value;
        profile.protocol = protocol_value;
        profile.port = port_value;
        profile.path = path_value;
        profile.username = username_value;

        match existing {
            Some(id) => {
                if let Some(stored) = settings.server_mut(&id) {
                    stored.clone_from(&profile);
                }
            }
            None => {
                add_profile(&mut settings, profile.clone());
                if is_first {
                    // The first server becomes the default (FR-009).
                    set_default_profile(&mut settings, &profile.id);
                }
            }
        }
        state.settings.set(settings.clone());
        store.save(settings);
        state.connect_error.set(None);
        commands.send(Command::Connect {
            server: profile,
            password: Some(password_value).filter(|value| !value.is_empty()),
        });
    };

    rsx! {
        div { class: "welcome",
            // The window's own top row; with nothing connected it carries the
            // application name, which is what the window title holds (FR-114,
            // docs/ui.md §Window chrome).
            TitleBar {
                span { class: "titlebar__title", "{crate::app::APP_NAME}" }
            }
            div { class: "welcome__card",
                h1 { class: "welcome__title", "Welcome to rustmission" }
                if !saved_servers.is_empty() {
                    div { class: "welcome__servers",
                        for profile in saved_servers.iter() {
                            button {
                                key: "{profile.id}",
                                r#type: "button",
                                class: if selected.read().as_deref() == Some(profile.id.as_str()) {
                                    "welcome__server welcome__server--active"
                                } else {
                                    "welcome__server"
                                },
                                onclick: {
                                    let profile = profile.clone();
                                    move |_| fill_from(&profile)
                                },
                                span { class: "welcome__server-name", "{profile.display_name()}" }
                                span { class: "welcome__server-address", "{profile.endpoint()}" }
                            }
                        }
                    }
                }
                if let Some(message) = error.clone() {
                    div { class: "welcome__error", role: "alert", "{message}" }
                }
                form {
                    class: "welcome__form",
                    onsubmit: move |event| {
                        event.prevent_default();
                        connect(());
                    },
                    div { class: "field",
                        label { class: "field__label", r#for: "welcome-host", "Host" }
                        input {
                            id: "welcome-host",
                            class: "field__input",
                            r#type: "text",
                            autocomplete: "off",
                            placeholder: "127.0.0.1",
                            value: "{host}",
                            oninput: move |event| {
                                let value = event.value();
                                match split_server_url(value.trim()) {
                                    Some(parts) => {
                                        // A pasted URL fills and locks the rest (FR-119).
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
                            label { class: "field__label", r#for: "welcome-protocol", "Protocol" }
                            select {
                                id: "welcome-protocol",
                                class: "field__select",
                                disabled: *locked.read(),
                                value: "{protocol}",
                                onchange: move |event| protocol.set(event.value()),
                                option { value: "http", "http" }
                                option { value: "https", "https" }
                            }
                        }
                        div { class: "field", style: "flex: 1 1 0; margin-bottom: 0;",
                            label { class: "field__label", r#for: "welcome-port", "Port" }
                            input {
                                id: "welcome-port",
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
                        label { class: "field__label", r#for: "welcome-username", "Username" }
                        input {
                            id: "welcome-username",
                            class: "field__input",
                            r#type: "text",
                            autocomplete: "username",
                            value: "{username}",
                            oninput: move |event| username.set(event.value()),
                        }
                    }
                    div { class: "field",
                        label { class: "field__label", r#for: "welcome-password", "Password" }
                        div { class: "field__row",
                            input {
                                id: "welcome-password",
                                class: "field__input",
                                r#type: if *reveal_password.read() { "text" } else { "password" },
                                autocomplete: "current-password",
                                value: "{password}",
                                oninput: move |event| password.set(event.value()),
                            }
                            button {
                                r#type: "button",
                                class: "btn btn--ghost welcome__password-toggle",
                                aria_label: "Show password",
                                onclick: move |_| {
                                    let next = !*reveal_password.read();
                                    reveal_password.set(next);
                                },
                                if *reveal_password.read() { "Hide" } else { "Show" }
                            }
                        }
                    }
                    div { class: "field",
                        label { class: "field__label", r#for: "welcome-path", "Path" }
                        div { class: "field__row",
                            input {
                                id: "welcome-path",
                                class: "field__input",
                                r#type: "text",
                                value: "{path}",
                                oninput: move |event| path.set(event.value()),
                            }
                            button {
                                r#type: "button",
                                class: "btn btn--ghost",
                                title: "Restore the default path",
                                onclick: move |_| path.set(DEFAULT_RPC_PATH.to_string()),
                                "Reset"
                            }
                        }
                        div { class: "field__hint", "{PATH_HINT}" }
                    }
                    div { class: "welcome__actions",
                        button {
                            r#type: "submit",
                            class: "btn btn--primary",
                            disabled: matches!(*state.connection.read(), ConnectionState::Connecting { .. }),
                            "Connect"
                        }
                    }
                }
            }
        }
    }
}

/// A stable id for a profile created from this form.
pub fn new_profile_id() -> String {
    Uuid::new_v4().to_string()
}
