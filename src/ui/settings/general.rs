//! The General Settings tab (T077, FR-103).
//!
//! Every control writes straight through to the settings document; there is no
//! Save button (ui-contract.md §9).

use dioxus::prelude::*;

use crate::persist::settings::{
    DisplaySize, ResizeMode, Settings, SettingsStore, SpeedUnit, StartupMode, SystemStartup, Theme,
};
use crate::platform;
use crate::state::{persist, AppState};

/// Apply one change and save it, debounced for text and immediate otherwise.
fn change(state: &mut AppState, store: &SettingsStore, edit: impl FnOnce(&mut Settings)) {
    let mut settings = state.settings.read().clone();
    edit(&mut settings);
    persist(state, store, settings);
}

/// The key of a select option, matching the serde name in settings-schema.md.
const fn startup_key(value: StartupMode) -> &'static str {
    match value {
        StartupMode::Default => "default",
        StartupMode::Ask => "ask",
        StartupMode::Latest => "latest",
    }
}

fn startup_from(key: &str) -> StartupMode {
    match key {
        "ask" => StartupMode::Ask,
        "latest" => StartupMode::Latest,
        _ => StartupMode::Default,
    }
}

const fn system_startup_key(value: SystemStartup) -> &'static str {
    match value {
        SystemStartup::Disabled => "disabled",
        SystemStartup::Open => "open",
        SystemStartup::Background => "background",
    }
}

fn system_startup_from(key: &str) -> SystemStartup {
    match key {
        "open" => SystemStartup::Open,
        "background" => SystemStartup::Background,
        _ => SystemStartup::Disabled,
    }
}

const fn theme_key(value: Theme) -> &'static str {
    match value {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

fn theme_from(key: &str) -> Theme {
    match key {
        "light" => Theme::Light,
        "dark" => Theme::Dark,
        _ => Theme::System,
    }
}

const fn size_key(value: DisplaySize) -> &'static str {
    match value {
        DisplaySize::Small => "small",
        DisplaySize::Normal => "normal",
        DisplaySize::Large => "large",
    }
}

fn size_from(key: &str) -> DisplaySize {
    match key {
        "small" => DisplaySize::Small,
        "large" => DisplaySize::Large,
        _ => DisplaySize::Normal,
    }
}

const fn resize_key(value: ResizeMode) -> &'static str {
    match value {
        ResizeMode::Overflow => "overflow",
        ResizeMode::Fixed => "fixed",
        ResizeMode::Relative => "relative",
    }
}

fn resize_from(key: &str) -> ResizeMode {
    match key {
        "fixed" => ResizeMode::Fixed,
        "relative" => ResizeMode::Relative,
        _ => ResizeMode::Overflow,
    }
}

const fn speed_unit_key(value: SpeedUnit) -> &'static str {
    match value {
        SpeedUnit::Bytes => "bytes",
        SpeedUnit::Bits => "bits",
    }
}

fn speed_unit_from(key: &str) -> SpeedUnit {
    match key {
        "bits" => SpeedUnit::Bits,
        _ => SpeedUnit::Bytes,
    }
}

/// One labelled settings row.
#[component]
fn Row(label: String, #[props(default)] hint: Option<String>, children: Element) -> Element {
    rsx! {
        div { class: "settings__row",
            div { class: "settings__row-label",
                "{label}"
                if let Some(hint) = hint {
                    div { class: "settings__row-hint", "{hint}" }
                }
            }
            div { class: "settings__row-control", {children} }
        }
    }
}

/// The interface preferences of one server, or of the application (FR-103).
#[component]
pub fn GeneralTab() -> Element {
    let mut state = use_context::<AppState>();
    let store = use_context::<SettingsStore>();
    let settings = state.settings.read().clone();

    let startup = startup_key(settings.startup);
    let system_startup = system_startup_key(settings.system_startup);
    let theme = theme_key(settings.ui.theme);
    let display_size = size_key(settings.ui.display_size);
    let resize_mode = resize_key(settings.ui.resize_mode);
    let speed_unit = speed_unit_key(settings.ui.speed_unit);

    rsx! {
        div { class: "settings__panel",
            div { class: "settings__group",
                div { class: "settings__group-title", "Startup" }
                Row {
                    label: "Startup Connection",
                    hint: "Which saved server rustmission connects to when it launches.",
                    select {
                        class: "field__input",
                        value: "{startup}",
                        onchange: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |s| s.startup = startup_from(&evt.value()))
                        },
                        option { value: "default", selected: startup == "default", "Default server" }
                        option { value: "ask", selected: startup == "ask", "Always ask" }
                        option { value: "latest", selected: startup == "latest", "Most recently used" }
                    }
                }
                if platform::system_startup_supported() {
                    Row {
                        label: "System Startup",
                        hint: "Start rustmission automatically when you log in.",
                        select {
                            class: "field__input",
                            value: "{system_startup}",
                            onchange: {
                                let store = store.clone();
                                move |evt| {
                                    let mode = system_startup_from(&evt.value());
                                    change(&mut state, &store, |s| s.system_startup = mode);
                                    if let Err(message) = crate::platform::startup::apply(mode) {
                                        tracing::warn!("system startup change failed: {message}");
                                    }
                                }
                            },
                            option { value: "disabled", selected: system_startup == "disabled", "Disabled" }
                            option { value: "open", selected: system_startup == "open", "Open the window" }
                            option { value: "background", selected: system_startup == "background", "Run in the background" }
                        }
                    }
                }
                Row {
                    label: "Synchronization Speed",
                    hint: "How often the torrent list is refreshed from the client.",
                    select {
                        class: "field__input",
                        value: "{settings.refresh_rate_ms}",
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let rate = evt.value().parse::<u64>().unwrap_or(2000);
                                change(&mut state, &store, |s| s.refresh_rate_ms = rate)
                            }
                        },
                        option { value: "1000", selected: settings.refresh_rate_ms == 1000, "Fast" }
                        option { value: "2000", selected: settings.refresh_rate_ms == 2000, "Default" }
                        option { value: "4000", selected: settings.refresh_rate_ms == 4000, "Slow" }
                    }
                }
                Row {
                    label: "Automatic Updates",
                    hint: "Check for a newer release at most once a day. rustmission never downloads or replaces itself.",
                    input {
                        r#type: "checkbox",
                        checked: settings.automatic_updates,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.automatic_updates = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Run in Background",
                    hint: "Closing the window hides rustmission to the tray instead of quitting.",
                    input {
                        r#type: "checkbox",
                        checked: settings.close_to_tray,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.close_to_tray = on)
                            }
                        },
                    }
                }
                if platform::magnet_registration_supported() {
                    Row {
                        label: "Magnet Links",
                        hint: "Register rustmission as the handler for magnet: links.",
                        input {
                            r#type: "checkbox",
                            checked: settings.magnet_protocol,
                            onchange: {
                                let store = store.clone();
                                move |evt| {
                                    let on = evt.checked();
                                    change(&mut state, &store, |s| s.magnet_protocol = on);
                                    if let Err(message) = crate::platform::magnet::register_handler(on) {
                                        tracing::warn!("magnet registration failed: {message}");
                                    }
                                }
                            },
                        }
                    }
                }
            }

            div { class: "settings__group",
                div { class: "settings__group-title", "Appearance" }
                Row {
                    label: "Theme",
                    hint: "System follows your operating system as it changes.",
                    select {
                        class: "field__input",
                        value: "{theme}",
                        onchange: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |s| s.ui.theme = theme_from(&evt.value()))
                        },
                        option { value: "system", selected: theme == "system", "System" }
                        option { value: "light", selected: theme == "light", "Light" }
                        option { value: "dark", selected: theme == "dark", "Dark" }
                    }
                }
                Row {
                    label: "Display Size",
                    hint: "Row height and text size in the torrent list.",
                    select {
                        class: "field__input",
                        value: "{display_size}",
                        onchange: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |s| s.ui.display_size = size_from(&evt.value()))
                        },
                        option { value: "small", selected: display_size == "small", "Small" }
                        option { value: "normal", selected: display_size == "normal", "Normal" }
                        option { value: "large", selected: display_size == "large", "Large" }
                    }
                }
                Row {
                    label: "Compact Listings",
                    hint: "Trim the row padding and hide the secondary line.",
                    input {
                        r#type: "checkbox",
                        checked: settings.ui.display_compact,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.ui.display_compact = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Table Resize Style",
                    hint: "How the columns react when the window changes size.",
                    select {
                        class: "field__input",
                        value: "{resize_mode}",
                        onchange: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |s| s.ui.resize_mode = resize_from(&evt.value()))
                        },
                        option { value: "overflow", selected: resize_mode == "overflow", "Overflow" }
                        option { value: "fixed", selected: resize_mode == "fixed", "Fixed" }
                        option { value: "relative", selected: resize_mode == "relative", "Relative" }
                    }
                }
                Row {
                    label: "Speed Units",
                    hint: "Bytes per second or bits per second.",
                    select {
                        class: "field__input",
                        value: "{speed_unit}",
                        onchange: {
                            let store = store.clone();
                            move |evt| change(&mut state, &store, |s| s.ui.speed_unit = speed_unit_from(&evt.value()))
                        },
                        option { value: "bytes", selected: speed_unit == "bytes", "Bytes (KB/s)" }
                        option { value: "bits", selected: speed_unit == "bits", "Bits (kb/s)" }
                    }
                }
                Row {
                    label: "Clean Names",
                    hint: "Show names with dots and underscores turned into spaces.",
                    input {
                        r#type: "checkbox",
                        checked: settings.ui.clean_names,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.ui.clean_names = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Fixed Header",
                    hint: "Keep the column header visible while the list scrolls.",
                    input {
                        r#type: "checkbox",
                        checked: settings.ui.fixed_header,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.ui.fixed_header = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Notifications",
                    hint: "Announce a torrent when it finishes downloading.",
                    input {
                        r#type: "checkbox",
                        checked: settings.ui.notifications,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.ui.notifications = on)
                            }
                        },
                    }
                }
            }
            div { class: "settings__group",
                div { class: "settings__group-title", "Torrents" }
                Row {
                    label: "Delete Torrent Files",
                    hint: "Remove the local .torrent file after a successful upload.",
                    input {
                        r#type: "checkbox",
                        checked: settings.auto_remove_torrents,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.auto_remove_torrents = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Always prompt for upload options",
                    hint: "Open the add dialog for every torrent, however it arrives.",
                    input {
                        r#type: "checkbox",
                        checked: settings.always_prompt_upload_options,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.always_prompt_upload_options = on)
                            }
                        },
                    }
                }
                Row {
                    label: "Confirm torrent data deletion",
                    hint: "Ask before removing a torrent together with its downloaded data.",
                    input {
                        r#type: "checkbox",
                        checked: settings.confirm_torrent_deletion,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.confirm_torrent_deletion = on)
                            }
                        },
                    }
                }
            }
            div { class: "settings__group",
                div { class: "settings__group-title", "Advanced" }
                Row {
                    label: "Debug Mode",
                    hint: "Enable the developer tools and info-level logging. This never changes how the client talks to Transmission.",
                    input {
                        r#type: "checkbox",
                        checked: settings.debug_mode,
                        onchange: {
                            let store = store.clone();
                            move |evt| {
                                let on = evt.checked();
                                change(&mut state, &store, |s| s.debug_mode = on)
                            }
                        },
                    }
                }
            }
        }
    }
}
