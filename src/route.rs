//! The router (T016, ui-contract.md §1).
//!
//! Settings is a layer drawn over whichever route is active, not a route of its
//! own, so it never appears here.

use dioxus::prelude::*;

use crate::ui::torrents::Torrents as TorrentsScreen;
use crate::ui::welcome::Welcome as WelcomeScreen;

/// The two routes of the application.
#[derive(Routable, Clone, PartialEq, Debug)]
pub enum Route {
    /// The welcome / connect form.
    #[route("/", WelcomeScreen)]
    Welcome {},
    /// The torrent list.
    #[route("/torrents", TorrentsScreen)]
    Torrents {},
}
