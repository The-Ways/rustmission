//! The Transmission RPC client: transport, CSRF handshake, authentication, and
//! the strict success rule (FR-002 - FR-006, FR-015, FR-016).
//!
//! This module is the only place that knows about HTTP. The worker owns one
//! client per connection; nothing above it sees a reqwest type.

use std::fmt::Write as _;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use reqwest::{Client, StatusCode};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::persist::settings::{
    certs_dir, read_certificate_pem, ServerProfile, Settings, TlsSecurity, TrustedCertificate,
};
use crate::transmission::error::{ErrorKind, RpcError};
use crate::transmission::types::CertificateDescription;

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
                if trusted_certificate_path(profile).is_some() {
                    let fingerprint = profile
                        .certificate_fingerprint
                        .as_deref()
                        .unwrap_or_default();
                    let pem = read_certificate_pem(fingerprint)
                        .map_err(|message| RpcError::new(ErrorKind::Tls, message))?;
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

// ---------------------------------------------------------------------------
// Certificate inspection and trust (FR-017, FR-018, docs/desktop.md
// §Certificates)
//
// The section lives next to the transport it inspects: it is the only other
// place that speaks TLS, its fetch is never a connection attempt, and the
// certificate's DER never leaves this layer - the interface only ever sees the
// description below.
// ---------------------------------------------------------------------------

/// The PEM block markers a trusted certificate file is written with.
const PEM_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const PEM_END: &str = "-----END CERTIFICATE-----";

/// The SHA-256 of a DER certificate as lower-case hex with no separators: the
/// identity of a trust decision and the name of its PEM file (FR-018).
pub fn certificate_fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    let mut fingerprint = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(fingerprint, "{byte:02x}");
    }
    fingerprint
}

/// Encode DER as a PEM certificate block, ready for `certs/<fingerprint>.pem`.
pub fn certificate_pem(der: &[u8]) -> String {
    use base64::Engine as _;

    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    let mut pem = String::with_capacity(encoded.len() + encoded.len() / 64 + 64);
    pem.push_str(PEM_BEGIN);
    pem.push('\n');
    for line in encoded.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(line).unwrap_or_default());
        pem.push('\n');
    }
    pem.push_str(PEM_END);
    pem.push('\n');
    pem
}

/// Describe the six fields the trust modal shows (FR-017).
pub fn describe_certificate(der: &[u8]) -> Result<CertificateDescription, RpcError> {
    let fields = parse_certificate(der)?;
    Ok(CertificateDescription {
        subject_common_name: fields.subject_common_name.unwrap_or_default(),
        issuer_common_name: fields.issuer_common_name.unwrap_or_default(),
        fingerprint_sha256: certificate_fingerprint(der),
        valid_from: crate::format::format_date_local(fields.not_before),
        valid_to: crate::format::format_date_local(fields.not_after),
        // A certificate that signs itself encodes its subject and issuer
        // identically.
        self_signed: fields.subject == fields.issuer,
    })
}

/// The notBefore/notAfter pair as unix seconds, for the settings record.
pub fn certificate_validity(der: &[u8]) -> Result<(i64, i64), RpcError> {
    let fields = parse_certificate(der)?;
    Ok((fields.not_before, fields.not_after))
}

/// The PEM a profile's trust decision selects, if any (FR-018).
///
/// The file lives in the configuration directory's `certs` folder; only the
/// profile that carries the fingerprint uses it, and only while verification
/// is on.
pub fn trusted_certificate_path(profile: &ServerProfile) -> Option<PathBuf> {
    let fingerprint = profile.certificate_fingerprint.as_deref()?;
    if fingerprint.is_empty() {
        return None;
    }
    Some(certs_dir().join(format!("{fingerprint}.pem")))
}

/// Write the PEM, record the fingerprint on the profile, and note the decision
/// in the document (FR-018, docs/desktop.md §Certificates).
///
/// `tls_security` is never touched: trusting a certificate keeps verification
/// on with that certificate as an additional root, and insecure TLS stays a
/// separate explicit action. The certificate directory is a parameter so the
/// decision can be exercised without the real configuration directory.
pub fn trust_certificate(
    settings: &mut Settings,
    server_id: &str,
    der: &[u8],
    certs_directory: &Path,
) -> Result<String, RpcError> {
    let description = describe_certificate(der)?;
    let (not_before, not_after) = certificate_validity(der)?;
    if settings.server(server_id).is_none() {
        return Err(der_error("The server no longer exists."));
    }

    let fingerprint = description.fingerprint_sha256.clone();
    let pem_path = certs_directory.join(format!("{fingerprint}.pem"));
    std::fs::create_dir_all(certs_directory)
        .and_then(|_| std::fs::write(&pem_path, certificate_pem(der)))
        .map_err(|error| {
            RpcError::new(
                ErrorKind::Tls,
                format!("The certificate could not be saved: {error}"),
            )
        })?;

    if let Some(profile) = settings.server_mut(server_id) {
        profile.certificate_fingerprint = Some(fingerprint.clone());
    }
    let record = TrustedCertificate {
        fingerprint_sha256: fingerprint.clone(),
        pem_path: format!("certs/{fingerprint}.pem"),
        subject: description.subject_common_name.clone(),
        issuer: description.issuer_common_name.clone(),
        not_before,
        not_after,
        self_signed: description.self_signed,
    };
    match settings
        .certificates
        .iter_mut()
        .find(|certificate| certificate.fingerprint_sha256 == fingerprint)
    {
        Some(existing) => *existing = record,
        None => settings.certificates.push(record),
    }
    Ok(fingerprint)
}

/// Fetch the certificate a server presents, without trusting it and without
/// treating the exchange as a connection (FR-017, docs/desktop.md
/// §Certificates: "Fetch the peer certificate without treating it as
/// success").
///
/// This is a diagnostic fetch: a TCP connection and a rustls handshake whose
/// verifier accepts and captures whatever the peer presents. The DER is
/// returned for description only; no request is ever sent over it, and its
/// success is never a connection result.
pub fn fetch_peer_certificate(profile: &ServerProfile) -> Result<Vec<u8>, RpcError> {
    ensure_crypto_provider();
    let address = resolve_address(profile)?;
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|error| RpcError::new(ErrorKind::Unreachable, error.to_string()))?;
    let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));

    let verifier = Arc::new(CapturingVerifier::default());
    let config = ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let server_name = ServerName::try_from(profile.host.clone())
        .map_err(|error| RpcError::new(ErrorKind::Address, error.to_string()))?;
    let connection = ClientConnection::new(Arc::new(config), server_name)
        .map_err(|error| RpcError::new(ErrorKind::Tls, error.to_string()))?;

    let mut stream = rustls::StreamOwned::new(connection, stream);
    let mut failure = None;
    while stream.conn.is_handshaking() {
        if let Err(error) = stream.conn.complete_io(&mut stream.sock) {
            failure = Some(error);
            break;
        }
    }

    // The Certificate message is processed before a handshake can fail for a
    // later reason (a missing client certificate, an aborted flight), so a
    // captured chain is returned even then.
    let captured = verifier
        .presented
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    match captured {
        Some(chain) => chain
            .into_iter()
            .next()
            .map(|certificate| certificate.to_vec())
            .ok_or_else(|| der_error("The peer presented no certificate.")),
        None => {
            let error = failure.unwrap_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "The TLS handshake did not finish.",
                )
            });
            let kind = match error.kind() {
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => ErrorKind::Timeout,
                _ => ErrorKind::Tls,
            };
            Err(RpcError::new(kind, error.to_string()))
        }
    }
}

/// Run the diagnostic fetch off the worker's async threads: it blocks on DNS
/// and on the handshake, which must not stall the command loop.
pub async fn fetch_peer_certificate_async(profile: &ServerProfile) -> Result<Vec<u8>, RpcError> {
    let profile = profile.clone();
    tokio::task::spawn_blocking(move || fetch_peer_certificate(&profile))
        .await
        .map_err(|error| RpcError::new(ErrorKind::Unknown, error.to_string()))?
}

/// The first resolved address of the profile's host and port.
fn resolve_address(profile: &ServerProfile) -> Result<SocketAddr, RpcError> {
    (profile.host.as_str(), profile.port)
        .to_socket_addrs()
        .map_err(|error| RpcError::new(ErrorKind::Unreachable, error.to_string()))?
        .next()
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::Unreachable,
                "The server address did not resolve.",
            )
        })
}

/// The verifier of the diagnostic fetch: it accepts and captures.
///
/// It is never used for a connection: the fetch it serves exists to show the
/// certificate to the user, and the connection that follows a trust decision
/// is built by [`RpcClient::new`] with ordinary verification.
#[derive(Debug, Default)]
struct CapturingVerifier {
    presented: Mutex<Option<Vec<CertificateDer<'static>>>>,
}

impl ServerCertVerifier for CapturingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let mut chain = Vec::with_capacity(intermediates.len() + 1);
        chain.push(end_entity.clone().into_owned());
        chain.extend(intermediates.iter().map(|der| der.clone().into_owned()));
        if let Ok(mut slot) = self.presented.lock() {
            *slot = Some(chain);
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// The DER reader's error kind: every parse failure is a TLS failure for the
/// caller, which falls back to the ordinary failure report.
fn der_error(detail: &str) -> RpcError {
    RpcError::new(ErrorKind::Tls, detail)
}

/// One DER element: its tag byte and the raw value bytes.
struct DerElement<'a> {
    tag: u8,
    value: &'a [u8],
}

/// The smallest DER reader the certificate fields need.
///
/// Definite lengths only, exactly as X.509 uses them; anything this reader
/// cannot parse fails the fetch rather than being guessed.
struct DerReader<'a> {
    input: &'a [u8],
    position: usize,
}

impl<'a> DerReader<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self { input, position: 0 }
    }

    fn is_empty(&self) -> bool {
        self.position >= self.input.len()
    }

    fn read(&mut self) -> Result<DerElement<'a>, RpcError> {
        let tag = *self
            .input
            .get(self.position)
            .ok_or_else(|| der_error("The certificate data ended early."))?;
        let first = *self
            .input
            .get(self.position + 1)
            .ok_or_else(|| der_error("The certificate data ended early."))?;
        self.position += 2;
        let length = if first & 0x80 == 0 {
            usize::from(first)
        } else {
            let count = usize::from(first & 0x7f);
            if count == 0 || count > std::mem::size_of::<usize>() {
                return Err(der_error(
                    "The certificate data holds an unsupported length.",
                ));
            }
            let mut length = 0usize;
            for _ in 0..count {
                let byte = *self
                    .input
                    .get(self.position)
                    .ok_or_else(|| der_error("The certificate data ended early."))?;
                length = (length << 8) | usize::from(byte);
                self.position += 1;
            }
            length
        };
        let end = self
            .position
            .checked_add(length)
            .filter(|end| *end <= self.input.len())
            .ok_or_else(|| der_error("The certificate data ended early."))?;
        let value = &self.input[self.position..end];
        self.position = end;
        Ok(DerElement { tag, value })
    }
}

const TAG_SEQUENCE: u8 = 0x30;
const TAG_SET: u8 = 0x31;
const TAG_OID: u8 = 0x06;
const TAG_UTC_TIME: u8 = 0x17;
const TAG_GENERALIZED_TIME: u8 = 0x18;
/// [0] EXPLICIT: the optional version at the head of a tbsCertificate.
const TAG_VERSION: u8 = 0xa0;
/// OID 2.5.4.3: commonName.
const OID_COMMON_NAME: &[u8] = &[0x55, 0x04, 0x03];

/// The certificate fields the description needs, borrowing the DER.
struct CertificateFields<'a> {
    subject: &'a [u8],
    issuer: &'a [u8],
    subject_common_name: Option<String>,
    issuer_common_name: Option<String>,
    not_before: i64,
    not_after: i64,
}

/// Walk tbsCertificate for the six fields.
fn parse_certificate(der: &[u8]) -> Result<CertificateFields<'_>, RpcError> {
    let mut outer = DerReader::new(der);
    let certificate = outer.read()?;
    expect_tag(&certificate, TAG_SEQUENCE, "outer sequence")?;
    let mut body = DerReader::new(certificate.value);
    let tbs = body.read()?;
    expect_tag(&tbs, TAG_SEQUENCE, "tbsCertificate")?;

    let mut fields = DerReader::new(tbs.value);
    let first = fields.read()?;
    let _serial = if first.tag == TAG_VERSION {
        fields.read()?
    } else {
        first
    };
    let _signature_algorithm = fields.read()?;
    let issuer = fields.read()?;
    expect_tag(&issuer, TAG_SEQUENCE, "issuer")?;
    let validity = fields.read()?;
    expect_tag(&validity, TAG_SEQUENCE, "validity")?;
    let subject = fields.read()?;
    expect_tag(&subject, TAG_SEQUENCE, "subject")?;

    let (not_before, not_after) = validity_window(validity.value)?;
    Ok(CertificateFields {
        subject: subject.value,
        issuer: issuer.value,
        subject_common_name: common_name(subject.value)?,
        issuer_common_name: common_name(issuer.value)?,
        not_before,
        not_after,
    })
}

/// The commonName of a Name's RDNSequence body, if it has one.
fn common_name(rdn_sequence: &[u8]) -> Result<Option<String>, RpcError> {
    let mut rdns = DerReader::new(rdn_sequence);
    while !rdns.is_empty() {
        let set = rdns.read()?;
        expect_tag(&set, TAG_SET, "relative distinguished name")?;
        let mut attributes = DerReader::new(set.value);
        while !attributes.is_empty() {
            let attribute = attributes.read()?;
            expect_tag(&attribute, TAG_SEQUENCE, "attribute")?;
            let mut pair = DerReader::new(attribute.value);
            let oid = pair.read()?;
            expect_tag(&oid, TAG_OID, "attribute type")?;
            let value = pair.read()?;
            if oid.value == OID_COMMON_NAME {
                // The directory string types are UTF-8-compatible in practice;
                // anything else is read lossily rather than refused.
                return Ok(Some(String::from_utf8_lossy(value.value).into_owned()));
            }
        }
    }
    Ok(None)
}

/// notBefore and notAfter as unix seconds.
fn validity_window(validity: &[u8]) -> Result<(i64, i64), RpcError> {
    let mut reader = DerReader::new(validity);
    let not_before = reader.read()?;
    let not_after = reader.read()?;
    Ok((time_to_unix(&not_before)?, time_to_unix(&not_after)?))
}

/// A UTCTime or GeneralizedTime as unix seconds; the trailing Z is the only
/// zone X.509 permits.
fn time_to_unix(element: &DerElement<'_>) -> Result<i64, RpcError> {
    let raw = std::str::from_utf8(element.value)
        .map_err(|_| der_error("The certificate's validity is not ASCII."))?;
    // A trailing Z is required; fractional seconds are legal in GeneralizedTime
    // and irrelevant here.
    let text = raw.trim_end_matches('Z').split('.').next().unwrap_or(raw);
    let digits = |start: usize, len: usize| -> Result<i64, RpcError> {
        text.get(start..start + len)
            .and_then(|part| part.parse::<i64>().ok())
            .ok_or_else(|| der_error("The certificate's validity is malformed."))
    };
    let (year, offset) = match element.tag {
        TAG_UTC_TIME => {
            let year = digits(0, 2)?;
            (if year >= 50 { 1900 + year } else { 2000 + year }, 2)
        }
        TAG_GENERALIZED_TIME => (digits(0, 4)?, 4),
        _ => {
            return Err(der_error(
                "The certificate's validity uses an unknown time format.",
            ))
        }
    };
    let month = digits(offset, 2)? as u8;
    let day = digits(offset + 2, 2)? as u8;
    let hour = digits(offset + 4, 2)? as u8;
    let minute = digits(offset + 6, 2)? as u8;
    let second = if text.len() >= offset + 10 {
        digits(offset + 8, 2)? as u8
    } else {
        0
    };
    let date = time::Date::from_calendar_date(
        year as i32,
        time::Month::try_from(month)
            .map_err(|_| der_error("The certificate's validity is not a real month."))?,
        day,
    )
    .map_err(|_| der_error("The certificate's validity is not a real date."))?;
    let clock = time::Time::from_hms(hour, minute, second)
        .map_err(|_| der_error("The certificate's validity is not a real time."))?;
    Ok(time::PrimitiveDateTime::new(date, clock)
        .assume_utc()
        .unix_timestamp())
}

fn expect_tag(element: &DerElement<'_>, tag: u8, what: &str) -> Result<(), RpcError> {
    if element.tag == tag {
        Ok(())
    } else {
        Err(der_error(&format!(
            "The certificate's {what} is malformed."
        )))
    }
}
