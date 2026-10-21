//! The user interface (T007).
//!
//! No module under `src/ui/` may name `reqwest`, a platform API, or a
//! Transmission protocol type that the worker did not already map.

pub mod details;
pub mod indexers;
pub mod menu;
pub mod modals;
pub mod search;
pub mod settings;
pub mod sidebar;
pub mod table;
pub mod titlebar;
pub mod torrents;
pub mod welcome;
