//! The Torznab tracker protocol (SPEC.md §Indexers and tracker search).
//!
//! This module is the tracker counterpart of `transmission`: it owns the wire
//! format, the request shapes, and the error vocabulary for a Torznab
//! endpoint, and it owns no user interface. A Torznab tracker is a read-only
//! search source - rustmission asks it what it can do and what releases it
//! has, and every torrent still enters the daemon through Transmission.

pub mod catalog;
pub mod client;
pub mod error;
pub mod map;
pub mod session;
pub mod types;
