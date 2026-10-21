//! The router (T016, ui-contract.md §1).
//!
//! Settings is a layer drawn over whichever route is active, not a route of its
//! own, so it never appears here. The indexer manager is a page, because it is
//! a place you go to and come back from (docs/DECISIONS.md, 2026-10-20).

use dioxus::prelude::*;

use crate::ui::indexers::Indexers as IndexersScreen;
use crate::ui::torrents::Torrents as TorrentsScreen;
use crate::ui::welcome::Welcome as WelcomeScreen;

/// The three routes of the application.
#[derive(Routable, Clone, PartialEq, Debug)]
pub enum Route {
    /// The welcome / connect form.
    #[route("/", WelcomeScreen)]
    Welcome {},
    /// The torrent list.
    #[route("/torrents", TorrentsScreen)]
    Torrents {},
    /// The indexer manager.
    #[route("/indexers", IndexersScreen)]
    Indexers {},
}
