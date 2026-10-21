//! The Torznab HTTP client, exercised against a local stub.
//!
//! These tests pin the wire behaviour: which query parameters a request
//! carries, how an HTTP failure becomes a sentence, and the promise that an API
//! key never leaves the request it was sent in - no error, warning, or notice
//! may repeat it.
//!
//! The parsing rules themselves live in tests/torznab_map.rs; here the bodies
//! are the same fixtures, served over HTTP.

use rustmission::indexer::client::{fetch_caps, search};
use rustmission::indexer::error::IndexerErrorKind;
use rustmission::indexer::types::{SearchKind, SearchRequest};
use rustmission::persist::settings::{IndexerProfile, TlsSecurity};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CAPS: &str = include_str!("fixtures/torznab/caps.xml");
const SEARCH: &str = include_str!("fixtures/torznab/search.xml");
const ERROR: &str = include_str!("fixtures/torznab/error.xml");

/// The key every test sends, and then looks for everywhere else.
const KEY: &str = "secret-key-1234";

fn profile_at(base_url: &str) -> IndexerProfile {
    IndexerProfile {
        id: "11111111-1111-4111-8111-111111111111".to_string(),
        name: "Example Tracker".to_string(),
        base_url: base_url.to_string(),
        api_path: "/api".to_string(),
        enabled: true,
        priority: 25,
        categories: Vec::new(),
        tls_security: TlsSecurity::Default,
    }
}

fn request() -> SearchRequest {
    SearchRequest {
        query: "example show".to_string(),
        kind: SearchKind::Tv,
        categories: vec![5000],
        limit: 25,
    }
}

/// The query pairs of the one request the server received.
async fn received_query(server: &MockServer) -> Vec<(String, String)> {
    let requests = server
        .received_requests()
        .await
        .expect("the stub records requests");
    assert_eq!(requests.len(), 1, "exactly one request");
    requests[0]
        .url
        .query_pairs()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[tokio::test]
async fn a_caps_request_asks_for_caps_and_carries_the_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(CAPS))
        .mount(&server)
        .await;

    let caps = fetch_caps(&profile_at(&server.uri()), Some(KEY))
        .await
        .expect("caps");
    assert_eq!(caps.title.as_deref(), Some("Example Tracker"));

    let query = received_query(&server).await;
    assert!(
        query.contains(&("t".to_string(), "caps".to_string())),
        "{query:?}"
    );
    assert!(
        query.contains(&("apikey".to_string(), KEY.to_string())),
        "{query:?}"
    );
}

#[tokio::test]
async fn a_search_request_carries_the_kind_the_query_the_categories_and_the_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(SEARCH))
        .mount(&server)
        .await;

    let releases = search(&profile_at(&server.uri()), &request(), Some(KEY))
        .await
        .expect("results");
    assert_eq!(releases.len(), 3);
    assert_eq!(releases[0].indexer_name, "Example Tracker");

    let query = received_query(&server).await;
    for expected in [
        ("t".to_string(), "tvsearch".to_string()),
        ("q".to_string(), "example show".to_string()),
        ("cat".to_string(), "5000".to_string()),
        ("limit".to_string(), "25".to_string()),
        ("extended".to_string(), "1".to_string()),
        ("apikey".to_string(), KEY.to_string()),
    ] {
        assert!(
            query.contains(&expected),
            "missing {expected:?} in {query:?}"
        );
    }
}

#[tokio::test]
async fn a_tracker_that_needs_no_key_is_sent_no_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(CAPS))
        .mount(&server)
        .await;

    fetch_caps(&profile_at(&server.uri()), None)
        .await
        .expect("caps");
    let query = received_query(&server).await;
    assert!(
        !query.iter().any(|(name, _)| name == "apikey"),
        "no key was stored, so none is sent: {query:?}"
    );
}

#[tokio::test]
async fn a_blank_key_is_the_same_as_no_key() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_string(CAPS))
        .mount(&server)
        .await;

    fetch_caps(&profile_at(&server.uri()), Some("   "))
        .await
        .expect("caps");
    let query = received_query(&server).await;
    assert!(!query.iter().any(|(name, _)| name == "apikey"), "{query:?}");
}

#[tokio::test]
async fn a_rejected_key_is_an_authentication_failure() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(401).set_body_string(ERROR))
        .mount(&server)
        .await;

    let error = fetch_caps(&profile_at(&server.uri()), Some(KEY))
        .await
        .expect_err("rejected");
    assert_eq!(error.kind, IndexerErrorKind::Authentication);
}

#[tokio::test]
async fn an_error_document_on_a_failing_status_is_read_for_its_code() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(400).set_body_string(ERROR))
        .mount(&server)
        .await;

    let error = search(&profile_at(&server.uri()), &request(), Some(KEY))
        .await
        .expect_err("rejected");
    assert_eq!(
        error.kind,
        IndexerErrorKind::Authentication,
        "code 100 wins over the bare status: {error}"
    );
}

#[tokio::test]
async fn a_forbidden_answer_is_an_authentication_failure() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;

    let error = fetch_caps(&profile_at(&server.uri()), None)
        .await
        .expect_err("forbidden");
    assert_eq!(error.kind, IndexerErrorKind::Authentication);
}

#[tokio::test]
async fn a_reached_limit_is_an_unavailable_tracker() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(
            ResponseTemplate::new(429)
                .set_body_string(r#"<error code="500" description="Request limit reached" />"#),
        )
        .mount(&server)
        .await;

    let error = fetch_caps(&profile_at(&server.uri()), Some(KEY))
        .await
        .expect_err("limited");
    assert_eq!(error.kind, IndexerErrorKind::Server);
    assert!(error.to_string().contains("limit reached"), "{error}");
}

#[tokio::test]
async fn a_server_error_is_an_unavailable_tracker() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let error = search(&profile_at(&server.uri()), &request(), Some(KEY))
        .await
        .expect_err("failed");
    assert_eq!(error.kind, IndexerErrorKind::Server);
}

#[tokio::test]
async fn an_unreachable_tracker_is_unreachable() {
    // Port 1 is never listening; the connection is refused before any request.
    let error = fetch_caps(&profile_at("http://127.0.0.1:1"), Some(KEY))
        .await
        .expect_err("refused");
    assert_eq!(error.kind, IndexerErrorKind::Unreachable);
}

#[tokio::test]
async fn an_html_page_is_an_invalid_response() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("<!doctype html><html><body>Sign in</body></html>"),
        )
        .mount(&server)
        .await;

    let error = fetch_caps(&profile_at(&server.uri()), None)
        .await
        .expect_err("html");
    assert_eq!(error.kind, IndexerErrorKind::Response);
}

#[tokio::test]
async fn no_failure_ever_repeats_the_key() {
    let bodies = [
        ResponseTemplate::new(401).set_body_string(ERROR),
        ResponseTemplate::new(403).set_body_string(ERROR),
        ResponseTemplate::new(500).set_body_string("upstream is sad"),
        ResponseTemplate::new(400)
            .set_body_string(r#"<error code="100" description="Invalid API Key" />"#),
    ];
    for body in bodies {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api"))
            .respond_with(body)
            .mount(&server)
            .await;

        let error = fetch_caps(&profile_at(&server.uri()), Some(KEY))
            .await
            .expect_err("failed");
        let message = error.to_string();
        assert!(
            !message.contains(KEY),
            "the key leaked into a message: {message}"
        );
        assert!(
            !message.contains(&server.uri()),
            "the address leaked into a message: {message}"
        );
    }
}

#[tokio::test]
async fn a_search_on_a_tracker_with_no_url_fails_without_a_request() {
    let error = search(&profile_at(""), &request(), None)
        .await
        .expect_err("no address");
    assert_eq!(error.kind, IndexerErrorKind::Response);
}
