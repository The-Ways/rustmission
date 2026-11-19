//! Downloading a `.torrent` URL the daemon could not fetch itself (FR-079).
//!
//! Transmission normally resolves a `filename` URL on its own. When it reports
//! `gotMetadataFromURL: ...` instead - an installation with no outbound access,
//! or a link that answers with something unexpected - the application fetches
//! the URL here and retries the add with the base64 `metainfo` a `.torrent`
//! file would send. The bytes are bounded in time and in size, and a body that
//! does not read as a torrent is reported rather than sent on.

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

/// The message a body past the size cap produces.
pub const TOO_LARGE: &str = "The .torrent download is too large to use.";

/// What downloading a torrent URL produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchOutcome {
    /// A bencoded torrent, already base64-encoded for the `metainfo` argument.
    Torrent(String),
    /// The body was not a torrent - most often the web page a link pointed at.
    NotATorrent,
    /// The download itself could not be made.
    Failed(String),
}

/// Download `url` and decide whether it is a `.torrent` (FR-079).
pub async fn fetch_torrent(url: &str) -> FetchOutcome {
    // The download may be the first TLS handshake of the process, so the
    // rustls provider is installed here exactly as the update check does.
    super::update::ensure_crypto_provider();
    let client = match reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
    {
        Ok(client) => client,
        Err(error) => {
            return FetchOutcome::Failed(format!(
                "The .torrent download could not start ({error})."
            ))
        }
    };
    let mut response = match client.get(url).send().await {
        Ok(response) => response,
        Err(error) => {
            return FetchOutcome::Failed(format!(
                "The .torrent at {url} could not be reached ({error})."
            ))
        }
    };
    let status = response.status();
    if !status.is_success() {
        return FetchOutcome::Failed(format!(
            "The .torrent at {url} answered with HTTP {status}."
        ));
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
                return FetchOutcome::Failed(format!(
                    "The .torrent at {url} could not be read ({error})."
                ))
            }
        }
    }
    classify(&bytes)
}

/// Decide what a downloaded body is (FR-079).
///
/// A bencoded document with an `info` dictionary is a torrent and is encoded
/// for the `metainfo` argument; anything else is not retried.
pub fn classify(bytes: &[u8]) -> FetchOutcome {
    if is_torrent_bytes(bytes) {
        FetchOutcome::Torrent(encode_metainfo_base64(bytes))
    } else {
        FetchOutcome::NotATorrent
    }
}
