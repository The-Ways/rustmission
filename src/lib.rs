//! rustmission — a lightweight desktop client for Transmission.
//!
//! The crate is split so the layer boundaries of the constitution are visible
//! in the module paths: `transmission` owns the daemon protocol, `indexer`
//! owns the tracker protocol, `persist` owns the disk, `platform` owns every
//! operating-system call, and `ui` owns the interface and never touches the
//! network.

pub mod format;
pub mod indexer;
pub mod persist;
pub mod platform;
pub mod runtime;
pub mod state;
pub mod transmission;

pub mod app;
pub mod route;
pub mod ui;
