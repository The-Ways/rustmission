//! The update check (FR-130, docs/desktop.md §Updates).
//!
//! One GET against the GitHub releases API; the reply is parsed against the
//! running version. Nothing is ever downloaded or replaced: when a newer
//! release exists, the application only points the user at its release page.

use std::sync::OnceLock;
use std::time::Duration;

use serde_json::Value;

/// The GitHub releases API endpoint for the newest release.
pub const RELEASES_API: &str = "https://api.github.com/repos/The-Ways/rustmission/releases/latest";

/// The user agent every request carries; GitHub rejects requests without one.
const USER_AGENT: &str = concat!("rustmission/", env!("CARGO_PKG_VERSION"));

/// The connect timeout of the update request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The timeout of the whole update request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// A newer release found on the feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// The newer version, without a leading `v`.
    pub version: String,
    /// The release page to open.
    pub url: String,
}

/// Install the rustls crypto provider exactly once per process.
///
/// reqwest is built with the provider-agnostic `rustls-no-provider` feature so
/// the build never compiles aws-lc-sys; the provider therefore has to be
/// selected explicitly before the first TLS handshake. The update check can
/// run before any RPC client was built (on launch, with no connection), so it
/// installs the provider itself; `install_default` reports an error on a
/// second call, which is ignored, so this and the copy in `client.rs` cannot
/// conflict.
pub(crate) fn ensure_crypto_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Compare a release payload against the running version (FR-130).
///
/// `tag_name` (a leading `v` is dropped) must parse as a semver strictly
/// greater than `current`, in which case the tagged version and `html_url`
/// come back; an equal or lower tag is `None`. An unparsable `current`
/// version means "no update"; a body that is not a JSON object, or that
/// misses one of the two keys, or that names a tag that is not a version, is
/// an error.
pub fn parse_release(current: &str, body: &str) -> Result<Option<UpdateInfo>, String> {
    let Ok(current) = semver::Version::parse(current) else {
        // The running build has no comparable version; nothing can be newer.
        return Ok(None);
    };
    let document: Value = serde_json::from_str(body)
        .map_err(|error| format!("The release feed did not answer with valid JSON ({error})."))?;
    let Value::Object(fields) = document else {
        return Err("The release feed did not answer with a JSON object.".to_string());
    };
    let tag = fields
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "The release feed has no tag_name.".to_string())?;
    let url = fields
        .get("html_url")
        .and_then(Value::as_str)
        .ok_or_else(|| "The release feed has no html_url.".to_string())?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let released = semver::Version::parse(version)
        .map_err(|_| format!("The release tag {tag:?} is not a version."))?;

    if released > current {
        Ok(Some(UpdateInfo {
            version: version.to_string(),
            url: url.to_string(),
        }))
    } else {
        Ok(None)
    }
}

/// GET `base_url` and compare its payload with the running version (FR-130).
///
/// The production call is `check_at(current, RELEASES_API)`. Nothing but this
/// one request is ever made: there is no download path here and no code that
/// would replace the binary.
pub async fn check_at(current: &str, base_url: &str) -> Result<Option<UpdateInfo>, String> {
    ensure_crypto_provider();
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|error| format!("The update check could not start ({error})."))?;
    let response = client
        .get(base_url)
        .send()
        .await
        .map_err(|error| format!("The release feed could not be reached ({error})."))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("The release feed answered with HTTP {status}."));
    }
    let body = response
        .text()
        .await
        .map_err(|error| format!("The release feed reply could not be read ({error})."))?;
    parse_release(current, &body)
}
