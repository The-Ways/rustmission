//! The Torznab wire format, exercised on the fixtures in tests/fixtures/torznab.
//!
//! These tests pin the protocol side of the feature: what a `<caps>` document
//! means, what one `<item>` becomes, which failures turn into which sentence,
//! and what a request URL looks like. The HTTP side lives in
//! tests/torznab_client.rs.

use rustmission::indexer::error::IndexerErrorKind;
use rustmission::indexer::map::{
    caps_url, magnet_from_hash, normalize_api_path, normalize_base_url, parse_caps, parse_error,
    parse_search, search_url,
};
use rustmission::indexer::types::{GrabLink, SearchKind, SearchRequest};
use rustmission::persist::settings::IndexerProfile;

const CAPS: &str = include_str!("fixtures/torznab/caps.xml");
const SEARCH: &str = include_str!("fixtures/torznab/search.xml");
const ERROR: &str = include_str!("fixtures/torznab/error.xml");

fn profile() -> IndexerProfile {
    IndexerProfile {
        id: "11111111-1111-4111-8111-111111111111".to_string(),
        name: "Example Tracker".to_string(),
        base_url: "https://tracker.example.org".to_string(),
        api_path: "/api".to_string(),
        enabled: true,
        priority: 25,
        categories: Vec::new(),
        tls_security: Default::default(),
    }
}

#[test]
fn caps_carry_the_title_and_the_limits() {
    let caps = parse_caps(CAPS).expect("parsed");
    assert_eq!(caps.title.as_deref(), Some("Example Tracker"));
    let limits = caps.limits.expect("limits");
    assert_eq!(limits.max, 100);
    assert_eq!(limits.default, 50);
}

#[test]
fn caps_list_only_the_modes_the_tracker_offers() {
    let caps = parse_caps(CAPS).expect("parsed");
    // movie-search and book-search say available="no".
    assert_eq!(
        caps.modes,
        vec![SearchKind::All, SearchKind::Tv, SearchKind::Music]
    );
}

#[test]
fn caps_flatten_subcategories_after_their_parent() {
    let caps = parse_caps(CAPS).expect("parsed");
    let ids: Vec<u32> = caps.categories.iter().map(|category| category.id).collect();
    assert_eq!(ids, vec![2000, 2040, 2045, 5000, 5040]);
    assert_eq!(caps.categories[0].name, "Movies");
    assert_eq!(caps.categories[1].name, "Movies/HD");
}

#[test]
fn caps_summary_names_the_tracker_and_what_it_offers() {
    let caps = parse_caps(CAPS).expect("parsed");
    let summary = caps.summary();
    assert!(summary.contains("Example Tracker"), "{summary}");
    assert!(summary.contains("100"), "{summary}");
    assert!(summary.contains("5 categories"), "{summary}");
}

#[test]
fn a_caps_document_without_a_server_title_still_parses() {
    let caps = parse_caps(r#"<caps><limits max="10" default="5"/></caps>"#).expect("parsed");
    assert_eq!(caps.title, None);
    assert_eq!(caps.limits.expect("limits").max, 10);
    assert!(caps.categories.is_empty());
    assert!(caps.modes.is_empty());
}

#[test]
fn a_search_skips_the_item_that_has_no_title() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    assert_eq!(releases.len(), 3);
    assert_eq!(releases[0].title, "Example.Show.S01E01.1080p.WEB-DL");
    assert_eq!(releases[0].indexer_id, "id-one");
    assert_eq!(releases[0].indexer_name, "Example Tracker");
}

#[test]
fn an_item_carries_its_size_seeders_and_links() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    let first = &releases[0];
    assert_eq!(first.size_bytes, Some(1_610_612_736));
    assert_eq!(first.seeders, Some(42));
    assert_eq!(first.leechers, Some(6));
    assert_eq!(
        first.info_hash.as_deref(),
        Some("0123456789abcdef0123456789abcdef01234567"),
        "the hash is lower-cased"
    );
    assert_eq!(
        first.download_url.as_deref(),
        Some("https://tracker.example.org/download/1101")
    );
    assert_eq!(
        first.info_url.as_deref(),
        Some("https://tracker.example.org/details/1101")
    );
    assert_eq!(first.categories, vec![5040], "the category repeats once");
}

#[test]
fn a_pub_date_becomes_a_unix_timestamp() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    assert_eq!(releases[0].publish_unix, Some(1_760_821_446));
    assert_eq!(releases[1].publish_unix, Some(1_760_837_400));
    assert_eq!(releases[2].publish_unix, Some(1_760_947_200));
}

#[test]
fn an_invalid_pub_date_leaves_the_time_unknown() {
    let xml = r#"<rss><channel><item>
        <title>Undated</title>
        <pubDate>the day before yesterday</pubDate>
    </item></channel></rss>"#;
    let releases = parse_search(xml, "id", "Tracker").expect("parsed");
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].publish_unix, None);
}

#[test]
fn a_missing_pub_date_leaves_the_time_unknown() {
    let xml = r#"<rss><channel><item><title>Undated</title></item></channel></rss>"#;
    let releases = parse_search(xml, "id", "Tracker").expect("parsed");
    assert_eq!(releases[0].publish_unix, None);
}

#[test]
fn an_enclosure_length_is_the_size_when_no_attribute_says_it() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    assert_eq!(releases[1].size_bytes, Some(734_003_200));
}

#[test]
fn a_release_with_only_a_base32_hash_still_has_a_magnet() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    let third = &releases[2];
    assert_eq!(third.size_bytes, Some(104_857_600));
    assert_eq!(third.download_url, None);
    match third.grab_link().expect("a grab link") {
        GrabLink::Magnet(magnet) => {
            // The exact string, not just its shape: a byte-swapped or
            // bit-shifted base32 decoder would still produce forty hex digits.
            assert_eq!(
                magnet,
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
            );
        }
        GrabLink::Url(url) => panic!("expected a magnet, got {url}"),
    }
    assert_eq!(
        magnet_from_hash("AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").as_deref(),
        Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
    );
}

#[test]
fn an_explicit_magnet_wins_in_the_fixture_too() {
    let releases = parse_search(SEARCH, "id-one", "Example Tracker").expect("parsed");
    match releases[0].grab_link().expect("a grab link") {
        GrabLink::Magnet(magnet) => assert!(magnet.contains("urn:btih:")),
        GrabLink::Url(url) => panic!("expected the tracker magnet, got {url}"),
    }
}

#[test]
fn an_error_element_becomes_a_sentence() {
    let error = parse_error(ERROR).expect("an error");
    assert_eq!(error.kind, IndexerErrorKind::Authentication);
    assert!(error.to_string().contains("rejected the API key"));
}

#[test]
fn a_missing_parameter_is_read_as_a_missing_key() {
    let xml = r#"<error code="200" description="Missing parameter: apikey" />"#;
    assert_eq!(
        parse_error(xml).expect("an error").kind,
        IndexerErrorKind::Authentication
    );
}

#[test]
fn a_reached_limit_is_read_as_an_unavailable_tracker() {
    let xml = r#"<error code="500" description="Request limit reached" />"#;
    let error = parse_error(xml).expect("an error");
    assert_eq!(error.kind, IndexerErrorKind::Server);
    assert!(error.to_string().contains("limit reached"), "{error}");
}

#[test]
fn an_unknown_error_code_is_an_invalid_response() {
    let xml = r#"<error code="900" description="Something else" />"#;
    assert_eq!(
        parse_error(xml).expect("an error").kind,
        IndexerErrorKind::Response
    );
}

#[test]
fn html_is_not_a_torznab_answer() {
    assert!(parse_error("<!doctype html><html><body>go away</body></html>").is_none());
    let error =
        parse_caps("<!doctype html><html><body>go away</body></html>").expect_err("not caps");
    assert_eq!(error.kind, IndexerErrorKind::Response);
}

#[test]
fn a_search_answer_that_is_an_error_never_returns_rows() {
    let error = parse_search(ERROR, "id", "Tracker").expect_err("not a feed");
    assert_eq!(error.kind, IndexerErrorKind::Authentication);
}

#[test]
fn a_feed_without_a_channel_is_an_invalid_response() {
    let error = parse_search("<rss></rss>", "id", "Tracker").expect_err("no channel");
    assert_eq!(error.kind, IndexerErrorKind::Response);
}

#[test]
fn the_caps_url_asks_for_caps() {
    assert_eq!(
        caps_url(&profile()).as_deref(),
        Some("https://tracker.example.org/api?t=caps")
    );
}

#[test]
fn a_search_url_carries_the_kind_the_categories_and_the_limit() {
    let request = SearchRequest {
        query: "example show".to_string(),
        kind: SearchKind::Tv,
        categories: vec![5000, 5040],
        limit: 50,
    };
    let url = search_url(&profile(), &request).expect("a url");
    assert!(url.starts_with("https://tracker.example.org/api?"), "{url}");
    assert!(url.contains("t=tvsearch"), "{url}");
    assert!(url.contains("extended=1"), "{url}");
    assert!(url.contains("cat=5000,5040"), "{url}");
    assert!(url.contains("limit=50"), "{url}");
    assert!(url.contains("q=example%20show"), "{url}");
}

#[test]
fn a_search_without_a_query_or_categories_sends_neither() {
    let request = SearchRequest {
        query: String::new(),
        kind: SearchKind::All,
        categories: Vec::new(),
        limit: 20,
    };
    let url = search_url(&profile(), &request).expect("a url");
    assert!(url.contains("t=search"), "{url}");
    assert!(!url.contains("q="), "{url}");
    assert!(!url.contains("cat="), "{url}");
}

#[test]
fn a_query_is_percent_encoded_for_non_ascii_too() {
    let request = SearchRequest {
        query: "日本語 & more".to_string(),
        kind: SearchKind::All,
        categories: Vec::new(),
        limit: 10,
    };
    let url = search_url(&profile(), &request).expect("a url");
    assert!(!url.contains(' '), "the space is escaped: {url}");
    assert!(url.contains("%26"), "the ampersand is escaped: {url}");
    assert!(url.contains("%20"), "the space is escaped: {url}");
}

#[test]
fn an_unnormalised_profile_still_produces_a_url() {
    let raw = IndexerProfile {
        base_url: "tracker.example.org/".to_string(),
        api_path: "api/".to_string(),
        ..profile()
    };
    assert_eq!(
        caps_url(&raw).as_deref(),
        Some("https://tracker.example.org/api?t=caps")
    );
}

#[test]
fn a_profile_without_a_url_has_no_endpoint() {
    let empty = IndexerProfile {
        base_url: String::new(),
        ..profile()
    };
    assert_eq!(caps_url(&empty), None);
    assert_eq!(search_url(&empty, &SearchRequest::default()), None);
}

#[test]
fn a_bare_host_gains_https_and_a_path_gains_its_slash() {
    assert_eq!(
        normalize_base_url("tracker.example.org").as_deref(),
        Some("https://tracker.example.org")
    );
    assert_eq!(
        normalize_base_url("http://tracker.example.org:8080/prowlarr/").as_deref(),
        Some("http://tracker.example.org:8080/prowlarr")
    );
    assert_eq!(normalize_api_path("api/torznab/api"), "/api/torznab/api");
}

#[test]
fn a_magnet_is_built_from_a_hex_hash() {
    assert_eq!(
        magnet_from_hash("0123456789ABCDEF0123456789ABCDEF01234567").as_deref(),
        Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
    );
}
