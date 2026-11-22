//! The tracker error vocabulary.
//!
//! A Torznab tracker is not a Transmission daemon, so it does not borrow
//! `transmission::error`'s sentences: those name a client and its password.
//! This is the same shape with tracker-facing wording, and the detail in
//! parentheses is whatever the tracker or the transport said, never the API
//! key.

use std::fmt;

/// Why a tracker request failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexerErrorKind {
    /// The tracker refused the API key.
    Authentication,
    /// No answer inside the request budget.
    Timeout,
    /// The host did not resolve or refused the connection.
    Unreachable,
    /// The TLS handshake or certificate check failed.
    Tls,
    /// The tracker answered with a server error, or reported a limit.
    Server,
    /// The body was not a Torznab document.
    Response,
    /// A newer search replaced this one, or the app is closing.
    Cancelled,
    /// The keychain refused to hand over the tracker key.
    Keychain,
    /// Anything else.
    Unknown,
}

impl IndexerErrorKind {
    /// The sentence the interface shows for this kind.
    pub fn sentence(self) -> &'static str {
        match self {
            IndexerErrorKind::Authentication => "The tracker rejected the API key.",
            IndexerErrorKind::Timeout => "The tracker did not answer in time.",
            IndexerErrorKind::Unreachable => "The tracker is unreachable.",
            IndexerErrorKind::Tls => "Secure connection to the tracker failed.",
            IndexerErrorKind::Server => "The tracker is unavailable.",
            IndexerErrorKind::Response => "The tracker returned an invalid response.",
            IndexerErrorKind::Cancelled => "Tracker request cancelled.",
            IndexerErrorKind::Keychain => {
                "The tracker key could not be read from the system keychain."
            }
            IndexerErrorKind::Unknown => "Could not reach the tracker.",
        }
    }
}

/// A failed tracker request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerError {
    /// What went wrong.
    pub kind: IndexerErrorKind,
    /// The tracker's own words, when it gave any.
    pub detail: Option<String>,
}

impl IndexerError {
    /// An error with no detail.
    pub fn new(kind: IndexerErrorKind) -> Self {
        Self { kind, detail: None }
    }

    /// An error carrying the tracker's explanation.
    pub fn with_detail(kind: IndexerErrorKind, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = detail.trim();
        if detail.is_empty() {
            Self::new(kind)
        } else {
            Self {
                kind,
                detail: Some(detail.to_string()),
            }
        }
    }

    /// The sentence alone, without the detail.
    pub fn sentence(&self) -> &'static str {
        self.kind.sentence()
    }
}

impl fmt::Display for IndexerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(formatter, "{} ({detail})", self.kind.sentence()),
            None => formatter.write_str(self.kind.sentence()),
        }
    }
}

impl std::error::Error for IndexerError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sentence_alone_carries_no_detail() {
        let error = IndexerError::with_detail(IndexerErrorKind::Server, "maintenance");
        assert_eq!(error.sentence(), "The tracker is unavailable.");
        assert_eq!(
            error.to_string(),
            "The tracker is unavailable. (maintenance)"
        );
    }

    #[test]
    fn a_blank_detail_is_dropped() {
        let error = IndexerError::with_detail(IndexerErrorKind::Response, "   ");
        assert_eq!(error.detail, None);
        assert_eq!(
            error.to_string(),
            "The tracker returned an invalid response."
        );
    }
}
