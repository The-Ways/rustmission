//! The indexer worker: the one place that holds tracker state.
//!
//! It mirrors the Transmission worker's shape (src/transmission/session.rs):
//! the user interface sends `Command` values into an unbounded channel and
//! reads `Event` values back out, so nothing above this module ever holds a
//! reqwest client, an API key, or a partially read feed.
//!
//! The API keys are re-read from the keychain on every command rather than
//! cached, so a key changed outside the application (or a locked keychain that
//! opened later) is picked up without a restart.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Semaphore;

use crate::indexer::client;
use crate::indexer::types::{
    Command, Event, IndexerCaps, IndexerSearchState, IndexerState, Release, SearchOutcome,
    SearchRequest,
};
use crate::persist::secrets::{self, KeyringStore, SecretStore};
use crate::persist::settings::{IndexerProfile, SettingsStore};
use crate::runtime::runtime;

/// How many trackers one search queries at the same time.
const SEARCH_CONCURRENCY: usize = 4;

/// The most rows one search keeps.
const MAX_RESULTS: usize = 500;

/// The handle the user interface uses to send commands.
#[derive(Clone)]
pub struct CommandSender {
    inner: UnboundedSender<Command>,
}

impl CommandSender {
    /// Send a command, reporting whether the worker is still alive.
    pub fn send(&self, command: Command) -> bool {
        self.inner.send(command).is_ok()
    }
}

/// The stream of events the worker produced, read once by the root component.
pub struct EventStream {
    inner: UnboundedReceiver<Event>,
}

impl EventStream {
    /// Wait for the next event; None once the worker has stopped.
    pub async fn recv(&mut self) -> Option<Event> {
        self.inner.recv().await
    }

    /// Take the next event if one is already queued.
    pub fn try_recv(&mut self) -> Option<Event> {
        self.inner.try_recv().ok()
    }
}

/// Start the worker and hand back both ends of the protocol.
pub fn start(store: SettingsStore) -> (CommandSender, EventStream) {
    let (command_tx, command_rx) = unbounded_channel();
    let (event_tx, event_rx) = unbounded_channel();
    runtime().spawn(Worker::new(store, event_tx).run(command_rx));
    (
        CommandSender { inner: command_tx },
        EventStream { inner: event_rx },
    )
}

/// The key stored for an indexer, if the keychain has one.
///
/// A blank entry counts as no entry: an empty key would otherwise be sent as
/// `apikey=`.
fn stored_key(secrets: &dyn SecretStore, indexer_id: &str) -> Option<String> {
    secrets
        .get(&secrets::indexer_account(indexer_id))
        .filter(|key| !key.trim().is_empty())
}

/// The worker itself.
struct Worker {
    store: SettingsStore,
    secrets: Box<dyn SecretStore>,
    events: UnboundedSender<Event>,
    /// Capabilities learned by a successful test, keyed by indexer id.
    caps: HashMap<String, IndexerCaps>,
    /// The last test failure per indexer, keyed by indexer id.
    errors: HashMap<String, String>,
    /// Discards the answer of a search that a newer search replaced.
    generation: Arc<AtomicU64>,
}

impl Worker {
    fn new(store: SettingsStore, events: UnboundedSender<Event>) -> Self {
        Self {
            store,
            secrets: Box::new(KeyringStore::new()),
            events,
            caps: HashMap::new(),
            errors: HashMap::new(),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        while let Some(command) = commands.recv().await {
            self.handle(command).await;
        }
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Refresh => self.refresh(),
            Command::SetApiKey {
                indexer_id,
                api_key,
            } => self.set_api_key(indexer_id, api_key),
            Command::Test { profile, api_key } => self.test(profile, api_key).await,
            Command::Search {
                request,
                indexer_ids,
            } => self.search(request, indexer_ids),
        }
    }

    /// Publish the configuration as it stands, with whatever was learned.
    fn refresh(&mut self) {
        let settings = self.store.latest();
        let known: Vec<&str> = settings
            .indexers
            .iter()
            .map(|indexer| indexer.id.as_str())
            .collect();
        self.caps.retain(|id, _| known.contains(&id.as_str()));
        self.errors.retain(|id, _| known.contains(&id.as_str()));

        let states = settings
            .indexers
            .iter()
            .map(|indexer| IndexerState {
                id: indexer.id.clone(),
                has_api_key: stored_key(self.secrets.as_ref(), &indexer.id).is_some(),
                caps: self.caps.get(&indexer.id).cloned(),
                error: self.errors.get(&indexer.id).cloned(),
            })
            .collect();
        self.emit(Event::Indexers(states));
    }

    /// Store or forget an indexer's key, then republish.
    fn set_api_key(&mut self, indexer_id: String, api_key: Option<String>) {
        let account = secrets::indexer_account(&indexer_id);
        let result = match api_key.map(|key| key.trim().to_string()) {
            Some(key) if !key.is_empty() => self.secrets.set(&account, &key),
            _ => self.secrets.delete(&account),
        };
        if let Err(message) = result {
            self.emit(Event::KeyFailed {
                indexer_id,
                message,
            });
            return;
        }
        self.refresh();
    }

    /// Test a tracker's endpoint and remember what it answered.
    async fn test(&mut self, profile: IndexerProfile, api_key: Option<String>) {
        let key = api_key
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
            .or_else(|| stored_key(self.secrets.as_ref(), &profile.id));
        match client::fetch_caps(&profile, key.as_deref()).await {
            Ok(caps) => {
                self.caps.insert(profile.id.clone(), caps);
                self.errors.remove(&profile.id);
            }
            Err(error) => {
                self.caps.remove(&profile.id);
                self.errors.insert(profile.id.clone(), error.to_string());
            }
        }
        self.refresh();
    }

    /// Query every requested tracker and publish the merged answer.
    fn search(&mut self, request: SearchRequest, indexer_ids: Vec<String>) {
        let settings = self.store.latest();
        let wanted = |id: &str| indexer_ids.is_empty() || indexer_ids.iter().any(|w| w == id);
        let mut work: Vec<(IndexerProfile, Option<String>)> = settings
            .indexers
            .iter()
            .filter(|indexer| indexer.enabled && wanted(&indexer.id))
            .map(|indexer| {
                (
                    indexer.clone(),
                    stored_key(self.secrets.as_ref(), &indexer.id),
                )
            })
            .collect();
        work.sort_by_key(|(indexer, _)| (indexer.priority, indexer.display_name()));

        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let counter = self.generation.clone();
        let events = self.events.clone();

        let request = Arc::new(request);
        runtime().spawn(async move {
            let mut answers = Vec::with_capacity(work.len());
            if !work.is_empty() {
                let permits = Arc::new(Semaphore::new(SEARCH_CONCURRENCY));
                let mut handles = Vec::with_capacity(work.len());
                for (profile, key) in work {
                    let Ok(permit) = permits.clone().acquire_owned().await else {
                        break;
                    };
                    let request = request.clone();
                    handles.push(tokio::spawn(async move {
                        let _permit = permit;
                        let answer = client::search(&profile, &request, key.as_deref()).await;
                        (profile, answer)
                    }));
                }
                for handle in handles {
                    if let Ok(answer) = handle.await {
                        answers.push(answer);
                    }
                }
            }

            // A newer search has already been started; this answer is stale.
            if counter.load(Ordering::SeqCst) != generation {
                return;
            }

            let mut states = Vec::with_capacity(answers.len());
            let mut merged: HashMap<String, Release> = HashMap::new();
            for (profile, answer) in answers {
                let name = profile.display_name();
                match answer {
                    Ok(releases) => {
                        states.push(IndexerSearchState {
                            indexer_id: profile.id.clone(),
                            indexer_name: name,
                            count: releases.len(),
                            error: None,
                        });
                        // `answers` is ordered by priority, so the first writer
                        // for a key is the indexer the user ranked highest.
                        for release in releases {
                            merged.entry(release.duplicate_key()).or_insert(release);
                        }
                    }
                    Err(error) => states.push(IndexerSearchState {
                        indexer_id: profile.id.clone(),
                        indexer_name: name,
                        count: 0,
                        error: Some(error.to_string()),
                    }),
                }
            }

            let mut results: Vec<Release> = merged.into_values().collect();
            results.sort_by(|left, right| {
                right
                    .seeders
                    .unwrap_or(0)
                    .cmp(&left.seeders.unwrap_or(0))
                    .then_with(|| {
                        right
                            .size_bytes
                            .unwrap_or(0)
                            .cmp(&left.size_bytes.unwrap_or(0))
                    })
                    .then_with(|| left.title.cmp(&right.title))
            });
            results.truncate(MAX_RESULTS);

            let _ = events.send(Event::SearchDone(SearchOutcome {
                results,
                indexers: states,
            }));
        });
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::secrets::MemorySecretStore;
    use crate::persist::settings::Settings;

    fn profile(id: &str) -> IndexerProfile {
        IndexerProfile {
            id: id.to_string(),
            name: "Tracker".to_string(),
            base_url: "https://tracker.example.org".to_string(),
            api_path: "/api".to_string(),
            enabled: true,
            priority: 25,
            categories: Vec::new(),
            tls_security: Default::default(),
        }
    }

    #[test]
    fn a_stored_key_is_read_back_through_its_own_account() {
        let secrets = MemorySecretStore::default();
        secrets
            .set(&secrets::indexer_account("one"), "key-one")
            .expect("stored");
        assert_eq!(stored_key(&secrets, "one").as_deref(), Some("key-one"));
        assert_eq!(stored_key(&secrets, "two"), None);
    }

    #[test]
    fn a_blank_key_is_not_a_key() {
        let secrets = MemorySecretStore::default();
        secrets
            .set(&secrets::indexer_account("one"), "   ")
            .expect("stored");
        assert_eq!(stored_key(&secrets, "one"), None);
    }

    #[test]
    fn an_indexer_with_no_url_never_reaches_a_profile() {
        let mut settings = Settings {
            indexers: vec![
                profile("good"),
                IndexerProfile {
                    base_url: String::new(),
                    ..profile("no-url")
                },
                IndexerProfile {
                    id: String::new(),
                    ..profile("no-id")
                },
                IndexerProfile {
                    priority: 900,
                    ..profile("clamped")
                },
            ],
            ..Settings::default()
        };
        settings.normalize();
        let ids: Vec<&str> = settings
            .indexers
            .iter()
            .map(|indexer| indexer.id.as_str())
            .collect();
        assert_eq!(ids, vec!["good", "clamped"]);
        assert_eq!(settings.indexers[1].priority, 50);
    }

    #[test]
    fn a_bare_host_is_made_into_an_endpoint() {
        let mut settings = Settings {
            indexers: vec![IndexerProfile {
                base_url: "  tracker.example.org/  ".to_string(),
                api_path: "api".to_string(),
                name: String::new(),
                ..profile("bare")
            }],
            ..Settings::default()
        };
        settings.normalize();
        let indexer = &settings.indexers[0];
        assert_eq!(indexer.base_url, "https://tracker.example.org");
        assert_eq!(indexer.api_path, "/api");
        assert_eq!(indexer.name, "tracker.example.org");
    }
}
