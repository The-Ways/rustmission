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

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc::unbounded_channel;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::Semaphore;

use crate::indexer::client;
use crate::indexer::error::{IndexerError, IndexerErrorKind};
use crate::indexer::map::effective_limit;
use crate::indexer::types::{
    Command, Event, IndexerCaps, IndexerSearchState, IndexerState, Release, SearchOutcome,
    SearchRequest, Secret, Truncation,
};
use crate::persist::secrets::{self, CachedSecretStore, KeyringStore, SecretStore};
use crate::persist::settings::{IndexerProfile, Settings, SettingsStore, TlsSecurity};
use crate::runtime::runtime;

/// How many trackers one search queries at the same time.
const SEARCH_CONCURRENCY: usize = 4;

/// The most rows one search keeps.
const MAX_RESULTS: usize = 500;

/// How many finished drafts are remembered at once.
///
/// One form is open at a time, so this only has to cover a person who tests a
/// tracker, cancels, and tries another; it exists so the set cannot grow.
const MAX_DRAFT_STATES: usize = 8;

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
    let (notice_tx, notice_rx) = unbounded_channel();
    let secrets = Box::new(CachedSecretStore::new(KeyringStore::new()));
    runtime().spawn(Worker::new(store, secrets, event_tx, notice_tx).run(command_rx, notice_rx));
    (
        CommandSender { inner: command_tx },
        EventStream { inner: event_rx },
    )
}

/// The key stored for an indexer, if the keychain has one.
///
/// A blank entry counts as no entry: an empty key would otherwise be sent as
/// `apikey=`.
fn is_proxy_indexer_path(path: &str) -> bool {
    let mut parts = path.trim_matches('/').split('/');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(id), Some("api"), None)
            if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
    )
}

/// The Prowlarr base URL shared by this indexer, when its path is a proxy path.
fn shared_group(indexer: &IndexerProfile, settings: &Settings) -> Option<String> {
    if !is_proxy_indexer_path(&indexer.api_path) {
        return None;
    }
    let peers = settings
        .indexers
        .iter()
        .filter(|peer| peer.base_url == indexer.base_url && is_proxy_indexer_path(&peer.api_path))
        .count();
    (peers >= 2).then_some(indexer.base_url.clone())
}

/// The account this indexer's key belongs to.
fn credential_account(indexer: &IndexerProfile, settings: &Settings) -> String {
    shared_group(indexer, settings)
        .map(|base_url| secrets::indexer_group_account(&base_url))
        .unwrap_or_else(|| secrets::indexer_account(&indexer.id))
}

/// Read an indexer's key, migrating a Prowlarr proxy key to its shared account.
///
/// The group keeps one keychain item for every indexer behind the same
/// Prowlarr host, so one prompt covers all of them. The per-indexer entries
/// stay in place: the first successful read seeds the group item.
fn stored_key(
    secrets: &dyn SecretStore,
    settings: &Settings,
    indexer: &IndexerProfile,
    group_errors: &mut HashSet<String>,
) -> Result<Option<String>, String> {
    if let Some(group) = shared_group(indexer, settings) {
        if group_errors.contains(&group) {
            return Err("the keychain read was already refused for this host".to_string());
        }
        let group_account = secrets::indexer_group_account(&group);
        match secrets.try_get(&group_account) {
            Ok(Some(key)) if !key.trim().is_empty() => return Ok(Some(key)),
            Ok(_) => {}
            Err(error) => {
                group_errors.insert(group);
                return Err(error);
            }
        }
        let own = match secrets.try_get(&secrets::indexer_account(&indexer.id)) {
            Ok(own) => own,
            Err(error) => {
                group_errors.insert(group);
                return Err(error);
            }
        };
        let Some(key) = own.filter(|key| !key.trim().is_empty()) else {
            return Ok(None);
        };
        if let Err(error) = secrets.set(&group_account, &key) {
            tracing::warn!(%error, "the shared tracker key could not be cached");
        }
        return Ok(Some(key));
    }
    Ok(secrets
        .try_get(&secrets::indexer_account(&indexer.id))?
        .filter(|key| !key.trim().is_empty()))
}

/// What identifies the endpoint a background fetch tried.
///
/// An indexer whose address or TLS setting changed is a different tracker and
/// deserves a fresh attempt; one that was tried at the same address and failed
/// does not.
fn address_key(indexer: &IndexerProfile) -> String {
    format!(
        "{}|{}|{}",
        indexer.base_url,
        indexer.api_path,
        matches!(indexer.tls_security, TlsSecurity::Insecure)
    )
}

/// Whether a background capabilities fetch is worth starting for this tracker.
///
/// Refresh is sent when the overlay opens and after every save or test, so a
/// tracker that already answered, already failed, is being tested right now, or
/// was already tried at this very address must be skipped: without the last
/// rule an unreachable tracker would be dialled again every time the overlay
/// opened. A changed address or TLS setting is a different tracker, so it earns
/// a fresh attempt, and an explicit Test clears the mark whatever this says.
fn wants_caps(
    indexer: &IndexerProfile,
    caps: &HashMap<String, IndexerCaps>,
    errors: &HashMap<String, String>,
    testing: &HashSet<String>,
    attempted: &HashMap<String, String>,
) -> bool {
    indexer.enabled
        && !caps.contains_key(&indexer.id)
        && !errors.contains_key(&indexer.id)
        && !testing.contains(&indexer.id)
        && attempted.get(&indexer.id) != Some(&address_key(indexer))
}

/// A message from a background request back into the worker's own loop.
///
/// A spawned fetch cannot touch the worker's maps, so it posts the id and the
/// answer back and the loop records it. Every write to `caps`, `errors`, and
/// `testing` therefore happens on the one task that owns them.
enum Notice {
    /// A capabilities fetch finished, whether a test or a background refresh.
    Caps {
        /// The settings profile id.
        indexer_id: String,
        /// What the tracker answered.
        result: Result<IndexerCaps, IndexerError>,
    },
}

/// The worker itself.
struct Worker {
    store: SettingsStore,
    secrets: Box<dyn SecretStore>,
    events: UnboundedSender<Event>,
    /// Capabilities learned from a tracker, keyed by indexer id.
    caps: HashMap<String, IndexerCaps>,
    /// The last failure per indexer, keyed by indexer id.
    errors: HashMap<String, String>,
    /// Ids whose capabilities fetch is in flight.
    ///
    /// A tracker may take half a minute to answer; without this a second Test
    /// for the same indexer would queue another request behind the first, and
    /// the capabilities fetch on refresh would repeat work already under way.
    testing: HashSet<String>,
    /// The address a background capabilities fetch was last tried at, by id.
    ///
    /// Refresh is sent on every overlay open, so an unreachable tracker would
    /// otherwise be contacted again each time; an explicit Test clears the mark
    /// so it always retries.
    attempted: HashMap<String, String>,
    /// Ids of unsaved drafts whose Test already came back.
    ///
    /// A Test can only tell its form what it found by publishing the answer, and
    /// a draft has no saved profile for `refresh` to keep it against. Without
    /// this set the answer would be pruned in the same breath it arrived, and
    /// "Test connection" would print nothing for a tracker being added.
    drafts: HashSet<String>,
    /// Shared Prowlarr groups whose keychain read was refused this session.
    ///
    /// One refusal must not turn into one dialog per indexer behind the same
    /// host; an explicit Test clears the mark and tries once more.
    group_errors: HashSet<String>,
    /// Tells the loop when a background request finished.
    notices: UnboundedSender<Notice>,
    /// Discards the answer of a search that a newer search replaced.
    generation: Arc<AtomicU64>,
}

impl Worker {
    fn new(
        store: SettingsStore,
        secrets: Box<dyn SecretStore>,
        events: UnboundedSender<Event>,
        notices: UnboundedSender<Notice>,
    ) -> Self {
        Self {
            store,
            secrets,
            events,
            caps: HashMap::new(),
            errors: HashMap::new(),
            testing: HashSet::new(),
            attempted: HashMap::new(),
            drafts: HashSet::new(),
            group_errors: HashSet::new(),
            notices,
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    async fn run(
        mut self,
        mut commands: UnboundedReceiver<Command>,
        mut notices: UnboundedReceiver<Notice>,
    ) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(command) => self.handle(command),
                    None => break,
                },
                notice = notices.recv() => match notice {
                    Some(notice) => self.apply(notice),
                    None => break,
                },
            }
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Refresh => self.refresh(),
            Command::SetApiKey {
                indexer_id,
                api_key,
            } => self.set_api_key(indexer_id, api_key),
            Command::Test { profile, api_key } => self.test(profile, api_key),
            Command::Search {
                request,
                indexer_ids,
            } => self.search(request, indexer_ids),
        }
    }

    /// Keep a finished draft's answer long enough for its form to read it.
    fn remember_draft(&mut self, indexer_id: String) {
        while self.drafts.len() >= MAX_DRAFT_STATES {
            let Some(oldest) = self.drafts.iter().next().cloned() else {
                break;
            };
            self.drafts.remove(&oldest);
            self.caps.remove(&oldest);
            self.errors.remove(&oldest);
        }
        self.drafts.insert(indexer_id);
    }

    /// Record the answer of a background request and republish.
    fn apply(&mut self, notice: Notice) {
        match notice {
            Notice::Caps { indexer_id, result } => {
                self.testing.remove(&indexer_id);
                match result {
                    Ok(caps) => {
                        self.caps.insert(indexer_id.clone(), caps);
                        self.errors.remove(&indexer_id);
                    }
                    Err(error) => {
                        self.caps.remove(&indexer_id);
                        self.errors.insert(indexer_id.clone(), error.to_string());
                    }
                }
                // A draft has no saved profile, so its answer is only kept if
                // its id is remembered here, before refresh prunes the maps.
                let saved = self
                    .store
                    .latest()
                    .indexers
                    .iter()
                    .any(|indexer| indexer.id == indexer_id);
                if !saved {
                    self.remember_draft(indexer_id);
                }
                self.refresh();
            }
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
        // A draft that has since been saved is an ordinary row now, so it does
        // not need the extra mark any more.
        self.drafts.retain(|id| !known.contains(&id.as_str()));
        // A draft being tested has no saved profile yet, so its id is kept for
        // as long as the fetch runs and while its form is still open; everything
        // else goes when its indexer does.
        self.caps.retain(|id, _| {
            known.contains(&id.as_str()) || self.testing.contains(id) || self.drafts.contains(id)
        });
        self.errors.retain(|id, _| {
            known.contains(&id.as_str()) || self.testing.contains(id) || self.drafts.contains(id)
        });
        // Keep the marks for indexers that still exist, and for a draft being
        // tested, so that deleting a tracker and adding it again asks for its
        // capabilities afresh instead of remembering a dead address forever.
        self.attempted
            .retain(|id, _| known.contains(&id.as_str()) || self.testing.contains(id));

        self.start_caps_fetches(&settings);
        self.publish(&settings);
    }

    /// Ask every enabled tracker whose capabilities are unknown what it can do.
    ///
    /// Refresh is sent when the overlay opens and after every save, so without
    /// this an indexer would stay untested for the life of the process: the
    /// overlay's category select reads the caps, and would stay empty until the
    /// user pressed Test in the manager (docs/DECISIONS.md, 2026-10-20). The
    /// fetches run on the runtime, four at a time, never inline.
    fn start_caps_fetches(&mut self, settings: &Settings) {
        let mut pending: Vec<(IndexerProfile, Option<String>)> = Vec::new();
        for indexer in &settings.indexers {
            if !wants_caps(
                indexer,
                &self.caps,
                &self.errors,
                &self.testing,
                &self.attempted,
            ) {
                continue;
            }
            self.attempted
                .insert(indexer.id.clone(), address_key(indexer));
            match stored_key(
                self.secrets.as_ref(),
                settings,
                indexer,
                &mut self.group_errors,
            ) {
                Ok(key) => pending.push((indexer.clone(), key)),
                Err(error) => {
                    self.errors.insert(
                        indexer.id.clone(),
                        IndexerError::with_detail(IndexerErrorKind::Keychain, error).to_string(),
                    );
                }
            }
        }
        if pending.is_empty() {
            return;
        }

        let notices = self.notices.clone();
        runtime().spawn(async move {
            let permits = Arc::new(Semaphore::new(SEARCH_CONCURRENCY));
            let mut handles = Vec::with_capacity(pending.len());
            for (profile, key) in pending {
                let Ok(permit) = permits.clone().acquire_owned().await else {
                    break;
                };
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    let result = client::fetch_caps(&profile, key.as_deref()).await;
                    (profile.id, result)
                }));
            }
            for handle in handles {
                if let Ok((indexer_id, result)) = handle.await {
                    let _ = notices.send(Notice::Caps { indexer_id, result });
                }
            }
        });
    }

    /// The states the interface reads: one per configured indexer, plus any
    /// unsaved draft whose test is still running.
    fn publish(&mut self, settings: &Settings) {
        let mut states: Vec<IndexerState> = Vec::with_capacity(settings.indexers.len());
        for indexer in &settings.indexers {
            let (has_api_key, key_error) = self.key_state(settings, &indexer.id);
            states.push(IndexerState {
                id: indexer.id.clone(),
                has_api_key,
                caps: self.caps.get(&indexer.id).cloned(),
                error: self.errors.get(&indexer.id).cloned().or(key_error),
                testing: self.testing.contains(&indexer.id),
            });
        }
        let testing: Vec<String> = self.testing.iter().cloned().collect();
        for id in &testing {
            if states.iter().any(|state| &state.id == id) {
                continue;
            }
            let (has_api_key, key_error) = self.key_state(settings, id);
            states.push(IndexerState {
                id: id.clone(),
                has_api_key,
                caps: self.caps.get(id).cloned(),
                error: self.errors.get(id).cloned().or(key_error),
                testing: true,
            });
        }
        // A draft whose test already finished is not in settings either, and its
        // form is still waiting to print what the tracker said.
        let drafts: Vec<String> = self.drafts.iter().cloned().collect();
        for id in &drafts {
            if states.iter().any(|state| &state.id == id) {
                continue;
            }
            let (has_api_key, key_error) = self.key_state(settings, id);
            states.push(IndexerState {
                id: id.clone(),
                has_api_key,
                caps: self.caps.get(id).cloned(),
                error: self.errors.get(id).cloned().or(key_error),
                testing: false,
            });
        }
        self.emit(Event::Indexers(states));
    }

    /// Whether this indexer has a key, and why the keychain would not answer.
    fn key_state(&mut self, settings: &Settings, indexer_id: &str) -> (bool, Option<String>) {
        let indexer = settings
            .indexer(indexer_id)
            .cloned()
            .unwrap_or_else(|| IndexerProfile {
                id: indexer_id.to_string(),
                ..IndexerProfile::default()
            });
        match stored_key(
            self.secrets.as_ref(),
            settings,
            &indexer,
            &mut self.group_errors,
        ) {
            Ok(key) => (key.is_some(), None),
            Err(error) => (
                false,
                Some(format!(
                    "The tracker key could not be read from the system keychain ({error})."
                )),
            ),
        }
    }

    /// Store or forget an indexer's key, then republish.
    fn set_api_key(&mut self, indexer_id: String, api_key: Secret) {
        let settings = self.store.latest();
        let profile = settings.indexer(&indexer_id).cloned();
        let group = profile
            .as_ref()
            .and_then(|profile| shared_group(profile, &settings));
        let account = profile
            .as_ref()
            .map(|profile| credential_account(profile, &settings))
            .unwrap_or_else(|| secrets::indexer_account(&indexer_id));
        let result = match api_key.into_inner() {
            Some(key) => self.secrets.set(&account, &key),
            None => {
                if let Some(group) = &group {
                    let peers: Vec<String> = settings
                        .indexers
                        .iter()
                        .filter(|peer| {
                            shared_group(peer, &settings).as_deref() == Some(group.as_str())
                        })
                        .map(|peer| secrets::indexer_account(&peer.id))
                        .collect();
                    let mut failure = None;
                    for peer in peers {
                        if let Err(error) = self.secrets.delete(&peer) {
                            failure = Some(error);
                            break;
                        }
                    }
                    if failure.is_none() {
                        failure = self
                            .secrets
                            .delete(&secrets::indexer_group_account(group))
                            .err();
                    }
                    failure.map_or(Ok(()), Err)
                } else {
                    self.secrets.delete(&account)
                }
            }
        };
        if let Some(group) = &group {
            self.group_errors.remove(group);
        }
        if let Err(message) = result {
            self.emit(Event::KeyFailed {
                indexer_id,
                message,
            });
            return;
        }
        // The failure, and the decision not to retry, belonged to the key that
        // was just replaced; both start again from nothing.
        self.errors.remove(&indexer_id);
        self.attempted.remove(&indexer_id);
        self.refresh();
    }

    /// Record that a Test for this id started, or report that one is running.
    ///
    /// The form disables its button off the published state, but the command
    /// can still arrive twice - a double press, or a click and a key press - and
    /// a second request would only be a second wait for the same answer.
    fn begin_test(&mut self, indexer_id: &str) -> bool {
        self.testing.insert(indexer_id.to_string())
    }

    /// Ask a tracker for its capabilities without blocking the loop.
    ///
    /// A dead tracker answers nothing for up to `REQUEST_TIMEOUT`, so awaiting
    /// the fetch here would hold up every Search and SetApiKey queued behind
    /// it. The answer arrives as a [`Notice`] instead, exactly like a search
    /// answer arrives as an [`Event`].
    fn test(&mut self, profile: IndexerProfile, api_key: Secret) {
        if !self.begin_test(&profile.id) {
            return;
        }
        let settings = self.store.latest();
        if let Some(group) = shared_group(&profile, &settings) {
            self.group_errors.remove(&group);
        }
        let key = match api_key.as_deref().map(str::to_string) {
            Some(key) => Some(key),
            None => match stored_key(
                self.secrets.as_ref(),
                &settings,
                &profile,
                &mut self.group_errors,
            ) {
                Ok(key) => key,
                Err(error) => {
                    self.testing.remove(&profile.id);
                    self.errors.insert(
                        profile.id.clone(),
                        IndexerError::with_detail(IndexerErrorKind::Keychain, error).to_string(),
                    );
                    self.publish(&settings);
                    return;
                }
            },
        };
        // An explicit Test always retries, whatever the refresh path decided.
        self.attempted.remove(&profile.id);
        // Publish `testing` straight away so the form can disable its button.
        self.refresh();

        let notices = self.notices.clone();
        runtime().spawn(async move {
            let result = client::fetch_caps(&profile, key.as_deref()).await;
            let _ = notices.send(Notice::Caps {
                indexer_id: profile.id,
                result,
            });
        });
    }

    /// Query every requested tracker and publish the merged answer.
    fn search(&mut self, request: SearchRequest, indexer_ids: Vec<String>) {
        let settings = self.store.latest();
        let wanted = |id: &str| indexer_ids.is_empty() || indexer_ids.iter().any(|w| w == id);
        let mut work: Vec<(IndexerProfile, Option<String>, Option<IndexerCaps>)> = Vec::new();
        let mut failures: Vec<(IndexerProfile, IndexerError)> = Vec::new();
        for indexer in settings
            .indexers
            .iter()
            .filter(|indexer| indexer.enabled && wanted(&indexer.id))
        {
            match stored_key(
                self.secrets.as_ref(),
                &settings,
                indexer,
                &mut self.group_errors,
            ) {
                Ok(key) => work.push((indexer.clone(), key, self.caps.get(&indexer.id).cloned())),
                Err(error) => failures.push((
                    indexer.clone(),
                    IndexerError::with_detail(IndexerErrorKind::Keychain, error),
                )),
            }
        }
        work.sort_by_key(|(indexer, _, _)| (indexer.priority, indexer.display_name()));

        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let counter = self.generation.clone();
        let events = self.events.clone();
        let store = self.store.clone();

        let request = Arc::new(request);
        runtime().spawn(async move {
            let mut answers = Vec::with_capacity(work.len() + failures.len());
            for (profile, error) in failures {
                answers.push((profile, Err(error)));
            }
            if !work.is_empty() {
                let permits = Arc::new(Semaphore::new(SEARCH_CONCURRENCY));
                let mut handles = Vec::with_capacity(work.len());
                for (profile, key, caps) in work {
                    let Ok(permit) = permits.clone().acquire_owned().await else {
                        break;
                    };
                    let mut request = (*request).clone();
                    // A tracker that advertises a smaller page than the overlay
                    // asks for answers an over-large `limit` with an error or a
                    // silently short list, so the caps win.
                    request.limit = effective_limit(request.limit, caps.as_ref());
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

            // An indexer deleted while the search ran must not deliver rows:
            // the user removed it, and the manager no longer lists it.
            let live: HashSet<String> = store
                .latest()
                .indexers
                .into_iter()
                .map(|indexer| indexer.id)
                .collect();
            states.retain(|state| live.contains(&state.indexer_id));
            let mut results: Vec<Release> = merged
                .into_values()
                .filter(|release| live.contains(&release.indexer_id))
                .collect();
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

            let total = results.len();
            let truncated = (total > MAX_RESULTS).then_some(Truncation {
                kept: MAX_RESULTS,
                total,
            });
            results.truncate(MAX_RESULTS);

            let _ = events.send(Event::SearchDone(SearchOutcome {
                results,
                indexers: states,
                truncated,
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
    use crate::indexer::error::IndexerErrorKind;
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
        let settings = Settings::default();
        let mut group_errors = HashSet::new();
        secrets
            .set(&secrets::indexer_account("one"), "key-one")
            .expect("stored");
        assert_eq!(
            stored_key(&secrets, &settings, &profile("one"), &mut group_errors)
                .expect("read")
                .as_deref(),
            Some("key-one")
        );
        assert_eq!(
            stored_key(&secrets, &settings, &profile("two"), &mut group_errors).expect("read"),
            None
        );
    }

    #[test]
    fn a_blank_key_is_not_a_key() {
        let secrets = MemorySecretStore::default();
        let settings = Settings::default();
        let mut group_errors = HashSet::new();
        secrets
            .set(&secrets::indexer_account("one"), "   ")
            .expect("stored");
        assert_eq!(
            stored_key(&secrets, &settings, &profile("one"), &mut group_errors).expect("read"),
            None
        );
    }

    #[derive(Clone)]
    struct CountingStore {
        inner: MemorySecretStore,
        reads: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl SecretStore for CountingStore {
        fn get(&self, account: &str) -> Option<String> {
            self.inner.get(account)
        }

        fn try_get(&self, account: &str) -> Result<Option<String>, String> {
            self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.try_get(account)
        }

        fn set(&self, account: &str, secret: &str) -> Result<(), String> {
            self.inner.set(account, secret)
        }

        fn delete(&self, account: &str) -> Result<(), String> {
            self.inner.delete(account)
        }
    }

    #[test]
    fn a_prowlarr_host_is_unlocked_with_two_keychain_reads() {
        let inner = CountingStore {
            inner: MemorySecretStore::default(),
            reads: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        };
        inner
            .set(&secrets::indexer_account("indexer-0"), "shared-key")
            .expect("stored");
        let secrets = CachedSecretStore::new(inner.clone());
        let settings = Settings {
            indexers: (0..58)
                .map(|index| {
                    let id = format!("indexer-{index}");
                    prowlarr_profile(&id, index + 1)
                })
                .collect(),
            ..Settings::default()
        };
        let mut group_errors = HashSet::new();
        for indexer in &settings.indexers {
            assert_eq!(
                stored_key(&secrets, &settings, indexer, &mut group_errors)
                    .expect("read")
                    .as_deref(),
                Some("shared-key")
            );
        }
        assert_eq!(
            inner.reads.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "the missing group entry and the seeded entry are the only inner reads"
        );
    }

    fn prowlarr_profile(id: &str, indexer_id: u32) -> IndexerProfile {
        IndexerProfile {
            id: id.to_string(),
            name: format!("Prowlarr {indexer_id}"),
            base_url: "http://prowlarr.example.org:9696".to_string(),
            api_path: format!("/{indexer_id}/api"),
            ..profile(id)
        }
    }

    #[test]
    fn prowlarr_proxy_paths_share_one_key() {
        let secrets = MemorySecretStore::default();
        let settings = Settings {
            indexers: vec![prowlarr_profile("yts", 83), prowlarr_profile("tpb", 63)],
            ..Settings::default()
        };
        secrets
            .set(&secrets::indexer_account("yts"), "shared-key")
            .expect("stored");
        let mut group_errors = HashSet::new();

        assert_eq!(
            stored_key(
                &secrets,
                &settings,
                &settings.indexers[0],
                &mut group_errors
            )
            .expect("read")
            .as_deref(),
            Some("shared-key")
        );
        assert_eq!(
            secrets.get(&secrets::indexer_group_account(
                "http://prowlarr.example.org:9696"
            )),
            Some("shared-key".to_string()),
            "the shared account is seeded from the first indexer"
        );
        assert_eq!(
            stored_key(
                &secrets,
                &settings,
                &settings.indexers[1],
                &mut group_errors
            )
            .expect("read")
            .as_deref(),
            Some("shared-key"),
            "the second indexer reads the shared account, not a missing own key"
        );
    }

    struct UnreadableStore;

    impl SecretStore for UnreadableStore {
        fn get(&self, _account: &str) -> Option<String> {
            None
        }

        fn try_get(&self, _account: &str) -> Result<Option<String>, String> {
            Err("access denied".to_string())
        }

        fn set(&self, _account: &str, _secret: &str) -> Result<(), String> {
            Err("access denied".to_string())
        }

        fn delete(&self, _account: &str) -> Result<(), String> {
            Err("access denied".to_string())
        }
    }

    #[test]
    fn an_explicit_test_reports_a_refused_keychain_read() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut indexer = profile("one");
        indexer.enabled = false;
        let store = SettingsStore::new(
            directory.path().join("settings.json"),
            Settings {
                indexers: vec![indexer.clone()],
                ..Settings::default()
            },
        );
        let (events, mut event_rx) = unbounded_channel();
        let (notices, _notice_rx) = unbounded_channel();
        let mut worker = Worker::new(store, Box::new(UnreadableStore), events, notices);

        worker.test(indexer, Secret::none());

        let Event::Indexers(states) = event_rx.try_recv().expect("published state") else {
            panic!("expected an indexer state");
        };
        let state = states.first().expect("one state");
        assert!(!state.testing, "the test must not stay running");
        assert!(
            state
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("system keychain"),
            "the row must name the keychain, not a tracker 401: {:?}",
            state.error
        );
    }

    #[test]
    fn clearing_a_shared_prowlarr_key_removes_both_accounts() {
        let directory = tempfile::tempdir().expect("temp dir");
        let mut settings = Settings {
            indexers: vec![prowlarr_profile("yts", 83), prowlarr_profile("tpb", 63)],
            ..Settings::default()
        };
        for indexer in &mut settings.indexers {
            indexer.enabled = false;
        }
        let remembered = settings.clone();
        let store = SettingsStore::new(directory.path().join("settings.json"), settings);
        let secrets = MemorySecretStore::default();
        let view = secrets.clone();
        view.set(&secrets::indexer_account("yts"), "legacy-yts")
            .expect("stored");
        view.set(&secrets::indexer_account("tpb"), "legacy-tpb")
            .expect("stored");
        let (events, _event_rx) = unbounded_channel();
        let (notices, _notice_rx) = unbounded_channel();
        let mut worker = Worker::new(store, Box::new(secrets), events, notices);
        let group = secrets::indexer_group_account("http://prowlarr.example.org:9696");

        worker.set_api_key(
            "yts".to_string(),
            Secret::new(Some("shared-key".to_string())),
        );
        assert_eq!(view.get(&group), Some("shared-key".to_string()));

        worker.set_api_key("yts".to_string(), Secret::none());
        assert_eq!(
            view.get(&group),
            None,
            "the shared account is cleared, not left behind for the peers"
        );
        assert_eq!(view.get(&secrets::indexer_account("yts")), None);
        assert_eq!(
            view.get(&secrets::indexer_account("tpb")),
            None,
            "a peer's legacy key would re-seed the group on the next refresh"
        );
        let mut group_errors = HashSet::new();
        assert_eq!(
            stored_key(
                &view,
                &remembered,
                &remembered.indexers[1],
                &mut group_errors
            )
            .expect("read"),
            None,
            "the next read must not resurrect the cleared key from a peer"
        );
        assert_eq!(view.get(&group), None);
    }

    #[test]
    fn ordinary_api_paths_do_not_share_a_key() {
        let secrets = MemorySecretStore::default();
        let settings = Settings {
            indexers: vec![profile("one"), profile("two")],
            ..Settings::default()
        };
        secrets
            .set(&secrets::indexer_account("one"), "key-one")
            .expect("stored");
        let mut group_errors = HashSet::new();
        assert_eq!(
            stored_key(
                &secrets,
                &settings,
                &settings.indexers[0],
                &mut group_errors
            )
            .expect("read")
            .as_deref(),
            Some("key-one")
        );
        assert_eq!(
            stored_key(
                &secrets,
                &settings,
                &settings.indexers[1],
                &mut group_errors
            )
            .expect("read"),
            None
        );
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

    /// A worker with no keychain and a settings file of its own.
    fn worker(indexers: Vec<IndexerProfile>) -> (Worker, UnboundedReceiver<Event>) {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "rustmission-indexer-session-{}-{serial}.json",
            std::process::id()
        ));
        let settings = Settings {
            indexers,
            ..Settings::default()
        };
        let store = SettingsStore::new(path, settings);
        let (events, event_rx) = unbounded_channel();
        let (notices, _notice_rx) = unbounded_channel();
        let secrets = Box::new(MemorySecretStore::default());
        (Worker::new(store, secrets, events, notices), event_rx)
    }

    fn last_states(events: &mut UnboundedReceiver<Event>) -> Vec<IndexerState> {
        let mut states = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let Event::Indexers(reported) = event {
                states = reported;
            }
        }
        states
    }

    #[test]
    fn a_test_in_flight_is_reported_so_the_form_can_disable_its_button() {
        let (mut worker, mut events) = worker(vec![profile("one")]);
        assert!(worker.begin_test("one"));
        assert!(
            !worker.begin_test("one"),
            "a second press while one runs is ignored"
        );
        worker.publish(&worker.store.latest());
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1);
        assert!(states[0].testing);
    }

    #[test]
    fn an_unsaved_draft_is_reported_while_its_test_runs() {
        let (mut worker, mut events) = worker(Vec::new());
        assert!(worker.begin_test("draft"));
        worker.publish(&worker.store.latest());
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].id, "draft");
        assert!(states[0].testing);
    }

    #[test]
    fn a_drafts_caps_reach_the_form_after_its_test_finishes() {
        let (mut worker, mut events) = worker(Vec::new());
        assert!(worker.begin_test("draft"));
        worker.apply(Notice::Caps {
            indexer_id: "draft".to_string(),
            result: Ok(IndexerCaps::default()),
        });
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1);
        assert_eq!(states[0].id, "draft");
        assert!(!states[0].testing);
        assert!(
            states[0].caps.is_some(),
            "the form can print what the tracker said"
        );
    }

    #[test]
    fn a_draft_that_is_saved_becomes_an_ordinary_row() {
        let (mut worker, mut events) = worker(Vec::new());
        assert!(worker.begin_test("draft"));
        worker.apply(Notice::Caps {
            indexer_id: "draft".to_string(),
            result: Ok(IndexerCaps::default()),
        });
        let mut settings = worker.store.latest();
        settings.indexers.push(profile("draft"));
        let _ = worker.store.save_now(&settings);
        worker.refresh();
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1, "the draft is not reported twice");
        assert!(states[0].caps.is_some(), "the caps follow it into the row");
        worker.refresh();
        assert_eq!(last_states(&mut events).len(), 1);
    }

    #[test]
    fn only_a_few_finished_drafts_are_remembered_at_once() {
        let (mut worker, mut events) = worker(Vec::new());
        for number in 0..(MAX_DRAFT_STATES + 4) {
            let id = format!("draft-{number}");
            assert!(worker.begin_test(&id));
            worker.apply(Notice::Caps {
                indexer_id: id,
                result: Ok(IndexerCaps::default()),
            });
        }
        let states = last_states(&mut events);
        assert_eq!(states.len(), MAX_DRAFT_STATES, "the set cannot grow");
    }

    #[test]
    fn a_finished_test_stops_saying_it_is_running() {
        let (mut worker, mut events) = worker(vec![profile("one")]);
        assert!(worker.begin_test("one"));
        worker.apply(Notice::Caps {
            indexer_id: "one".to_string(),
            result: Ok(IndexerCaps::default()),
        });
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1);
        assert!(!states[0].testing);
        assert!(states[0].caps.is_some());
        assert_eq!(states[0].error, None);
    }

    #[test]
    fn a_failed_fetch_is_remembered_rather_than_retried() {
        let (mut worker, mut events) = worker(vec![profile("one")]);
        worker.apply(Notice::Caps {
            indexer_id: "one".to_string(),
            result: Err(IndexerError::new(IndexerErrorKind::Timeout)),
        });
        let states = last_states(&mut events);
        assert_eq!(states.len(), 1);
        assert!(states[0].error.is_some());
        assert!(states[0].caps.is_none());
        // A second refresh must not start another fetch: the failure stands
        // until the indexer is saved or tested again.
        worker.refresh();
        assert!(worker.errors.contains_key("one"));
    }

    #[test]
    fn a_tracker_is_asked_for_caps_only_once_per_address() {
        let indexer = profile("one");
        let mut caps = HashMap::new();
        let mut errors = HashMap::new();
        let mut testing = HashSet::new();
        let mut attempted = HashMap::new();
        let asks = |caps: &HashMap<String, IndexerCaps>,
                    errors: &HashMap<String, String>,
                    testing: &HashSet<String>,
                    attempted: &HashMap<String, String>| {
            wants_caps(&indexer, caps, errors, testing, attempted)
        };
        assert!(asks(&caps, &errors, &testing, &attempted));

        attempted.insert("one".to_string(), address_key(&indexer));
        assert!(!asks(&caps, &errors, &testing, &attempted), "already tried");

        // The same indexer at a new address is a different tracker.
        let moved = IndexerProfile {
            base_url: "https://other.example.org".to_string(),
            ..profile("one")
        };
        attempted.insert("one".to_string(), address_key(&moved));
        assert!(asks(&caps, &errors, &testing, &attempted));

        caps.insert("one".to_string(), IndexerCaps::default());
        assert!(!asks(&caps, &errors, &testing, &attempted), "already known");
        caps.clear();

        testing.insert("one".to_string());
        assert!(
            !asks(&caps, &errors, &testing, &attempted),
            "already testing"
        );
        testing.clear();

        errors.insert("one".to_string(), "unreachable".to_string());
        assert!(
            !asks(&caps, &errors, &testing, &attempted),
            "already failed"
        );
        errors.clear();

        assert!(
            !wants_caps(
                &IndexerProfile {
                    enabled: false,
                    ..profile("one")
                },
                &caps,
                &errors,
                &testing,
                &attempted
            ),
            "a disabled indexer is not dialled"
        );
    }
}
