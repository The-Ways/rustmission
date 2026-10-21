//! The Torznab wire format, as pure functions.
//!
//! Nothing here opens a socket: a request is built into a string and an answer
//! is parsed out of a string, so every rule below is testable without a
//! tracker (tests/torznab_map.rs). The shapes follow the published Torznab 1.0
//! specification and the Newznab attribute feed it inherits.
//!
//! Two details are worth knowing before reading:
//!
//! * A feed declares `<torznab:attr>` and `<newznab:attr>` - often both, for
//!   the same values. Elements are matched on their local name, so either
//!   namespace works and so does a bare `<attr>`.
//! * A request URL never carries the API key. `src/indexer/client.rs` appends
//!   it at the last moment, so a URL built here is safe to show or log.

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use roxmltree::{Document, Node};
use time::format_description::well_known::Rfc2822;
use time::OffsetDateTime;

use crate::indexer::error::{IndexerError, IndexerErrorKind};
use crate::indexer::types::{
    CapsLimits, IndexerCaps, IndexerCategory, Release, SearchKind, SearchRequest,
};
use crate::persist::settings::IndexerProfile;

/// The characters left alone in a query value: unreserved, plus the comma that
/// separates category ids.
const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b',');

/// The URL rules a profile obeys are the settings document's rules, so they
/// live with the profile and are re-exported here under their protocol names.
pub use crate::persist::settings::{normalize_api_path, normalize_base_url, DEFAULT_API_PATH};

/// The endpoint a profile names, without a query string.
fn endpoint(profile: &IndexerProfile) -> Option<String> {
    let base = normalize_base_url(&profile.base_url)?;
    Some(format!("{base}{}", normalize_api_path(&profile.api_path)))
}

/// The capabilities URL for a profile.
pub fn caps_url(profile: &IndexerProfile) -> Option<String> {
    Some(format!("{}?t=caps", endpoint(profile)?))
}

/// The search URL for a profile and a request.
pub fn search_url(profile: &IndexerProfile, request: &SearchRequest) -> Option<String> {
    let mut url = format!("{}?t={}", endpoint(profile)?, request.kind.query_value());
    url.push_str("&extended=1");
    if !request.categories.is_empty() {
        let categories = request
            .categories
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        url.push_str("&cat=");
        url.push_str(&categories);
    }
    if request.limit > 0 {
        url.push_str("&limit=");
        url.push_str(&request.limit.to_string());
    }
    let query = request.query.trim();
    if !query.is_empty() {
        url.push_str("&q=");
        url.push_str(&utf8_percent_encode(query, QUERY_VALUE).to_string());
    }
    Some(url)
}

/// The page size to ask a tracker for.
///
/// The request's own limit wins unless the tracker's caps declare a smaller
/// maximum: a tracker that advertises `max="100"` answers a `limit=500` with an
/// error or a silently short page, so the caps clamp it. `0` stays `0`, which
/// is the caller saying "send no `limit` parameter at all".
pub fn effective_limit(requested: u32, caps: Option<&IndexerCaps>) -> u32 {
    match caps.and_then(|caps| caps.max_results()) {
        Some(max) if max > 0 => requested.min(max),
        _ => requested,
    }
}

/// A magnet link for a torrent info hash, in hex or base32.
///
/// The hash is normalized to lowercase hex, which is what `btih` expects.
pub fn magnet_from_hash(hash: &str) -> Option<String> {
    let hash = hash.trim();
    if hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Some(format!("magnet:?xt=urn:btih:{}", hash.to_ascii_lowercase()));
    }
    if hash.len() == 32 {
        let bytes = base32_decode(hash)?;
        if bytes.len() == 20 {
            let hex = bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            return Some(format!("magnet:?xt=urn:btih:{hex}"));
        }
    }
    None
}

/// Decode RFC 4648 base32 (upper or lower case, optional padding).
fn base32_decode(value: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    let mut out = Vec::with_capacity(value.len() * 5 / 8);
    for character in value.bytes() {
        if character == b'=' {
            continue;
        }
        let upper = character.to_ascii_uppercase();
        let index = ALPHABET.iter().position(|entry| *entry == upper)? as u32;
        buffer = (buffer << 5) | index;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// Read `<error>` out of a body, when the body is an error document.
pub fn parse_error(xml: &str) -> Option<IndexerError> {
    let document = Document::parse(xml).ok()?;
    error_from(&document)
}

/// Read `<error>` out of a parsed document.
///
/// Only the root element counts. A search answer may legitimately mention an
/// `<error>` somewhere inside it - a feed is not a schema, and a tracker that
/// quotes one in a release description is still answering - so scanning every
/// descendant would turn a body full of rows into a failed search with none.
fn error_from(document: &Document<'_>) -> Option<IndexerError> {
    let element = document.root_element();
    if element.tag_name().name() != "error" {
        return None;
    }
    let code = element
        .attribute("code")
        .and_then(|value| value.trim().parse::<u32>().ok());
    let description = element
        .attribute("description")
        .or_else(|| element.text())
        .unwrap_or_default()
        .trim()
        .to_string();
    let lowered = description.to_lowercase();
    let names_key = lowered.contains("apikey") || lowered.contains("api key");

    if matches!(code, Some(100..=199)) {
        return Some(IndexerError::with_detail(
            IndexerErrorKind::Authentication,
            "the tracker rejected the key",
        ));
    }
    // A missing parameter is a bad request. Only one that names the API key is
    // an authentication failure; "Missing parameter: q" is what a query-less
    // search earns and must not be reported as a missing key.
    if lowered.contains("missing parameter") {
        return Some(if names_key {
            IndexerError::with_detail(
                IndexerErrorKind::Authentication,
                "the tracker needs an API key",
            )
        } else {
            IndexerError::with_detail(
                IndexerErrorKind::Server,
                if description.is_empty() {
                    "a parameter is missing".to_string()
                } else {
                    description
                },
            )
        });
    }
    if lowered.contains("limit reached") || matches!(code, Some(500 | 501)) {
        return Some(IndexerError::with_detail(
            IndexerErrorKind::Server,
            if description.is_empty() {
                "request limit reached".to_string()
            } else {
                description
            },
        ));
    }
    if names_key {
        return Some(IndexerError::with_detail(
            IndexerErrorKind::Authentication,
            "the tracker rejected the key",
        ));
    }
    Some(IndexerError::with_detail(
        IndexerErrorKind::Response,
        if description.is_empty() {
            match code {
                Some(code) => format!("error {code}"),
                None => String::new(),
            }
        } else {
            description
        },
    ))
}

/// Parse a `<caps>` document.
pub fn parse_caps(xml: &str) -> Result<IndexerCaps, IndexerError> {
    let document = Document::parse(xml).map_err(|error| {
        IndexerError::with_detail(IndexerErrorKind::Response, error.to_string())
    })?;
    if let Some(error) = error_from(&document) {
        return Err(error);
    }
    let root = document.root_element();
    if root.tag_name().name() != "caps" {
        return Err(IndexerError::with_detail(
            IndexerErrorKind::Response,
            "the tracker did not answer with capabilities",
        ));
    }

    let title = root
        .children()
        .find(|node| node.tag_name().name() == "server")
        .and_then(|node| node.attribute("title"))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);

    let limits = root
        .children()
        .find(|node| node.tag_name().name() == "limits")
        .map(|node| CapsLimits {
            max: node
                .attribute("max")
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(100),
            default: node
                .attribute("default")
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(50),
        });

    let mut modes = Vec::new();
    if let Some(searching) = root
        .children()
        .find(|node| node.tag_name().name() == "searching")
    {
        for child in searching.children().filter(Node::is_element) {
            let available = child
                .attribute("available")
                .map(|value| value.eq_ignore_ascii_case("yes"))
                .unwrap_or(true);
            if !available {
                continue;
            }
            if let Some(kind) = SearchKind::from_caps_name(child.tag_name().name()) {
                if !modes.contains(&kind) {
                    modes.push(kind);
                }
            }
        }
    }

    let mut categories = Vec::new();
    if let Some(container) = root
        .children()
        .find(|node| node.tag_name().name() == "categories")
    {
        for category in container
            .children()
            .filter(|node| node.tag_name().name() == "category")
        {
            push_category(&mut categories, category);
            for subcategory in category
                .children()
                .filter(|node| node.tag_name().name() == "subcat")
            {
                push_category(&mut categories, subcategory);
            }
        }
    }

    Ok(IndexerCaps {
        title,
        limits,
        categories,
        modes,
    })
}

fn push_category(categories: &mut Vec<IndexerCategory>, node: Node<'_, '_>) {
    let Some(id) = node
        .attribute("id")
        .and_then(|value| value.trim().parse::<u32>().ok())
    else {
        return;
    };
    let name = node
        .attribute("name")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("Unnamed")
        .to_string();
    if categories.iter().any(|entry| entry.id == id) {
        return;
    }
    categories.push(IndexerCategory { id, name });
}

/// Parse a search feed into releases.
///
/// `indexer_id` and `indexer_name` are copied into every row so a result
/// survives an edit of the indexer it came from.
pub fn parse_search(
    xml: &str,
    indexer_id: &str,
    indexer_name: &str,
) -> Result<Vec<Release>, IndexerError> {
    let document = Document::parse(xml).map_err(|error| {
        IndexerError::with_detail(IndexerErrorKind::Response, error.to_string())
    })?;
    if let Some(error) = error_from(&document) {
        return Err(error);
    }
    let channel = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "channel")
        .ok_or_else(|| {
            IndexerError::with_detail(IndexerErrorKind::Response, "the answer had no channel")
        })?;

    let mut releases = Vec::new();
    for item in channel
        .children()
        .filter(|node| node.tag_name().name() == "item")
    {
        if let Some(release) = read_item(item, indexer_id, indexer_name) {
            releases.push(release);
        }
    }
    Ok(releases)
}

/// Read one `<item>`, or `None` when it has no title to show.
fn read_item(item: Node<'_, '_>, indexer_id: &str, indexer_name: &str) -> Option<Release> {
    let title = child_text(item, "title")?;
    let link = child_text(item, "link");
    let comments = child_text(item, "comments");
    let guid = child_text(item, "guid")
        .or_else(|| link.clone())
        .unwrap_or_else(|| title.clone());

    let mut size_attribute = None;
    let mut seeders = None;
    let mut leechers = None;
    let mut peers = None;
    let mut info_hash = None;
    let mut magnet = None;
    let mut download_attribute = None;
    let mut categories = Vec::new();

    for node in item.children().filter(Node::is_element) {
        match node.tag_name().name() {
            "attr" => {
                let (Some(name), Some(value)) = (node.attribute("name"), node.attribute("value"))
                else {
                    continue;
                };
                match name.trim().to_lowercase().as_str() {
                    "size" => size_attribute = value.trim().parse::<u64>().ok(),
                    "seeders" => seeders = value.trim().parse::<u32>().ok(),
                    "leechers" => leechers = value.trim().parse::<u32>().ok(),
                    "peers" => peers = value.trim().parse::<u32>().ok(),
                    "infohash" => info_hash = Some(value.trim().to_lowercase()),
                    "magneturl" => magnet = Some(value.trim().to_string()),
                    "downloadurl" => download_attribute = Some(value.trim().to_string()),
                    "category" => {
                        if let Ok(id) = value.trim().parse::<u32>() {
                            if !categories.contains(&id) {
                                categories.push(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
            "category" => {
                if let Ok(id) = node.text().unwrap_or_default().trim().parse::<u32>() {
                    if !categories.contains(&id) {
                        categories.push(id);
                    }
                }
            }
            _ => {}
        }
    }

    let enclosure = item
        .children()
        .find(|node| node.tag_name().name() == "enclosure");
    let enclosure_url = enclosure.and_then(|node| node.attribute("url"));
    let enclosure_length = enclosure
        .and_then(|node| node.attribute("length"))
        .and_then(|value| value.trim().parse::<u64>().ok());

    if magnet.is_none() {
        if let Some(link) = link.as_deref() {
            if link.starts_with("magnet:") {
                magnet = Some(link.to_string());
            }
        }
    }

    let download_url = download_attribute.or_else(|| {
        if magnet.is_some() && link.is_none() {
            return enclosure_url.map(str::to_string);
        }
        match link.as_deref() {
            Some(link) if !link.starts_with("magnet:") => Some(link.to_string()),
            Some(_) => null_to_none(enclosure_url),
            None => null_to_none(enclosure_url),
        }
    });

    let size_bytes = size_attribute.or(enclosure_length);

    let publish_unix = child_text(item, "pubDate").and_then(|value| {
        OffsetDateTime::parse(&value, &Rfc2822)
            .ok()
            .map(|time| time.unix_timestamp())
    });

    Some(Release {
        guid,
        title,
        indexer_id: indexer_id.to_string(),
        indexer_name: indexer_name.to_string(),
        size_bytes,
        seeders,
        leechers: leechers.or(peers),
        publish_unix,
        magnet,
        info_hash,
        download_url,
        info_url: comments,
        categories,
    })
}

fn null_to_none(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn child_text(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.tag_name().name() == name)
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_host_becomes_an_https_url() {
        assert_eq!(
            normalize_base_url("tracker.example.org").as_deref(),
            Some("https://tracker.example.org")
        );
        assert_eq!(
            normalize_base_url(" https://tracker.example.org/ ").as_deref(),
            Some("https://tracker.example.org")
        );
        assert_eq!(normalize_base_url("   "), None);
        assert_eq!(normalize_base_url("ftp://tracker.example.org"), None);
    }

    #[test]
    fn an_api_path_always_starts_with_a_slash() {
        assert_eq!(normalize_api_path("api/torznab/api"), "/api/torznab/api");
        assert_eq!(normalize_api_path("/api/"), "/api");
        assert_eq!(normalize_api_path("  "), "/api");
    }

    #[test]
    fn a_hex_or_base32_hash_becomes_a_magnet() {
        let hex = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            magnet_from_hash(hex).as_deref(),
            Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
        );
        // The exact bytes, not just a length: a byte-swapped or bit-shifted
        // decoder produces a 20-byte hash that a length assertion accepts.
        let base32 = "AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH";
        assert_eq!(
            magnet_from_hash(base32).as_deref(),
            Some("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567")
        );
        // Padding and lowercase are both legal spellings of the same hash.
        assert_eq!(
            magnet_from_hash("aerukz4jvpg66ajdivtytk6n54asgrlh").as_deref(),
            magnet_from_hash(base32).as_deref()
        );
        assert_eq!(magnet_from_hash("nonsense"), None);
    }

    #[test]
    fn the_page_size_stops_at_the_trackers_own_maximum() {
        let no_caps = None;
        assert_eq!(effective_limit(500, no_caps), 500);

        let capped = IndexerCaps {
            limits: Some(CapsLimits {
                max: 100,
                default: 50,
            }),
            ..IndexerCaps::default()
        };
        assert_eq!(effective_limit(500, Some(&capped)), 100);
        assert_eq!(effective_limit(25, Some(&capped)), 25);
        assert_eq!(effective_limit(0, Some(&capped)), 0);

        let without_limits = IndexerCaps::default();
        assert_eq!(effective_limit(500, Some(&without_limits)), 500);
    }

    #[test]
    fn a_missing_parameter_that_names_no_key_is_not_an_authentication_failure() {
        let error = parse_error(r#"<error code="200" description="Missing parameter: q" />"#)
            .expect("an error");
        assert_eq!(error.kind, IndexerErrorKind::Server);
        assert_eq!(error.detail.as_deref(), Some("Missing parameter: q"));

        let keyed = parse_error(r#"<error code="200" description="Missing parameter: apikey" />"#)
            .expect("an error");
        assert_eq!(keyed.kind, IndexerErrorKind::Authentication);
    }

    #[test]
    fn an_error_element_inside_a_feed_is_not_an_error_document() {
        let xml = r#"<rss><channel><item>
            <title>An error report</title>
            <description>&lt;error code="100"&gt;</description>
        </item>
        <error code="100" description="Invalid API Key" />
        </channel></rss>"#;
        // The root is `<rss>`, so this is a feed that happens to contain an
        // `<error>` element, not a failed request.
        assert!(parse_error(xml).is_none());
        let releases = parse_search(xml, "id", "Tracker").expect("a feed");
        assert_eq!(releases.len(), 1);
    }
}
