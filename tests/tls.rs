//! Certificate trust: the diagnostic fetch, the description the modal shows,
//! the PEM a trust decision writes, and the one-retry budget (FR-017, FR-018,
//! T083).
//!
//! Coverage note. The embedded self-signed certificate below is a real one,
//! generated at authoring time with
//!
//! ```text
//! openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
//!     -subj "/CN=rustmission-test" -keyout key.pem -out cert.pem
//! ```
//!
//! * The description, the fingerprint, the written PEM, and the recorded
//!   profile fields are covered against that certificate directly.
//! * The fetch is covered against a real rustls server built from the same
//!   certificate and key, both directly and through the worker.
//! * The retry budget is covered through the pure decision helper the connect
//!   path uses: counting attempts inside the worker would need the worker to
//!   write a trusted PEM into the real configuration directory, which a test
//!   must not do. The helper is the same call the worker makes, so the budget
//!   is asserted where it is decided.

use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rustmission::persist::settings::{
    certs_dir, ServerProfile, Settings, SettingsStore, TlsSecurity,
};
use rustmission::transmission::client::{self, RpcClient};
use rustmission::transmission::error::{ErrorKind, RpcError};
use rustmission::transmission::session::{self, EventStream};
use rustmission::transmission::types::{Command, ConnectionState, Event};

/// A real self-signed certificate, subject and issuer CN `rustmission-test`.
const CERTIFICATE_PEM: &str = "\
-----BEGIN CERTIFICATE-----
MIIDFzCCAf+gAwIBAgIUCx9I0NokeacF4ESMUXnaR+X48NMwDQYJKoZIhvcNAQEL
BQAwGzEZMBcGA1UEAwwQcnVzdG1pc3Npb24tdGVzdDAeFw0yNjEwMTYwMDE5MjRa
Fw0zNjEwMTMwMDE5MjRaMBsxGTAXBgNVBAMMEHJ1c3RtaXNzaW9uLXRlc3QwggEi
MA0GCSqGSIb3DQEBAQUAA4IBDwAwggEKAoIBAQDM3REsNAYyVlqj2lr1Qy2GJlxR
iK7FjhMpSF1CukmqsnKo5i684VK8fp+Gtt4cM6pke/WTP9XGQCksX3kSWQ8ATPH2
VJtDJ8lCRyLmZN/fICymaQKL7gHMYNl+RcRXYgaju/2HG/x/Cn9TIkHQ1LaU4nnI
GmBmy5YoIFWTAkeKuyIohRrX3vLx2k46QUVoNMKIOm7MwkiANTg5lk3exXW+WGFn
jvacZ5x+kqc8tvhHT/27+7X58X+2zH2E3yTqRuNjh0SOM9eD+mnaIqenvPz2aar9
tATEusJWQpPzm23DyLN9AZsNnuOE7fb517qhuKp8LAkfrDgZh6W3YTe/6bNTAgMB
AAGjUzBRMB0GA1UdDgQWBBSf3Wx2/hCEnHS3ZFU1he17+1JJrTAfBgNVHSMEGDAW
gBSf3Wx2/hCEnHS3ZFU1he17+1JJrTAPBgNVHRMBAf8EBTADAQH/MA0GCSqGSIb3
DQEBCwUAA4IBAQDLW18V0gQZmDaejEaXWXoSUDPvtHc+VVT7/DtDvOUhm3RG/cVU
TPx042uLdRgo/qU/GPBm8LUP8jtJwpTr248LGBW8JFgdgkhfVy+G69MtxBvAftmp
jmh5AMUPyS3OAp8XS5bZBg0FZpfRSDdkwqz28YyoKtIGqXhVSFBp7iiK9hDEZiv5
bwSiFZoDUirQ3T3v6lK5NZpXFEvfAUrnTEIsqYOZ+dCHtA1XINkdoH2Ul7fd5rO9
qDLfCaE8bq2/kf03onaJ16/S2M5Bjcev2Zonk39RQ+vkM6aTwdYE6i4OifbqqcUt
AzD2X/jRsgUZ65l7J831LxPFFtRCiAo3QOAz
-----END CERTIFICATE-----
";

/// The private key of [`CERTIFICATE_PEM`], so the tests can serve it.
const PRIVATE_KEY_PEM: &str = "\
-----BEGIN PRIVATE KEY-----
MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQDM3REsNAYyVlqj
2lr1Qy2GJlxRiK7FjhMpSF1CukmqsnKo5i684VK8fp+Gtt4cM6pke/WTP9XGQCks
X3kSWQ8ATPH2VJtDJ8lCRyLmZN/fICymaQKL7gHMYNl+RcRXYgaju/2HG/x/Cn9T
IkHQ1LaU4nnIGmBmy5YoIFWTAkeKuyIohRrX3vLx2k46QUVoNMKIOm7MwkiANTg5
lk3exXW+WGFnjvacZ5x+kqc8tvhHT/27+7X58X+2zH2E3yTqRuNjh0SOM9eD+mna
IqenvPz2aar9tATEusJWQpPzm23DyLN9AZsNnuOE7fb517qhuKp8LAkfrDgZh6W3
YTe/6bNTAgMBAAECggEAGbY1ODhfVA9ag5jINGLLYpGLTKsRpGHXLdCTQ+i1jjhP
WRDAFPICvFL4GqRLmXvdNYyz9FiIBWslam2hIxhiYEXyqFlTaJ5PDYPNcYp/k+Ap
5R47ikHDoARtHQK3SHBZJ6ZUhOc8+C+NGMCtRKnYhd8sLF0tyY5hDjA2DU61Q/Kh
v2OpHUrE5LfEV7TJ02STIdHpF2BSPF6uVaEY5+AxDCdCcmtGMiIQLsXSHPSP6e67
WB+R/6ZqdgP7YTbt6a3K3NfA+Apys4OOmGaqarAZBuFx/t33yxJ2trCdW3CsWult
z7mC8VRsCAfY9upmIr7vAQg1YvmhNe9x52BK1wBxYQKBgQD0b7wEE57hfDSLkIGc
QtOUCymrysgA6bsgOYMqIaH3Nf1HdD9NKuhSnB3+2n4m2BdPex1chUOoWkG2pOu5
YhpkJW+fF7NpKg3DCFsI2VIOJm63/TlFBmjb8rH5bxAx+K2WfXGWg/IcZrp0cO9X
+vMuQNHARAyUKtPqC9+GBzQdzwKBgQDWjhT5BkbjiZZfioxyPR/o8ljrOHY5lN8Z
Jw8TsLz3R9E0ye0AoMFSkrewzeiTZoyMrQEO/dEB14HPt9VnHT49wo4Q8tjm7KHD
88TLNVZGnLHtY9ON9IdgZejeMu//IvFYDiY9YmVxNBMHE2fgGu6Yve3maLSMqmrz
cC3sll8XPQKBgGRSn6ZEr0b4hVBqxOdvfgsa8cVyetf1FjpJoI3gM+uUmxmCmqB/
Zc7SCHWbE3+53QdgDlL01yn3sVTXJ3B01UQZIVD4l0goXHGZslNVbpokJ/kX0zOD
R/JOD8HCVbFM0WIcpkwSZ4JEn24/E9zWQIzRScVRqJ//W+6JZPpLZpZ9AoGBAJBA
4Qr5VGohlI/SGFGqlSzK3EvyH1LhrAo+P53Og46Co78pUIbOjoxVBtoB5zBLj435
t697qa3iVm3xPLLib3mYuGnezUSdrrmPyS2TQ9mf+uUP7CoSUX7XpfTXLJNOzBOX
F9DHukqdZ3mna3y6vtbFRBFZLqMw5U2di9L42yBFAoGBAMHeO16srjhp+6sA+YR5
lGtK75lDhQlCmG4fkML2YEfq0/i54GPVfvLKGvTsW3WY616rIhKfC2nOVHaRoJ1K
UyXJzazsVp8VMIbawmgED9P9IoIlvsTFd6yYcnYuW1K7GubeY1qgdLpr5pOQMo1w
xWaYq+aMwUhEZtspJiROpqYs
-----END PRIVATE KEY-----
";

/// The DER encoding of [`CERTIFICATE_PEM`].
fn embedded_der() -> Vec<u8> {
    rustls_pemfile::certs(&mut CERTIFICATE_PEM.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .expect("the embedded certificate parses")
        .into_iter()
        .next()
        .expect("the embedded certificate holds one certificate")
        .to_vec()
}

#[test]
fn the_fingerprint_is_the_lowercase_hex_sha256_of_the_der() {
    use sha2::{Digest, Sha256};

    let der = embedded_der();
    // The expected value is computed independently of the implementation.
    let digest = Sha256::digest(&der);
    let expected: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();

    let fingerprint = client::certificate_fingerprint(&der);
    assert_eq!(fingerprint, expected);
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character)),
        "the fingerprint is lowercase hex with no separators: {fingerprint}"
    );

    // Stable across calls, and the description carries the same value.
    assert_eq!(client::certificate_fingerprint(&der), fingerprint);
    let description = client::describe_certificate(&der).expect("the certificate describes");
    assert_eq!(description.fingerprint_sha256, fingerprint);
}

#[test]
fn the_description_carries_the_common_names_and_the_validity_window() {
    let der = embedded_der();
    let description = client::describe_certificate(&der).expect("the certificate describes");

    assert_eq!(description.subject_common_name, "rustmission-test");
    assert_eq!(description.issuer_common_name, "rustmission-test");
    assert!(description.self_signed, "subject and issuer are identical");

    let (not_before, not_after) = client::certificate_validity(&der).expect("the window parses");
    assert!(not_before < not_after);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after 1970")
        .as_secs() as i64;
    assert!(
        not_before <= now && now <= not_after,
        "the embedded certificate is current"
    );

    // The window renders as the same short dates the rest of the interface uses.
    assert_eq!(
        description.valid_from,
        rustmission::format::format_date_local(not_before)
    );
    assert_eq!(
        description.valid_to,
        rustmission::format::format_date_local(not_after)
    );
    assert!(!description.valid_from.is_empty());
    assert!(!description.valid_to.is_empty());
}

#[test]
fn trusting_writes_the_pem_and_keeps_verification_on() {
    let directory = tempfile::tempdir().expect("tempdir");
    let der = embedded_der();
    let fingerprint = client::certificate_fingerprint(&der);

    let profile = ServerProfile {
        id: "server-one".to_string(),
        host: "nas.local".to_string(),
        protocol: "https".to_string(),
        ..ServerProfile::default()
    };
    let mut settings = Settings {
        servers: vec![profile],
        ..Settings::default()
    };

    let recorded = client::trust_certificate(&mut settings, "server-one", &der, directory.path())
        .expect("the trust decision is recorded");
    assert_eq!(recorded, fingerprint);

    // certs/<fingerprint>.pem contains exactly that certificate.
    let path = directory.path().join(format!("{fingerprint}.pem"));
    assert!(path.is_file(), "the PEM is written under its fingerprint");
    let written = std::fs::read_to_string(&path).expect("the PEM is readable");
    assert!(written.starts_with("-----BEGIN CERTIFICATE-----"));
    let round_tripped: Vec<u8> = rustls_pemfile::certs(&mut written.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .expect("the written PEM parses")
        .into_iter()
        .next()
        .expect("the written PEM holds one certificate")
        .to_vec();
    assert_eq!(round_tripped, der);

    // Recording trust sets the fingerprint and leaves verification on: trust
    // is never insecure mode (FR-018).
    let stored = settings.server("server-one").expect("the profile stays");
    assert_eq!(
        stored.certificate_fingerprint.as_deref(),
        Some(fingerprint.as_str())
    );
    assert_eq!(stored.tls_security, TlsSecurity::Default);
    assert_ne!(
        stored.tls_security,
        TlsSecurity::Insecure,
        "trusting a certificate never enables insecure TLS"
    );

    // The document also carries the fingerprint for the settings list.
    let entry = settings
        .certificates
        .iter()
        .find(|certificate| certificate.fingerprint_sha256 == fingerprint)
        .expect("the fingerprint is recorded in the document");
    assert!(entry.self_signed);
    assert_eq!(entry.pem_path, format!("certs/{fingerprint}.pem"));
    assert!(entry.not_before < entry.not_after);

    // Trusting the same certificate again replaces its entry, never duplicates.
    client::trust_certificate(&mut settings, "server-one", &der, directory.path())
        .expect("the second decision is recorded");
    assert_eq!(
        settings
            .certificates
            .iter()
            .filter(|certificate| certificate.fingerprint_sha256 == fingerprint)
            .count(),
        1
    );
}

#[test]
fn the_extra_root_is_selected_per_server() {
    let trusting = ServerProfile {
        id: "trusting".to_string(),
        certificate_fingerprint: Some("abc123".to_string()),
        ..ServerProfile::default()
    };
    let untouched = ServerProfile {
        id: "untouched".to_string(),
        ..ServerProfile::default()
    };
    let blank = ServerProfile {
        certificate_fingerprint: Some(String::new()),
        ..ServerProfile::default()
    };

    // Only the profile that carries the fingerprint selects a PEM.
    assert_eq!(
        client::trusted_certificate_path(&trusting),
        Some(certs_dir().join("abc123.pem"))
    );
    assert_eq!(client::trusted_certificate_path(&untouched), None);
    assert_eq!(client::trusted_certificate_path(&blank), None);

    // With verification on, the selected PEM is really consulted: a fingerprint
    // whose file does not exist fails the client build with a TLS error.
    let missing = "f".repeat(64);
    let verifying = ServerProfile {
        protocol: "https".to_string(),
        certificate_fingerprint: Some(missing.clone()),
        ..ServerProfile::default()
    };
    let error = RpcClient::new(&verifying, None).expect_err("the trusted PEM must be read");
    assert_eq!(error.kind, ErrorKind::Tls);

    // Insecure mode never consults it: the mode itself implies no trust.
    let insecure = ServerProfile {
        protocol: "https".to_string(),
        tls_security: TlsSecurity::Insecure,
        certificate_fingerprint: Some(missing),
        ..ServerProfile::default()
    };
    RpcClient::new(&insecure, None).expect("insecure TLS needs no trusted PEM");
}

#[test]
fn the_prompt_budget_is_one_per_attempt() {
    let profile = ServerProfile {
        protocol: "https".to_string(),
        ..ServerProfile::default()
    };
    let tls_error = RpcError::new(ErrorKind::Tls, "invalid peer certificate: UnknownIssuer");

    // A user-initiated connect may raise the prompt...
    assert!(session::should_prompt_after_tls_error(
        &tls_error, &profile, true
    ));
    // ...and the connect that follows a trust decision may not: the retry is
    // attempted once and a second failure is reported normally (FR-018).
    assert!(!session::should_prompt_after_tls_error(
        &tls_error, &profile, false
    ));

    // Only certificate failures qualify.
    assert!(!session::should_prompt_after_tls_error(
        &RpcError::kind(ErrorKind::Timeout),
        &profile,
        true
    ));
    assert!(!session::should_prompt_after_tls_error(
        &RpcError::kind(ErrorKind::Authentication),
        &profile,
        true
    ));

    // An insecure profile has no verification to fix.
    let insecure = ServerProfile {
        protocol: "https".to_string(),
        tls_security: TlsSecurity::Insecure,
        ..ServerProfile::default()
    };
    assert!(!session::should_prompt_after_tls_error(
        &tls_error, &insecure, true
    ));
}

// ---------------------------------------------------------------------------
// A live TLS server presenting the embedded identity
// ---------------------------------------------------------------------------

/// A minimal TLS server on an ephemeral loopback port, one thread per
/// connection, used to exercise the diagnostic fetch for real.
struct TlsTestServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl TlsTestServer {
    fn start() -> Self {
        let certificate = rustls::pki_types::CertificateDer::from(embedded_der());
        let key = rustls_pemfile::private_key(&mut PRIVATE_KEY_PEM.as_bytes())
            .expect("the embedded key parses")
            .expect("the embedded key holds one key");
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![certificate], key)
            .expect("the server config builds");
        let listener = TcpListener::bind("127.0.0.1:0").expect("the port binds");
        listener
            .set_nonblocking(true)
            .expect("the listener is nonblocking");
        let port = listener.local_addr().expect("the address reads").port();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            let config = Arc::new(config);
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let config = Arc::clone(&config);
                        thread::spawn(move || serve_connection(config, stream));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for TlsTestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Complete the handshake, then hold the connection until the peer leaves.
fn serve_connection(config: Arc<rustls::ServerConfig>, stream: TcpStream) {
    // The listener is non-blocking, and macOS hands the accepted socket back
    // in the same non-blocking mode. Make it blocking before any I/O: under
    // load `complete_io` can otherwise reach for a byte that has not arrived
    // yet, fail with `WouldBlock`, and drop the connection mid-handshake -
    // which the client sees as "unexpected end of file" instead of the
    // certificate this test is here to fetch.
    stream
        .set_nonblocking(false)
        .expect("the accepted stream is blocking");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("the read timeout is set");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("the write timeout is set");
    let Ok(connection) = rustls::ServerConnection::new(config) else {
        return;
    };
    let mut stream = rustls::StreamOwned::new(connection, stream);
    while stream.conn.is_handshaking() {
        if stream.conn.complete_io(&mut stream.sock).is_err() {
            return;
        }
    }
    let mut buffer = [0u8; 256];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

#[test]
fn the_peer_certificate_is_fetched_from_a_live_tls_server() {
    let server = TlsTestServer::start();
    let profile = ServerProfile {
        host: "127.0.0.1".to_string(),
        port: server.port,
        protocol: "https".to_string(),
        ..ServerProfile::default()
    };

    let der = client::fetch_peer_certificate(&profile).expect("the peer certificate is fetched");
    assert_eq!(
        der,
        embedded_der(),
        "the end-entity certificate comes back verbatim"
    );

    let description =
        client::describe_certificate(&der).expect("the fetched certificate describes");
    assert_eq!(description.subject_common_name, "rustmission-test");
    assert!(description.self_signed);
}

#[tokio::test]
async fn a_tls_failure_raises_the_prompt_without_connecting() {
    let server = TlsTestServer::start();
    let directory = tempfile::tempdir().expect("tempdir");
    let store = SettingsStore::new(
        directory.path().join("settings.json"),
        Settings {
            // No release feed is checked while this test runs.
            automatic_updates: false,
            ..Settings::default()
        },
    );
    let (commands, mut events) = session::start(store.clone());
    let profile = ServerProfile {
        id: "rejected-server".to_string(),
        host: "127.0.0.1".to_string(),
        port: server.port,
        protocol: "https".to_string(),
        ..ServerProfile::default()
    };
    assert!(commands.send(Command::Connect {
        server: profile,
        password: None,
    }));

    let description = prompt_timeout(&mut events).await;
    assert_eq!(description.subject_common_name, "rustmission-test");
    assert_eq!(description.issuer_common_name, "rustmission-test");
    assert!(description.self_signed);
    assert_eq!(
        description.fingerprint_sha256,
        client::certificate_fingerprint(&embedded_der())
    );

    // Nothing was trusted automatically and no success was reported.
    assert!(
        store.latest().certificates.is_empty(),
        "a prompt never records a trust decision"
    );
    assert!(store
        .latest()
        .servers
        .iter()
        .all(|server| server.certificate_fingerprint.is_none()));

    drop(commands);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while events.recv().await.is_some() {}
    })
    .await
    .expect("the worker must stop when its command channel closes");
}

/// Wait for the certificate prompt; a successful connection in between fails
/// the test, because a TLS failure must never be treated as success.
async fn prompt_timeout(
    events: &mut EventStream,
) -> rustmission::transmission::types::CertificateDescription {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            match events.recv().await.expect("the worker stays alive") {
                Event::CertificateRejected {
                    server_id,
                    description,
                } => {
                    assert_eq!(server_id, "rejected-server");
                    return description;
                }
                Event::ConnectionStateChanged(ConnectionState::Connected { .. }) => {
                    panic!("a TLS failure must never count as a successful connection");
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the certificate prompt must arrive")
}
