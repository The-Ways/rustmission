//! Live-daemon conformance tests: the level the project never had.
//!
//! Every test here is `#[ignore]`, so the default hermetic `cargo test` never
//! touches the network. They run against a real Transmission daemon and assert
//! the request shapes and reply shapes the application's assumptions actually
//! depend on - the duplicate reply, the unfetchable-URL result, and the read
//! path - so a fabricated fixture or a drifted assumption fails loudly.
//!
//! Run them with:
//!
//! ```text
//! scripts/live_tests.sh
//! ```
//!
//! which sources the gitignored `.env` and executes
//! `cargo test --test live_daemon -- --ignored --test-threads=1`.
//!
//! The daemon belongs to a person: every test that could add a torrent adds it
//! paused and removes what it added, and never triggers a download.

use rustmission::persist::settings::ServerProfile;
use rustmission::transmission::client::RpcClient;
use rustmission::transmission::map::{
    add_request, add_step, duplicate_torrent, is_duplicate, is_fetch_failure, torrent_rows,
    AddStep, SLIM_FIELDS,
};
use rustmission::transmission::types::{TorrentSource, UploadOptions};
use serde_json::{json, Value};

/// The profile and password, read from the environment. The live runner sources
/// the gitignored `.env` before invoking `cargo test`.
fn live_profile() -> (ServerProfile, Option<String>) {
    let host = std::env::var("TRANSMISSION_HOST")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            panic!(
                "TRANSMISSION_HOST is not set. Run scripts/live_tests.sh, or export \
                 TRANSMISSION_HOST/PORT/USERNAME/PASSWORD (see the gitignored .env)."
            )
        });
    let port = std::env::var("TRANSMISSION_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(9091);
    let username = std::env::var("TRANSMISSION_USERNAME").unwrap_or_default();
    let password = std::env::var("TRANSMISSION_PASSWORD")
        .ok()
        .filter(|value| !value.is_empty());
    let profile = ServerProfile {
        protocol: "http".to_string(),
        host,
        port,
        path: "/transmission/rpc".to_string(),
        username,
        ..ServerProfile::default()
    };
    (profile, password)
}

/// A real client, exercising the 409 handshake and basic auth on every test.
fn client() -> RpcClient {
    let (profile, password) = live_profile();
    RpcClient::new(&profile, password.as_deref()).expect("the live client must build")
}

/// The info hash of every torrent the daemon holds.
async fn torrent_hashes(client: &RpcClient) -> Vec<String> {
    let document = client
        .request("torrent-get", json!({ "fields": ["hashString"] }))
        .await
        .expect("torrent-get must succeed");
    document["torrents"]
        .as_array()
        .expect("a torrents array")
        .iter()
        .filter_map(|torrent| torrent["hashString"].as_str().map(str::to_string))
        .collect()
}

/// Remove anything that appeared since `before`, so a test never leaves a
/// torrent behind, then prove the count is back.
async fn remove_new_torrents(client: &RpcClient, before: &[String]) {
    let after = torrent_hashes(client).await;
    let added: Vec<String> = after
        .into_iter()
        .filter(|hash| !before.contains(hash))
        .collect();
    if !added.is_empty() {
        client
            .request(
                "torrent-remove",
                json!({ "ids": added, "delete-local-data": false }),
            )
            .await
            .expect("the test's torrents must be removable");
    }
    let final_hashes = torrent_hashes(client).await;
    assert_eq!(
        final_hashes.len(),
        before.len(),
        "the test must not leave a torrent behind"
    );
}

/// The app's connection must accept the real daemon and learn its version, and
/// the poll's session-get must carry the fields the worker reads.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn session_get_reports_a_version_and_the_fields_the_worker_reads() {
    let client = client();

    let info = client
        .connect()
        .await
        .expect("the live daemon must connect");
    assert!(
        !info.version.trim().is_empty(),
        "a real daemon reports a version"
    );
    assert!(
        info.version
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit()),
        "the version starts with a digit: {:?}",
        info.version
    );

    // connect() already called session-get; read the rest of the reply.
    let session = client.session_get().await.expect("session-get");
    let rpc_version = session
        .get("rpc-version")
        .and_then(Value::as_i64)
        .expect("rpc-version is an integer");
    assert!(rpc_version >= 1, "rpc-version {rpc_version}");
    assert!(
        session.get("download-dir-free-space").is_some(),
        "the free-space path the worker reads must be present"
    );
}

/// The read path: the slim poll is accepted, every torrent maps to a row, and
/// the sampled fields are in the domains the mapper documents.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn the_slim_poll_maps_every_real_torrent_and_fields_stay_in_their_domains() {
    let client = client();
    let document = client
        .request("torrent-get", json!({ "fields": SLIM_FIELDS }))
        .await
        .expect("the real daemon accepts the slim field set");
    let raw = document["torrents"].as_array().expect("a torrents array");
    assert!(
        !raw.is_empty(),
        "the daemon holds at least one torrent to check"
    );

    for torrent in raw {
        let hash = torrent
            .get("hashString")
            .and_then(Value::as_str)
            .expect("every torrent carries a hashString, or the mapper drops it");
        assert_eq!(hash.len(), 40, "hashString is a 40-char hex digest: {hash}");

        let status = torrent["status"].as_i64().expect("status is an integer");
        assert!(
            (0..=6).contains(&status),
            "status {status} is a documented code"
        );

        let percent = torrent["percentDone"]
            .as_f64()
            .expect("percentDone is a number");
        assert!(
            (0.0..=1.0).contains(&percent),
            "percentDone {percent} is in [0,1]"
        );

        for field in [
            "rateDownload",
            "rateUpload",
            "downloadedEver",
            "uploadedEver",
            "totalSize",
        ] {
            assert!(
                torrent[field].as_u64().is_some(),
                "{field} must be a non-negative integer, got {}",
                torrent[field]
            );
        }
    }

    let rows = torrent_rows(&document, false);
    assert_eq!(
        rows.len(),
        raw.len(),
        "every real torrent maps to exactly one row"
    );
    for row in &rows {
        assert!(
            (0.0..=1.0).contains(&row.percent_done),
            "mapped percentDone out of range"
        );
        assert!(row.eta.is_none_or(|eta| eta >= 1));
    }
}

/// `file-count` is not a real Transmission field: asking for it makes the
/// daemon zero-fill an unknown name, which is exactly the defect that made the
/// Files column always show 0. The slim poll must never ask for it.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn the_slim_fields_never_ask_for_a_field_the_daemon_zero_fills() {
    let client = client();
    assert!(
        !SLIM_FIELDS.contains(&"file-count"),
        "the slim poll must not ask for the zero-filled file-count"
    );

    let document = client
        .request(
            "torrent-get",
            json!({ "fields": ["hashString", "file-count"] }),
        )
        .await
        .expect("torrent-get must succeed");
    let torrents = document["torrents"].as_array().expect("a torrents array");
    assert!(
        !torrents.is_empty(),
        "the daemon holds at least one torrent"
    );
    for torrent in torrents {
        assert_eq!(
            torrent["file-count"].as_i64(),
            Some(0),
            "the daemon zero-fills the unknown file-count: {torrent}"
        );
    }
}

/// The count the app shows is the length of a real `files` array, and a slim
/// poll without that array leaves the count unknown rather than zero.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn the_file_count_matches_the_real_files_array_length() {
    let client = client();
    let listing = client
        .request("torrent-get", json!({ "fields": ["hashString"] }))
        .await
        .expect("torrent-get must succeed");
    let ids: Vec<&str> = listing["torrents"]
        .as_array()
        .expect("a torrents array")
        .iter()
        .filter_map(|torrent| torrent["hashString"].as_str())
        .take(3)
        .collect();
    assert!(
        !ids.is_empty(),
        "the daemon holds at least one torrent to count"
    );

    // The slim poll carries no `files`, so the count stays unknown.
    let slim = client
        .request(
            "torrent-get",
            json!({ "ids": ids, "fields": ["hashString"] }),
        )
        .await
        .expect("the slim sample must answer");
    for row in torrent_rows(&slim, false) {
        assert_eq!(
            row.file_count, None,
            "a slim poll must not invent a count for {}",
            row.id
        );
    }

    // Asking for `files` yields the real count for every sampled torrent.
    let with_files = client
        .request(
            "torrent-get",
            json!({ "ids": ids, "fields": ["hashString", "files"] }),
        )
        .await
        .expect("the files sample must answer");
    let rows = torrent_rows(&with_files, false);
    assert_eq!(rows.len(), ids.len(), "every sampled torrent maps to a row");
    for row in &rows {
        let torrent = with_files["torrents"]
            .as_array()
            .expect("a torrents array")
            .iter()
            .find(|torrent| torrent["hashString"] == row.id.as_str())
            .expect("the sampled torrent");
        let length = torrent["files"]
            .as_array()
            .expect("the daemon answers files with an array")
            .len() as u32;
        assert_eq!(
            row.file_count,
            Some(length),
            "the count for {} must be the files array length",
            row.id
        );
    }
}

/// The duplicate shape: re-add an existing torrent by magnet (genuinely
/// side-effect free) and prove the app reads what the daemon actually sends.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn re_adding_an_existing_torrent_reports_the_real_duplicate_shape() {
    let client = client();
    let before = torrent_hashes(&client).await;

    let discovered = client
        .request(
            "torrent-get",
            json!({ "fields": ["id", "hashString", "name"] }),
        )
        .await
        .expect("discovery torrent-get");
    let existing = discovered["torrents"]
        .as_array()
        .and_then(|torrents| torrents.first())
        .expect("at least one torrent to re-add");
    let hash = existing["hashString"].as_str().expect("hashString");
    let name = existing["name"].as_str().expect("name");

    let source = TorrentSource::Magnet(format!("magnet:?xt=urn:btih:{hash}"));
    let request = add_request(
        &source,
        &UploadOptions {
            // Never start anything; a re-add must not change the existing one.
            start_torrent: false,
            ..UploadOptions::default()
        },
    );
    let reply = client
        .call(&request.method, request.arguments.clone())
        .await
        .expect("the live add must answer");

    // The daemon answers "success" and names the duplicate; a fabricated
    // "duplicate" result would pass a test and fail here.
    assert!(
        reply.is_success(),
        "a duplicate is result=success: {reply:?}"
    );
    assert!(
        is_duplicate(&reply.result, &reply.arguments),
        "the app must recognise this as a duplicate: {reply:?}"
    );
    assert_eq!(
        add_step(&request, &reply.result, &reply.arguments),
        AddStep::Duplicate
    );

    let (found_name, found_hash) =
        duplicate_torrent(&reply.arguments).expect("a torrent-duplicate object");
    assert_eq!(found_name, name, "the app recovers the existing name");
    assert_eq!(
        found_hash.to_ascii_lowercase(),
        hash.to_ascii_lowercase(),
        "the app recovers the existing hash"
    );

    remove_new_torrents(&client, &before).await;
}

/// The URL-fetch failure shape: the whole app-side fetch fallback keys off the
/// `gotMetadataFromURL` prefix, so it is pinned here. The daemon cannot reach
/// the network in this setup and creates nothing.
#[tokio::test]
#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]
async fn a_url_the_daemon_cannot_fetch_is_recognised_as_a_fetch_failure() {
    let client = client();
    let before = torrent_hashes(&client).await;

    let source =
        TorrentSource::Url("http://this-host-does-not-exist.invalid/a.torrent".to_string());
    let request = add_request(
        &source,
        &UploadOptions {
            start_torrent: false,
            ..UploadOptions::default()
        },
    );
    let reply = client
        .call(&request.method, request.arguments)
        .await
        .expect("the live add must answer");

    assert!(!reply.is_success(), "an unfetchable URL is not a success");
    assert!(
        is_fetch_failure(&reply.result),
        "the result {:?} must trigger the app-side fetch, or the fallback is dead",
        reply.result
    );

    remove_new_torrents(&client, &before).await;
}
