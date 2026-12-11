//! Resolving an HTTP(S) torrent URL in the application before calling Transmission (FR-079).
//!
//! Indexer proxies such as Prowlarr frequently answer a download URL with an
//! HTTP redirect to a `magnet:?` URI, which Transmission's libcurl refuses to
//! follow, or live on a LAN the daemon cannot reach. Resolving the URL here
//! turns a `3xx` redirect to `magnet:?` (or a plain magnet body) into a native
//! magnet add, turns a bencoded `.torrent` body into base64 `metainfo`, rejects
//! web pages without touching the daemon, and falls back to offering the URL to
//! Transmission only when this machine cannot reach or authenticate to the
//! host. The download is bounded in redirects, time, and size, and query
//! strings are stripped from error messages so API keys never appear on screen.

use std::time::Duration;

use crate::domain::metainfo::{encode_metainfo_base64, is_torrent_bytes};

/// The user agent the download carries.
const USER_AGENT: &str = concat!("rustmission/", env!("CARGO_PKG_VERSION"));

/// The connect timeout of the download.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The timeout of the whole download.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The largest body this will keep, in bytes.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// The largest plain-text magnet body `classify` will inspect, in bytes.
const MAX_MAGNET_BODY_BYTES: usize = 64 * 1024;

/// The maximum number of HTTP(S) redirect hops before aborting.
const MAX_REDIRECTS: usize = 10;

/// The message a body past the size cap produces.
pub const TOO_LARGE: &str = "The .torrent download is too large to use.";

/// What resolving a torrent URL produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome {
    /// A bencoded torrent, already base64-encoded for the `metainfo` argument.
    Torrent(String),
    /// A magnet URI obtained from a redirect `Location` header or plain body.
    Magnet(String),
    /// The body was not a torrent or magnet - most often the web page a link pointed at.
    NotATorrent,
    /// This machine could not reach or authenticate to the host; the daemon may still succeed.
    RetryOnDaemon(String),
    /// The download failed in a way the daemon cannot recover from.
    Failed(String),
}

/// Strip query strings, fragments, and embedded credentials before formatting a
/// URL in a user-facing notice so API keys and tracker passkeys never leak.
pub fn display_url(url: &str) -> String {
    if let Ok(mut parsed) = url::Url::parse(url) {
        let _ = parsed.set_password(None);
        let _ = parsed.set_username("");
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.into();
    }
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    if let Some((scheme, rest)) = without_query.split_once("://") {
        let (authority, tail) = match rest.find('/') {
            Some(slash) => (&rest[..slash], &rest[slash..]),
            None => (rest, ""),
        };
        if let Some((_, host)) = authority.rsplit_once('@') {
            return format!("{scheme}://{host}{tail}");
        }
    }
    without_query.to_string()
}

/// Download `url` and decide whether it resolves to a `.torrent` or a magnet (FR-079).
pub async fn fetch_torrent(url: &str) -> FetchOutcome {
    // The download may be the first TLS handshake of the process, so the
    // rustls provider is installed here exactly as the update check does.
    super::update::ensure_crypto_provider();
    let client = match reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let scheme = attempt.url().scheme();
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                attempt.stop()
            } else if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        }))
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return FetchOutcome::Failed(format!(
                "The .torrent download could not start ({error})."
            ))
        }
    };
    let shown = display_url(url);
    let mut response = match client.get(url).send().await {
        Ok(response) => response,
        Err(error) => {
            let unrecoverable = error.is_redirect() || error.is_builder();
            let detail = error.without_url();
            let message = format!("The .torrent at {shown} could not be reached ({detail}).");
            return if unrecoverable {
                FetchOutcome::Failed(message)
            } else {
                FetchOutcome::RetryOnDaemon(message)
            };
        }
    };
    let status = response.status();
    if status.is_redirection() {
        if let Some(magnet) = magnet_from_location(response.headers()) {
            return FetchOutcome::Magnet(magnet);
        }
    }
    if !status.is_success() {
        let message = format!("The .torrent at {shown} answered with HTTP {status}.");
        return if matches!(
            status,
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
        ) {
            FetchOutcome::RetryOnDaemon(message)
        } else {
            FetchOutcome::Failed(message)
        };
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BYTES as u64)
    {
        return FetchOutcome::Failed(TOO_LARGE.to_string());
    }
    // The body is read in chunks so a server that lies about - or omits - its
    // content length still cannot push the download past the cap.
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len() + chunk.len() > MAX_BYTES {
                    return FetchOutcome::Failed(TOO_LARGE.to_string());
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(error) => {
                let detail = error.without_url();
                return FetchOutcome::Failed(format!(
                    "The .torrent at {shown} could not be read ({detail})."
                ));
            }
        }
    }
    classify(&bytes)
}

/// Decide what a downloaded body is (FR-079).
///
/// A bencoded document with an `info` dictionary is a torrent and is encoded
/// for the `metainfo` argument; a plain-text magnet URI is returned as a
/// magnet; anything else is reported as not a torrent.
pub fn classify(bytes: &[u8]) -> FetchOutcome {
    if is_torrent_bytes(bytes) {
        FetchOutcome::Torrent(encode_metainfo_base64(bytes))
    } else if let Some(magnet) = magnet_from_body(bytes) {
        FetchOutcome::Magnet(magnet)
    } else {
        FetchOutcome::NotATorrent
    }
}

/// Extract a `magnet:?` URI from a redirect response's `Location` header.
fn magnet_from_location(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let raw = headers
        .get(reqwest::header::LOCATION)?
        .to_str()
        .ok()?
        .trim();
    if is_magnet_uri(raw) {
        Some(raw.to_string())
    } else {
        None
    }
}

/// Extract a single-token `magnet:?` URI from a small plain-text response body.
fn magnet_from_body(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_MAGNET_BODY_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?.trim();
    if is_magnet_uri(text) && !text.chars().any(char::is_whitespace) {
        Some(text.to_string())
    } else {
        None
    }
}

/// True when `value` starts with `magnet:?` (case-insensitively) and carries a query.
fn is_magnet_uri(value: &str) -> bool {
    value.len() > 8
        && value
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:?"))
}
