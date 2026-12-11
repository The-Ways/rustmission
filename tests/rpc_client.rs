//! RPC transport behaviour: URL building, the 409 CSRF handshake, the strict
//! success rule, and every documented error mapping (FR-002 - FR-006, FR-019).
//!
//! A body that claims to be "what Transmission sends" is built from a recorded
//! reply in `tests/fixtures/` (see `PROVENANCE.md`), parsed and adjusted rather
//! than retyped.

mod common;

use std::time::Duration;

use rustmission::persist::settings::{split_server_url, ServerProfile, Settings, SettingsStore};
use rustmission::state::add_notice;
use rustmission::transmission::client::{RpcClient, MISSING_VERSION, SESSION_HEADER};
use rustmission::transmission::error::ErrorKind;
use rustmission::transmission::map::{
    action_request, add_request, add_step, added_torrent_id, details_fields, is_duplicate,
    tracker_add_request, tracker_edit_request, AddStep, FILES_FIELDS, INFO_EXTRA_FIELDS,
    PEERS_FIELDS, SLIM_FIELDS, TRACKERS_FIELDS, TRACKER_LOOKUP_FIELDS, TRACKER_NOT_FOUND,
};
use rustmission::transmission::session::{self, CommandSender, EventStream};
use rustmission::transmission::types::{
    AddOutcome, Command, DetailsView, Event, ListSnapshot, NoticeKind, RefreshTarget,
    TorrentAction, TorrentId, TorrentSource, UploadOptions,
};
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn profile_for(server: &MockServer) -> ServerProfile {
    let url = url::Url::parse(&server.uri()).expect("mock url");
    ServerProfile {
        host: url.host_str().expect("host").to_string(),
        port: url.port().expect("port"),
        protocol: "http".to_string(),
        path: "/transmission/rpc".to_string(),
        ..ServerProfile::default()
    }
}

fn success_body(result: &str) -> serde_json::Value {
    // The daemon's action acknowledgement is `{"result":..,"arguments":{}}`; the
    // recorded unfetchable-URL reply has the same empty arguments, so only the
    // result string is adjusted.
    let mut reply = common::fixture("torrent-add-url-failure.json");
    reply["result"] = json!(result);
    reply
}

#[test]
fn a_pasted_url_fills_protocol_host_port_and_path() {
    let parts = split_server_url("https://nas.local:9091/transmission/rpc").expect("parsed");
    assert_eq!(parts.protocol, "https");
    assert_eq!(parts.host, "nas.local");
    assert_eq!(parts.port, 9091);
    assert_eq!(parts.path, "/transmission/rpc");

    // No port and no path still produce the documented defaults.
    let parts = split_server_url("http://127.0.0.1").expect("parsed");
    assert_eq!(parts.protocol, "http");
    assert_eq!(parts.host, "127.0.0.1");
    assert_eq!(parts.port, 9091);
    assert_eq!(parts.path, "/transmission/rpc");

    // A bracketed IPv6 host keeps its address without the brackets.
    let parts = split_server_url("http://[::1]:8080/rpc").expect("parsed");
    assert_eq!(parts.host, "::1");
    assert_eq!(parts.port, 8080);
    assert_eq!(parts.path, "/rpc");

    assert!(split_server_url("nas.local:9091").is_none());
}

#[test]
fn the_endpoint_brackets_ipv6_and_collapses_duplicate_slashes() {
    let profile = ServerProfile {
        protocol: "https".to_string(),
        host: "::1".to_string(),
        port: 9091,
        path: "//transmission//rpc".to_string(),
        ..ServerProfile::default()
    };
    assert_eq!(profile.endpoint(), "https://[::1]:9091/transmission/rpc");

    let profile = ServerProfile {
        host: "nas.local".to_string(),
        path: "   ".to_string(),
        ..ServerProfile::default()
    };
    assert_eq!(profile.endpoint(), "http://nas.local:9091/transmission/rpc");

    let profile = ServerProfile {
        host: "nas.local".to_string(),
        path: "transmission/rpc".to_string(),
        ..ServerProfile::default()
    };
    assert_eq!(profile.endpoint(), "http://nas.local:9091/transmission/rpc");
}

#[tokio::test]
async fn a_409_challenge_is_answered_once_with_the_identical_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transmission/rpc"))
        .respond_with(ResponseTemplate::new(409).insert_header(SESSION_HEADER, "abc123"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/transmission/rpc"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::fixture("session-get.json")))
        .mount(&server)
        .await;

    let expected_version = common::fixture("session-get.json")["arguments"]["version"]
        .as_str()
        .expect("the recorded session-get carries a version")
        .to_string();
    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let info = client.connect().await.expect("connect");
    assert_eq!(info.version, expected_version);

    let requests = server.received_requests().await.expect("requests");
    assert_eq!(requests.len(), 2, "exactly one retry");
    assert_eq!(
        requests[0].body, requests[1].body,
        "the retry repeats the identical body"
    );
    assert_eq!(
        requests[1]
            .headers
            .get(SESSION_HEADER)
            .and_then(|value| value.to_str().ok()),
        Some("abc123")
    );
    assert!(
        requests[0].headers.get(SESSION_HEADER).is_none(),
        "the first attempt carries no session id"
    );
}

#[tokio::test]
async fn a_second_409_is_an_error_and_not_a_third_attempt() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(409).insert_header(SESSION_HEADER, "abc123"))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Response);
    assert_eq!(server.received_requests().await.expect("requests").len(), 2);
}

#[tokio::test]
async fn unauthorized_maps_to_authentication() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), Some("wrong")).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Authentication);
    assert_eq!(error.kind.sentence(), "Incorrect username or password.");
}

#[tokio::test]
async fn only_the_success_result_is_success() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        // A recorded, real non-success result: the daemon's own refusal string.
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-refused.json")),
        )
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Response);
}

#[tokio::test]
async fn a_duplicate_torrent_result_stays_visible_to_the_caller() {
    // The legacy daemon answered with a bare non-success result and no object.
    // That shape is a permutation of the recorded duplicate reply: the same
    // success envelope with the result string rewritten and the object moved
    // out. The transport must keep it visible rather than flatten it to success.
    let mut legacy = common::fixture("torrent-add-duplicate.json");
    legacy["result"] = json!("torrent-duplicate");
    legacy["arguments"] = json!({});

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(legacy))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let reply = client
        .call(
            "torrent-add",
            json!({ "filename": "magnet:?xt=urn:btih:abc" }),
        )
        .await
        .expect("transport");
    assert_eq!(reply.result, "torrent-duplicate");
    assert!(!reply.is_success());
    assert!(is_duplicate(&reply.result, &reply.arguments));
}

#[tokio::test]
async fn a_missing_version_is_reported() {
    // The recorded session-get with its version removed: a success reply that
    // still cannot prove which daemon answered.
    let mut without_version = common::fixture("session-get.json");
    without_version["arguments"]
        .as_object_mut()
        .expect("arguments object")
        .remove("version");

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(without_version))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.connect().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Response);
    assert_eq!(error.detail, MISSING_VERSION);
}

#[tokio::test]
async fn a_server_error_maps_to_server() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Server);
}

#[tokio::test]
async fn a_malformed_reply_maps_to_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_string("this is not json"))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Response);
}

#[tokio::test]
async fn a_reply_without_a_result_field_maps_to_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "arguments": {} })))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Response);
}

#[tokio::test]
async fn a_closed_port_maps_to_unreachable() {
    let profile = ServerProfile {
        host: "127.0.0.1".to_string(),
        port: 1,
        ..ServerProfile::default()
    };
    let client = RpcClient::new(&profile, None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Unreachable);
}

#[tokio::test]
async fn a_slow_daemon_maps_to_timeout() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(600))
                .set_body_json(success_body("success")),
        )
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let error = client
        .call_with_timeout("session-get", json!({}), Duration::from_millis(80))
        .await
        .expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Timeout);
}

#[tokio::test]
async fn an_unusable_host_maps_to_address() {
    let profile = ServerProfile {
        host: "not a host".to_string(),
        port: 9091,
        ..ServerProfile::default()
    };
    let client = RpcClient::new(&profile, None).expect("client");
    let error = client.session_get().await.expect_err("must fail");
    assert_eq!(error.kind, ErrorKind::Address);
}

#[tokio::test]
async fn credentials_are_sent_as_http_basic() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(common::fixture("session-get.json")))
        .mount(&server)
        .await;

    let mut profile = profile_for(&server);
    profile.username = "admin".to_string();
    let client = RpcClient::new(&profile, Some("hunter2")).expect("client");
    client.connect().await.expect("connect");

    let requests = server.received_requests().await.expect("requests");
    let authorization = requests[0]
        .headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    // base64("admin:hunter2")
    assert_eq!(authorization, "Basic YWRtaW46aHVudGVyMg==");
}

#[tokio::test]
async fn the_connect_timeout_is_shorter_than_the_request_timeout() {
    assert_eq!(
        rustmission::transmission::client::CONNECT_TIMEOUT,
        Duration::from_secs(10)
    );
    assert_eq!(
        rustmission::transmission::client::REQUEST_TIMEOUT,
        Duration::from_secs(30)
    );
}
// ---------------------------------------------------------------------------
// Action bodies (T047, FR-063 - FR-066, FR-093)
// ---------------------------------------------------------------------------

fn ids() -> Vec<TorrentId> {
    vec![TorrentId::from("aaa"), TorrentId::from("bbb")]
}

#[test]
fn simple_actions_use_the_documented_method_and_carry_the_ids() {
    let cases = [
        (TorrentAction::Start, "torrent-start"),
        (TorrentAction::Stop, "torrent-stop"),
        (TorrentAction::Verify, "torrent-verify"),
        (TorrentAction::QueueUp, "queue-move-up"),
        (TorrentAction::QueueDown, "queue-move-down"),
    ];
    for (action, method) in cases {
        let (sent, arguments) = action_request(&action, &ids());
        assert_eq!(sent, method);
        assert_eq!(arguments, json!({ "ids": ["aaa", "bbb"] }));
    }
}

#[test]
fn pause_all_and_resume_all_omit_the_ids() {
    let (method, arguments) = action_request(&TorrentAction::Stop, &[]);
    assert_eq!(method, "torrent-stop");
    assert_eq!(arguments, json!({}));

    let (method, arguments) = action_request(&TorrentAction::Start, &[]);
    assert_eq!(method, "torrent-start");
    assert_eq!(arguments, json!({}));
}

#[test]
fn removing_alone_never_asks_for_the_local_data() {
    let (method, arguments) = action_request(&TorrentAction::Remove, &ids());
    assert_eq!(method, "torrent-remove");
    assert_eq!(arguments, json!({ "ids": ["aaa", "bbb"] }));
    assert!(arguments.get("delete-local-data").is_none());

    let (method, arguments) = action_request(&TorrentAction::RemoveWithData, &ids());
    assert_eq!(method, "torrent-remove");
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "delete-local-data": true })
    );
}

#[test]
fn setting_a_location_moves_the_data() {
    let (method, arguments) = action_request(
        &TorrentAction::SetLocation {
            location: "/data/tv".to_string(),
        },
        &ids(),
    );
    assert_eq!(method, "torrent-set-location");
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "location": "/data/tv", "move": true })
    );
}

#[test]
fn a_label_is_a_one_element_list_and_clearing_sends_an_empty_one() {
    let (method, arguments) = action_request(
        &TorrentAction::SetLabel {
            label: Some("linux".to_string()),
        },
        &ids(),
    );
    assert_eq!(method, "torrent-set");
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "labels": ["linux"] })
    );

    let (_, arguments) = action_request(&TorrentAction::SetLabel { label: None }, &ids());
    assert_eq!(arguments, json!({ "ids": ["aaa", "bbb"], "labels": [] }));
}

#[test]
fn speed_limits_follow_the_limited_rules_and_blanks_stay_untouched() {
    let (method, arguments) = action_request(
        &TorrentAction::SetSpeedLimits {
            download_kbps: Some(100),
            upload_kbps: Some(50),
        },
        &ids(),
    );
    assert_eq!(method, "torrent-set");
    assert_eq!(
        arguments,
        json!({
            "ids": ["aaa", "bbb"],
            "downloadLimit": 100,
            "downloadLimited": true,
            "uploadLimit": 50,
            "uploadLimited": true,
        })
    );

    // Zero clears the direction; a blank field leaves it alone (FR-065).
    let (_, arguments) = action_request(
        &TorrentAction::SetSpeedLimits {
            download_kbps: Some(0),
            upload_kbps: None,
        },
        &ids(),
    );
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "downloadLimit": 0, "downloadLimited": false })
    );
}

#[test]
fn a_ratio_limit_turns_the_mode_on() {
    let (method, arguments) = action_request(&TorrentAction::SetRatio { limit: 2.5 }, &ids());
    assert_eq!(method, "torrent-set");
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "seedRatioMode": 1, "seedRatioLimit": 2.5 })
    );
}

#[test]
fn file_priorities_split_wanted_from_unwanted() {
    let (method, arguments) = action_request(
        &TorrentAction::SetFilePriorities {
            wanted: vec![0],
            unwanted: vec![1],
            low: vec![2],
            normal: vec![3],
            high: vec![4],
        },
        &ids(),
    );
    assert_eq!(method, "torrent-set");
    assert_eq!(
        arguments,
        json!({
            "ids": ["aaa", "bbb"],
            "files-wanted": [0, 2, 3, 4],
            "files-unwanted": [1],
            "priority-low": [2],
            "priority-normal": [3],
            "priority-high": [4],
        })
    );

    // Skip carries no priority value at all (FR-093).
    let (_, arguments) = action_request(
        &TorrentAction::SetFilePriorities {
            wanted: Vec::new(),
            unwanted: vec![7],
            low: Vec::new(),
            normal: Vec::new(),
            high: Vec::new(),
        },
        &ids(),
    );
    assert_eq!(
        arguments,
        json!({ "ids": ["aaa", "bbb"], "files-unwanted": [7] })
    );
}

// ---------------------------------------------------------------------------
// The add handshake over the wire (T059, FR-075 - FR-082)
// ---------------------------------------------------------------------------

/// Run the whole add handshake exactly as the worker does: the add itself,
/// then - and only then - the follow-up the reply calls for.
async fn add_requests(
    server: &MockServer,
    reply: serde_json::Value,
) -> (Vec<wiremock::Request>, AddStep) {
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(reply))
        .mount(server)
        .await;
    let client = RpcClient::new(&profile_for(server), None).expect("client");
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());
    let request = add_request(&source, &options_with_follow_up());
    let answer = client
        .call(&request.method, request.arguments.clone())
        .await
        .expect("add");
    let step = add_step(&request, &answer.result, &answer.arguments);
    if let AddStep::FollowUp(arguments) = &step {
        client
            .call("torrent-set", arguments.clone())
            .await
            .expect("follow-up");
    }
    let sent = server.received_requests().await.expect("requests");
    (sent, step)
}

fn options_with_follow_up() -> UploadOptions {
    UploadOptions {
        peer_limit: Some(50),
        sequential: true,
        ..UploadOptions::default()
    }
}

#[tokio::test]
async fn a_plain_add_is_one_post_and_reports_the_new_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&server)
        .await;
    let expected_id = common::fixture("torrent-add-added.json")["arguments"]["torrent-added"]["id"]
        .as_i64()
        .expect("the recorded reply carries an id");

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());
    let request = add_request(&source, &UploadOptions::default());
    assert!(request.follow_up.is_none(), "no options means no follow-up");
    let reply = client
        .call(&request.method, request.arguments)
        .await
        .expect("add");

    assert!(reply.is_success());
    assert_eq!(added_torrent_id(&reply.arguments), Some(expected_id));
    let sent = server.received_requests().await.expect("requests");
    assert_eq!(sent.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(body["method"], json!("torrent-add"));
    assert_eq!(
        body["arguments"]["filename"],
        json!("magnet:?xt=urn:btih:abc")
    );
    // The magnet itself is never echoed back as a metainfo blob.
    assert!(body["arguments"].get("metainfo").is_none());
}

#[tokio::test]
async fn an_add_with_options_sends_the_follow_up_set_second() {
    let server = MockServer::start().await;
    let (sent, step) = add_requests(&server, common::fixture("torrent-add-added.json")).await;

    assert!(
        matches!(step, AddStep::FollowUp(_)),
        "a follow-up is required"
    );
    assert_eq!(sent.len(), 2, "the add plus one follow-up");
    let add: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(add["method"], json!("torrent-add"));
    let follow: serde_json::Value = serde_json::from_slice(&sent[1].body).expect("json");
    assert_eq!(follow["method"], json!("torrent-set"));
    // The follow-up addresses the numeric id the daemon just reported.
    let expected_id = common::fixture("torrent-add-added.json")["arguments"]["torrent-added"]["id"]
        .as_i64()
        .expect("the recorded reply carries an id");
    assert_eq!(follow["arguments"]["ids"], json!([expected_id]));
    assert_eq!(follow["arguments"]["peer-limit"], json!(50));
    assert_eq!(follow["arguments"]["sequentialDownload"], json!(true));
    assert_eq!(follow["arguments"]["sequential_download"], json!(true));
}

#[tokio::test]
async fn a_duplicate_add_never_triggers_a_follow_up() {
    let server = MockServer::start().await;
    let (sent, step) = add_requests(&server, common::fixture("torrent-add-duplicate.json")).await;

    // A real Transmission 3.00 duplicate is result=success with a
    // torrent-duplicate object, never the success result alone.
    assert_eq!(step, AddStep::Duplicate);
    assert_eq!(sent.len(), 1, "no follow-up for a duplicate");
}

#[tokio::test]
async fn a_successful_add_without_an_id_is_reported_as_missing() {
    // The recorded successful reply with its torrent-added object removed: a
    // success that still cannot address the follow-up.
    let mut without_id = common::fixture("torrent-add-added.json");
    without_id["arguments"]
        .as_object_mut()
        .expect("arguments object")
        .remove("torrent-added");

    let server = MockServer::start().await;
    let (sent, step) = add_requests(&server, without_id).await;

    assert_eq!(step, AddStep::MissingId);
    // The follow-up is never sent when the id is unknown.
    assert_eq!(sent.len(), 1);
}

// ---------------------------------------------------------------------------
// The details views and the tracker commands (T067, FR-090, FR-093, FR-096)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn the_info_request_carries_the_slim_fields_plus_the_documented_additions() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let fields = details_fields(DetailsView::Info);
    client
        .call(
            "torrent-get",
            json!({ "ids": ["abc"], "fields": fields.clone() }),
        )
        .await
        .expect("info");

    // Every slim field and every documented addition is asked for.
    for field in SLIM_FIELDS.iter().chain(INFO_EXTRA_FIELDS.iter()) {
        assert!(fields.contains(&field.to_string()), "missing {field}");
    }
    // The Info view asks for `files` so the Content section can derive the
    // real file count: the daemon has no `file-count` field, so the count is
    // the length of this array (see docs/DECISIONS.md).
    assert!(
        fields.contains(&"files".to_string()),
        "the Info view derives the file count from files"
    );
    // The remaining expensive per-file and per-peer arrays belong to their own
    // views.
    for excluded in ["fileStats", "peers", "priorities", "wanted"] {
        assert!(
            !fields.contains(&excluded.to_string()),
            "the Info view must not ask for {excluded}"
        );
    }

    let sent = server.received_requests().await.expect("requests");
    let body: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(body["method"], json!("torrent-get"));
    assert_eq!(body["arguments"]["ids"], json!(["abc"]));
    assert_eq!(body["arguments"]["fields"], json!(fields));
}

#[tokio::test]
async fn the_files_peers_and_trackers_views_each_ask_for_their_own_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    for (view, expected) in [
        (DetailsView::Files, FILES_FIELDS.to_vec()),
        (DetailsView::Peers, PEERS_FIELDS.to_vec()),
        (DetailsView::Trackers, TRACKERS_FIELDS.to_vec()),
    ] {
        let fields = details_fields(view);
        assert_eq!(fields, expected, "{view:?} asks for its own set");
        client
            .call("torrent-get", json!({ "ids": ["abc"], "fields": fields }))
            .await
            .expect("view");
    }

    let sent = server.received_requests().await.expect("requests");
    assert_eq!(sent.len(), 3);
    let files: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(
        files["arguments"]["fields"],
        json!(["files", "fileStats", "priorities", "wanted"])
    );
    let peers: serde_json::Value = serde_json::from_slice(&sent[1].body).expect("json");
    assert_eq!(peers["arguments"]["fields"], json!(["peers"]));
    let trackers: serde_json::Value = serde_json::from_slice(&sent[2].body).expect("json");
    assert_eq!(trackers["arguments"]["fields"], json!(["trackerStats"]));
}

#[tokio::test]
async fn the_info_view_never_asks_for_the_same_field_twice() {
    let fields = details_fields(DetailsView::Info);
    let mut sorted = fields.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), fields.len(), "no field is requested twice");
}

#[tokio::test]
async fn a_tracker_is_added_with_its_announce_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body("success")))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    let torrent = TorrentId::from("abc");
    let (method, arguments) = tracker_add_request(&torrent, "http://tracker.example.com/announce");
    let reply = client.call(&method, arguments).await.expect("tracker add");
    assert!(reply.is_success());

    let sent = server.received_requests().await.expect("requests");
    let body: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(body["method"], json!("torrent-set"));
    assert_eq!(
        body["arguments"]["trackerAdd"],
        json!(["http://tracker.example.com/announce"])
    );
    // A torrent-set without ids would be applied to every torrent, so the
    // command always names the one it came from.
    assert_eq!(body["arguments"]["ids"], json!(["abc"]));
}

#[tokio::test]
async fn a_tracker_edit_resolves_the_id_from_the_announce_url() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body("success")))
        .mount(&server)
        .await;

    let client = RpcClient::new(&profile_for(&server), None).expect("client");
    // The lookup asks for the tracker list, then the edit addresses the id.
    let document = json!({
        "trackers": [
            { "id": 4, "announce": "http://old.example.com/announce", "tier": 0 },
            { "id": 7, "announce": "http://other.example.com/announce", "tier": 1 }
        ]
    });
    let torrent = TorrentId::from("abc");
    let (method, arguments) = tracker_edit_request(
        &torrent,
        &document,
        "http://old.example.com/announce",
        Some("http://new.example.com/announce"),
    )
    .expect("resolved");
    assert_eq!(method, "torrent-set");
    assert_eq!(arguments["ids"], json!(["abc"]));
    assert_eq!(
        arguments["trackerReplace"],
        json!([4, "http://new.example.com/announce"])
    );

    client
        .call(
            "torrent-get",
            json!({ "ids": ["abc"], "fields": TRACKER_LOOKUP_FIELDS }),
        )
        .await
        .expect("lookup");
    client.call(&method, arguments).await.expect("edit");

    let sent = server.received_requests().await.expect("requests");
    let lookup: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("json");
    assert_eq!(lookup["arguments"]["fields"], json!(["trackers"]));
    let edit: serde_json::Value = serde_json::from_slice(&sent[1].body).expect("json");
    assert_eq!(edit["method"], json!("torrent-set"));
    assert_eq!(
        edit["arguments"]["trackerReplace"],
        json!([4, "http://new.example.com/announce"])
    );
}

#[tokio::test]
async fn a_tracker_remove_resolves_the_id_from_the_announce_url() {
    let document = json!({
        "trackers": [{ "id": 4, "announce": "http://old.example.com/announce" }]
    });
    let torrent = TorrentId::from("abc");
    let (method, arguments) =
        tracker_edit_request(&torrent, &document, "http://old.example.com/announce", None)
            .expect("resolved");
    assert_eq!(method, "torrent-set");
    assert_eq!(arguments["ids"], json!(["abc"]));
    assert_eq!(arguments["trackerRemove"], json!([4]));
    // A remove never sends a replacement URL.
    assert!(arguments.get("trackerReplace").is_none());
}

#[tokio::test]
async fn an_announce_url_that_is_not_in_the_torrent_is_reported_as_not_found() {
    let document = json!({
        "trackers": [{ "id": 4, "announce": "http://old.example.com/announce" }]
    });
    let torrent = TorrentId::from("abc");
    let edit = tracker_edit_request(
        &torrent,
        &document,
        "http://missing.example.com/announce",
        Some("http://new.example.com/announce"),
    );
    assert_eq!(edit.unwrap_err(), TRACKER_NOT_FOUND);

    let remove = tracker_edit_request(
        &torrent,
        &document,
        "http://missing.example.com/announce",
        None,
    );
    assert_eq!(remove.unwrap_err(), TRACKER_NOT_FOUND);

    // A torrent with no trackers at all fails the same way.
    let empty = json!({ "trackers": [] });
    assert!(
        tracker_edit_request(&torrent, &empty, "http://old.example.com/announce", None).is_err()
    );
}

// ---------------------------------------------------------------------------
// The routine list polls (T092, FR-024, FR-136)
// ---------------------------------------------------------------------------

/// Fields a routine list poll must never ask for: the unbounded per-piece and
/// per-peer arrays (FR-136) and the per-file arrays that belong to the Files
/// view (FR-024).
const FORBIDDEN_LIST_FIELDS: [&str; 6] = [
    "pieces",
    "peers",
    "files",
    "fileStats",
    "priorities",
    "wanted",
];

/// The `torrent-get` bodies among the received requests, in arrival order.
fn list_bodies(requests: &[wiremock::Request]) -> Vec<serde_json::Value> {
    requests
        .iter()
        .map(|request| serde_json::from_slice::<serde_json::Value>(&request.body).expect("json"))
        .filter(|body| body["method"] == json!("torrent-get"))
        .collect()
}

/// The next list snapshot, skipping connection and notice events.
async fn next_list_snapshot(events: &mut EventStream) -> ListSnapshot {
    loop {
        if let Event::ListSnapshot(snapshot) = events.recv().await.expect("the worker stays alive")
        {
            return snapshot;
        }
    }
}

#[test]
fn the_slim_list_fields_never_ask_for_pieces_or_peers() {
    for forbidden in FORBIDDEN_LIST_FIELDS {
        assert!(
            !SLIM_FIELDS.contains(&forbidden),
            "the routine list poll must never ask for {forbidden} (FR-024, FR-136)"
        );
    }
}

#[tokio::test]
async fn both_routine_list_polls_ask_only_for_the_slim_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    // The settings document is never read back; the worker only needs a path.
    let store = SettingsStore::new(
        std::env::temp_dir().join(format!(
            "rustmission-slim-poll-{}.json",
            server.address().port()
        )),
        worker_settings(),
    );
    let (commands, mut events) = session::start(store);
    assert!(
        commands.send(Command::Connect {
            server: profile_for(&server),
            password: None,
        }),
        "the worker must accept the connect command"
    );
    // The connect poll is a full one and immediate (contract §4 row 1); the
    // interface sends no Refresh command to get it.
    let full = tokio::time::timeout(Duration::from_secs(10), next_list_snapshot(&mut events))
        .await
        .expect("the full poll after connect must arrive");
    assert!(full.full, "the first poll after connect is a full one");

    // The full body is on the wire before the recently-active one is asked
    // for, so the first torrent-get body is that full poll.
    let first = list_bodies(&server.received_requests().await.expect("requests"));
    assert!(!first.is_empty(), "the full poll must have been sent");
    assert!(
        first[0]["arguments"].get("ids").is_none(),
        "the full poll carries no ids: {}",
        first[0]
    );

    assert!(
        commands.send(Command::Refresh {
            target: RefreshTarget::RecentlyActive,
        }),
        "the worker must accept the refresh command"
    );
    let bodies = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let bodies = list_bodies(&server.received_requests().await.expect("requests"));
            let saw_recently_active = bodies.iter().any(|body| {
                body["arguments"]
                    .get("ids")
                    .and_then(serde_json::Value::as_str)
                    == Some("recently-active")
            });
            if saw_recently_active {
                return bodies;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the recently-active poll must be sent");

    assert!(bodies.len() >= 2, "both polls are on the wire");
    let expected = json!(SLIM_FIELDS);
    let mut saw_recently_active = false;
    for body in &bodies {
        assert_eq!(body["method"], json!("torrent-get"));
        let fields = body["arguments"]["fields"]
            .as_array()
            .expect("a fields array");
        assert_eq!(
            body["arguments"]["fields"], expected,
            "a routine poll asks for the slim set and nothing else"
        );
        for forbidden in FORBIDDEN_LIST_FIELDS {
            assert!(
                !fields.contains(&json!(forbidden)),
                "a routine poll must not ask for {forbidden}: {body}"
            );
        }
        match body["arguments"]
            .get("ids")
            .and_then(serde_json::Value::as_str)
        {
            None => {}
            Some("recently-active") => saw_recently_active = true,
            Some(other) => panic!("a routine poll addresses only the recently-active set: {other}"),
        }
    }
    assert!(
        saw_recently_active,
        "the recently-active poll must have been observed"
    );
    finish_worker(commands, events).await;
}

/// The automatic poll path (T037, FR-021, FR-022; contract §4 rows 1-2): the
/// connect poll is full and immediate, and every interval after it asks only
/// for the daemon's recently-active delta. No `Command::Refresh` is sent, so
/// this proves the shape the loop chooses on its own.
#[tokio::test]
async fn the_automatic_polls_are_an_immediate_full_poll_then_recently_active_deltas() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    // A short interval keeps the test quick; the worker uses whatever the
    // store holds (`Duration::from_millis(refresh_rate_ms.max(1))`).
    let settings = Settings {
        refresh_rate_ms: 250,
        ..worker_settings()
    };
    let store = SettingsStore::new(
        std::env::temp_dir().join(format!(
            "rustmission-auto-poll-{}.json",
            server.address().port()
        )),
        settings,
    );
    let (commands, mut events) = session::start(store);
    assert!(
        commands.send(Command::Connect {
            server: profile_for(&server),
            password: None,
        }),
        "the worker must accept the connect command"
    );

    // Row 1: the first poll is full and arrives without any command.
    let full = tokio::time::timeout(Duration::from_secs(10), next_list_snapshot(&mut events))
        .await
        .expect("the full poll on connect must arrive");
    assert!(full.full, "the connect poll is a full one");

    // Row 2: the next interval asks for the recently-active delta, still with
    // no command from the interface.
    let bodies = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let bodies = list_bodies(&server.received_requests().await.expect("requests"));
            let saw_recently_active = bodies.iter().any(|body| {
                body["arguments"]
                    .get("ids")
                    .and_then(serde_json::Value::as_str)
                    == Some("recently-active")
            });
            if saw_recently_active {
                return bodies;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the automatic recently-active poll must be sent");

    let expected = json!(SLIM_FIELDS);
    let mut full_polls = 0;
    let mut recent_polls = 0;
    for body in &bodies {
        assert_eq!(body["method"], json!("torrent-get"));
        let fields = body["arguments"]["fields"]
            .as_array()
            .expect("a fields array");
        assert_eq!(
            body["arguments"]["fields"], expected,
            "a routine poll asks for the slim set and nothing else"
        );
        for forbidden in FORBIDDEN_LIST_FIELDS {
            assert!(
                !fields.contains(&json!(forbidden)),
                "a routine poll must not ask for {forbidden}: {body}"
            );
        }
        match body["arguments"]
            .get("ids")
            .and_then(serde_json::Value::as_str)
        {
            None => full_polls += 1,
            Some("recently-active") => recent_polls += 1,
            Some(other) => {
                panic!("an automatic routine poll addresses only the recently-active set: {other}")
            }
        }
    }
    assert!(full_polls >= 1, "the full connect body is on the wire");
    assert!(recent_polls >= 1, "the recently-active body is on the wire");
    finish_worker(commands, events).await;
}

/// A `torrent-get` body that asks only for `files`.
fn asks_for_files(body: &serde_json::Value) -> bool {
    body["method"] == json!("torrent-get") && body["arguments"]["fields"] == json!(["files"])
}

/// The file-count request bodies already on the wire.
async fn files_request_bodies(server: &MockServer) -> Vec<serde_json::Value> {
    bodies_for(server, "torrent-get")
        .await
        .into_iter()
        .filter(asks_for_files)
        .collect()
}

/// Wait until at least `count` file-count requests have arrived.
async fn wait_for_files_requests(server: &MockServer, count: usize) -> Vec<serde_json::Value> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let bodies = files_request_bodies(server).await;
            if bodies.len() >= count {
                return bodies;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the file-count requests must arrive")
}

/// The next file-count event, skipping connection and list events.
async fn next_file_counts(events: &mut EventStream) -> Vec<(TorrentId, Option<u32>)> {
    loop {
        if let Event::FileCounts { values, .. } =
            events.recv().await.expect("the worker stays alive")
        {
            return values;
        }
    }
}

/// The visible-rows file-count request (FR-024, FR-033): it asks only for
/// `files`, only for the ids it was handed, and at most once per reconcile.
#[tokio::test]
async fn file_counts_are_requested_once_per_reconcile_for_the_visible_rows() {
    let server = MockServer::start().await;

    // The count reply is the recorded slim reply, with a synthetic `files`
    // array added per torrent - the file-array edge case the recording itself
    // does not carry (see tests/fixtures/PROVENANCE.md).
    let mut files_reply = common::fixture("torrent-get.json");
    let mut expected: Vec<(String, u32)> = Vec::new();
    for (index, torrent) in files_reply["arguments"]["torrents"]
        .as_array_mut()
        .expect("a torrents array")
        .iter_mut()
        .enumerate()
    {
        let count = index as u32 + 1;
        torrent["files"] = json!((0..count)
            .map(|file| json!({ "name": format!("file{file}") }))
            .collect::<Vec<_>>());
        let hash = torrent["hashString"]
            .as_str()
            .expect("hashString")
            .to_string();
        expected.push((hash, count));
    }
    let ids: Vec<String> = expected.iter().map(|(hash, _)| hash.clone()).collect();

    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "method": "torrent-get", "arguments": { "fields": ["files"] } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(files_reply))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    let (commands, mut events) = live_worker(&server, "file-counts").await;

    let visible: Vec<TorrentId> = ids.iter().cloned().map(TorrentId::from).collect();
    assert!(commands.send(Command::FileCounts {
        ids: visible.clone(),
    }));

    // One request, scoped to exactly the visible ids and asking only for files.
    let bodies = wait_for_files_requests(&server, 1).await;
    assert_eq!(bodies[0]["arguments"]["fields"], json!(["files"]));
    assert_eq!(bodies[0]["arguments"]["ids"], json!(ids));

    // The event carries the count derived from each `files` array.
    let values = tokio::time::timeout(Duration::from_secs(10), next_file_counts(&mut events))
        .await
        .expect("a file-count event must arrive");
    for (hash, count) in &expected {
        let found = values
            .iter()
            .find(|(id, _)| id.as_str() == hash)
            .map(|(_, value)| *value);
        assert_eq!(found, Some(Some(*count)), "count for {hash}");
    }

    // Asking again for the same ids, or a subset of them, before a reconcile
    // is a no-op: the cache already holds them.
    assert!(commands.send(Command::FileCounts {
        ids: visible.clone(),
    }));
    assert!(commands.send(Command::FileCounts {
        ids: vec![TorrentId::from(ids[0].clone())],
    }));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        files_request_bodies(&server).await.len(),
        1,
        "the same ids are requested at most once per reconcile"
    );

    // Only the id that was not already requested is asked for next.
    let fresh = TorrentId::from("cccccccccccccccccccccccccccccccccccccccc");
    assert!(commands.send(Command::FileCounts {
        ids: vec![TorrentId::from(ids[0].clone()), fresh.clone()],
    }));
    let bodies = wait_for_files_requests(&server, 2).await;
    assert_eq!(
        bodies[1]["arguments"]["ids"],
        json!([fresh.as_str()]),
        "only the not-yet-requested id is sent"
    );

    // A full reconcile clears the cache, so the same id may be asked again.
    assert!(commands.send(Command::Refresh {
        target: RefreshTarget::Full,
    }));
    loop {
        let snapshot =
            tokio::time::timeout(Duration::from_secs(10), next_list_snapshot(&mut events))
                .await
                .expect("the reconcile snapshot must arrive");
        if snapshot.full {
            break;
        }
    }
    assert!(commands.send(Command::FileCounts {
        ids: vec![TorrentId::from(ids[0].clone())],
    }));
    let bodies = wait_for_files_requests(&server, 3).await;
    assert_eq!(bodies[2]["arguments"]["ids"], json!([ids[0]]));

    finish_worker(commands, events).await;
}

// ---------------------------------------------------------------------------
// URL adds the daemon cannot fetch, duplicates, and refused adds (T059, FR-079 -
// FR-082)
// ---------------------------------------------------------------------------

/// A small, valid single-file `.torrent`.
const TORRENT: &[u8] = b"d8:announce13:http://t.co/a4:infod6:lengthi1024e4:name4:testee";

/// The reply every non-`torrent-add` request gets: a version for the connect
/// and an empty list for the polls. It is the recorded session-get with an empty
/// `torrents` array added, so the daemon's own field set stays the base.
fn session_reply() -> serde_json::Value {
    let mut reply = common::fixture("session-get.json");
    reply["arguments"]["torrents"] = json!([]);
    reply
}

/// Settings for a worker under test.
///
/// The automatic release check stays off. That task holds an event sender for
/// the whole feed request, whose timeout is longer than `finish_worker`'s wait,
/// so a slow feed would fail the test after the polls had already stopped.
fn worker_settings() -> Settings {
    Settings {
        automatic_updates: false,
        ..Settings::default()
    }
}

/// Connect a worker and wait for the initial full list snapshot, so the session
/// is live before a command that needs one.
async fn live_worker(server: &MockServer, name: &str) -> (CommandSender, EventStream) {
    let store = SettingsStore::new(
        std::env::temp_dir().join(format!(
            "rustmission-add-{name}-{}.json",
            server.address().port()
        )),
        worker_settings(),
    );
    let (commands, mut events) = session::start(store);
    assert!(
        commands.send(Command::Connect {
            server: profile_for(server),
            password: None,
        }),
        "the worker must accept the connect command"
    );
    tokio::time::timeout(Duration::from_secs(10), next_list_snapshot(&mut events))
        .await
        .expect("the full poll after connect must arrive");
    (commands, events)
}

/// Drop the command sender and wait until the worker has cancelled its polls.
///
/// The mock server must still be alive for this wait. Dropping it first frees
/// the port while a poll tick is in flight, and the next test that binds the
/// port counts that stray request as its own.
async fn finish_worker(commands: CommandSender, mut events: EventStream) {
    drop(commands);
    tokio::time::timeout(Duration::from_secs(5), async {
        while events.recv().await.is_some() {}
    })
    .await
    .expect("the worker must stop when its command channel closes");
}

/// A worker whose interface is gone must not keep polling. The interval here
/// is short enough that a poll left running would land another request before
/// the sleep ends.
#[tokio::test]
async fn stopping_the_worker_stops_the_poll() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&server)
        .await;

    let settings = Settings {
        refresh_rate_ms: 50,
        ..worker_settings()
    };
    let store = SettingsStore::new(
        std::env::temp_dir().join(format!(
            "rustmission-stop-poll-{}.json",
            server.address().port()
        )),
        settings,
    );
    let (commands, mut events) = session::start(store);
    assert!(commands.send(Command::Connect {
        server: profile_for(&server),
        password: None,
    }));
    tokio::time::timeout(Duration::from_secs(10), next_list_snapshot(&mut events))
        .await
        .expect("the connect poll must arrive");

    finish_worker(commands, events).await;
    // A request already on the wire can still be recorded after the task is
    // cancelled. Let that settle, then prove nothing new is sent.
    tokio::time::sleep(Duration::from_millis(50)).await;
    let settled = server.received_requests().await.expect("requests").len();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = server.received_requests().await.expect("requests").len();
    assert_eq!(
        settled, after,
        "a stopped worker must not send another request"
    );
}

/// The next add outcome, skipping connection and notice events.
async fn next_add_outcome(events: &mut EventStream) -> AddOutcome {
    loop {
        if let Event::AddFinished { outcome, .. } =
            events.recv().await.expect("the worker stays alive")
        {
            return outcome;
        }
    }
}

/// Every request body whose method is `wanted`, in arrival order.
async fn bodies_for(server: &MockServer, wanted: &str) -> Vec<serde_json::Value> {
    server
        .received_requests()
        .await
        .expect("requests")
        .iter()
        .map(|request| serde_json::from_slice::<serde_json::Value>(&request.body).expect("json"))
        .filter(|body| body["method"] == json!(wanted))
        .collect()
}

#[tokio::test]
async fn a_url_serving_a_torrent_is_resolved_locally_and_sent_as_metainfo() {
    // The host the URL points at serves a real `.torrent`.
    let torrent_host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(TORRENT))
        .mount(&torrent_host)
        .await;
    let url = format!("{}/a.torrent?apikey=topsecret", torrent_host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-add" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "fetch").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::Added);

    // The app resolves the `.torrent` locally and sends one `metainfo` add so
    // the URL's query string never travels to Transmission.
    let adds = bodies_for(&daemon, "torrent-add").await;
    assert_eq!(adds.len(), 1, "one resolved metainfo add");
    assert!(adds[0]["arguments"].get("filename").is_none());
    assert_eq!(
        adds[0]["arguments"]["metainfo"],
        json!(rustmission::domain::metainfo::encode_metainfo_base64(
            TORRENT
        ))
    );
    assert_eq!(adds[0]["arguments"]["paused"], json!(false));
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_url_that_redirects_to_a_magnet_is_sent_as_a_magnet_add() {
    let magnet = "magnet:?xt=urn:btih:787071E3EE79B703130DD439D938D395FD2CD7BA&dn=Example";
    let prowlarr = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(301).insert_header("Location", magnet))
        .mount(&prowlarr)
        .await;
    let url = format!("{}/33/download?apikey=secret&link=abc", prowlarr.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-add" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-set" })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "result": "success", "arguments": {} })),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "magnet-redirect").await;
    let options = UploadOptions {
        location: Some("/downloads/movies".to_string()),
        start_torrent: false,
        peer_limit: Some(40),
        ..UploadOptions::default()
    };
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options,
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::Added);

    let adds = bodies_for(&daemon, "torrent-add").await;
    assert_eq!(adds.len(), 1, "one resolved magnet add");
    assert_eq!(adds[0]["arguments"]["filename"], json!(magnet));
    assert!(adds[0]["arguments"].get("metainfo").is_none());
    assert_eq!(
        adds[0]["arguments"]["download-dir"],
        json!("/downloads/movies")
    );
    assert_eq!(adds[0]["arguments"]["paused"], json!(true));
    let sets = bodies_for(&daemon, "torrent-set").await;
    assert_eq!(sets.len(), 1, "follow-up options still apply");
    assert_eq!(sets[0]["arguments"]["peer-limit"], json!(40));
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_multi_hop_redirect_to_a_magnet_is_followed_and_sent_as_a_magnet_add() {
    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";
    let host = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path("/hop1"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", format!("{}/hop2", host.uri())),
        )
        .mount(&host)
        .await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path("/hop2"))
        .respond_with(ResponseTemplate::new(301).insert_header("Location", magnet))
        .mount(&host)
        .await;
    let url = format!("{}/hop1", host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-add" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "multi-hop-magnet").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::Added);

    let adds = bodies_for(&daemon, "torrent-add").await;
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0]["arguments"]["filename"], json!(magnet));
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_url_that_serves_a_web_page_is_reported_and_never_sent_to_the_daemon() {
    let page_host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("<!DOCTYPE html><html><body>a topic</body></html>"),
        )
        .mount(&page_host)
        .await;
    let url = format!("{}/topics/view/728532.html", page_host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "page").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::NotATorrent);

    // The user is told exactly what the link was, and nothing is sent to the daemon.
    let (kind, _, body) = add_notice(&outcome).expect("a web page is reported");
    assert_eq!(kind, NoticeKind::Warning);
    assert_eq!(body, rustmission::state::NOT_A_TORRENT);
    assert_eq!(
        bodies_for(&daemon, "torrent-add").await.len(),
        0,
        "a web page never touches torrent-add"
    );
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_url_the_app_cannot_access_falls_back_to_the_daemon() {
    let host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&host)
        .await;
    let url = format!("{}/private.torrent?passkey=seedbox-only", host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "method": "torrent-add", "arguments": { "filename": url } }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "daemon-fallback").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url.clone()),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::Added);

    let adds = bodies_for(&daemon, "torrent-add").await;
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0]["arguments"]["filename"], json!(url));
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_url_neither_app_nor_daemon_can_fetch_surfaces_the_redacted_app_error() {
    let host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&host)
        .await;
    let url = format!("{}/66/download?apikey=supersecretkey", host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "method": "torrent-add", "arguments": { "filename": url } }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(common::fixture("torrent-add-url-failure.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "both-fail").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    match outcome {
        AddOutcome::Failed { message, .. } => {
            assert!(message.contains("HTTP 403 Forbidden"), "{message}");
            assert!(
                !message.contains("supersecretkey"),
                "query secrets must never appear in notices: {message}"
            );
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_non_magnet_redirect_fails_with_a_redacted_url() {
    let host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(301))
        .mount(&host)
        .await;
    let url = format!("{}/66/download?apikey=supersecretkey", host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "bare-301").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    match outcome {
        AddOutcome::Failed { message, .. } => {
            assert!(message.contains("HTTP 301 Moved Permanently"), "{message}");
            assert!(
                !message.contains("supersecretkey"),
                "query secrets must never appear in notices: {message}"
            );
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(bodies_for(&daemon, "torrent-add").await.len(), 0);
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_redirect_to_an_unsupported_scheme_fails_without_calling_the_daemon() {
    let host = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "ftp://example.org/a"))
        .mount(&host)
        .await;
    let url = format!("{}/download?apikey=supersecretkey", host.uri());

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "ftp-redirect").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    match outcome {
        AddOutcome::Failed { message, .. } => {
            assert!(message.contains("HTTP 302 Found"), "{message}");
            assert!(!message.contains("supersecretkey"), "{message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(bodies_for(&daemon, "torrent-add").await.len(), 0);
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_redirect_loop_fails_without_falling_back_to_the_daemon() {
    let host = MockServer::start().await;
    let loop_url = format!("{}/loop?apikey=supersecretkey", host.uri());
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", loop_url.as_str()))
        .mount(&host)
        .await;

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "redirect-loop").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(loop_url),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    match outcome {
        AddOutcome::Failed { message, .. } => {
            assert!(message.contains("could not be reached"), "{message}");
            assert!(!message.contains("supersecretkey"), "{message}");
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    assert_eq!(bodies_for(&daemon, "torrent-add").await.len(), 0);
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn an_unreachable_url_falls_back_to_the_daemon() {
    // Bind and immediately drop a local listener so the port refuses connections.
    let closed_port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        listener.local_addr().expect("local addr").port()
    };
    let url = format!("http://127.0.0.1:{closed_port}/lan.torrent?apikey=secret");

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "method": "torrent-add", "arguments": { "filename": url } }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(common::fixture("torrent-add-added.json")),
        )
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "unreachable-fallback").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Url(url.clone()),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(outcome, AddOutcome::Added);

    let adds = bodies_for(&daemon, "torrent-add").await;
    assert_eq!(adds.len(), 1);
    assert_eq!(adds[0]["arguments"]["filename"], json!(url));
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_duplicate_add_names_the_torrent_and_is_not_a_failure() {
    // The recorded duplicate reply; the name and hash are read back out of it
    // rather than retyped here.
    let duplicate = common::fixture("torrent-add-duplicate.json");
    let name = duplicate["arguments"]["torrent-duplicate"]["name"]
        .as_str()
        .expect("the recorded duplicate names the torrent")
        .to_string();
    let hash = duplicate["arguments"]["torrent-duplicate"]["hashString"]
        .as_str()
        .expect("the recorded duplicate carries the hash")
        .to_string();

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-add" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(duplicate))
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "duplicate").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Magnet(format!("magnet:?xt=urn:btih:{hash}")),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(
        outcome,
        AddOutcome::Duplicate {
            name: name.clone(),
            hash_string: hash.clone(),
        }
    );

    let (kind, _, body) = add_notice(&outcome).expect("a duplicate is reported");
    assert_eq!(kind, NoticeKind::Warning, "a duplicate is not an error");
    assert_eq!(body, format!("«{name}» is already in Transmission"));
    assert_eq!(
        bodies_for(&daemon, "torrent-set").await.len(),
        0,
        "a duplicate never triggers a follow-up"
    );
    finish_worker(commands, events).await;
}

#[tokio::test]
async fn a_refused_add_surfaces_the_daemons_own_result_string() {
    // A recorded, real refusal; the string is read out of the fixture.
    let refusal = common::fixture("torrent-add-refused.json");
    let refusal_message = refusal["result"]
        .as_str()
        .expect("a result string")
        .to_string();

    let daemon = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "method": "torrent-add" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(refusal))
        .mount(&daemon)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session_reply()))
        .mount(&daemon)
        .await;

    let (commands, mut events) = live_worker(&daemon, "refused").await;
    assert!(commands.send(Command::AddTorrent {
        source: TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string()),
        options: UploadOptions::default(),
    }));
    let outcome = tokio::time::timeout(Duration::from_secs(10), next_add_outcome(&mut events))
        .await
        .expect("an add result must arrive");
    assert_eq!(
        outcome,
        AddOutcome::Failed {
            kind: ErrorKind::Response,
            message: refusal_message.clone(),
        }
    );

    let (kind, _, body) = add_notice(&outcome).expect("a refusal is reported");
    assert_eq!(kind, NoticeKind::Error);
    assert_eq!(
        body, refusal_message,
        "the daemon's own words reach the notice"
    );
    finish_worker(commands, events).await;
}

/// An add with no live server is parked in `pending_magnet` (FR-126) *and* made
/// visible, rather than appearing to do nothing.
///
/// `begin_add` reads and writes `AppState`'s `Signal`s, so it runs inside a
/// headless `VirtualDom`, the same way the budget test drives the state.
#[test]
fn an_add_with_no_connection_is_queued_visibly() {
    fn root() -> dioxus::prelude::Element {
        use dioxus::prelude::ReadableExt;
        let mut state = rustmission::state::AppState::new(Settings::default());
        let store = SettingsStore::new(
            std::env::temp_dir().join("rustmission-add-disconnected.json"),
            worker_settings(),
        );
        let (commands, _events) = session::start(store);
        rustmission::state::begin_add(
            &mut state,
            &commands,
            TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string()),
            false,
        );

        let notices = state.notices.read().clone();
        assert_eq!(notices.len(), 1, "the queue is not silent");
        assert_eq!(notices[0].kind, NoticeKind::Warning);
        assert_eq!(notices[0].title, rustmission::state::QUEUED_TITLE);
        assert_eq!(notices[0].body, rustmission::state::QUEUED_NOTICE);
        assert_eq!(
            state.pending_magnet.read().as_deref(),
            Some("magnet:?xt=urn:btih:abc"),
            "the source still waits for the connection"
        );
        dioxus::core::VNode::empty()
    }

    let mut dom = dioxus::core::VirtualDom::new(root);
    dom.rebuild_in_place();
}
