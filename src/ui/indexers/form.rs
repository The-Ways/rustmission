//! The add/edit form for one indexer.
//!
//! The draft is local: nothing reaches the settings document until Save, so a
//! half-typed address never lands in a file. Test connection asks the tracker
//! with the draft as it stands, which is why the form carries its own id - the
//! worker keys its cached capabilities by indexer id.

use dioxus::prelude::*;

use crate::app::IndexerCommands;
use crate::indexer::catalog::PRESETS;
use crate::indexer::types::{Command as IndexerCommand, Secret};
use crate::persist::settings::{
    IndexerProfile, SettingsStore, TlsSecurity, MAX_INDEXER_PRIORITY, MIN_INDEXER_PRIORITY,
};
use crate::state::{persist, AppState};

/// One indexer being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// Stable across Test and Save, so a test result follows the form.
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_path: String,
    /// The key the user typed. Never read back from the keychain.
    pub api_key: String,
    /// True when Save should delete the stored key instead of writing one.
    pub remove_key: bool,
    pub enabled: bool,
    pub priority: String,
    /// Comma-separated Torznab category ids, empty for every category.
    pub categories: String,
    pub insecure: bool,
    /// Which preset filled the address, or None for a custom tracker.
    pub preset: Option<usize>,
}

impl Default for Draft {
    fn default() -> Self {
        let profile = IndexerProfile {
            id: uuid::Uuid::new_v4().to_string(),
            ..IndexerProfile::default()
        };
        Self {
            id: profile.id,
            name: String::new(),
            base_url: String::new(),
            api_path: profile.api_path,
            api_key: String::new(),
            remove_key: false,
            enabled: profile.enabled,
            priority: profile.priority.to_string(),
            categories: String::new(),
            insecure: false,
            preset: None,
        }
    }
}

impl Draft {
    /// A blank indexer with a fresh id.
    pub fn new() -> Self {
        Self::default()
    }

    /// The draft for an existing indexer. The key is never shown.
    pub fn from_profile(profile: &IndexerProfile) -> Self {
        Self {
            id: profile.id.clone(),
            name: profile.name.clone(),
            base_url: profile.base_url.clone(),
            api_path: profile.api_path.clone(),
            api_key: String::new(),
            remove_key: false,
            enabled: profile.enabled,
            priority: profile.priority.to_string(),
            categories: profile
                .categories
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            insecure: profile.tls_security == TlsSecurity::Insecure,
            preset: PRESETS
                .iter()
                .position(|preset| preset.base_url == profile.base_url),
        }
    }

    /// The profile this draft describes, before normalization.
    pub fn to_profile(&self) -> IndexerProfile {
        IndexerProfile {
            id: self.id.clone(),
            name: self.name.trim().to_string(),
            base_url: self.base_url.trim().to_string(),
            api_path: self.api_path.trim().to_string(),
            enabled: self.enabled,
            priority: self.priority.trim().parse().unwrap_or(0),
            categories: parse_categories(&self.categories),
            tls_security: if self.insecure {
                TlsSecurity::Insecure
            } else {
                TlsSecurity::Default
            },
        }
    }

    /// The key to store, or None to delete one.
    pub fn key_value(&self) -> Option<String> {
        let key = self.api_key.trim();
        if self.remove_key || key.is_empty() {
            None
        } else {
            Some(key.to_string())
        }
    }

    /// True when saving has to touch the keychain at all.
    pub fn touches_key(&self) -> bool {
        self.remove_key || !self.api_key.trim().is_empty()
    }

    /// The one sentence to show when the draft cannot be saved.
    pub fn validate(&self) -> Option<&'static str> {
        if crate::persist::settings::normalize_base_url(&self.base_url).is_none() {
            return Some("Enter the tracker URL, for example https://tracker.example.org.");
        }
        // A field that does not parse used to become 1 through `unwrap_or`,
        // which is the number that means "ask me first" - the opposite of what
        // the person typing "abc" meant. Say so rather than saving a guess; the
        // settings still clamp the number on load.
        match self.priority.trim().parse::<u32>() {
            Ok(priority) if (MIN_INDEXER_PRIORITY..=MAX_INDEXER_PRIORITY).contains(&priority) => {}
            _ => return Some("Enter a priority from 1 to 50."),
        }
        None
    }
}

/// `"2000, 5040 5070"` becomes `[2000, 5040, 5070]`; anything else is ignored.
fn parse_categories(text: &str) -> Vec<u32> {
    let mut ids: Vec<u32> = text
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// The form itself.
#[component]
pub fn IndexerForm(draft: Draft, on_done: EventHandler<()>) -> Element {
    let mut app = use_context::<AppState>();
    let indexer_commands = use_context::<IndexerCommands>();
    let store = use_context::<SettingsStore>();
    let mut form = use_signal(move || draft);
    let mut error = use_signal(|| None::<String>);

    let current = form.read().clone();
    let id = current.id.clone();

    // Whatever the worker last learned about this id, if anything.
    let reported = app
        .indexers
        .read()
        .iter()
        .find(|state| state.id == id)
        .cloned();

    // A test in flight is drawn from the worker's report, so a second press is
    // not offered: the worker ignores the duplicate anyway.
    let testing = reported.as_ref().is_some_and(|state| state.testing);

    let save = {
        let indexer_commands = indexer_commands.clone();
        move |_| {
            let draft = form.read().clone();
            if let Some(message) = draft.validate() {
                error.set(Some(message.to_string()));
                return;
            }
            let profile = draft.to_profile();
            let mut settings = app.settings.read().clone();
            match settings
                .indexers
                .iter_mut()
                .find(|indexer| indexer.id == profile.id)
            {
                Some(existing) => *existing = profile.clone(),
                None => settings.indexers.push(profile.clone()),
            }
            persist(&mut app, &store, settings);
            if draft.touches_key() {
                indexer_commands.0.send(IndexerCommand::SetApiKey {
                    indexer_id: profile.id.clone(),
                    api_key: Secret::new(draft.key_value()),
                });
            }
            indexer_commands.0.send(IndexerCommand::Refresh);
            on_done.call(());
        }
    };

    let test = {
        let indexer_commands = indexer_commands.clone();
        move |_| {
            let draft = form.read().clone();
            if let Some(message) = draft.validate() {
                error.set(Some(message.to_string()));
                return;
            }
            error.set(None);
            indexer_commands.0.send(IndexerCommand::Test {
                profile: draft.to_profile(),
                api_key: Secret::new(draft.key_value()),
            });
        }
    };

    rsx! {
        div {
            class: "modal-backdrop",
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    on_done.call(());
                }
            },
            div { class: "modal modal--indexer", role: "dialog", "aria-modal": "true", "aria-label": "Indexer",
                header { class: "modal__header",
                    h2 { class: "modal__title",
                        if current.name.trim().is_empty() { "Add indexer" } else { "Edit indexer" }
                    }
                    button {
                        class: "btn btn--ghost",
                        "aria-label": "Close",
                        onclick: move |_| on_done.call(()),
                        "Close"
                    }
                }
                div { class: "modal__body indexer-form",
                    label { class: "field",
                        span { class: "field__label", "Preset" }
                        select {
                            class: "field__input",
                            value: current.preset.map(|index| index.to_string()).unwrap_or_default(),
                            onchange: move |event| {
                                let value = event.value();
                                let mut draft = form.write();
                                draft.preset = value.parse().ok();
                                if let Some(preset) = draft.preset.and_then(|index| PRESETS.get(index)) {
                                    if !preset.base_url.is_empty() {
                                        draft.base_url = preset.base_url.to_string();
                                        draft.api_path = preset.api_path.to_string();
                                        if draft.name.trim().is_empty() {
                                            draft.name = preset.name.to_string();
                                        }
                                    }
                                }
                            },
                            option { value: "", "Custom Torznab" }
                            for (index, preset) in PRESETS.iter().enumerate() {
                                option { value: "{index}", "{preset.name}" }
                            }
                        }
                    }
                    label { class: "field",
                        span { class: "field__label", "Name" }
                        input {
                            class: "field__input",
                            r#type: "text",
                            placeholder: "Example Tracker",
                            value: "{current.name}",
                            oninput: move |event| form.write().name = event.value(),
                        }
                    }
                    label { class: "field",
                        span { class: "field__label", "Tracker URL" }
                        input {
                            class: "field__input",
                            r#type: "text",
                            placeholder: "https://tracker.example.org",
                            value: "{current.base_url}",
                            oninput: move |event| form.write().base_url = event.value(),
                        }
                    }
                    label { class: "field",
                        span { class: "field__label", "API path" }
                        input {
                            class: "field__input",
                            r#type: "text",
                            placeholder: "/api",
                            value: "{current.api_path}",
                            oninput: move |event| form.write().api_path = event.value(),
                        }
                    }
                    label { class: "field",
                        span { class: "field__label", "API key" }
                        input {
                            class: "field__input",
                            r#type: "password",
                            placeholder: if current.remove_key { "The stored key will be deleted" } else { "Stored in the keychain" },
                            value: "{current.api_key}",
                            oninput: move |event| form.write().api_key = event.value(),
                        }
                        span { class: "field__hint",
                            if current.remove_key {
                                "The stored key is deleted when you save."
                            } else {
                                "Leave blank to keep the stored key."
                            }
                        }
                    }
                    label { class: "field field--inline",
                        input {
                            r#type: "checkbox",
                            checked: current.remove_key,
                            onchange: move |event| form.write().remove_key = event.checked(),
                        }
                        span { "Remove the stored key" }
                    }
                    label { class: "field field--inline",
                        input {
                            r#type: "checkbox",
                            checked: current.enabled,
                            onchange: move |event| form.write().enabled = event.checked(),
                        }
                        span { "Enabled" }
                    }
                    label { class: "field field--inline",
                        input {
                            r#type: "checkbox",
                            checked: current.insecure,
                            onchange: move |event| form.write().insecure = event.checked(),
                        }
                        span { "Allow insecure TLS" }
                    }
                    label { class: "field",
                        span { class: "field__label", "Priority" }
                        input {
                            class: "field__input",
                            r#type: "number",
                            min: "{MIN_INDEXER_PRIORITY}",
                            max: "{MAX_INDEXER_PRIORITY}",
                            value: "{current.priority}",
                            oninput: move |event| form.write().priority = event.value(),
                        }
                        span { class: "field__hint", "1 is asked first; 50 last." }
                    }
                    label { class: "field",
                        span { class: "field__label", "Categories" }
                        input {
                            class: "field__input",
                            r#type: "text",
                            placeholder: "2000, 5040",
                            value: "{current.categories}",
                            oninput: move |event| form.write().categories = event.value(),
                        }
                        span { class: "field__hint", "Leave blank to search every category." }
                    }

                    if let Some(message) = error.read().clone() {
                        p { class: "field__error", "{message}" }
                    }
                    if let Some(state) = reported {
                        if let Some(caps) = state.caps {
                            p { class: "indexers__status", "{caps.summary()}" }
                        }
                        if let Some(failure) = state.error {
                            p { class: "indexers__status indexers__status--bad", "{failure}" }
                        }
                    }
                }
                footer { class: "modal__footer",
                    button {
                        class: "btn btn--ghost",
                        disabled: testing,
                        onclick: test,
                        if testing { "Testing…" } else { "Test connection" }
                    }
                    span { class: "modal__spacer" }
                    button { class: "btn btn--ghost", onclick: move |_| on_done.call(()), "Cancel" }
                    button { class: "btn btn--primary", onclick: save, "Save" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_are_read_however_they_are_separated() {
        assert_eq!(parse_categories("2000, 5040"), vec![2000, 5040]);
        assert_eq!(parse_categories("5040 2000"), vec![2000, 5040]);
        assert_eq!(parse_categories(""), Vec::<u32>::new());
        assert_eq!(parse_categories("movies, 2000"), vec![2000]);
        assert_eq!(parse_categories("2000,2000"), vec![2000]);
    }

    #[test]
    fn a_priority_that_is_not_a_number_blocks_the_save() {
        let draft = Draft {
            base_url: "tracker.example.org".to_string(),
            priority: "abc".to_string(),
            ..Draft::default()
        };
        assert_eq!(draft.validate(), Some("Enter a priority from 1 to 50."));
        for number in ["0", "51", "1000", "-3", "2.5"] {
            let draft = Draft {
                base_url: "tracker.example.org".to_string(),
                priority: number.to_string(),
                ..Draft::default()
            };
            assert_eq!(
                draft.validate(),
                Some("Enter a priority from 1 to 50."),
                "{number}"
            );
        }
    }

    #[test]
    fn a_priority_inside_the_range_saves() {
        for number in ["1", "25", "50"] {
            let draft = Draft {
                base_url: "tracker.example.org".to_string(),
                priority: number.to_string(),
                ..Draft::default()
            };
            assert_eq!(draft.validate(), None, "{number}");
        }
    }

    #[test]
    fn a_blank_url_is_what_blocks_a_save() {
        let draft = Draft {
            base_url: "  ".to_string(),
            ..Draft::default()
        };
        assert!(draft.validate().is_some());
        let draft = Draft {
            base_url: "tracker.example.org".to_string(),
            ..Draft::default()
        };
        assert!(draft.validate().is_none());
    }

    #[test]
    fn a_typed_key_is_stored_and_a_blank_one_is_kept() {
        let blank = Draft::default();
        assert_eq!(blank.key_value(), None);
        assert!(
            !blank.touches_key(),
            "a blank key leaves the keychain alone"
        );

        let typed = Draft {
            api_key: " hunter2 ".to_string(),
            ..Draft::default()
        };
        assert_eq!(typed.key_value().as_deref(), Some("hunter2"));
        assert!(typed.touches_key());

        let removed = Draft {
            api_key: "hunter2".to_string(),
            remove_key: true,
            ..Draft::default()
        };
        assert_eq!(removed.key_value(), None);
        assert!(
            removed.touches_key(),
            "removing still writes to the keychain"
        );
    }

    #[test]
    fn a_draft_round_trips_through_a_profile_without_the_key() {
        let draft = Draft {
            name: "Example".to_string(),
            base_url: " tracker.example.org ".to_string(),
            api_path: "/api".to_string(),
            api_key: "hunter2".to_string(),
            priority: "7".to_string(),
            categories: "2000, 5040".to_string(),
            insecure: true,
            ..Draft::default()
        };
        let profile = draft.to_profile();
        assert_eq!(profile.name, "Example");
        assert_eq!(profile.base_url, "tracker.example.org");
        assert_eq!(profile.priority, 7);
        assert_eq!(profile.categories, vec![2000, 5040]);
        assert_eq!(profile.tls_security, TlsSecurity::Insecure);

        let again = Draft::from_profile(&profile);
        assert_eq!(again.api_key, "", "the key is never read back");
        assert_eq!(again.categories, "2000, 5040");
        assert!(again.insecure);
    }

    #[test]
    fn a_preset_is_recognised_on_an_existing_indexer() {
        let preset = &PRESETS[0];
        let profile = IndexerProfile {
            base_url: preset.base_url.to_string(),
            ..IndexerProfile::default()
        };
        assert_eq!(Draft::from_profile(&profile).preset, Some(0));
    }
}
