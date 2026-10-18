//! The update check (FR-130, docs/desktop.md §Updates).
//!
//! The check is a pure version comparison plus exactly one GET against the
//! releases API; these tests prove a higher tag is reported with its release
//! page and that no download or replacement request is ever made.

use rustmission::transmission::update::{check_at, parse_release, UpdateInfo};
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The releases path the production endpoint resolves to.
const RELEASES_PATH: &str = "/repos/The-Ways/rustmission/releases/latest";

fn release_body(tag: &str, url: &str) -> String {
    json!({ "tag_name": tag, "html_url": url }).to_string()
}

#[test]
fn a_higher_tag_is_an_update_with_its_release_page() {
    let info = parse_release(
        "0.1.0",
        &release_body(
            "v0.2.0",
            "https://github.com/The-Ways/rustmission/releases/tag/v0.2.0",
        ),
    )
    .expect("the feed parses")
    .expect("a newer release");
    assert_eq!(
        info,
        UpdateInfo {
            version: "0.2.0".to_string(),
            url: "https://github.com/The-Ways/rustmission/releases/tag/v0.2.0".to_string(),
        }
    );

    // Numeric ordering, not string ordering: 0.10.0 is newer than 0.9.0.
    let info = parse_release(
        "0.9.0",
        &release_body("v0.10.0", "https://example.test/v0.10.0"),
    )
    .expect("the feed parses")
    .expect("a newer release");
    assert_eq!(info.version, "0.10.0");
}

#[test]
fn a_leading_v_is_normalised() {
    let info = parse_release(
        "1.2.3",
        &release_body("v1.3.0", "https://example.test/v1.3.0"),
    )
    .expect("the feed parses")
    .expect("a newer release");
    assert_eq!(info.version, "1.3.0");
}

#[test]
fn an_equal_tag_is_not_an_update() {
    let parsed = parse_release(
        "1.2.3",
        &release_body("v1.2.3", "https://example.test/v1.2.3"),
    )
    .expect("the feed parses");
    assert_eq!(parsed, None);
}

#[test]
fn a_lower_tag_is_not_an_update() {
    let parsed = parse_release(
        "1.2.3",
        &release_body("v1.2.2", "https://example.test/v1.2.2"),
    )
    .expect("the feed parses");
    assert_eq!(parsed, None);

    let parsed = parse_release(
        "1.2.3",
        &release_body("v0.9.9", "https://example.test/v0.9.9"),
    )
    .expect("the feed parses");
    assert_eq!(parsed, None);
}

#[test]
fn an_unparsable_current_version_is_never_an_update() {
    let parsed = parse_release(
        "dev",
        &release_body("v9.9.9", "https://example.test/v9.9.9"),
    )
    .expect("an unparsable current version is not a feed error");
    assert_eq!(parsed, None);
}

#[test]
fn a_malformed_body_is_an_error_not_a_panic() {
    // Not JSON, or JSON that is not an object.
    for body in ["", "not json", "[]", "null", "42"] {
        assert!(
            parse_release("1.2.3", body).is_err(),
            "the body {body:?} must be an error"
        );
    }
    // An object that misses a key, carries the wrong types, or names a tag
    // that is not a version.
    for body in [
        json!({ "html_url": "https://example.test/v9.9.9" }),
        json!({ "tag_name": "v9.9.9" }),
        json!({ "tag_name": 9, "html_url": 9 }),
        json!({ "tag_name": "not-a-version", "html_url": "https://example.test/x" }),
    ] {
        assert!(
            parse_release("1.2.3", &body.to_string()).is_err(),
            "the body {body} must be an error"
        );
    }
}

#[tokio::test]
async fn a_server_error_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RELEASES_PATH))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let result = check_at("1.2.3", &format!("{}{RELEASES_PATH}", server.uri())).await;
    assert!(result.is_err(), "HTTP 500 must be an error");
}

#[tokio::test]
async fn a_feed_without_a_newer_release_reports_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RELEASES_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tag_name": "v1.2.3",
            "html_url": "https://example.test/v1.2.3"
        })))
        .mount(&server)
        .await;

    let found = check_at("1.2.3", &format!("{}{RELEASES_PATH}", server.uri()))
        .await
        .expect("the feed answers");
    assert_eq!(found, None);
}

#[tokio::test]
async fn the_check_is_one_get_and_never_a_download() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(RELEASES_PATH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tag_name": "v0.2.0",
            "html_url": "https://github.com/The-Ways/rustmission/releases/tag/v0.2.0",
            // A real payload carries downloadable assets; none may be fetched.
            "assets": [
                {
                    "name": "rustmission.app.zip",
                    "browser_download_url": "https://github.com/The-Ways/rustmission/releases/download/v0.2.0/rustmission.app.zip"
                }
            ]
        })))
        .mount(&server)
        .await;

    let found = check_at("0.1.0", &format!("{}{RELEASES_PATH}", server.uri()))
        .await
        .expect("the feed answers");
    assert_eq!(found.expect("an update").version, "0.2.0");

    let requests = server.received_requests().await.expect("the request log");
    assert_eq!(requests.len(), 1, "one request, and only one");
    assert_eq!(requests[0].method.as_str(), "GET");
    assert_eq!(requests[0].url.path(), RELEASES_PATH);
    let agent = requests[0]
        .headers
        .get("user-agent")
        .expect("GitHub rejects requests without a user agent")
        .to_str()
        .expect("an ASCII header");
    assert!(agent.starts_with("rustmission/"), "got {agent:?}");
}
