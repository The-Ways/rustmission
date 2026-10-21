//! The Torznab HTTP client: one GET per request, and nothing else.
//!
//! There are two process-wide clients, one that verifies certificates and one
//! that does not, because TLS policy is a per-indexer setting and a reqwest
//! client carries exactly one policy. Connection pooling is per client, so a
//! search reuses the sockets the previous search opened.
//!
//! The API key is appended as the `apikey` query parameter at the last moment,
//! and no error, warning, or notice ever carries a URL: an error sentence says
//! what went wrong to whom, never to which address.

use std::sync::OnceLock;
use std::time::Duration;

use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use reqwest::{Client, StatusCode};

use crate::indexer::error::{IndexerError, IndexerErrorKind};
use crate::indexer::map::{caps_url, parse_caps, parse_error, parse_search, search_url};
use crate::indexer::types::{IndexerCaps, Release, SearchRequest};
use crate::persist::settings::{IndexerProfile, TlsSecurity};
use crate::runtime::ensure_crypto_provider;

/// The user agent every request carries.
pub const USER_AGENT: &str = concat!("rustmission/", env!("CARGO_PKG_VERSION"));

/// The connect timeout of a tracker request.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The timeout of the whole tracker request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The largest answer the client will read.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// The message used when a tracker answers with a body too large to read.
pub const TOO_LARGE: &str = "the answer was too large";

/// The client used for one TLS policy.
fn client(profile: &IndexerProfile) -> Result<&'static Client, IndexerError> {
    fn build(insecure: bool) -> Result<Client, String> {
        ensure_crypto_provider();
        Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .pool_max_idle_per_host(1)
            .danger_accept_invalid_certs(insecure)
            .danger_accept_invalid_hostnames(insecure)
            // A tracker answers at the address the user configured. Following
            // a redirect would post the `apikey` query parameter to whatever
            // host the answer names, so a 3xx is a failure, not a hop
            // (docs/DECISIONS.md, 2026-10-20).
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error.to_string())
    }

    static STRICT: OnceLock<Result<Client, String>> = OnceLock::new();
    static INSECURE: OnceLock<Result<Client, String>> = OnceLock::new();
    let insecure = matches!(profile.tls_security, TlsSecurity::Insecure);
    let slot = if insecure {
        INSECURE.get_or_init(|| build(true))
    } else {
        STRICT.get_or_init(|| build(false))
    };
    slot.as_ref()
        .map_err(|_| IndexerError::new(IndexerErrorKind::Unknown))
}

/// Append the API key to a request URL.
///
/// A tracker that needs no key gets the URL it asked for; a tracker that needs
/// one unwraps the value here and nowhere else.
fn with_key(url: String, api_key: Option<&str>) -> String {
    match api_key.map(str::trim).filter(|key| !key.is_empty()) {
        Some(key) => format!(
            "{url}&apikey={}",
            utf8_percent_encode(key, NON_ALPHANUMERIC)
        ),
        None => url,
    }
}

/// GET a URL and return the body, capped in size.
async fn get(profile: &IndexerProfile, url: String) -> Result<String, IndexerError> {
    let response = client(profile)?
        .get(url)
        .send()
        .await
        .map_err(|error| transport_error(&error))?;
    let status = response.status();
    if status.is_redirection() {
        return Err(redirect_error());
    }
    let body = read_body(response).await?;

    if let Some(error) = parse_error(&body) {
        return Err(error);
    }
    if !status.is_success() {
        return Err(status_error(status));
    }
    Ok(body)
}

/// Read a body in chunks, refusing anything over [`MAX_BYTES`].
async fn read_body(mut response: reqwest::Response) -> Result<String, IndexerError> {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        let chunk = response
            .chunk()
            .await
            .map_err(|error| transport_error(&error))?;
        let Some(chunk) = chunk else {
            break;
        };
        if buffer.len() + chunk.len() > MAX_BYTES {
            return Err(IndexerError::with_detail(
                IndexerErrorKind::Response,
                TOO_LARGE,
            ));
        }
        buffer.extend_from_slice(&chunk);
    }
    String::from_utf8(buffer).map_err(|_| {
        IndexerError::with_detail(IndexerErrorKind::Response, "the answer was not text")
    })
}

/// The sentence for a tracker that answered with a redirect.
///
/// The address is deliberately not repeated: it is the tracker's, and the point
/// of refusing is that this request is not going there.
fn redirect_error() -> IndexerError {
    IndexerError::with_detail(
        IndexerErrorKind::Response,
        "the tracker redirected the request",
    )
}

/// A sentence for an HTTP status that carried no Torznab error document.
fn status_error(status: StatusCode) -> IndexerError {
    if status.is_redirection() {
        return redirect_error();
    }
    match status.as_u16() {
        401 | 403 => IndexerError::new(IndexerErrorKind::Authentication),
        429 => IndexerError::with_detail(IndexerErrorKind::Server, "request limit reached"),
        _ => IndexerError::new(IndexerErrorKind::Server),
    }
}

/// Classify a transport failure without ever repeating the URL.
fn transport_error(error: &reqwest::Error) -> IndexerError {
    if error.is_timeout() {
        return IndexerError::new(IndexerErrorKind::Timeout);
    }
    if error.is_connect() {
        // A TLS failure also reports as a connect error; reqwest keeps the
        // reason in the source chain, which never holds the URL.
        let text = error.to_string().to_lowercase();
        if text.contains("certificate")
            || text.contains("tls")
            || text.contains("ssl")
            || text.contains("handshake")
        {
            return IndexerError::new(IndexerErrorKind::Tls);
        }
        return IndexerError::new(IndexerErrorKind::Unreachable);
    }
    if error.is_body() || error.is_decode() {
        return IndexerError::new(IndexerErrorKind::Response);
    }
    IndexerError::new(IndexerErrorKind::Unknown)
}

/// Fetch and parse a tracker's capabilities.
pub async fn fetch_caps(
    profile: &IndexerProfile,
    api_key: Option<&str>,
) -> Result<IndexerCaps, IndexerError> {
    let url = caps_url(profile).ok_or_else(|| {
        IndexerError::with_detail(IndexerErrorKind::Response, "the tracker URL is not a URL")
    })?;
    let body = get(profile, with_key(url, api_key)).await?;
    parse_caps(&body)
}

/// Run one search against one tracker.
pub async fn search(
    profile: &IndexerProfile,
    request: &SearchRequest,
    api_key: Option<&str>,
) -> Result<Vec<Release>, IndexerError> {
    let url = search_url(profile, request).ok_or_else(|| {
        IndexerError::with_detail(IndexerErrorKind::Response, "the tracker URL is not a URL")
    })?;
    let body = get(profile, with_key(url, api_key)).await?;
    parse_search(&body, &profile.id, &profile.display_name())
}
