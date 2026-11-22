//! The router (T016, ui-contract.md §1).
//!
//! Settings is a layer drawn over whichever route is active, not a route of its
//! own, so it never appears here. The indexer manager is a page, because it is
//! a place you go to and come back from (docs/DECISIONS.md, 2026-10-20).

use dioxus::prelude::*;

use crate::ui::indexers::Indexers as IndexersScreen;
use crate::ui::torrents::Torrents as TorrentsScreen;
use crate::ui::welcome::{Start as StartScreen, Welcome as WelcomeScreen};

/// The four routes of the application.
#[derive(Routable, Clone, PartialEq, Debug)]
pub enum Route {
    /// The launch screen: the torrent page when a startup server resolved,
    /// otherwise the welcome form.
    #[route("/", StartScreen)]
    Start {},
    /// The welcome / connect form.
    #[route("/welcome", WelcomeScreen)]
    Welcome {},
    /// The torrent list.
    #[route("/torrents", TorrentsScreen)]
    Torrents {},
    /// The indexer manager.
    #[route("/indexers", IndexersScreen)]
    Indexers {},
}
