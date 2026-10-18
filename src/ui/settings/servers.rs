//! The Servers settings tab (T079, FR-011, FR-108).
//!
//! One row per saved server: the default toggle, the read-only connection
//! facts, and the row actions. Removing a row takes a second click, because it
//! disconnects the active session and drops the trusted-certificate reference
//! that belonged to the profile; the keychain entry is deleted by the worker,
//! which owns the keychain, when it receives `Command::ForgetStoredPassword`
//! (ui-contract.md §9).

use dioxus::prelude::*;

use crate::persist::settings::{ServerProfile, Settings, SettingsStore, TlsSecurity};
use crate::state::{
    persist, remove_profile, rename_profile, reorder_profile, set_default_profile, AppState,
};
use crate::transmission::session::CommandSender;
use crate::transmission::types::Command;

/// Apply one change to the live document and save it, exactly like the other
/// settings tabs (ui-contract.md §9).
fn change(state: &mut AppState, store: &SettingsStore, edit: impl FnOnce(&mut Settings)) {
    let mut settings = state.settings.read().clone();
    edit(&mut settings);
    persist(state, store, settings);
}

/// The glyph the Protocol cell shows (FR-108).
const fn lock_glyph(secure: bool) -> &'static str {
    if secure {
        "🔒"
    } else {
        "🔓"
    }
}

/// The Servers tab: every saved server with its per-row actions (FR-108).
#[component]
pub fn ServersTab() -> Element {
    let state = use_context::<AppState>();
    let profiles = state.settings.read().servers.clone();
    let active = state.active_server.read().clone();

    rsx! {
        div { class: "settings__panel",
            div { class: "settings__group",
                div { class: "settings__group-title", "Servers" }
                div { class: "settings__servers",
                    if profiles.is_empty() {
                        div { class: "settings__empty", "No servers are saved yet. Add one on the Connection tab." }
                    }
                    for (index, profile) in profiles.iter().enumerate() {
                        ServerRow {
                            key: "{profile.id}",
                            profile: profile.clone(),
                            index,
                            active: active.as_deref() == Some(profile.id.as_str()),
                        }
                    }
                }
            }
        }
    }
}

/// One saved server: the read-only facts, the default toggle, and the actions.
#[component]
fn ServerRow(profile: ServerProfile, index: usize, active: bool) -> Element {
    let mut state = use_context::<AppState>();
    let store = use_context::<SettingsStore>();
    let commands = use_context::<CommandSender>();

    // The rename draft; Some only while the row shows its inline editor.
    let mut renaming = use_signal(|| None::<String>);
    // True between the Remove click and the answer to the confirmation.
    let mut confirming = use_signal(|| false);

    let id = profile.id.clone();
    let name = profile.name.clone();
    let insecure = profile.tls_security == TlsSecurity::Insecure;
    let has_name = !profile.name.trim().is_empty();
    let draft = renaming.read().clone();
    let confirming_remove = *confirming.read();

    rsx! {
        div {
            class: if active {
                "settings__server-row settings__server-row--active"
            } else {
                "settings__server-row"
            },
            // The default server: at most one radio is on (FR-009).
            div {
                input {
                    r#type: "radio",
                    name: "settings-servers-default",
                    checked: profile.is_default,
                    title: "Default server",
                    "aria-label": "Make {profile.display_name()} the default server",
                    onchange: {
                        let store = store.clone();
                        let id = id.clone();
                        move |_| change(&mut state, &store, |settings| {
                            set_default_profile(settings, &id);
                        })
                    },
                }
            }
            // The host, with the optional display name under it. Both are
            // read-only here; the Connection tab edits the connection.
            div {
                div { class: "truncate", title: "{profile.host}", "{profile.host}" }
                if has_name {
                    div {
                        class: "truncate settings__row-hint",
                        title: "{profile.display_name()}",
                        "{profile.display_name()}"
                    }
                }
            }
            // https locks, http stays open.
            div {
                span {
                    title: "{profile.protocol}",
                    "aria-label": "{profile.protocol}",
                    "{lock_glyph(profile.is_secure())}"
                }
            }
            // The flag is named only when it is set (FR-108).
            div {
                if insecure {
                    span { title: "Certificate verification is off for this server.", "Insecure TLS" }
                }
            }
            div { "{profile.port}" }
            div { class: "truncate", title: "{profile.username}", "{profile.username}" }
            div {
                class: "settings__server-actions",
                style: "display: flex; align-items: center; justify-content: flex-end; gap: var(--space-2);",
                if confirming_remove {
                    span { class: "muted", "Remove this server?" }
                    button {
                        class: "btn btn--small btn--ghost",
                        onclick: move |_| confirming.set(false),
                        "Cancel"
                    }
                    button {
                        class: "btn btn--small btn--danger",
                        onclick: {
                            let store = store.clone();
                            let commands = commands.clone();
                            let id = id.clone();
                            move |_| {
                                let was_active =
                                    state.active_server.read().as_deref() == Some(id.as_str());
                                let mut settings = state.settings.read().clone();
                                // Unknown ids cannot happen; if one did, nothing
                                // would have been removed, so nothing else runs.
                                if remove_profile(&mut settings, &id).is_none() {
                                    confirming.set(false);
                                    return;
                                }
                                persist(&mut state, &store, settings);
                                // The keychain is the worker's to touch: it
                                // deletes the removed profile's stored password
                                // and a removal still succeeds when the
                                // keychain is unavailable (FR-011).
                                commands.send(Command::ForgetStoredPassword {
                                    server_id: id.clone(),
                                });
                                if was_active {
                                    state.active_server.set(None);
                                    commands.send(Command::Disconnect);
                                }
                                confirming.set(false);
                            }
                        },
                        "Remove"
                    }
                } else if let Some(draft) = draft {
                    input {
                        class: "field__input",
                        style: "width: 180px;",
                        r#type: "text",
                        placeholder: "Transmission @ {profile.host}",
                        value: "{draft}",
                        oninput: move |evt| renaming.set(Some(evt.value())),
                        onkeydown: {
                            let store = store.clone();
                            let id = id.clone();
                            move |evt| match evt.key() {
                                Key::Escape => renaming.set(None),
                                Key::Enter => commit_rename(&mut state, &store, &id, renaming),
                                _ => {}
                            }
                        },
                    }
                    button {
                        class: "btn btn--small btn--primary",
                        onclick: {
                            let store = store.clone();
                            let id = id.clone();
                            move |_| commit_rename(&mut state, &store, &id, renaming)
                        },
                        "Save"
                    }
                    button {
                        class: "btn btn--small btn--ghost",
                        onclick: move |_| renaming.set(None),
                        "Cancel"
                    }
                } else {
                    button {
                        class: "btn btn--small",
                        disabled: index == 0,
                        title: "Move this server up. This order is the Servers menu order.",
                        onclick: {
                            let store = store.clone();
                            move |_| change(&mut state, &store, |settings| {
                                reorder_profile(settings, index, index.saturating_sub(1));
                            })
                        },
                        "Move up"
                    }
                    button {
                        class: "btn btn--small",
                        onclick: move |_| renaming.set(Some(name.clone())),
                        "Rename"
                    }
                    if insecure {
                        button {
                            class: "btn btn--small",
                            title: "Turn certificate verification back on for this server.",
                            onclick: {
                                let store = store.clone();
                                let id = id.clone();
                                move |_| change(&mut state, &store, |settings| {
                                    if let Some(profile) = settings.server_mut(&id) {
                                        profile.tls_security = TlsSecurity::Default;
                                    }
                                })
                            },
                            "Disable insecure TLS"
                        }
                    }
                    button {
                        class: "btn btn--small btn--danger",
                        onclick: move |_| confirming.set(true),
                        "Remove"
                    }
                }
            }
        }
    }
}

/// Commit the rename draft. An empty name is allowed and means the profile
/// shows as `Transmission @ <host>` again (FR-011).
fn commit_rename(
    state: &mut AppState,
    store: &SettingsStore,
    id: &str,
    mut renaming: Signal<Option<String>>,
) {
    let Some(name) = renaming.read().clone() else {
        return;
    };
    change(state, store, |settings| {
        rename_profile(settings, id, &name);
    });
    renaming.set(None);
}

#[cfg(test)]
mod tests {
    use super::lock_glyph;

    /// The Protocol cell locks for https and opens for http (FR-108).
    #[test]
    fn the_lock_glyph_follows_the_protocol() {
        assert_eq!(lock_glyph(true), "🔒");
        assert_eq!(lock_glyph(false), "🔓");
        assert_ne!(lock_glyph(true), lock_glyph(false));
    }
}
