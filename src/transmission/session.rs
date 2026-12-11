//! The Transmission worker (T019, T026, T032, T037, T038, T039, worker-protocol.md §4).
//!
//! One task owns the RPC client, the CSRF session id, and the generation
//! counter. The user interface talks to it with `Command` values and reads
//! `Event` values back; nothing else may touch the network.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use crate::persist::secrets::{self, KeyringStore, SecretStore};
use crate::persist::settings::{certs_dir, ServerProfile, SettingsStore, TlsSecurity};
use crate::transmission::client::{self, RpcClient};
use crate::transmission::error::{ErrorKind, RpcError};
use crate::transmission::fetch;
use crate::transmission::map;
use crate::transmission::types::{
    ActionResult, AddOutcome, Command, ConnectionState, DetailsView, Event, ListSnapshot, Notice,
    NoticeKind, RefreshTarget, TorrentAction, TorrentId, TorrentRow, TorrentSource, UploadOptions,
};
use crate::transmission::update;

/// The title every failed connection attempt carries.
const CONNECT_FAILED_TITLE: &str = "Connection failed";

/// The title of the completion notification (FR-039).
const COMPLETED_TITLE: &str = "Torrent Completed!";

/// How often the whole list is re-read and reconciled (FR-022).
pub const FULL_RECONCILE: Duration = Duration::from_secs(30);

/// How often the open details view is re-read (FR-089).
pub const DETAILS_INTERVAL: Duration = Duration::from_secs(2);

/// The title every failed tracker command carries (FR-096).
const INVALID_ACTION_TITLE: &str = "Invalid action";

/// The title of the manual "you're up to date" notice (FR-130).
const UP_TO_DATE_TITLE: &str = "You're up to date";

/// The title of a failed manual update check (FR-130).
const UPDATE_FAILED_TITLE: &str = "Update check failed";

/// How long an automatic update check is good for (FR-130).
const UPDATE_CHECK_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;

/// The process-wide tokio runtime the worker runs on.
pub use crate::runtime::runtime;

/// The unix millisecond of the last automatic update check in this process,
/// or zero when none has run. The settings schema carries no persisted
/// timestamp, so the once-a-day guard lives in the process only
/// (docs/DECISIONS.md).
static LAST_AUTOMATIC_UPDATE_CHECK: AtomicU64 = AtomicU64::new(0);

/// True when the automatic update check may run now; the attempt is recorded
/// so a repeat within a day is refused (FR-130).
///
/// The guard is in-process: the settings schema has no field for the last
/// check, so a fresh launch checks again.
fn claim_automatic_update_check() -> bool {
    let now = now_unix_ms() as u64;
    let last = LAST_AUTOMATIC_UPDATE_CHECK.load(Ordering::SeqCst);
    if now.saturating_sub(last) < UPDATE_CHECK_INTERVAL_MS {
        return false;
    }
    LAST_AUTOMATIC_UPDATE_CHECK.store(now, Ordering::SeqCst);
    true
}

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

/// Start the worker on the shared runtime and hand back both ends of the
/// protocol.
pub fn start(store: SettingsStore) -> (CommandSender, EventStream) {
    start_in(runtime().handle().clone(), store)
}

/// The poll periods the loops run with; production uses the constants above.
#[derive(Debug, Clone, Copy)]
pub struct PollTiming {
    /// The full reconcile period.
    pub full_reconcile: Duration,
    /// The open details view's period.
    pub details_interval: Duration,
}

impl Default for PollTiming {
    fn default() -> Self {
        Self {
            full_reconcile: FULL_RECONCILE,
            details_interval: DETAILS_INTERVAL,
        }
    }
}

/// Start the worker on the caller's runtime.
///
/// Every task the worker spawns - the poll loop, the details loop, adds,
/// actions, trackers and the update check - is spawned on `handle`, which is
/// why the worker stores it instead of reaching for [`runtime`] itself. The
/// production entry point [`start`] passes the shared runtime and is otherwise
/// identical.
pub fn start_in(
    handle: tokio::runtime::Handle,
    store: SettingsStore,
) -> (CommandSender, EventStream) {
    start_in_with_timing(handle, store, PollTiming::default())
}

/// [`start_in`] with explicit poll timing, so a cadence test can drive the real
/// loops without waiting for the production 30 s reconcile.
pub fn start_in_with_timing(
    handle: tokio::runtime::Handle,
    store: SettingsStore,
    timing: PollTiming,
) -> (CommandSender, EventStream) {
    let (command_tx, command_rx) = unbounded_channel();
    let (event_tx, event_rx) = unbounded_channel();
    handle.spawn(Worker::new(store, event_tx, handle.clone(), timing).run(command_rx));
    (
        CommandSender { inner: command_tx },
        EventStream { inner: event_rx },
    )
}

/// A manual refresh waits here until the poll loop is free (I1).
#[derive(Default)]
struct RefreshChannel {
    pending: Mutex<Option<RefreshTarget>>,
    notify: Notify,
}

impl RefreshChannel {
    /// Ask the poll loop for one more list request.
    fn request(&self, target: RefreshTarget) {
        if let Ok(mut slot) = self.pending.lock() {
            *slot = Some(target);
        }
        self.notify.notify_one();
    }

    /// Take the outstanding request, if any.
    fn take(&self) -> Option<RefreshTarget> {
        self.pending.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// The live connection: everything a request needs, and nothing that outlives
/// the generation it was created under (I8).
struct Session {
    client: RpcClient,
    generation: u64,
    server_id: String,
    version: String,
}

/// A certificate rejection waiting for the user's decision (FR-017, FR-018).
///
/// The DER stays here: the interface only ever sees the description, and the
/// trust command only ever names the server.
struct PendingCertificate {
    server_id: String,
    /// The profile of the failed attempt; the trust decision re-reads the
    /// stored one.
    profile: ServerProfile,
    der: Vec<u8>,
}

/// The worker's private state.
struct Worker {
    store: SettingsStore,
    secrets: Box<dyn SecretStore>,
    events: UnboundedSender<Event>,
    /// The runtime every task this worker spawns runs on.
    handle: tokio::runtime::Handle,
    /// The poll periods; production uses [`PollTiming::default`].
    timing: PollTiming,
    /// Bumped on every `Connect` before the first request goes out (FR-014).
    /// The poll loop compares against its own generation to notice it is stale.
    generation: Arc<AtomicU64>,
    /// The connection the interface last heard about.
    connection: ConnectionState,
    /// The client of the live session, replaced on every connect (I8).
    session: Option<Arc<Session>>,
    /// The running poll loop, aborted whenever the session changes.
    poll_task: Option<JoinHandle<()>>,
    /// The wake-up channel a manual refresh uses.
    refresh: Arc<RefreshChannel>,
    /// Info hashes whose availability is already requested (FR-026); cleared on
    /// every full reconcile so the cache is rebuilt once per minute at most.
    availability: Arc<Mutex<HashSet<TorrentId>>>,
    /// Info hashes whose file count is already requested (FR-033); cleared on
    /// every full reconcile alongside the availability set.
    file_counts: Arc<Mutex<HashSet<TorrentId>>>,
    /// The active list interval in milliseconds.
    refresh_rate_ms: u64,
    /// Monotonic id for the notices this worker raises.
    notice_id: u64,
    /// The dedicated details poll for one hash, if a panel is open (FR-089).
    details_task: Option<JoinHandle<()>>,
    /// The hash that poll is for, so a view switch keeps the same torrent.
    details_id: Option<TorrentId>,
    /// The view the open panel is showing.
    details_view: DetailsView,
    /// The certificate rejection awaiting a trust decision (FR-017).
    pending_certificate: Option<PendingCertificate>,
}

impl Worker {
    fn new(
        store: SettingsStore,
        events: UnboundedSender<Event>,
        handle: tokio::runtime::Handle,
        timing: PollTiming,
    ) -> Self {
        let refresh_rate_ms = store.latest().refresh_rate_ms;
        Self {
            store,
            secrets: Box::new(KeyringStore::new()),
            events,
            handle,
            timing,
            generation: Arc::new(AtomicU64::new(0)),
            connection: ConnectionState::Disconnected,
            session: None,
            poll_task: None,
            refresh: Arc::new(RefreshChannel::default()),
            availability: Arc::new(Mutex::new(HashSet::new())),
            file_counts: Arc::new(Mutex::new(HashSet::new())),
            refresh_rate_ms,
            notice_id: 0,
            details_task: None,
            details_id: None,
            details_view: DetailsView::Info,
            pending_certificate: None,
        }
    }

    /// The command intake loop (worker-protocol.md §4).
    async fn run(mut self, mut commands: UnboundedReceiver<Command>) {
        // The launch check is automatic only (FR-130); Help → Check For
        // Updates always runs later when the user asks.
        if self.store.latest().automatic_updates {
            self.check_for_updates(false);
        }
        while let Some(command) = commands.recv().await {
            self.handle(command).await;
        }
        // The interface dropped its sender. Polls keep their own client, so
        // they have to be cancelled and joined here: a tick that outlives the
        // server it was aimed at will connect to whoever binds that port next.
        self.shutdown().await;
    }

    /// Stop the background polls and wait until their requests are cancelled.
    async fn shutdown(&mut self) {
        join_aborted(self.poll_task.take()).await;
        join_aborted(self.details_task.take()).await;
        self.session = None;
    }

    async fn handle(&mut self, command: Command) {
        match command {
            Command::Connect { server, password } => self.connect(server, password).await,
            Command::TrustCertificate { server_id } => self.trust_certificate(&server_id).await,
            Command::ForgetStoredPassword { server_id } => self.forget_stored_password(&server_id),
            Command::Disconnect => self.disconnect(),
            Command::SetRefreshRate { millis } => {
                self.refresh_rate_ms = millis;
                self.start_polling();
            }
            Command::Refresh { target } => self.refresh.request(target),
            Command::TorrentAction { action, ids } => self.torrent_action(action, ids),
            Command::AddTorrent { source, options } => self.add_torrent(source, options),
            Command::DetailsOpen { id, view } => self.details_open(id, view),
            Command::DetailsViewChanged { view } => self.details_view_changed(view),
            Command::DetailsClose => self.details_close(),
            Command::TrackerAdd { id, url } => self.tracker_add(id, url),
            Command::TrackerEdit { id, url, new_url } => self.tracker_edit(id, url, new_url),
            Command::TrackerRemove { id, url } => self.tracker_remove(id, url),
            Command::CheckForUpdates => self.check_for_updates(true),
            Command::Availability { ids } => self.request_availability(ids),
            Command::FileCounts { ids } => self.request_file_counts(ids),
        }
    }

    /// Connect to a server (worker-protocol.md §5, FR-006, FR-008, FR-014).
    async fn connect(&mut self, server: ServerProfile, password: Option<String>) {
        self.connect_with_prompt(server, password, true).await;
    }

    /// One connection attempt, optionally allowed to raise the certificate
    /// prompt (FR-017, FR-018).
    ///
    /// The connect that follows a trust decision passes `allow_prompt = false`,
    /// which is what makes the retry budget exactly one: a second TLS failure
    /// is reported normally and never re-opens the modal.
    async fn connect_with_prompt(
        &mut self,
        server: ServerProfile,
        password: Option<String>,
        allow_prompt: bool,
    ) {
        // The previous session stops first, so no reply from it can be applied.
        self.stop_polling();
        self.stop_details();
        self.session = None;
        // A new attempt supersedes any rejection still waiting for a decision.
        self.pending_certificate = None;

        // The generation moves before any request is sent, so a reply from the
        // previous server can never be applied (I6).
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        self.emit_connection(ConnectionState::Connecting {
            server_id: server.id.clone(),
        });

        // The password lives in the OS keychain and nowhere else (FR-008). A
        // typed password replaces the stored one; an empty field reuses it.
        let typed = password.filter(|value| !value.is_empty());
        if let Some(password) = typed.as_deref() {
            if let Err(message) = self.secrets.set(&secrets::account(&server.id), password) {
                self.notice(NoticeKind::Warning, CONNECT_FAILED_TITLE, &message);
            }
        }
        let password = typed.or_else(|| self.secrets.get(&secrets::account(&server.id)));

        let client = match RpcClient::new(&server, password.as_deref()) {
            Ok(client) => client,
            Err(error) => {
                self.connect_failed(&server, &error);
                return;
            }
        };

        match client.connect().await {
            Ok(info) => {
                if !self.is_current(generation) {
                    return;
                }
                let version = info.version;
                self.session = Some(Arc::new(Session {
                    client,
                    generation,
                    server_id: server.id.clone(),
                    version: version.clone(),
                }));
                self.emit_connection(ConnectionState::Connected {
                    server_id: server.id.clone(),
                    version,
                    free_disk_space: None,
                });
                self.remember_used(&server);
                self.start_polling();
            }
            Err(error) => {
                if should_prompt_after_tls_error(&error, &server, allow_prompt)
                    && self.prompt_for_certificate(&server).await
                {
                    return;
                }
                self.connect_failed(&server, &error);
            }
        }
    }

    /// Fetch the certificate the failed handshake presented and raise the
    /// trust prompt (FR-017, docs/desktop.md §Certificates).
    ///
    /// Returns true when the prompt was raised, which means the failure has
    /// already been reported to the user and is never treated as a success. A
    /// fetch that cannot produce a description falls back to the ordinary
    /// failure report.
    async fn prompt_for_certificate(&mut self, server: &ServerProfile) -> bool {
        let Ok(der) = client::fetch_peer_certificate_async(server).await else {
            return false;
        };
        let Ok(description) = client::describe_certificate(&der) else {
            return false;
        };
        if server.certificate_fingerprint.as_deref()
            == Some(description.fingerprint_sha256.as_str())
        {
            // The profile already trusts the certificate that just failed
            // verification, so another decision would not change anything.
            return false;
        }
        self.pending_certificate = Some(PendingCertificate {
            server_id: server.id.clone(),
            profile: server.clone(),
            der,
        });
        self.emit_connection(ConnectionState::Disconnected);
        let _ = self.events.send(Event::CertificateRejected {
            server_id: server.id.clone(),
            description,
        });
        true
    }

    /// Trust the certificate the user just saw and retry the connection exactly
    /// once (FR-018, docs/desktop.md §Certificates).
    ///
    /// The PEM is written, the fingerprint is stored on the profile and in the
    /// settings document, and verification stays on: `tls_security` is never
    /// touched. The retry re-reads the stored profile and may not prompt again.
    async fn trust_certificate(&mut self, server_id: &str) {
        let Some(pending) = self.pending_certificate.take() else {
            return;
        };
        if pending.server_id != server_id {
            return;
        }

        let mut settings = self.store.latest();
        let fingerprint =
            match client::trust_certificate(&mut settings, server_id, &pending.der, &certs_dir()) {
                Ok(fingerprint) => fingerprint,
                Err(error) => {
                    self.connect_failed(&pending.profile, &error);
                    return;
                }
            };
        // The decision is written through before the retry, so a CRASH between
        // the two cannot lose a trust the user already gave.
        if let Err(error) = self.store.save_now(&settings) {
            tracing::warn!(
                target: "rustmission::worker",
                "the trust decision could not be saved: {error}"
            );
        }
        tracing::info!(
            target: "rustmission::worker",
            "trusted the certificate {fingerprint} for {server_id}"
        );

        let Some(profile) = settings.server(server_id).cloned() else {
            return;
        };
        self.connect_with_prompt(profile, None, false).await;
    }

    /// Drop the connection and stop every in-flight request (FR-014).
    fn disconnect(&mut self) {
        self.stop_polling();
        self.stop_details();
        self.session = None;
        self.pending_certificate = None;
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.emit_connection(ConnectionState::Disconnected);
    }

    /// Delete a removed profile's stored password (FR-008, FR-011).
    ///
    /// The keychain is the worker's to touch: the interface has already
    /// dropped the profile from the document, and a removal must still
    /// succeed when the keychain is unavailable, so a failure here is logged
    /// and never surfaced.
    fn forget_stored_password(&mut self, server_id: &str) {
        if let Err(error) = self.secrets.delete(&secrets::account(server_id)) {
            tracing::warn!(
                target: "rustmission::worker",
                "the stored password for {server_id} could not be deleted: {error}"
            );
        }
    }

    /// Report a failed attempt: back to disconnected, with the mapped message
    /// left on the form (FR-019).
    fn connect_failed(&mut self, server: &ServerProfile, error: &RpcError) {
        self.session = None;
        self.emit_connection(ConnectionState::Disconnected);
        let body = error.kind.sentence();
        let mut detail = format!("{} ({})", body, server.display_name());
        if !error.detail.is_empty() {
            detail.push_str(&format!("\n{}", error.detail));
        }
        self.notice(NoticeKind::Error, CONNECT_FAILED_TITLE, body);
        tracing::warn!(target: "rustmission::worker", "connect failed: {detail}");
    }

    /// Record that a profile was just used (FR-010).
    fn remember_used(&mut self, server: &ServerProfile) {
        let mut settings = self.store.latest();
        if let Some(stored) = settings.server_mut(&server.id) {
            stored.last_used_unix_ms = now_unix_ms();
        }
        self.store.save(settings);
    }

    /// (Re)start the poll loop for the live session.
    fn start_polling(&mut self) {
        self.stop_polling();
        let Some(session) = self.session.clone() else {
            return;
        };
        let settings = self.store.latest();
        let interval = Duration::from_millis(self.refresh_rate_ms.max(1));
        let task = self.handle.spawn(poll_loop(
            session,
            self.events.clone(),
            Arc::clone(&self.generation),
            Arc::clone(&self.refresh),
            Arc::clone(&self.availability),
            Arc::clone(&self.file_counts),
            interval,
            self.timing.full_reconcile,
            settings.ui.clean_names,
            settings.ui.notifications,
        ));
        self.poll_task = Some(task);
        // Contract §4 row 1: connect gets a full slim poll right away, not one
        // interval later (FR-021). `Notify` keeps one permit, so the request
        // is seen even when it lands before the fresh loop first waits.
        self.refresh.request(RefreshTarget::Full);
    }

    /// Stop the poll loop; its in-flight request is dropped with it (I1).
    fn stop_polling(&mut self) {
        if let Some(handle) = self.poll_task.take() {
            handle.abort();
        }
    }

    /// Send one torrent mutation and refresh what it touched (FR-063, FR-071).
    ///
    /// The action is fire-and-forget: the interface hears the outcome as an
    /// event, and a success is followed by exactly one targeted refresh (I10).
    fn torrent_action(&mut self, action: TorrentAction, ids: Vec<TorrentId>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        let refresh = Arc::clone(&self.refresh);
        let affected = ids.clone();

        self.handle.spawn(async move {
            let (method, arguments) = map::action_request(&action, &ids);
            let outcome = match session.client.call(&method, arguments).await {
                Ok(reply) => {
                    if reply.is_success() {
                        ActionResult::Ok
                    } else {
                        // The raw result stays in the log; the interface shows
                        // the documented sentence (FR-072).
                        tracing::warn!("{method} failed with result {:?}", reply.result);
                        ActionResult::Failed(ErrorKind::Response)
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        "{method} failed: {} ({})",
                        error.kind.sentence(),
                        error.detail
                    );
                    ActionResult::Failed(error.kind)
                }
            };

            if current.load(Ordering::SeqCst) != session.generation {
                return;
            }
            let succeeded = matches!(outcome, ActionResult::Ok);
            let _ = events.send(Event::ActionFinished {
                action,
                ids,
                outcome,
            });
            if succeeded {
                let target = if affected.is_empty() {
                    RefreshTarget::RecentlyActive
                } else {
                    RefreshTarget::Ids(affected)
                };
                refresh.request(target);
            }
        });
    }

    /// Upload one torrent and, when the options ask for it, follow up with a
    /// `torrent-set` on the id the daemon just handed back (FR-077 - FR-081).
    ///
    /// A duplicate is reported as such and never followed up; a follow-up that
    /// cannot be addressed fails with the documented sentence instead of
    /// silently dropping the options.
    fn add_torrent(&mut self, source: TorrentSource, options: UploadOptions) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        let refresh = Arc::clone(&self.refresh);
        let source_path = source.local_path().cloned();

        self.handle.spawn(async move {
            let outcome = add_outcome(&session.client, &source, &options).await;
            if current.load(Ordering::SeqCst) != session.generation {
                return;
            }
            let succeeded = matches!(outcome, AddOutcome::Added);
            // The local file is only ever a deletion candidate on a success, so
            // a magnet or a failure never carries a path (FR-082).
            let _ = events.send(Event::AddFinished {
                outcome,
                source_path: if succeeded { source_path } else { None },
            });
            if succeeded {
                refresh.request(RefreshTarget::RecentlyActive);
            }
        });
    }

    /// Ask for the availability of a handful of visible rows (FR-026).
    ///
    /// Each info hash is requested at most once between two full reconciles;
    /// the reply only carries the per-piece array, which never appears on a
    /// list poll.
    fn request_availability(&mut self, ids: Vec<TorrentId>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let wanted: Vec<TorrentId> = {
            let Ok(mut requested) = self.availability.lock() else {
                return;
            };
            ids.into_iter()
                .filter(|id| requested.insert(id.clone()))
                .collect()
        };
        if wanted.is_empty() {
            return;
        }

        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        let availability = Arc::clone(&self.availability);
        let requested_ids = wanted.clone();
        self.handle.spawn(async move {
            let arguments = json!({
                "fields": ["availability"],
                "ids": wanted.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            });
            let values = match session.client.request("torrent-get", arguments).await {
                Ok(document) => availability_values(&document),
                Err(error) => {
                    tracing::debug!(
                        "availability request failed: {} ({})",
                        error.kind.sentence(),
                        error.detail
                    );
                    // Let a later pass try again instead of caching the miss.
                    if let Ok(mut requested) = availability.lock() {
                        for id in &requested_ids {
                            requested.remove(id);
                        }
                    }
                    return;
                }
            };
            if current.load(Ordering::SeqCst) != session.generation || values.is_empty() {
                return;
            }
            let _ = events.send(Event::Availability {
                generation: session.generation,
                values,
            });
        });
    }

    /// Ask for the file count of a handful of visible rows (FR-033).
    ///
    /// The daemon has no `file-count` field, so the count is the length of a
    /// real `files` array; asking for that array for every torrent on every
    /// poll would be far too heavy (FR-024), so it is requested once per
    /// reconcile for the visible rows only, mirroring [`Self::request_availability`].
    fn request_file_counts(&mut self, ids: Vec<TorrentId>) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let wanted: Vec<TorrentId> = {
            let Ok(mut requested) = self.file_counts.lock() else {
                return;
            };
            ids.into_iter()
                .filter(|id| requested.insert(id.clone()))
                .collect()
        };
        if wanted.is_empty() {
            return;
        }

        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        let file_counts = Arc::clone(&self.file_counts);
        let requested_ids = wanted.clone();
        self.handle.spawn(async move {
            let arguments = json!({
                "fields": ["files"],
                "ids": wanted.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            });
            let values = match session.client.request("torrent-get", arguments).await {
                Ok(document) => file_count_values(&document),
                Err(error) => {
                    tracing::debug!(
                        "file count request failed: {} ({})",
                        error.kind.sentence(),
                        error.detail
                    );
                    // Let a later pass try again instead of caching the miss.
                    if let Ok(mut requested) = file_counts.lock() {
                        for id in &requested_ids {
                            requested.remove(id);
                        }
                    }
                    return;
                }
            };
            if current.load(Ordering::SeqCst) != session.generation || values.is_empty() {
                return;
            }
            let _ = events.send(Event::FileCounts {
                generation: session.generation,
                values,
            });
        });
    }

    // ------------------------------------------------------------- Details

    /// Open (or replace) the details subscription for one hash (FR-089).
    ///
    /// Only one hash is ever subscribed to: opening a second one drops the
    /// first, which is what keeps the extra traffic to a single 2 s request.
    fn details_open(&mut self, id: TorrentId, view: DetailsView) {
        self.stop_details();
        self.details_id = Some(id.clone());
        self.details_view = view;
        let Some(session) = self.session.clone() else {
            return;
        };
        self.details_task = Some(self.handle.spawn(details_loop(
            session,
            self.events.clone(),
            Arc::clone(&self.generation),
            self.store.clone(),
            self.timing.details_interval,
            id,
            view,
        )));
    }

    /// Switch the open panel to another view, keeping its torrent (FR-089).
    fn details_view_changed(&mut self, view: DetailsView) {
        self.details_view = view;
        let Some(id) = self.details_id.clone() else {
            return;
        };
        self.details_open(id, view);
    }

    /// Cancel the subscription (FR-089).
    fn details_close(&mut self) {
        self.stop_details();
        self.details_id = None;
    }

    /// Stop the details poll; its in-flight request is dropped with it.
    fn stop_details(&mut self) {
        if let Some(handle) = self.details_task.take() {
            handle.abort();
        }
    }

    // ------------------------------------------------------------ Trackers

    /// Add a tracker to one torrent (FR-095).
    fn tracker_add(&mut self, id: TorrentId, url: String) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        self.handle.spawn(async move {
            let (method, arguments) = map::tracker_add_request(&id, &url);
            let failure = run_tracker_request(&session, &method, arguments).await;
            if current.load(Ordering::SeqCst) != session.generation {
                return;
            }
            if let Some(message) = failure {
                send_tracker_failure(&events, &message);
            }
        });
    }

    /// Replace a tracker's announce URL, resolving its id by URL first
    /// (FR-095, FR-096).
    fn tracker_edit(&mut self, id: TorrentId, url: String, new_url: String) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        self.handle.spawn(async move {
            let document = match lookup_trackers(&session, &id).await {
                Ok(document) => document,
                Err(message) => {
                    if current.load(Ordering::SeqCst) == session.generation {
                        send_tracker_failure(&events, &message);
                    }
                    return;
                }
            };
            let request = map::tracker_edit_request(&id, &document, &url, Some(&new_url));
            let (method, arguments) = match request {
                Ok(request) => request,
                Err(message) => {
                    if current.load(Ordering::SeqCst) == session.generation {
                        send_tracker_failure(&events, &message);
                    }
                    return;
                }
            };
            let failure = run_tracker_request(&session, &method, arguments).await;
            if current.load(Ordering::SeqCst) != session.generation {
                return;
            }
            if let Some(message) = failure {
                send_tracker_failure(&events, &message);
            }
        });
    }

    /// Remove a tracker, resolving its id by URL first (FR-095, FR-096).
    fn tracker_remove(&mut self, id: TorrentId, url: String) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let events = self.events.clone();
        let current = Arc::clone(&self.generation);
        self.handle.spawn(async move {
            let document = match lookup_trackers(&session, &id).await {
                Ok(document) => document,
                Err(message) => {
                    if current.load(Ordering::SeqCst) == session.generation {
                        send_tracker_failure(&events, &message);
                    }
                    return;
                }
            };
            let request = map::tracker_edit_request(&id, &document, &url, None);
            let (method, arguments) = match request {
                Ok(request) => request,
                Err(message) => {
                    if current.load(Ordering::SeqCst) == session.generation {
                        send_tracker_failure(&events, &message);
                    }
                    return;
                }
            };
            let failure = run_tracker_request(&session, &method, arguments).await;
            if current.load(Ordering::SeqCst) != session.generation {
                return;
            }
            if let Some(message) = failure {
                send_tracker_failure(&events, &message);
            }
        });
    }

    // -------------------------------------------------------------- Updates

    /// Ask the release feed whether a newer version exists (FR-130,
    /// docs/desktop.md §Updates).
    ///
    /// The request runs on the worker runtime, so it never blocks the command
    /// loop or the list poll, and it never downloads anything. An automatic
    /// check is silent unless there is an update to report; a check the user
    /// asked for by hand always answers, also with "you're up to date" or the
    /// error message.
    fn check_for_updates(&mut self, manual: bool) {
        if !manual && !claim_automatic_update_check() {
            return;
        }
        let events = self.events.clone();
        let current = env!("CARGO_PKG_VERSION");
        self.handle.spawn(async move {
            match update::check_at(current, update::RELEASES_API).await {
                Ok(Some(info)) => {
                    let _ = events.send(Event::UpdateAvailable {
                        version: info.version,
                        url: info.url,
                    });
                }
                Ok(None) if manual => {
                    send_notice(
                        &events,
                        NoticeKind::Success,
                        UP_TO_DATE_TITLE,
                        &format!("rustmission {current} is the latest version."),
                    );
                }
                Ok(None) => {}
                Err(message) if manual => {
                    send_notice(&events, NoticeKind::Error, UPDATE_FAILED_TITLE, &message);
                }
                Err(message) => {
                    // An unreachable feed at launch is not worth a toast; the
                    // Help menu is where the user asks for the error.
                    tracing::debug!(
                        target: "rustmission::worker",
                        "automatic update check failed: {message}"
                    );
                }
            }
        });
    }

    /// Record and publish a connection change.
    fn emit_connection(&mut self, connection: ConnectionState) {
        self.connection = connection.clone();
        let _ = self.events.send(Event::ConnectionStateChanged(connection));
    }

    /// Raise a notice the toast host shows (FR-058).
    fn notice(&mut self, kind: NoticeKind, title: &str, body: &str) {
        self.notice_id = self.notice_id.wrapping_add(1);
        let _ = self.events.send(Event::Notice(Notice {
            id: self.notice_id,
            kind,
            title: title.to_string(),
            body: body.to_string(),
        }));
    }

    /// True when an event carrying this generation still belongs to the live session.
    fn is_current(&self, generation: u64) -> bool {
        generation == self.generation.load(Ordering::SeqCst)
    }
}

/// Abort a task and wait until it has stopped.
///
/// Awaiting the handle parks this task, which frees a worker thread to poll
/// the cancellation. This runtime has two threads; blocking on the handle
/// (`block_on` or a non-async join) would stall one of them.
async fn join_aborted(handle: Option<JoinHandle<()>>) {
    let Some(handle) = handle else {
        return;
    };
    handle.abort();
    let _ = handle.await;
}

impl Drop for Worker {
    fn drop(&mut self) {
        // `run` already joins these. This covers the task being cancelled
        // before that, where the polls would otherwise keep the runtime busy.
        self.stop_polling();
        self.stop_details();
    }
}

/// Whether a failed connect attempt may raise the certificate trust prompt
/// (FR-017, FR-018).
///
/// Only a TLS failure of a user-initiated attempt against a profile whose
/// verification is on qualifies. The connect that follows a trust decision
/// passes `allow_prompt = false`, which is what caps the retry budget at
/// exactly one: a second TLS failure is reported normally and never re-opens
/// the modal.
pub fn should_prompt_after_tls_error(
    error: &RpcError,
    profile: &ServerProfile,
    allow_prompt: bool,
) -> bool {
    allow_prompt && error.kind.offers_trust_prompt() && profile.tls_security == TlsSecurity::Default
}

/// What woke the poll loop.
enum Tick {
    /// The interval elapsed (FR-022).
    Periodic,
    /// The user asked for a refresh.
    Requested(RefreshTarget),
}

/// The `(full, ids)` shape of one list poll: a full poll carries no ids and
/// reconciles, while every other target asks only for the rows it names
/// (FR-021, FR-022, contract §4).
fn list_poll_shape(target: &RefreshTarget) -> (bool, Option<Value>) {
    match target {
        RefreshTarget::Full => (true, None),
        RefreshTarget::RecentlyActive => {
            (false, Some(Value::String("recently-active".to_string())))
        }
        RefreshTarget::Ids(list) => {
            let names: Vec<Value> = list
                .iter()
                .map(|id| Value::String(id.as_str().to_string()))
                .collect();
            (false, Some(Value::Array(names)))
        }
    }
}

/// The list poll loop: one request in flight, missed ticks skipped, a full
/// reconcile every 30 seconds (FR-022, FR-023, FR-028).
#[expect(
    clippy::too_many_arguments,
    reason = "nine explicit inputs keep the poll loop free of shared mutable state; grouping them into a struct would only move the same fields behind one name"
)]
async fn poll_loop(
    session: Arc<Session>,
    events: UnboundedSender<Event>,
    current: Arc<AtomicU64>,
    refresh: Arc<RefreshChannel>,
    availability: Arc<Mutex<HashSet<TorrentId>>>,
    file_counts: Arc<Mutex<HashSet<TorrentId>>>,
    interval: Duration,
    full_reconcile: Duration,
    clean_names: bool,
    notifications: bool,
) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticker.tick().await; // the first tick fires at once; skip it
    let mut known: HashMap<TorrentId, TorrentRow> = HashMap::new();
    let mut lost = false;
    // The connect poll is the immediate full one `start_polling` asks for
    // (contract §4 row 1); this deadline makes any tick that sneaks in before
    // it a full poll too, and it schedules the next full reconcile.
    let mut next_full = Instant::now();

    loop {
        let tick = tokio::select! {
            _ = ticker.tick() => Tick::Periodic,
            _ = refresh.notify.notified() => match refresh.take() {
                Some(target) => Tick::Requested(target),
                None => continue,
            },
        };
        if current.load(Ordering::SeqCst) != session.generation {
            break;
        }

        // A full poll replaces the map and reconciles removals; every other
        // poll asks only for what changed since the last one (FR-021, FR-022,
        // contract §4): a periodic tick that is not the 30 s reconcile asks
        // for the recently-active delta (row 2), and only a due tick asks for
        // the full slim reconcile (row 3).
        let (full, ids) = match &tick {
            Tick::Periodic if Instant::now() >= next_full => (true, None),
            Tick::Periodic => list_poll_shape(&PERIODIC_TARGET),
            Tick::Requested(target) => list_poll_shape(target),
        };
        if full {
            next_full = Instant::now() + full_reconcile;
        }

        let fields: Vec<Value> = map::SLIM_FIELDS
            .iter()
            .map(|field| Value::String((*field).to_string()))
            .collect();
        let mut arguments = json!({ "fields": fields });
        if let Some(ids) = ids {
            arguments["ids"] = ids;
        }

        // The free-space request rides along, so a slow one cannot delay the
        // list (FR-038).
        let (list, session_reply) = tokio::join!(
            session.client.request("torrent-get", arguments),
            session.client.session_get(),
        );
        if current.load(Ordering::SeqCst) != session.generation {
            break;
        }

        match list {
            Ok(document) => {
                let rows = map::torrent_rows(&document, clean_names);
                let removed: Vec<TorrentId> = if full {
                    known
                        .keys()
                        .filter(|id| !rows.iter().any(|row| &&row.id == id))
                        .cloned()
                        .collect()
                } else {
                    removed_ids(&document)
                };
                if notifications {
                    notify_completions(&known, &rows);
                }
                if full {
                    known.clear();
                    if let Ok(mut requested) = availability.lock() {
                        requested.clear();
                    }
                    if let Ok(mut requested) = file_counts.lock() {
                        requested.clear();
                    }
                }
                for id in &removed {
                    known.remove(id);
                }
                for row in &rows {
                    known.insert(row.id.clone(), row.clone());
                }

                if lost {
                    lost = false;
                    let _ =
                        events.send(Event::ConnectionStateChanged(ConnectionState::Connected {
                            server_id: session.server_id.clone(),
                            version: session.version.clone(),
                            free_disk_space: None,
                        }));
                }
                let _ = events.send(Event::ListSnapshot(ListSnapshot {
                    generation: session.generation,
                    full,
                    rows,
                    removed,
                    free_disk_space: None,
                    version: session.version.clone(),
                }));
                if let Ok(arguments) = session_reply {
                    if let Some(bytes) = arguments
                        .get("download-dir-free-space")
                        .and_then(Value::as_i64)
                    {
                        if bytes >= 0 {
                            let _ = events.send(Event::FreeSpace(bytes as u64));
                        }
                    }
                }
            }
            Err(error) => {
                // A superseded reply is not a connection problem (FR-014).
                if error.kind == ErrorKind::Cancelled {
                    continue;
                }
                if !lost {
                    lost = true;
                    let _ = events.send(Event::ConnectionStateChanged(ConnectionState::Lost {
                        server_id: session.server_id.clone(),
                        since: now_unix_ms(),
                    }));
                }
                tracing::warn!(
                    target: "rustmission::worker",
                    "refresh failed: {} ({})",
                    error.kind.sentence(),
                    error.detail
                );
            }
        }
    }
}

/// The details poll: one request every 2 s for exactly one hash, carrying only
/// the open view's fields (FR-089, FR-090).
async fn details_loop(
    session: Arc<Session>,
    events: UnboundedSender<Event>,
    current: Arc<AtomicU64>,
    store: SettingsStore,
    interval: Duration,
    id: TorrentId,
    view: DetailsView,
) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let arguments = json!({
            "ids": [id.as_str()],
            "fields": map::details_fields(view),
        });
        let document = match session.client.request("torrent-get", arguments).await {
            Ok(document) => document,
            Err(error) => {
                if current.load(Ordering::SeqCst) != session.generation {
                    return;
                }
                // The panel shows the mapped sentence inline and the loop
                // keeps trying, so a blip heals itself (FR-097).
                let _ = events.send(Event::DetailsFailed {
                    id: id.clone(),
                    message: error.kind.sentence().to_string(),
                });
                continue;
            }
        };
        let Some(torrent) = document
            .get("torrents")
            .and_then(Value::as_array)
            .and_then(|rows| rows.first())
        else {
            // The torrent is gone; the panel falls back to its empty state.
            return;
        };
        let unit = store.latest().ui.speed_unit;
        let payload = map::details_payload(view, torrent, unit);
        if current.load(Ordering::SeqCst) != session.generation {
            return;
        }
        if events
            .send(Event::DetailsPayload {
                id: id.clone(),
                generation: session.generation,
                payload,
            })
            .is_err()
        {
            return;
        }
    }
}

/// Ask the daemon for one torrent's tracker list, so an edit or a removal can
/// address the tracker by the id the daemon knows (FR-096).
async fn lookup_trackers(session: &Session, id: &TorrentId) -> Result<Value, String> {
    let arguments = json!({
        "ids": [id.as_str()],
        "fields": map::TRACKER_LOOKUP_FIELDS,
    });
    let document = session
        .client
        .request("torrent-get", arguments)
        .await
        .map_err(|error| error.kind.sentence().to_string())?;
    document
        .get("torrents")
        .and_then(Value::as_array)
        .and_then(|rows| rows.first())
        .cloned()
        .ok_or_else(|| map::TRACKER_NOT_FOUND.to_string())
}

/// Send one tracker request, returning the message to show when it failed.
async fn run_tracker_request(session: &Session, method: &str, arguments: Value) -> Option<String> {
    match session.client.call(method, arguments).await {
        Ok(reply) if reply.is_success() => None,
        Ok(reply) => {
            // The raw result stays in the log (FR-072).
            tracing::warn!("{method} failed with result {:?}", reply.result);
            Some(ErrorKind::Response.sentence().to_string())
        }
        Err(error) => {
            tracing::warn!(
                "{method} failed: {} ({})",
                error.kind.sentence(),
                error.detail
            );
            Some(error.kind.sentence().to_string())
        }
    }
}

/// Report a tracker command that could not be carried out (FR-096).
fn send_tracker_failure(events: &UnboundedSender<Event>, message: &str) {
    send_notice(events, NoticeKind::Error, INVALID_ACTION_TITLE, message);
}

/// Send one notice from a spawned task, which has no notice counter of its
/// own. The toast host assigns its own stack keys and deduplicates by title
/// and body (FR-058), so the zero is never displayed.
fn send_notice(events: &UnboundedSender<Event>, kind: NoticeKind, title: &str, body: &str) {
    let _ = events.send(Event::Notice(Notice {
        id: 0,
        kind,
        title: title.to_string(),
        body: body.to_string(),
    }));
}

/// The ids a `recently-active` reply says are gone.
/// The availability percents of a reply that asked only for `availability`.
fn availability_values(document: &Value) -> Vec<(TorrentId, Option<f64>)> {
    document
        .get("torrents")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let hash = row.get("hashString").and_then(Value::as_str)?;
                    Some((TorrentId::from(hash), map::availability_of(row)))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The file counts of a reply that asked only for `files`.
fn file_count_values(document: &Value) -> Vec<(TorrentId, Option<u32>)> {
    document
        .get("torrents")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let hash = row.get("hashString").and_then(Value::as_str)?;
                    Some((TorrentId::from(hash), map::file_count(row)))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn removed_ids(document: &Value) -> Vec<TorrentId> {
    document
        .get("removed")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(TorrentId::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Raise one operating-system notification per torrent that just finished
/// (FR-039). A torrent that was already complete, or that is seen for the
/// first time, never notifies.
fn notify_completions(known: &HashMap<TorrentId, TorrentRow>, rows: &[TorrentRow]) {
    for row in rows {
        if !row.is_complete() {
            continue;
        }
        let was_incomplete = known
            .get(&row.id)
            .map(|previous| !previous.is_complete())
            .unwrap_or(false);
        if was_incomplete {
            let _ = crate::platform::notify::notify(COMPLETED_TITLE, &row.display_name);
        }
    }
}

/// The wall clock in unix milliseconds, clamped at zero.
fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// The list poll interval the worker was started with, for the tests.
pub fn refresh_interval(store: &SettingsStore) -> u64 {
    store.latest().refresh_rate_ms
}

/// The refresh target a periodic tick uses (FR-022).
pub const PERIODIC_TARGET: RefreshTarget = RefreshTarget::RecentlyActive;

/// Add one torrent and reduce the whole handshake to an outcome (FR-077 - FR-082).
///
/// An HTTP(S) URL is resolved in this process first so `3xx` redirects to
/// `magnet:?` become native magnet adds and `.torrent` responses travel as
/// base64 `metainfo` without exposing query-string API keys to the daemon.
/// Only when this machine cannot reach or authenticate to the host is the URL
/// offered to the daemon as `filename` (FR-079).
async fn add_outcome(
    client: &RpcClient,
    source: &TorrentSource,
    options: &UploadOptions,
) -> AddOutcome {
    if let TorrentSource::Url(url) = source {
        return add_url_outcome(client, url, options).await;
    }
    let request = map::add_request(source, options);
    send_add(client, &request).await
}

/// Resolve an HTTP(S) URL into a magnet or base64 metainfo, falling back to
/// daemon-side fetching only when this machine cannot reach or authenticate to
/// the host.
async fn add_url_outcome(client: &RpcClient, url: &str, options: &UploadOptions) -> AddOutcome {
    match fetch::fetch_torrent(url).await {
        fetch::FetchOutcome::Torrent(metainfo_base64) => {
            let request = map::add_metainfo_request(&metainfo_base64, options);
            send_add(client, &request).await
        }
        fetch::FetchOutcome::Magnet(magnet) => {
            let request = map::add_request(&TorrentSource::Magnet(magnet), options);
            send_add(client, &request).await
        }
        fetch::FetchOutcome::NotATorrent => AddOutcome::NotATorrent,
        fetch::FetchOutcome::RetryOnDaemon(app_error) => {
            let request = map::add_request(&TorrentSource::Url(url.to_string()), options);
            let outcome = send_add(client, &request).await;
            if let AddOutcome::Failed { message, .. } = &outcome {
                if map::is_fetch_failure(message) {
                    return AddOutcome::Failed {
                        kind: ErrorKind::Response,
                        message: app_error,
                    };
                }
            }
            outcome
        }
        fetch::FetchOutcome::Failed(message) => AddOutcome::Failed {
            kind: ErrorKind::Response,
            message,
        },
    }
}

/// Send one `torrent-add` and, when the options ask for it, the follow-up
/// `torrent-set` on the id the daemon just handed back (FR-079 - FR-081).
async fn send_add(client: &RpcClient, request: &map::AddRequest) -> AddOutcome {
    match client
        .call(&request.method, request.arguments.clone())
        .await
    {
        Ok(reply) => match map::add_step(request, &reply.result, &reply.arguments) {
            // The daemon already has this torrent; the follow-up is skipped and
            // the existing torrent is named for the notice (FR-080).
            map::AddStep::Duplicate => {
                let (name, hash_string) =
                    map::duplicate_torrent(&reply.arguments).unwrap_or_default();
                AddOutcome::Duplicate { name, hash_string }
            }
            map::AddStep::FollowUp(arguments) => {
                if let Err(error) = client.call("torrent-set", arguments).await {
                    // The torrent is already in the session, so a failed
                    // follow-up is logged but not fatal.
                    tracing::warn!(
                        "the add follow-up failed: {} ({})",
                        error.kind.sentence(),
                        error.detail
                    );
                }
                AddOutcome::Added
            }
            map::AddStep::Done => AddOutcome::Added,
            // The options were asked for but the id needed to apply them never
            // arrived (FR-081).
            map::AddStep::MissingId => AddOutcome::MissingId,
            map::AddStep::Failed => {
                tracing::warn!("torrent-add failed with result {:?}", reply.result);
                AddOutcome::Failed {
                    kind: ErrorKind::Response,
                    message: reply.result,
                }
            }
        },
        Err(error) => {
            tracing::warn!(
                "torrent-add failed: {} ({})",
                error.kind.sentence(),
                error.detail
            );
            AddOutcome::Failed {
                kind: error.kind,
                message: String::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::secrets::MemorySecretStore;
    use crate::persist::settings::Settings;

    /// The guard lives in a process static; the first claim is granted because
    /// the empty static is older than a day, and an immediate second is not.
    #[test]
    fn the_automatic_update_check_is_claimed_once() {
        assert!(claim_automatic_update_check());
        assert!(!claim_automatic_update_check());
    }

    /// A settings path under the temporary directory; the worker never writes
    /// it, so nothing has to exist or be cleaned up.
    fn worker_settings_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!("rustmission-session-{name}-{}", std::process::id()))
            .join("settings.json")
    }

    /// A worker whose keychain is a fake, so the command path is driven
    /// without the real keychain.
    fn worker_with_secrets(name: &str, secrets: Box<dyn SecretStore>) -> Worker {
        let store = SettingsStore::new(worker_settings_path(name), Settings::default());
        let (events, _event_rx) = unbounded_channel();
        let mut worker = Worker::new(
            store,
            events,
            tokio::runtime::Handle::current(),
            PollTiming::default(),
        );
        worker.secrets = secrets;
        worker
    }

    /// Removing a profile sends `ForgetStoredPassword`; the worker deletes the
    /// keychain entry, which the interface may no longer touch itself (FR-011).
    #[tokio::test]
    async fn forgetting_a_password_deletes_the_worker_keychain_entry() {
        let secrets = MemorySecretStore::default();
        let account = secrets::account("server-x");
        secrets.set(&account, "hunter2").expect("set");
        let mut worker = worker_with_secrets("forget", Box::new(secrets.clone()));

        worker
            .handle(Command::ForgetStoredPassword {
                server_id: "server-x".to_string(),
            })
            .await;
        assert_eq!(secrets.get(&account), None, "the entry is deleted");
    }

    /// A keychain whose deletion always fails, counting the attempts.
    struct RefusingSecrets {
        deletions: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl SecretStore for RefusingSecrets {
        fn get(&self, _account: &str) -> Option<String> {
            None
        }

        fn set(&self, _account: &str, _secret: &str) -> Result<(), String> {
            Err("the keychain is unavailable".to_string())
        }

        fn delete(&self, _account: &str) -> Result<(), String> {
            self.deletions.fetch_add(1, Ordering::SeqCst);
            Err("the keychain is unavailable".to_string())
        }
    }

    /// A removal must still succeed when the keychain is unavailable: the
    /// worker attempts the deletion once and swallows the failure with a
    /// warning instead of surfacing it (FR-011).
    #[tokio::test]
    async fn forgetting_a_password_survives_an_unavailable_keychain() {
        let deletions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut worker = worker_with_secrets(
            "refusing",
            Box::new(RefusingSecrets {
                deletions: Arc::clone(&deletions),
            }),
        );

        worker
            .handle(Command::ForgetStoredPassword {
                server_id: "server-y".to_string(),
            })
            .await;
        assert_eq!(deletions.load(Ordering::SeqCst), 1, "the deletion is tried");
    }
}
