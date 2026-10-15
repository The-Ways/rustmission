//! The fixed set of connection failure kinds and their user-facing sentences.
//!
//! Every variant maps to exactly one sentence (FR-019); no other wording is used
//! anywhere in the interface.

use std::fmt;

/// A connection or request failure, reduced to the documented set.
///
/// It is serializable because it travels inside worker events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ErrorKind {
    /// HTTP 401 or a daemon reply whose result was "401".
    Authentication,
    /// The connect (10 s) or request (30 s) deadline elapsed.
    Timeout,
    /// DNS failure, refused socket, or a host that cannot be reached.
    Unreachable,
    /// A malformed address or path.
    Address,
    /// Certificate verification failed: unknown issuer, expired, or hostname mismatch.
    Tls,
    /// The daemon answered 5xx.
    Server,
    /// The reply could not be parsed, or its result was not "success".
    Response,
    /// Superseded by a newer connection; never surfaced in the interface.
    Cancelled,
    /// Anything not covered above.
    Unknown,
}

impl ErrorKind {
    /// The one sentence shown for this kind (data-model.md §3.2).
    pub const fn sentence(self) -> &'static str {
        match self {
            Self::Authentication => "Incorrect username or password.",
            Self::Timeout => "Connection timed out.",
            Self::Unreachable => "Client is unreachable.",
            Self::Address => "Check the client address and path.",
            Self::Tls => "Secure connection failed.",
            Self::Server => "Client is unavailable.",
            Self::Response => "Client returned an invalid response.",
            Self::Cancelled => "Connection cancelled.",
            Self::Unknown => "Could not connect to client.",
        }
    }

    /// Whether this kind is ever shown to the user. Cancelled never is (FR-019).
    pub const fn is_user_visible(self) -> bool {
        !matches!(self, Self::Cancelled)
    }

    /// Whether the failure additionally offers the certificate trust modal (FR-017).
    pub const fn offers_trust_prompt(self) -> bool {
        matches!(self, Self::Tls)
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.sentence())
    }
}

/// The single error type used across the transmission layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    /// The reduced kind the interface switches on.
    pub kind: ErrorKind,
    /// The raw daemon "result" string or transport message; log-only (FR-072).
    pub detail: String,
}

impl RpcError {
    /// Build an error from a kind and a log-only detail string.
    pub fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }

    /// Build an error carrying only the kind.
    pub fn kind(kind: ErrorKind) -> Self {
        Self::new(kind, String::new())
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.kind)
        } else {
            write!(f, "{} ({})", self.kind, self.detail)
        }
    }
}

impl std::error::Error for RpcError {}
