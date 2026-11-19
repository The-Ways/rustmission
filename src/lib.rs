//! rustmission — a lightweight desktop client for Transmission.
//!
//! The crate is split so the layer boundaries of the constitution are visible
//! in the module paths: `transmission` owns the daemon protocol, `indexer`
//! owns the tracker protocol, `persist` owns the disk, `platform` owns every
//! operating-system call, and `ui` owns the interface and never touches the
//! network.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::dbg_macro
    )
)]

pub mod domain;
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
