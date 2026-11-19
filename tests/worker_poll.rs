//! The worker's poll cadence, driven through the real command and poll loops
//! (FR-021, FR-022, FR-023, FR-028, FR-089), and the `auto_remove_torrents`
//! success path (FR-082).
//!
//! `session::start_in_with_timing` hands the worker this test's runtime and
//! shrinks its poll periods, so every test observes the real loops in well
//! under a second. The loop always runs in real time: a paused clock would
//! suspend `reqwest`'s own connect and request timeouts and stall the first
//! RPC before it ever reached wiremock. Every assertion counts the requests the
//! daemon actually received; a cadence test that cannot distinguish three ticks
//! from one catch-up is not a test.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use dioxus::core::VNode;
use rustmission::app::apply_event;
use rustmission::persist::settings::{ServerProfile, Settings, SettingsStore};
use rustmission::state::AppState;
use rustmission::transmission::map::details_fields;
use rustmission::transmission::session::{self, CommandSender, EventStream, PollTiming};
use rustmission::transmission::types::{
    ActionResult, AddOutcome, Command, DetailsPayload, DetailsView, Event, ListSnapshot,
    TorrentAction, TorrentId, TorrentSource, UploadOptions,
};
use serde_json::{json, Value};
use tempfile::TempDir;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// Every await in these tests is bounded: a test that hangs is not a test.
const GUARD: Duration = Duration::from_secs(5);

/// The same recorded single-file torrent `tests/rpc_client.rs` uploads; the
/// mocked daemon never decodes it, but it must be the bytes the app would
/// base64-encode.
const TORRENT: &[u8] = b"d8:announce13:http://t.co/a4:infod6:lengthi1024e4:name4:testee";

fn settings_with(refresh_rate_ms: u64) -> Settings {
    Settings {
        refresh_rate_ms,
        automatic_updates: false,
        ..Settings::default()
    }
}

fn auto_remove_settings(on: bool) -> Settings {
    Settings {
        refresh_rate_ms: 1000,
        automatic_updates: false,
        auto_remove_torrents: on,
        ..Settings::default()
    }
}

fn profile_for(server: &MockServer) -> ServerProfile {
    let uri = server.uri();
    let authority = uri.strip_prefix("http://").unwrap_or(&uri);
    let (host, port) = authority.rsplit_once(':').expect("host:port");
    ServerProfile {
        host: host.to_string(),
        port: port.parse().expect("the mock port is a number"),
        protocol: "http".to_string(),
        path: "/transmission/rpc".to_string(),
        ..ServerProfile::default()
    }
}

/// The reply every non-`torrent-add` request gets: a version for the connect
/// and an empty list for the polls.
fn session_reply() -> Value {
    let mut reply = common::fixture("session-get.json");
    reply["arguments"]["torrents"] = json!([]);
    reply
}

/// The details payload for the one hash the details poll names. The loop stops
/// when the reply carries no torrent, so every details request must find this.
fn details_reply(arguments: &Value) -> Value {
    let id = arguments["ids"][0].as_str().unwrap_or_default();
    json!({
        "result": "success",
        "arguments": {
            "torrents": [{
                "id": 1,
                "hashString": id,
                "name": "Sample",
                "totalSize": 1024,
                "percentDone": 1.0,
                "status": 6,
                "rateDownload": 0,
                "rateUpload": 0,
                "uploadRatio": 0.0,
                "files": [],
                "peers": [],
                "trackers": []
            }]
        }
    })
}

/// One daemon for every RPC method the worker uses.
///
/// `delay_first_torrent_get` stalls exactly one list request, which is how the
/// missed-tick test builds a backlog without slowing the rest of the run.
#[derive(Clone)]
struct Daemon {
    add_reply: Value,
    slow_first_torrent_get_ms: Arc<AtomicU64>,
}

impl Daemon {
    fn new(add_reply: Value) -> Self {
        Self {
            add_reply,
            slow_first_torrent_get_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    fn delay_first_torrent_get(self, millis: u64) -> Self {
        self.slow_first_torrent_get_ms
            .store(millis, Ordering::SeqCst);
        self
    }
}

impl Respond for Daemon {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&request.body).expect("the RPC body is JSON");
        let arguments = &body["arguments"];
        let method = body["method"].as_str().unwrap_or_default();
        let reply = match method {
            "torrent-add" => self.add_reply.clone(),
            // A request that names ids in an array is the details poll (the
            // RecentlyActive target names a string, a full poll names none).
            "torrent-get" if arguments["ids"].is_array() => details_reply(arguments),
            _ => session_reply(),
        };
        let delay = self.slow_first_torrent_get_ms.swap(0, Ordering::SeqCst);
        let template = ResponseTemplate::new(200).set_body_json(reply);
        if method == "torrent-get" && delay > 0 {
            template.set_delay(Duration::from_millis(delay))
        } else {
            template
        }
    }
}

async fn mount_daemon(server: &MockServer, daemon: Daemon) {
    Mock::given(method("POST"))
        .respond_with(daemon)
        .mount(server)
        .await;
}

/// Start a worker on the caller's runtime with the given poll periods, connect
/// it, and wait for the connect poll's full snapshot. The `TempDir` keeps the
/// settings file alive for the test.
async fn connect_worker(
    server: &MockServer,
    settings: Settings,
    timing: PollTiming,
) -> (TempDir, CommandSender, EventStream) {
    let dir = tempfile::tempdir().expect("temp dir for the settings file");
    let store = SettingsStore::new(dir.path().join("settings.json"), settings);
    let (commands, mut events) =
        session::start_in_with_timing(tokio::runtime::Handle::current(), store, timing);
    assert!(
        commands.send(Command::Connect {
            server: profile_for(server),
            password: None,
        }),
        "the worker must accept the connect command"
    );
    let first = next_snapshot(&mut events).await;
    assert!(first.full, "the connect poll is a full one");
    (dir, commands, events)
}

async fn next_snapshot(events: &mut EventStream) -> ListSnapshot {
    loop {
        let event = tokio::time::timeout(GUARD, events.recv())
            .await
            .expect("a list snapshot must arrive within the guard")
            .expect("the worker must stay alive");
        if let Event::ListSnapshot(snapshot) = event {
            return snapshot;
        }
    }
}

async fn next_payload(events: &mut EventStream) -> DetailsPayload {
    loop {
        let event = tokio::time::timeout(GUARD, events.recv())
            .await
            .expect("a details payload must arrive within the guard")
            .expect("the worker must stay alive");
        if let Event::DetailsPayload { payload, .. } = event {
            return payload;
        }
    }
}

async fn next_action(events: &mut EventStream) -> ActionResult {
    loop {
        let event = tokio::time::timeout(GUARD, events.recv())
            .await
            .expect("an action outcome must arrive within the guard")
            .expect("the worker must stay alive");
        if let Event::ActionFinished { outcome, .. } = event {
            return outcome;
        }
    }
}

async fn received_bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .expect("the mock records requests")
        .iter()
        .map(|request| serde_json::from_slice(&request.body).expect("every request body is JSON"))
        .collect()
}

fn requests_for<'a>(bodies: &'a [Value], wanted: &str) -> Vec<&'a Value> {
    bodies
        .iter()
        .filter(|body| body["method"].as_str() == Some(wanted))
        .collect()
}

fn list_ids(body: &Value) -> Option<&Value> {
    body["arguments"].get("ids")
}

fn is_details_poll(body: &Value) -> bool {
    list_ids(body).is_some_and(Value::is_array)
}

#[tokio::test]
async fn the_connect_poll_is_full_then_recently_active_with_a_thirty_second_reconcile() {
    let server = MockServer::start().await;
    mount_daemon(
        &server,
        Daemon::new(common::fixture("torrent-add-added.json")),
    )
    .await;
    // The production cadence is a 30 s reconcile; an 800 ms one observes the
    // same branch in the real loop without an 800 ms-long assertion handicap.
    let timing = PollTiming {
        full_reconcile: Duration::from_millis(800),
        ..PollTiming::default()
    };
    let (_dir, _commands, mut events) = connect_worker(&server, settings_with(20), timing).await;
    let connected_at = Instant::now();

    let mut deltas: Vec<ListSnapshot> = Vec::new();
    let reconcile;
    loop {
        let snapshot = next_snapshot(&mut events).await;
        if snapshot.full {
            reconcile = snapshot;
            break;
        }
        deltas.push(snapshot);
    }
    let reconcile_at = connected_at.elapsed();

    assert!(
        deltas.len() >= 2,
        "the interval must produce recently-active deltas before the reconcile, saw {}",
        deltas.len()
    );
    assert!(
        reconcile_at >= Duration::from_millis(600),
        "the full reconcile waits for its deadline, not the next tick ({reconcile_at:?})"
    );

    let bodies = received_bodies(&server).await;
    let polls = requests_for(&bodies, "torrent-get");
    assert_eq!(
        polls.len(),
        deltas.len() + 2,
        "one connect poll, one request per delta, one reconcile"
    );
    assert!(
        list_ids(polls[0]).is_none(),
        "the connect poll carries no ids: {polls:?}"
    );
    for poll in &polls[1..=deltas.len()] {
        assert_eq!(
            list_ids(poll),
            Some(&json!("recently-active")),
            "every delta asks for the recently-active slice: {poll}"
        );
    }
    assert!(
        list_ids(polls[deltas.len() + 1]).is_none(),
        "the reconcile carries no ids: {polls:?}"
    );
    assert!(reconcile.rows.is_empty());
}

#[tokio::test]
async fn missed_ticks_produce_one_catch_up_request_not_one_per_missed_tick() {
    let server = MockServer::start().await;
    mount_daemon(
        &server,
        Daemon::new(common::fixture("torrent-add-added.json")).delay_first_torrent_get(400),
    )
    .await;
    // The connect poll stalls for ten intervals; the delay behaviour answers
    // that with one catch-up, while a burst would replay all ten at once.
    let timing = PollTiming {
        full_reconcile: Duration::from_secs(60),
        ..PollTiming::default()
    };
    let (_dir, _commands, mut events) = connect_worker(&server, settings_with(40), timing).await;

    // Watch the next 200 ms: a burst replays the ten missed ticks immediately,
    // a delayed loop only resumes its normal cadence.
    let window = Instant::now();
    let mut snapshots = 0;
    loop {
        let remaining = Duration::from_millis(200).saturating_sub(window.elapsed());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, next_snapshot(&mut events)).await {
            Ok(_) => snapshots += 1,
            Err(_) => break,
        }
    }

    let polls = requests_for(&received_bodies(&server).await, "torrent-get").len();
    assert!(
        snapshots >= 2,
        "the poll loop must keep running after the stall"
    );
    assert!(
        polls <= 9,
        "ten missed intervals must not replay ten requests: saw {polls}"
    );
}

#[tokio::test]
async fn a_torrent_action_refreshes_its_ids_before_the_next_tick() {
    let server = MockServer::start().await;
    mount_daemon(
        &server,
        Daemon::new(common::fixture("torrent-add-added.json")),
    )
    .await;
    // A minute-long interval means nothing but the action can trigger the next
    // poll inside this test.
    let timing = PollTiming {
        full_reconcile: Duration::from_secs(60),
        ..PollTiming::default()
    };
    let (_dir, commands, mut events) = connect_worker(&server, settings_with(60_000), timing).await;
    let id = TorrentId::new("6741de1907574b65ba0755f5e44fe875472b290b");

    assert!(
        commands.send(Command::TorrentAction {
            action: TorrentAction::Stop,
            ids: vec![id.clone()],
        }),
        "the worker must accept the action command"
    );
    assert_eq!(
        next_action(&mut events).await,
        ActionResult::Ok,
        "the mocked daemon accepts the stop"
    );

    let snapshot = next_snapshot(&mut events).await;
    assert!(!snapshot.full, "the action refresh is a delta");

    let bodies = received_bodies(&server).await;
    let polls = requests_for(&bodies, "torrent-get");
    assert_eq!(
        polls.len(),
        2,
        "the connect poll plus the action's targeted refresh"
    );
    assert_eq!(
        list_ids(polls[1]),
        Some(&json!([id.as_str()])),
        "the refresh asks for exactly the torrent the action touched"
    );
    assert_eq!(
        requests_for(&bodies, "torrent-stop").len(),
        1,
        "the action itself was sent once"
    );
}

#[tokio::test]
async fn the_details_poll_targets_only_the_open_hash_and_stops_on_close() {
    let server = MockServer::start().await;
    mount_daemon(
        &server,
        Daemon::new(common::fixture("torrent-add-added.json")),
    )
    .await;
    // A minute-long list interval keeps the base poll out of the way; the
    // details period is the only cadence this test observes.
    let timing = PollTiming {
        full_reconcile: Duration::from_secs(60),
        details_interval: Duration::from_millis(50),
    };
    let (_dir, commands, mut events) = connect_worker(&server, settings_with(60_000), timing).await;
    let id = TorrentId::new("6741de1907574b65ba0755f5e44fe875472b290b");

    assert!(
        commands.send(Command::DetailsOpen {
            id: id.clone(),
            view: DetailsView::Info,
        }),
        "the worker must accept the details command"
    );
    let first = next_payload(&mut events).await;
    assert!(
        matches!(first, DetailsPayload::Info(_)),
        "the first payload is the requested Info view"
    );

    let bodies = received_bodies(&server).await;
    let details: Vec<&Value> = requests_for(&bodies, "torrent-get")
        .into_iter()
        .filter(|body| is_details_poll(body))
        .collect();
    assert_eq!(details.len(), 1, "opening the panel polls once immediately");
    assert_eq!(
        list_ids(details[0]),
        Some(&json!([id.as_str()])),
        "the details poll names only the open hash"
    );
    assert_eq!(
        details[0]["arguments"]["fields"],
        json!(details_fields(DetailsView::Info)),
        "the Info view asks for its own field set"
    );

    // The dedicated interval is independent of the list rate.
    let second = next_payload(&mut events).await;
    assert!(matches!(second, DetailsPayload::Info(_)));
    let details = requests_for(&received_bodies(&server).await, "torrent-get")
        .into_iter()
        .filter(|body| is_details_poll(body))
        .count();
    assert_eq!(details, 2, "the second details tick polled once");

    // Switching the view re-subscribes the same hash immediately, with the new
    // view's fields; it does not wait for the next tick.
    assert!(commands.send(Command::DetailsViewChanged {
        view: DetailsView::Files,
    }));
    let switched = next_payload(&mut events).await;
    assert!(
        matches!(switched, DetailsPayload::Files(_)),
        "the switched view answers with the Files payload"
    );
    let bodies = received_bodies(&server).await;
    let details: Vec<&Value> = requests_for(&bodies, "torrent-get")
        .into_iter()
        .filter(|body| is_details_poll(body))
        .collect();
    assert_eq!(details.len(), 3, "the view switch polls at once");
    assert_eq!(
        list_ids(details[2]),
        Some(&json!([id.as_str()])),
        "the switch keeps the same hash"
    );
    assert_eq!(
        details[2]["arguments"]["fields"],
        json!(details_fields(DetailsView::Files)),
        "the Files view asks for its own field set"
    );

    // Closing stops the subscription: further intervals produce neither a
    // request nor a payload.
    assert!(commands.send(Command::DetailsClose));
    let quiet = tokio::time::timeout(Duration::from_millis(300), next_payload(&mut events)).await;
    assert!(
        quiet.is_err(),
        "a closed panel must not poll again: {quiet:?}"
    );
    let details = requests_for(&received_bodies(&server).await, "torrent-get")
        .into_iter()
        .filter(|body| is_details_poll(body))
        .count();
    assert_eq!(details, 3, "closing the panel stops its poll");
}

/// What one auto-remove scenario observed.
struct AddScenario {
    outcome: AddOutcome,
    source_path: Option<PathBuf>,
    path: PathBuf,
    deleted: bool,
    bodies: Vec<Value>,
}

/// Upload one local `.torrent` through the real worker, drive every event into
/// the real `apply_event` (which owns the `auto_remove_torrents` deletion), and
/// report whether the source file survived.
async fn auto_remove_scenario(
    state: AppState,
    settings: Settings,
    add_reply: Value,
) -> AddScenario {
    let dir = tempfile::tempdir().expect("temp dir for the source torrent");
    let path = dir.path().join("source.torrent");
    std::fs::write(&path, TORRENT).expect("the source torrent can be written");

    let server = MockServer::start().await;
    mount_daemon(&server, Daemon::new(add_reply)).await;
    let store = SettingsStore::new(dir.path().join("settings.json"), settings);
    let (commands, mut events) = session::start_in(tokio::runtime::Handle::current(), store);
    assert!(
        commands.send(Command::Connect {
            server: profile_for(&server),
            password: None,
        }),
        "the worker must accept the connect command"
    );

    // Wait for the connect poll before adding, so the worker holds a session.
    let _first = next_snapshot(&mut events).await;

    let metainfo_base64 = base64::engine::general_purpose::STANDARD.encode(TORRENT);
    assert!(
        commands.send(Command::AddTorrent {
            source: TorrentSource::File {
                path: path.clone(),
                metainfo_base64,
            },
            options: UploadOptions::default(),
        }),
        "the worker must accept the add command"
    );

    let mut outcome = None;
    let mut source_path = None;
    loop {
        let event = tokio::time::timeout(GUARD, events.recv())
            .await
            .expect("the add must finish within the guard")
            .expect("the worker must stay alive");
        if let Event::AddFinished {
            outcome: finished,
            source_path: candidate,
        } = &event
        {
            outcome = Some(finished.clone());
            source_path = candidate.clone();
        }
        apply_event(state, event);
        if outcome.is_some() {
            break;
        }
    }

    AddScenario {
        outcome: outcome.expect("the add reported an outcome"),
        source_path,
        deleted: !path.exists(),
        path,
        bodies: received_bodies(&server).await,
    }
}

/// F4: `auto_remove_torrents` deletes the source `.torrent` after a successful
/// file upload and leaves it after a failure (FR-082).
///
/// The removal happens in `src/app.rs`'s `Event::AddFinished` branch, not in
/// the worker: a torrent-remove RPC is only ever sent for an explicit
/// `TorrentAction::Remove`, so the removal is asserted through the real event
/// handler and the real filesystem. `AppState` needs a Dioxus owner scope, so
/// the scenarios run inside a headless `VirtualDom`.
#[test]
fn auto_remove_deletes_the_source_torrent_only_after_a_successful_add() {
    fn root() -> dioxus::prelude::Element {
        // Signals attach to this scope, so every state is built before the
        // runtime starts.
        let removed_state = AppState::new(auto_remove_settings(true));
        let kept_state = AppState::new(auto_remove_settings(false));
        let failed_state = AppState::new(auto_remove_settings(true));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the test runtime can be built");
        runtime.block_on(async move {
            let added = common::fixture("torrent-add-added.json");
            assert_eq!(
                added["arguments"]["torrent-added"]["id"],
                json!(472),
                "the recorded reply carries the id the app needs to reach the delete branch"
            );

            // Success with auto-remove on: the file goes and no torrent-remove
            // is invented (the daemon already owns the torrent).
            let removed =
                auto_remove_scenario(removed_state, auto_remove_settings(true), added.clone())
                    .await;
            assert_eq!(removed.outcome, AddOutcome::Added);
            assert_eq!(
                removed.source_path.as_deref(),
                Some(removed.path.as_path()),
                "a success names the local file as the deletion candidate"
            );
            assert!(
                removed.deleted,
                "a successful add deletes the source .torrent"
            );
            let adds = requests_for(&removed.bodies, "torrent-add");
            assert_eq!(adds.len(), 1, "the add is one request");
            assert!(
                adds[0]["arguments"].get("metainfo").is_some(),
                "a file add carries metainfo: {adds:?}"
            );
            assert!(
                adds[0]["arguments"].get("filename").is_none(),
                "a file add does not also send a filename: {adds:?}"
            );
            assert!(
                requests_for(&removed.bodies, "torrent-remove").is_empty(),
                "auto-remove is a local file deletion, not a torrent-remove"
            );

            // Success with auto-remove off: the file stays.
            let kept = auto_remove_scenario(kept_state, auto_remove_settings(false), added).await;
            assert_eq!(kept.outcome, AddOutcome::Added);
            assert_eq!(
                kept.source_path.as_deref(),
                Some(kept.path.as_path()),
                "the worker still names the file; the setting decides its fate"
            );
            assert!(
                !kept.deleted,
                "auto_remove_torrents off leaves the source .torrent alone"
            );
            assert!(
                requests_for(&kept.bodies, "torrent-remove").is_empty(),
                "auto-remove off never sends torrent-remove"
            );

            // Failure with auto-remove on: the file stays even though the
            // setting is on, and the add's source_path is withheld.
            let mut refused = common::fixture("torrent-add-url-failure.json");
            refused["result"] = json!("torrent-add refused");
            let failed =
                auto_remove_scenario(failed_state, auto_remove_settings(true), refused).await;
            assert!(
                matches!(failed.outcome, AddOutcome::Failed { .. }),
                "the daemon's refusal is a failure: {:?}",
                failed.outcome
            );
            assert_eq!(
                failed.source_path, None,
                "a failure carries no deletion candidate"
            );
            assert!(
                !failed.deleted,
                "a failed add never deletes the source .torrent"
            );
            assert!(
                requests_for(&failed.bodies, "torrent-remove").is_empty(),
                "a failed add never sends torrent-remove"
            );
        });
        VNode::empty()
    }

    let mut dom = dioxus::core::VirtualDom::new(root);
    dom.rebuild_in_place();
}
