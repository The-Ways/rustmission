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

use std::sync::OnceLock;

use tokio::runtime::Runtime;

/// The process-wide runtime, created on first use.
static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// The shared runtime, created on first use.
pub fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("rustmission-worker")
            .enable_all()
            .build()
            .expect("the worker runtime must start")
    })
}
