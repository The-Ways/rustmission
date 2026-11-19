//! The tokio runtime the background workers share.
//!
//! The user interface never awaits a request: it sends a `Command` to a
//! worker and reads `Event` values back. Both workers - the Transmission
//! daemon worker in `src/transmission/session.rs` and the Torznab indexer
//! worker in `src/indexer/session.rs` - run their tasks on this one runtime,
//! because they are both IO-bound and neither needs a thread of its own.
//!
//! A worker still owns its own HTTP client and its own in-flight request
//! generation; only the scheduler is shared.
//!
//! This module also installs the process-wide rustls crypto provider. It lives
//! here rather than beside the daemon client because both HTTP layers need it
//! and neither is the other's dependency: the tracker layer must not import the
//! Transmission layer just to make a TLS handshake possible.

use std::sync::OnceLock;

use tokio::runtime::Runtime;

/// The process-wide runtime, created on first use.
static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Install the rustls crypto provider exactly once per process.
///
/// reqwest is built with the provider-agnostic `rustls-no-provider` feature so
/// the build never compiles aws-lc-sys; the provider therefore has to be
/// selected explicitly before the first TLS handshake. The update check can run
/// before any RPC client was built (on launch, with no connection), so it calls
/// this too. `install_default` reports an error on a second call, which is
/// ignored, so no caller has to know whether it is the first.
pub(crate) fn ensure_crypto_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// The shared runtime, created on first use.
///
/// A runtime that cannot be built leaves the whole application without a
/// scheduler, so there is nothing to degrade to: report it on the log channel
/// configured for this process and exit with `70` (the `EX_SOFTWARE` code) so
/// the failure is loud in the process status instead of a silent stall.
pub fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        let built = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rustmission-worker")
            .enable_all()
            .build();
        match built {
            Ok(runtime) => runtime,
            Err(error) => {
                tracing::error!("the worker runtime must start: {error}");
                std::process::exit(70);
            }
        }
    })
}
