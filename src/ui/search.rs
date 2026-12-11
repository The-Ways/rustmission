//! The tracker search overlay (SPEC.md §Indexers and tracker search).
//!
//! This is a separate search from the list filter in the action header: the
//! filter narrows the torrents Transmission already knows, and never reaches
//! the network; this overlay asks the configured trackers for releases that
//! are not in Transmission yet. A row's Add button hands a magnet or a
//! `.torrent` URL to the normal add path, so a tracker result travels exactly
//! the same road as a dropped file.

use dioxus::prelude::*;

use crate::app::IndexerCommands;
use crate::format::{format_bytes, format_date_local};
use crate::indexer::session::CommandSender as IndexerCommandsSender;
use crate::indexer::types::{
    Command as IndexerCommand, GrabLink, IndexerCategory, IndexerSearchState, IndexerState,
    Release, SearchKind, SearchRequest,
};
use crate::platform;
use crate::route::Route;
use crate::state::{begin_add, AppState};
use crate::transmission::session::CommandSender;
use crate::transmission::types::TorrentSource;

/// The overlay: a wide panel over whichever route is showing.
#[component]
pub fn SearchOverlay() -> Element {
    let mut state = use_context::<AppState>();
    let indexer_commands = use_context::<IndexerCommands>();

    // The tracker list may have changed while the overlay was closed, so the
    // manager state is refreshed the first time it opens.
    let refresh = indexer_commands.0.clone();
    use_hook(move || {
        refresh.send(IndexerCommand::Refresh);
    });

    let search = state.search.read().clone();
    let configured = state.settings.read().indexers.len();
    let enabled = state
        .settings
        .read()
        .indexers
        .iter()
        .filter(|indexer| indexer.enabled)
        .count();
    let indexers = state.indexers.read().clone();
    let categories = categories_of(&indexers);
    let kinds = kinds_of(&indexers);
    let mut status_expanded = use_signal(|| false);

    let search_sender = indexer_commands.0.clone();
    let enter_sender = indexer_commands.0.clone();

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| state.search_open.set(false),
            onkeydown: move |event: KeyboardEvent| {
                if event.key() == Key::Escape {
                    state.search_open.set(false);
                }
            },
            div {
                class: "modal modal--tsearch",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "Search trackers",
                onclick: move |event| event.stop_propagation(),
                header { class: "modal__header",
                    h2 { class: "modal__title", "Search trackers" }
                    button {
                        class: "btn btn--ghost",
                        "aria-label": "Close tracker search",
                        onclick: move |_| state.search_open.set(false),
                        "Close"
                    }
                }
                div { class: "tsearch__bar",
                    input {
                        class: "search__input tsearch__query",
                        r#type: "text",
                        placeholder: "Search trackers…",
                        autofocus: true,
                        value: "{search.query}",
                        oninput: move |event| state.search.write().query = event.value(),
                        onkeydown: move |event| {
                            if event.key() == Key::Enter {
                                run_search(&mut state, &enter_sender, &mut status_expanded);
                            }
                        },
                    }
                    select {
                        class: "tsearch__kind",
                        "aria-label": "Search type",
                        value: "{search.kind.query_value()}",
                        onchange: move |event| {
                            if let Some(kind) = kind_from_value(&event.value()) {
                                state.search.write().kind = kind;
                            }
                        },
                        for kind in kinds.iter().copied() {
                            option { value: "{kind.query_value()}", "{kind.label()}" }
                        }
                    }
                    select {
                        class: "tsearch__category",
                        "aria-label": "Category",
                        disabled: categories.is_empty(),
                        value: search.category.map(|id| id.to_string()).unwrap_or_default(),
                        onchange: move |event| {
                            state.search.write().category = event.value().parse().ok();
                        },
                        option { value: "", "Every category" }
                        for category in categories.iter() {
                            option {
                                value: "{category.id}",
                                "{category.id} — {category.name}"
                            }
                        }
                    }
                    button {
                        class: "btn btn--primary tsearch__go",
                        disabled: search.running
                            || enabled == 0
                            || search.query.trim().is_empty(),
                        onclick: move |_| run_search(&mut state, &search_sender, &mut status_expanded),
                        if search.running { "Searching…" } else { "Search" }
                    }
                }

                if configured == 0 {
                    div { class: "tsearch__empty",
                        p { "No indexers are configured yet. Add one to search trackers." }
                        button {
                            class: "btn btn--primary",
                            onclick: move |_| {
                                state.search_open.set(false);
                                // This overlay is a sibling of `Router`. `use_navigator`
                                // panics unless it is called from a descendant, which
                                // aborts the process the moment search opens.
                                if let Some(router) = dioxus::router::root_router() {
                                    router.push(Route::Indexers {});
                                }
                            },
                            "Open indexer manager"
                        }
                    }
                } else if enabled == 0 {
                    div { class: "tsearch__empty",
                        p { "Every indexer is disabled. Enable one in the indexer manager." }
                    }
                } else if search.is_empty() {
                    div { class: "tsearch__empty",
                        p { "Search {enabled} enabled trackers" }
                        p { "Trackers answer with release metadata only; Add hands the magnet or .torrent to Transmission." }
                    }
                } else if let Some(error) = &search.error {
                    div { class: "tsearch__empty tsearch__empty--error", p { "{error}" } }
                } else {
                    div { class: "tsearch__list",
                        for release in search.results.iter().cloned() {
                            ReleaseRow {
                                key: "{release.indexer_id}:{release.guid}:{release.size_bytes.unwrap_or(0)}",
                                release,
                            }
                        }
                    }
                }

                if search.truncated.is_some() || !search.indexers.is_empty() {
                    div { class: "tsearch__status",
                        div { class: "tsearch__status-bar",
                            div { class: "tsearch__status-summary",
                                span { "{status_summary(search.results.len(), &search.indexers)}" }
                                if let Some(truncation) = search.truncated {
                                    span { class: "tsearch__line tsearch__line--note", "{truncation.sentence()}" }
                                }
                            }
                            if !search.indexers.is_empty() {
                                button {
                                    class: "btn btn--ghost btn--small tsearch__status-toggle",
                                    "aria-expanded": "{status_expanded}",
                                    onclick: move |_| status_expanded.set(!status_expanded()),
                                    if status_expanded() { "Hide details ▴" } else { "Tracker details ▾" }
                                }
                            }
                        }
                        if status_expanded() && !search.indexers.is_empty() {
                            div { class: "tsearch__status-list",
                                for line in search.indexers.iter() {
                                    span {
                                        key: "{line.indexer_id}",
                                        class: if line.error.is_some() { "tsearch__line tsearch__line--bad" } else { "tsearch__line" },
                                        if let Some(error) = &line.error {
                                            "{line.indexer_name}: {error}"
                                        } else {
                                            "{line.indexer_name}: {line.count} results"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Ask every enabled tracker for what the query field says.
fn run_search(
    state: &mut AppState,
    sender: &IndexerCommandsSender,
    status_expanded: &mut Signal<bool>,
) {
    let kinds = kinds_of(&state.indexers.read());
    let request = {
        let search = state.search.read();
        let query = search.query.trim().to_string();
        // A query-less search is not a search: Torznab answers it with "missing
        // parameter: q", which reads as a broken tracker rather than an empty
        // box. The button is disabled for the same reason.
        if query.is_empty() {
            return;
        }
        SearchRequest {
            query,
            // The chosen kind may have been offered by a tracker that has since
            // gone; asking for one it advertises keeps the answer a list.
            kind: if kinds.contains(&search.kind) {
                search.kind
            } else {
                kinds.first().copied().unwrap_or_default()
            },
            categories: search.category.into_iter().collect(),
            ..SearchRequest::default()
        }
    };
    {
        status_expanded.set(false);
        let mut search = state.search.write();
        search.running = true;
        search.error = None;
        search.indexers = Vec::new();
    }
    sender.send(IndexerCommand::Search {
        request,
        // An empty id list means every enabled tracker.
        indexer_ids: Vec::new(),
    });
}

/// One release: a title that opens its page, then what the tracker said.
#[component]
fn ReleaseRow(release: Release) -> Element {
    let mut state = use_context::<AppState>();
    let commands = use_context::<CommandSender>();

    let link = release.grab_link();
    let copyable = match &link {
        Some(GrabLink::Magnet(url)) => Some(url.clone()),
        Some(GrabLink::Url(url)) => Some(url.clone()),
        None => None,
    };
    let title = release.title.clone();
    let info_url = release
        .info_url
        .clone()
        .or_else(|| release.download_url.clone());

    let meta = {
        let mut parts = vec![release.indexer_name.clone()];
        if let Some(size) = release.size_bytes {
            parts.push(format_bytes(size));
        }
        match (release.seeders, release.leechers) {
            (Some(seeders), Some(leechers)) => parts.push(format!("{seeders} / {leechers}")),
            (Some(seeders), None) => parts.push(format!("{seeders} seeds")),
            (None, Some(leechers)) => parts.push(format!("{leechers} peers")),
            (None, None) => {}
        }
        if let Some(published) = release.publish_unix {
            parts.push(format_date_local(published));
        }
        parts.join(" · ")
    };

    rsx! {
        div { class: "tsearch__row",
            div { class: "tsearch__meta",
                button {
                    class: "tsearch__title",
                    title: "{title}",
                    onclick: move |_| {
                        if let Some(url) = info_url.as_deref() {
                            let _ = platform::open_url(url);
                        }
                    },
                    "{title}"
                }
                span { class: "tsearch__sub", "{meta}" }
            }
            div { class: "tsearch__actions",
                button {
                    class: "btn btn--primary btn--small",
                    disabled: link.is_none(),
                    title: if link.is_none() { "This tracker returned nothing to add" } else { "Send this release to Transmission" },
                    onclick: move |_| {
                        if let Some(link) = release.grab_link() {
                            let source = match link {
                                GrabLink::Magnet(url) => TorrentSource::Magnet(url),
                                GrabLink::Url(url) => TorrentSource::Url(url),
                            };
                            begin_add(&mut state, &commands, source, false);
                        }
                    },
                    "Add"
                }
                button {
                    class: "btn btn--ghost btn--small",
                    disabled: copyable.is_none(),
                    onclick: move |_| {
                        if let Some(text) = copyable.as_deref() {
                            if let Err(error) = platform::copy_to_clipboard(text) {
                                tracing::warn!("the clipboard refused the magnet: {error}");
                            }
                        }
                    },
                    "Copy"
                }
            }
        }
    }
}

/// Every category any configured tracker offered, by id.
fn categories_of(indexers: &[IndexerState]) -> Vec<IndexerCategory> {
    let mut all: Vec<IndexerCategory> = indexers
        .iter()
        .filter_map(|indexer| indexer.caps.as_ref())
        .flat_map(|caps| caps.categories.iter().cloned())
        .collect();
    all.sort_by_key(|category| category.id);
    all.dedup_by_key(|category| category.id);
    all
}

/// The search kind a `<select>` value names.
/// The kinds the trackers whose caps are known actually implement.
///
/// A Torznab caps document lists the searches a tracker answers (`modes`);
/// offering "Books" to a tracker that only searches films sends a request it
/// rejects. Until any caps have arrived every kind is offered, because a
/// narrower guess would hide the search the user came for.
fn kinds_of(indexers: &[IndexerState]) -> Vec<SearchKind> {
    let mut kinds: Vec<SearchKind> = Vec::new();
    for state in indexers {
        let Some(caps) = &state.caps else {
            continue;
        };
        for kind in &caps.modes {
            if !kinds.contains(kind) {
                kinds.push(*kind);
            }
        }
    }
    if kinds.is_empty() {
        return SearchKind::ALL.to_vec();
    }
    kinds.sort_by_key(|kind| {
        SearchKind::ALL
            .iter()
            .position(|candidate| candidate == kind)
            .unwrap_or(0)
    });
    kinds
}

fn kind_from_value(value: &str) -> Option<SearchKind> {
    SearchKind::ALL
        .into_iter()
        .find(|kind| kind.query_value() == value)
}

/// One compact sentence for the status bar: how many releases came back, how
/// many trackers answered with at least one result, and how many failed.
fn status_summary(result_count: usize, indexers: &[IndexerSearchState]) -> String {
    let results = match result_count {
        1 => "1 result".to_string(),
        count => format!("{count} results"),
    };
    if indexers.is_empty() {
        return results;
    }
    let total = indexers.len();
    let matched = indexers
        .iter()
        .filter(|line| line.error.is_none() && line.count > 0)
        .count();
    let failed = indexers.iter().filter(|line| line.error.is_some()).count();
    let trackers = if total == 1 {
        if matched == 1 {
            "1 tracker matched".to_string()
        } else {
            "0 of 1 tracker matched".to_string()
        }
    } else {
        format!("{matched} of {total} trackers matched")
    };
    let mut summary = format!("{results} · {trackers}");
    if failed > 0 {
        summary.push_str(&format!(" · {failed} failed"));
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexer::types::{CapsLimits, IndexerCaps, IndexerSearchState};

    fn state_with(categories: Vec<IndexerCategory>) -> IndexerState {
        IndexerState {
            id: "a".to_string(),
            caps: Some(IndexerCaps {
                title: Some("Example".to_string()),
                limits: Some(CapsLimits {
                    max: 100,
                    default: 50,
                }),
                categories,
                modes: Vec::new(),
            }),
            ..IndexerState::default()
        }
    }

    fn category(id: u32, name: &str) -> IndexerCategory {
        IndexerCategory {
            id,
            name: name.to_string(),
        }
    }

    #[test]
    fn a_category_offered_by_two_trackers_appears_once() {
        let indexers = vec![
            state_with(vec![category(5040, "TV/HD"), category(2000, "Movies")]),
            state_with(vec![category(5040, "TV/HD")]),
        ];
        let ids: Vec<u32> = categories_of(&indexers).iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![2000, 5040]);
    }

    #[test]
    fn a_tracker_without_caps_offers_no_category() {
        let indexers = vec![IndexerState::default()];
        assert!(categories_of(&indexers).is_empty());
    }

    #[test]
    fn only_the_kinds_the_trackers_advertise_are_offered() {
        let indexers = vec![
            state_with(Vec::new()),
            IndexerState {
                id: "b".to_string(),
                caps: Some(IndexerCaps {
                    modes: vec![SearchKind::Tv, SearchKind::Movie],
                    ..IndexerCaps::default()
                }),
                ..IndexerState::default()
            },
        ];
        // Sorted into the order the select draws them, and a kind only one
        // tracker advertises is still offered.
        assert_eq!(kinds_of(&indexers), vec![SearchKind::Movie, SearchKind::Tv]);
    }

    #[test]
    fn every_kind_is_offered_before_any_caps_have_arrived() {
        assert_eq!(kinds_of(&[]), SearchKind::ALL.to_vec());
        assert_eq!(
            kinds_of(&[IndexerState::default()]),
            SearchKind::ALL.to_vec()
        );
    }

    #[test]
    fn a_kind_no_tracker_advertises_is_not_one_that_was_asked_for() {
        let kinds = [SearchKind::Movie];
        let chosen = SearchKind::Book;
        let effective = if kinds.contains(&chosen) {
            chosen
        } else {
            kinds.first().copied().unwrap_or_default()
        };
        assert_eq!(effective, SearchKind::Movie);
    }

    #[test]
    fn every_kind_has_a_select_value() {
        for kind in SearchKind::ALL {
            assert_eq!(kind_from_value(kind.query_value()), Some(kind));
        }
        assert_eq!(kind_from_value("nonsense"), None);
    }

    fn line(id: &str, count: usize, error: Option<&str>) -> IndexerSearchState {
        IndexerSearchState {
            indexer_id: id.to_string(),
            indexer_name: id.to_string(),
            count,
            error: error.map(str::to_string),
        }
    }

    #[test]
    fn status_summary_reports_every_matched_tracker() {
        let indexers = vec![line("a", 12, None), line("b", 3, None)];
        assert_eq!(
            status_summary(15, &indexers),
            "15 results · 2 of 2 trackers matched"
        );
    }

    #[test]
    fn status_summary_counts_failures_and_zero_result_matches() {
        let indexers = vec![
            line("a", 7, None),
            line("b", 0, None),
            line("c", 0, Some("timed out")),
        ];
        assert_eq!(
            status_summary(7, &indexers),
            "7 results · 1 of 3 trackers matched · 1 failed"
        );
        assert_eq!(
            status_summary(0, &[line("a", 0, None)]),
            "0 results · 0 of 1 tracker matched"
        );
    }

    #[test]
    fn status_summary_uses_singular_forms_and_handles_no_indexers() {
        assert_eq!(status_summary(1, &[]), "1 result");
        assert_eq!(status_summary(0, &[]), "0 results");
        assert_eq!(
            status_summary(1, &[line("a", 1, None)]),
            "1 result · 1 tracker matched"
        );
        assert_eq!(
            status_summary(0, &[line("a", 0, Some("boom"))]),
            "0 results · 0 of 1 tracker matched · 1 failed"
        );
    }
}
