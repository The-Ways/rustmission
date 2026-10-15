//! The Transmission RPC client: transport, CSRF handshake, authentication, and
//! the strict success rule (FR-002 - FR-006, FR-015, FR-016).
//!
//! This module is the only place that knows about HTTP. The worker owns one
//! client per connection; nothing above it sees a reqwest type.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use reqwest::{Client, StatusCode};
use serde_json::{json, Value};

use crate::persist::settings::{certs_dir, ServerProfile, TlsSecurity};
use crate::transmission::error::{ErrorKind, RpcError};

/// The connect/login timeout: the first request of a connection (FR-016).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The timeout for every request after the connection is up.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The header Transmission uses for its CSRF token.
pub const SESSION_HEADER: &str = "X-Transmission-Session-Id";

/// The user agent every request carries.
pub const USER_AGENT: &str = concat!("rustmission/", env!("CARGO_PKG_VERSION"));

/// The message used when the daemon never revealed its version (FR-006).
pub const MISSING_VERSION: &str = "Transmission did not return its version";

/// Install the rustls crypto provider exactly once per process.
///
/// reqwest is built with the provider-agnostic `rustls-no-provider` feature so
/// the build never compiles aws-lc-sys; the provider therefore has to be
/// selected explicitly before the first TLS handshake.
fn ensure_crypto_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// A raw RPC reply: the daemon's result string plus its arguments.
#[derive(Debug, Clone)]
pub struct RpcReply {
    /// The result field, verbatim.
    pub result: String,
    /// The arguments object, or null when the daemon sent none.
    pub arguments: Value,
}

impl RpcReply {
    /// True when the daemon reported success - the only accepted value (FR-005).
    pub fn is_success(&self) -> bool {
        self.result == "success"
    }

    /// The arguments, or the mapped error when the daemon did not report success.
    pub fn into_arguments(self) -> Result<Value, RpcError> {
        if self.is_success() {
            Ok(self.arguments)
        } else {
            Err(RpcError::new(ErrorKind::Response, self.result))
        }
    }
}

/// What a successful session-get told us about the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonInfo {
    /// The daemon version, never blank (FR-006).
    pub version: String,
}

/// One connection to one daemon.
pub struct RpcClient {
    http: Client,
    endpoint: String,
    session_id: Mutex<Option<String>>,
    username: String,
    password: Option<String>,
}

impl std::fmt::Debug for RpcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RpcClient")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl RpcClient {
    /// Build a client for a profile, applying its transport security choices.
    ///
    /// Verification stays on unless the profile explicitly opted into
    /// `insecure`; a trusted certificate is added as an extra root while
    /// verification remains enabled (FR-015).
    pub fn new(profile: &ServerProfile, password: Option<&str>) -> Result<Self, RpcError> {
        ensure_crypto_provider();
        let endpoint = profile.endpoint();
        let mut builder = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_max_idle_per_host(1)
            .redirect(reqwest::redirect::Policy::none());

        match profile.tls_security {
            TlsSecurity::Insecure => {
                builder = builder
                    .danger_accept_invalid_certs(true)
                    .danger_accept_invalid_hostnames(true);
            }
            TlsSecurity::Default => {
                if let Some(fingerprint) = profile.certificate_fingerprint.as_deref() {
                    if !fingerprint.is_empty() {
                        let path = certs_dir().join(format!("{fingerprint}.pem"));
                        let pem = std::fs::read(&path).map_err(|_| {
                            RpcError::new(
                                ErrorKind::Tls,
                                format!("The trusted certificate {fingerprint} could not be read."),
                            )
                        })?;
                        let mut roots = Vec::new();
                        for certificate in rustls_pemfile::certs(&mut pem.as_slice()) {
                            let der = certificate.map_err(|error| {
                                RpcError::new(
                                    ErrorKind::Tls,
                                    format!("The trusted certificate is not valid PEM: {error}"),
                                )
                            })?;
                            roots.push(reqwest::Certificate::from_der(der.as_ref()).map_err(
                                |error| {
                                    RpcError::new(
                                        ErrorKind::Tls,
                                        format!("The trusted certificate is not usable: {error}"),
                                    )
                                },
                            )?);
                        }
                        if roots.is_empty() {
                            return Err(RpcError::new(
                                ErrorKind::Tls,
                                "The trusted certificate file holds no certificate.",
                            ));
                        }
                        builder = builder.tls_certs_merge(roots);
                    }
                }
            }
        }

        let http = builder
            .build()
            .map_err(|error| RpcError::new(ErrorKind::Address, error.to_string()))?;
        Ok(Self {
            http,
            endpoint,
            session_id: Mutex::new(None),
            username: profile.username.trim().to_string(),
            password: password.map(str::to_string),
        })
    }

    /// The endpoint this client talks to.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The daemon version and the rest of session-get (FR-006).
    pub async fn connect(&self) -> Result<DaemonInfo, RpcError> {
        let arguments = self.session_get().await?;
        let version = arguments
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        if version.is_empty() {
            return Err(RpcError::new(ErrorKind::Response, MISSING_VERSION));
        }
        Ok(DaemonInfo { version })
    }

    /// session-get, with the connect timeout applied (FR-016).
    pub async fn session_get(&self) -> Result<Value, RpcError> {
        self.call_with_timeout("session-get", json!({}), CONNECT_TIMEOUT)
            .await?
            .into_arguments()
    }

    /// A request after the connection is up, with the request timeout applied.
    pub async fn request(&self, method: &str, arguments: Value) -> Result<Value, RpcError> {
        self.call_with_timeout(method, arguments, REQUEST_TIMEOUT)
            .await?
            .into_arguments()
    }

    /// The same as request but without unwrapping the result, so the add path
    /// can recognise torrent-duplicate.
    pub async fn call(&self, method: &str, arguments: Value) -> Result<RpcReply, RpcError> {
        self.call_with_timeout(method, arguments, REQUEST_TIMEOUT)
            .await
    }

    /// One RPC call: POST the body, retry once on 409, and map every failure.
    pub async fn call_with_timeout(
        &self,
        method: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<RpcReply, RpcError> {
        // The body is serialized once and re-sent byte for byte on the CSRF
        // retry, because Transmission hashes the body it was given (FR-004).
        let body = json!({ "method": method, "arguments": arguments }).to_string();

        let first = self.post(&body, timeout).await?;
        if first.status() != StatusCode::CONFLICT {
            return self.read_reply(first).await;
        }

        // 409 is the CSRF handshake, never a user-visible error.
        let challenge = first
            .headers()
            .get(SESSION_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let Some(challenge) = challenge else {
            return Err(RpcError::new(
                ErrorKind::Response,
                "Transmission asked for a session id without sending one.",
            ));
        };
        if let Ok(mut slot) = self.session_id.lock() {
            *slot = Some(challenge);
        }

        let second = self.post(&body, timeout).await?;
        if second.status() == StatusCode::CONFLICT {
            return Err(RpcError::new(
                ErrorKind::Response,
                "Transmission rejected the session id twice.",
            ));
        }
        self.read_reply(second).await
    }

    /// POST one body with the current session id, mapping transport failures.
    async fn post(&self, body: &str, timeout: Duration) -> Result<reqwest::Response, RpcError> {
        let mut request = self
            .http
            .post(&self.endpoint)
            .timeout(timeout)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string());
        if !self.username.is_empty() || self.password.is_some() {
            request = request.basic_auth(self.username.clone(), self.password.clone());
        }
        if let Ok(slot) = self.session_id.lock() {
            if let Some(session_id) = slot.as_deref() {
                request = request.header(SESSION_HEADER, session_id);
            }
        }
        request.send().await.map_err(map_transport_error)
    }

    /// Turn a non-409 response into a reply or a mapped error.
    async fn read_reply(&self, response: reqwest::Response) -> Result<RpcReply, RpcError> {
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(RpcError::new(
                ErrorKind::Authentication,
                "Incorrect username or password.",
            ));
        }
        if status.is_server_error() {
            return Err(RpcError::new(
                ErrorKind::Server,
                format!("Transmission answered with HTTP {status}."),
            ));
        }
        if !status.is_success() {
            return Err(RpcError::new(
                ErrorKind::Response,
                format!("Transmission answered with HTTP {status}."),
            ));
        }
        let text = response.text().await.map_err(|error| {
            RpcError::new(
                ErrorKind::Response,
                format!("The reply could not be read: {error}"),
            )
        })?;
        let document: Value = serde_json::from_str(&text).map_err(|error| {
            RpcError::new(
                ErrorKind::Response,
                format!("The reply was not JSON: {error}"),
            )
        })?;
        let result = document
            .get("result")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                RpcError::new(ErrorKind::Response, "The reply carried no result field.")
            })?
            .to_string();
        let arguments = document.get("arguments").cloned().unwrap_or(Value::Null);
        Ok(RpcReply { result, arguments })
    }
}

/// Map a transport failure onto the documented error kinds (FR-019).
pub fn map_transport_error(error: reqwest::Error) -> RpcError {
    if error.is_timeout() {
        return RpcError::new(ErrorKind::Timeout, error.to_string());
    }
    if let Some(status) = error.status() {
        return match status {
            StatusCode::UNAUTHORIZED => {
                RpcError::new(ErrorKind::Authentication, "Incorrect username or password.")
            }
            _ if status.is_server_error() => RpcError::new(ErrorKind::Server, error.to_string()),
            _ => RpcError::new(ErrorKind::Response, error.to_string()),
        };
    }
    if error.is_builder() {
        return RpcError::new(ErrorKind::Address, error.to_string());
    }
    if looks_like_tls(&error) {
        return RpcError::new(ErrorKind::Tls, error.to_string());
    }
    if error.is_connect() {
        return RpcError::new(ErrorKind::Unreachable, error.to_string());
    }
    if error.is_decode() || error.is_body() {
        return RpcError::new(ErrorKind::Response, error.to_string());
    }
    RpcError::new(ErrorKind::Unknown, error.to_string())
}

/// Whether a transport failure came from the TLS handshake.
///
/// reqwest folds certificate failures into its connect error, so the chain has
/// to be inspected to tell "no route to host" from "untrusted certificate".
fn looks_like_tls(error: &reqwest::Error) -> bool {
    let mut current: Option<&(dyn std::error::Error + 'static)> = Some(error);
    let mut depth = 0;
    while let Some(source) = current {
        let text = source.to_string();
        let lowered = text.to_ascii_lowercase();
        if lowered.contains("certificate")
            || lowered.contains("handshake")
            || lowered.contains("tls")
            || lowered.contains("ssl")
            || lowered.contains("unknownissuer")
            || lowered.contains("notvalidforname")
        {
            return true;
        }
        current = source.source();
        depth += 1;
        if depth > 8 {
            break;
        }
    }
    false
}
