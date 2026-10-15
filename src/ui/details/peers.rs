//! The Peers tab (FR-094).
//!
//! There is no GeoIP database and no network geo service, so the Country column
//! is deliberately always blank; it stays in the table so the columns match the
//! documented layout.

use dioxus::prelude::*;

use crate::format;
use crate::state::AppState;
use crate::transmission::types::{DetailsPayload, Peer};

/// The Peers view of the open torrent.
#[component]
pub fn PeersTab() -> Element {
    let state = use_context::<AppState>();
    let unit = state.settings.read().ui.speed_unit;

    let peers: Vec<Peer> = match state.details.read().current() {
        Some(DetailsPayload::Peers(peers)) => peers.clone(),
        _ => Vec::new(),
    };

    let has_rows = !peers.is_empty();

    rsx! {
        div { class: "dtable", style: "--dtable-cols: 76px 132px 62px minmax(0, 1fr) 150px 92px 92px 96px 120px",
            div { class: "dtable__head",
                for label in [
                    "Country",
                    "IP",
                    "Port",
                    "Client",
                    "Progress",
                    "Down",
                    "Up",
                    "Connection",
                    "Flags",
                ] {
                    span { key: "{label}", class: "dtable__cell", "{label}" }
                }
            }
            if !has_rows {
                div { class: "dtable__empty", "No peers are connected to this torrent." }
            }
            for peer in peers {
                PeerRow { key: "{peer.address}:{peer.port}", peer, unit }
            }
        }
    }
}

/// One connected peer.
#[component]
fn PeerRow(peer: Peer, unit: crate::persist::settings::SpeedUnit) -> Element {
    let country = peer.country.clone().unwrap_or_default();
    let address = peer.address.clone();
    let port = peer.port.to_string();
    let client = peer.client.clone();
    let progress = format::format_percent(peer.progress * 100.0);
    let down = format::format_speed(peer.rate_to_client, unit);
    let up = format::format_speed(peer.rate_to_peer, unit);
    let flags = peer.flags.clone();
    let connection = if peer.incoming {
        "Incoming"
    } else {
        "Outgoing"
    };

    rsx! {
        div { class: "dtable__row",
            div { class: "dtable__cell", "{country}" }
            div { class: "dtable__cell mono", "{address}" }
            div { class: "dtable__cell dtable__cell--num", "{port}" }
            div { class: "dtable__cell truncate", title: "{client}", "{client}" }
            div { class: "dtable__cell dtable__cell--num", "{progress}" }
            div { class: "dtable__cell dtable__cell--num", "{down}" }
            div { class: "dtable__cell dtable__cell--num", "{up}" }
            div { class: "dtable__cell", "{connection}" }
            div { class: "dtable__cell truncate", title: "{flags}", "{flags}" }
        }
    }
}
