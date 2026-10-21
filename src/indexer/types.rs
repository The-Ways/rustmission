//! The tracker protocol types and the worker's command and event shapes.
//!
//! Nothing here names a Transmission type. A release leaves this module as a
//! [`GrabLink`] - a magnet or a URL - and the interface turns that into a
//! `TorrentSource` at the hand-off, so the tracker layer cannot reach the
//! daemon on its own.

use crate::persist::settings::IndexerProfile;
use std::fmt;

/// Which Torznab search mode to ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchKind {
    /// `t=search`: everything the tracker will match.
    #[default]
    All,
    /// `t=movie`.
    Movie,
    /// `t=tvsearch`.
    Tv,
    /// `t=music`.
    Music,
    /// `t=book`.
    Book,
}

impl SearchKind {
    /// Every kind, in menu order.
    pub const ALL: [SearchKind; 5] = [
        SearchKind::All,
        SearchKind::Movie,
        SearchKind::Tv,
        SearchKind::Music,
        SearchKind::Book,
    ];

    /// The `t=` value the tracker understands.
    pub fn query_value(self) -> &'static str {
        match self {
            SearchKind::All => "search",
            SearchKind::Movie => "movie",
            SearchKind::Tv => "tvsearch",
            SearchKind::Music => "music",
            SearchKind::Book => "book",
        }
    }

    /// The label the interface shows.
    pub fn label(self) -> &'static str {
        match self {
            SearchKind::All => "All",
            SearchKind::Movie => "Movies",
            SearchKind::Tv => "TV",
            SearchKind::Music => "Music",
            SearchKind::Book => "Books",
        }
    }

    /// Map a caps `<searching>` child name onto a kind.
    pub fn from_caps_name(name: &str) -> Option<Self> {
        match name {
            "search" => Some(SearchKind::All),
            "movie-search" => Some(SearchKind::Movie),
            "tv-search" => Some(SearchKind::Tv),
            "audio-search" => Some(SearchKind::Music),
            "book-search" => Some(SearchKind::Book),
            _ => None,
        }
    }
}

/// One tracker query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    /// The free-text query; empty means "whatever the tracker has".
    pub query: String,
    /// Which search mode to ask for.
    pub kind: SearchKind,
    /// Torznab category ids; empty means every category.
    pub categories: Vec<u32>,
    /// How many releases to ask each tracker for.
    pub limit: u32,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            kind: SearchKind::All,
            categories: Vec::new(),
            limit: 50,
        }
    }
}

/// The `<limits>` block of a tracker's capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapsLimits {
    /// The largest page the tracker will return.
    pub max: u32,
    /// The page size it uses when none is asked for.
    pub default: u32,
}

/// One Torznab category the tracker advertises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerCategory {
    /// The numeric id, which is what a search sends back.
    pub id: u32,
    /// The tracker's name for it.
    pub name: String,
}

/// What a tracker says it can do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexerCaps {
    /// The `<server title>` attribute, when the tracker sets one.
    pub title: Option<String>,
    /// The `<limits>` block.
    pub limits: Option<CapsLimits>,
    /// Every advertised category, sub-categories included.
    pub categories: Vec<IndexerCategory>,
    /// Which of the five search modes the tracker advertises.
    pub modes: Vec<SearchKind>,
}

impl IndexerCaps {
    /// A one-line summary for the test result.
    pub fn summary(&self) -> String {
        let name = self.title.as_deref().unwrap_or("Unnamed tracker");
        let modes = self.modes.len();
        let categories = self.categories.len();
        match self.limits {
            Some(limits) => format!(
                "{name} - up to {} results, {modes} search modes, {categories} categories",
                limits.max
            ),
            None => format!("{name} - {modes} search modes, {categories} categories"),
        }
    }

    /// The first few advertised category names, for a one-glance summary.
    ///
    /// Three names and a "+n more" tail. `None` when the tracker advertised
    /// none, so the caller falls back to the count `summary` already carries.
    pub fn category_names(&self) -> Option<String> {
        /// How many names fit before the tail takes over.
        const SHOWN: usize = 3;

        if self.categories.is_empty() {
            return None;
        }
        let names: Vec<&str> = self
            .categories
            .iter()
            .map(|category| category.name.trim())
            .filter(|name| !name.is_empty())
            .take(SHOWN)
            .collect();
        if names.is_empty() {
            return None;
        }
        let remaining = self
            .categories
            .iter()
            .filter(|category| !category.name.trim().is_empty())
            .count()
            .saturating_sub(names.len());
        if remaining > 0 {
            return Some(format!("{}, +{remaining} more", names.join(", ")));
        }
        Some(names.join(", "))
    }

    /// The largest page this tracker will honour, when it said.
    pub fn max_results(&self) -> Option<u32> {
        self.limits.map(|limits| limits.max)
    }
}

/// A release a tracker offered.
///
/// Every field is optional except the title, because a Torznab feed is only
/// required to carry the title, a link, and a publication date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The tracker's own identifier for the row.
    pub guid: String,
    /// The release name.
    pub title: String,
    /// The indexer that returned it.
    pub indexer_id: String,
    /// That indexer's display name, copied so a row survives a settings edit.
    pub indexer_name: String,
    /// Size in bytes.
    pub size_bytes: Option<u64>,
    /// Seeders, when the tracker reports them.
    pub seeders: Option<u32>,
    /// Leechers, when the tracker reports them.
    pub leechers: Option<u32>,
    /// Publication time, unix seconds.
    pub publish_unix: Option<i64>,
    /// A magnet link, from `magneturl` or built from the info hash.
    pub magnet: Option<String>,
    /// The torrent info hash, lowercase hex when the tracker gave one.
    pub info_hash: Option<String>,
    /// A direct `.torrent` URL.
    pub download_url: Option<String>,
    /// The tracker's detail page.
    pub info_url: Option<String>,
    /// Torznab category ids.
    pub categories: Vec<u32>,
}

impl Release {
    /// What to hand the add path.
    ///
    /// An explicit magnet wins, then the tracker's own `.torrent` URL - which
    /// is what carries a private tracker's passkey - and only then a magnet
    /// built from the info hash.
    pub fn grab_link(&self) -> Option<GrabLink> {
        if let Some(magnet) = self.magnet.as_ref() {
            return Some(GrabLink::Magnet(magnet.clone()));
        }
        if let Some(url) = self.download_url.as_ref() {
            return Some(GrabLink::Url(url.clone()));
        }
        self.info_hash
            .as_deref()
            .and_then(super::map::magnet_from_hash)
            .map(GrabLink::Magnet)
    }

    /// The key a duplicate check compares on: the info hash when the tracker
    /// gave one, else the title and the size.
    pub fn duplicate_key(&self) -> String {
        match self.info_hash.as_ref() {
            Some(hash) => format!("hash:{}", hash.to_lowercase()),
            None => format!(
                "title:{}:{}",
                self.title.trim().to_lowercase(),
                self.size_bytes.unwrap_or(0)
            ),
        }
    }
}

/// What a release hands to the add path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrabLink {
    /// A magnet link.
    Magnet(String),
    /// A `.torrent` URL.
    Url(String),
}

/// What the worker knows about one configured indexer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IndexerState {
    /// The settings profile id.
    pub id: String,
    /// Whether an API key is stored in the keychain.
    pub has_api_key: bool,
    /// The last capabilities the tracker reported.
    pub caps: Option<IndexerCaps>,
    /// The last failure, if the last test failed.
    pub error: Option<String>,
    /// True while a capabilities fetch for this indexer is in flight.
    ///
    /// The form disables its Test button on it: a tracker can take half a
    /// minute to answer, and pressing Test again would only queue another
    /// request the worker is going to ignore.
    pub testing: bool,
}

/// How one indexer answered a search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexerSearchState {
    /// The indexer id.
    pub indexer_id: String,
    /// Its display name.
    pub indexer_name: String,
    /// How many releases it returned.
    pub count: usize,
    /// The failure, when it failed.
    pub error: Option<String>,
}

/// The merged answer to one search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchOutcome {
    /// Releases from every tracker, deduplicated and sorted.
    pub results: Vec<Release>,
    /// One line per tracker that was asked.
    pub indexers: Vec<IndexerSearchState>,
    /// Set when the row cap dropped releases the trackers did return.
    pub truncated: Option<Truncation>,
}

impl SearchOutcome {
    /// The first tracker failure, for the empty-result banner.
    pub fn first_error(&self) -> Option<String> {
        self.indexers.iter().find_map(|state| state.error.clone())
    }

    /// True when every tracker that was asked failed.
    pub fn all_failed(&self) -> bool {
        !self.indexers.is_empty() && self.indexers.iter().all(|state| state.error.is_some())
    }
}

/// What one search dropped on the floor, if anything.
///
/// The row cap is an interface budget, not a tracker answer, so the overlay has
/// to be able to say it truncated rather than pretend the list is everything a
/// tracker had (docs/ui.md §Tracker search overlay).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truncation {
    /// The number of releases that fit.
    pub kept: usize,
    /// How many there were before the cap.
    pub total: usize,
}

impl Truncation {
    /// 500 kept out of 1300 reads "showing the first 500 of 1300 releases".
    pub fn sentence(self) -> String {
        format!(
            "Showing the first {} of {} releases.",
            self.kept, self.total
        )
    }
}

/// A shipped Torznab endpoint the add form offers as a starting point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// The name to prefill.
    pub name: &'static str,
    /// The base URL to prefill; empty for the custom entry.
    pub base_url: &'static str,
    /// The API path to prefill.
    pub api_path: &'static str,
}

/// An API key on its way to or from the worker.
///
/// Wrapped rather than passed as a bare `Option<String>` so the one place a key
/// could escape a debug line is closed: [`Command`] derives `Debug`, and a
/// `{:?}` of a command is the sort of thing a future notice or log line picks
/// up without thinking. The `Debug` output is `<redacted>` and says nothing
/// about whether a key is present.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Secret(Option<String>);

impl Secret {
    /// A key as typed. Surrounding space is dropped, and an all-blank key is
    /// no key at all, so every caller treats "   " the same way.
    pub fn new(key: Option<String>) -> Self {
        let key = key.map(|key| key.trim().to_string());
        match key {
            Some(key) if !key.is_empty() => Self(Some(key)),
            _ => Self(None),
        }
    }

    /// A key nobody typed: the worker falls back to the keychain.
    pub fn none() -> Self {
        Self(None)
    }

    /// The key, if there is one.
    pub fn as_deref(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// Take the key out, for the keychain call that consumes it.
    pub fn into_inner(self) -> Option<String> {
        self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("<redacted>")
    }
}

/// A message for the indexer worker.
#[derive(Debug, Clone)]
pub enum Command {
    /// Re-read the configured indexers and their keychain state.
    Refresh,
    /// Store or delete a tracker's API key.
    SetApiKey {
        /// The settings profile id.
        indexer_id: String,
        /// `Some` stores, `None` deletes.
        api_key: Secret,
    },
    /// Ask a tracker for its capabilities. The profile may be unsaved.
    Test {
        /// The profile as the form currently holds it.
        profile: IndexerProfile,
        /// A key typed into the form; `None` reuses the stored one.
        api_key: Secret,
    },
    /// Search every enabled tracker, or the listed ones.
    Search {
        /// The query.
        request: SearchRequest,
        /// Empty means every enabled indexer.
        indexer_ids: Vec<String>,
    },
}

/// A message from the indexer worker.
#[derive(Debug, Clone)]
pub enum Event {
    /// The configured indexers and what is known about each.
    Indexers(Vec<IndexerState>),
    /// One search finished.
    SearchDone(SearchOutcome),
    /// A keychain write or delete failed.
    KeyFailed {
        /// The settings profile id.
        indexer_id: String,
        /// Why it failed.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_search_kind_has_a_wire_value_and_a_label() {
        for kind in SearchKind::ALL {
            assert!(!kind.query_value().is_empty());
            assert!(!kind.label().is_empty());
        }
        assert_eq!(SearchKind::Tv.query_value(), "tvsearch");
        assert_eq!(SearchKind::Book.label(), "Books");
    }

    #[test]
    fn a_caps_name_maps_onto_a_kind() {
        assert_eq!(SearchKind::from_caps_name("search"), Some(SearchKind::All));
        assert_eq!(
            SearchKind::from_caps_name("audio-search"),
            Some(SearchKind::Music)
        );
        assert_eq!(SearchKind::from_caps_name("proxied-search"), None);
    }

    fn sample_release() -> Release {
        Release {
            guid: "g".to_string(),
            title: "T".to_string(),
            indexer_id: "i".to_string(),
            indexer_name: "N".to_string(),
            size_bytes: Some(10),
            seeders: Some(1),
            leechers: Some(0),
            publish_unix: None,
            magnet: Some("magnet:?xt=urn:btih:aa".to_string()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
            download_url: Some("https://tracker.example.org/t.torrent".to_string()),
            info_url: None,
            categories: Vec::new(),
        }
    }

    #[test]
    fn an_explicit_magnet_wins_over_a_download_url() {
        assert_eq!(
            sample_release().grab_link(),
            Some(GrabLink::Magnet("magnet:?xt=urn:btih:aa".to_string()))
        );
    }

    #[test]
    fn the_tracker_url_wins_over_a_hash_only_magnet() {
        let without_magnet = Release {
            magnet: None,
            ..sample_release()
        };
        assert_eq!(
            without_magnet.grab_link(),
            Some(GrabLink::Url(
                "https://tracker.example.org/t.torrent".to_string()
            ))
        );
    }

    #[test]
    fn a_release_with_only_a_hash_still_grabs() {
        let hash_only = Release {
            magnet: None,
            download_url: None,
            ..sample_release()
        };
        assert_eq!(
            hash_only.grab_link(),
            Some(GrabLink::Magnet(
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string()
            ))
        );
    }

    #[test]
    fn a_release_with_nothing_to_grab_has_no_link() {
        let empty = Release {
            magnet: None,
            download_url: None,
            info_hash: None,
            ..sample_release()
        };
        assert_eq!(empty.grab_link(), None);
    }

    #[test]
    fn a_duplicate_key_prefers_the_info_hash() {
        let mut release = Release {
            guid: "g".to_string(),
            title: "Some.Release".to_string(),
            indexer_id: "i".to_string(),
            indexer_name: "N".to_string(),
            size_bytes: Some(10),
            seeders: None,
            leechers: None,
            publish_unix: None,
            magnet: None,
            info_hash: Some("ABCDEF".to_string()),
            download_url: None,
            info_url: None,
            categories: Vec::new(),
        };
        assert_eq!(release.duplicate_key(), "hash:abcdef");
        release.info_hash = None;
        assert_eq!(release.duplicate_key(), "title:some.release:10");
    }

    #[test]
    fn a_key_a_debug_line_prints_is_redacted() {
        let command = Command::Test {
            profile: crate::persist::settings::IndexerProfile::default(),
            api_key: Secret::new(Some("secret-key-1234".to_string())),
        };
        let printed = format!("{command:?}");
        assert!(!printed.contains("secret-key-1234"), "{printed}");
        assert!(printed.contains("<redacted>"), "{printed}");
    }

    #[test]
    fn a_blank_key_is_no_key() {
        assert_eq!(Secret::new(Some("   ".to_string())).as_deref(), None);
        assert_eq!(Secret::new(None).as_deref(), None);
        assert_eq!(
            Secret::new(Some("  key  ".to_string())).as_deref(),
            Some("key")
        );
    }

    #[test]
    fn a_caps_summary_names_the_first_few_categories() {
        let caps = IndexerCaps {
            categories: ["Movies", "TV/HD", "Music", "Books", "Audio"]
                .into_iter()
                .enumerate()
                .map(|(index, name)| IndexerCategory {
                    id: 1000 + index as u32,
                    name: name.to_string(),
                })
                .collect(),
            ..IndexerCaps::default()
        };
        assert_eq!(
            caps.category_names().as_deref(),
            Some("Movies, TV/HD, Music, +2 more")
        );

        let two = IndexerCaps {
            categories: caps.categories[..2].to_vec(),
            ..IndexerCaps::default()
        };
        assert_eq!(two.category_names().as_deref(), Some("Movies, TV/HD"));

        assert_eq!(IndexerCaps::default().category_names(), None);
    }

    #[test]
    fn a_truncated_answer_says_what_it_fits() {
        assert_eq!(
            Truncation {
                kept: 500,
                total: 1300
            }
            .sentence(),
            "Showing the first 500 of 1300 releases."
        );
    }

    #[test]
    fn a_search_error_belongs_to_every_tracker_failing_together() {
        let answered = SearchOutcome {
            results: Vec::new(),
            indexers: vec![
                IndexerSearchState {
                    indexer_id: "a".to_string(),
                    indexer_name: "A".to_string(),
                    count: 0,
                    error: None,
                },
                IndexerSearchState {
                    indexer_id: "b".to_string(),
                    indexer_name: "B".to_string(),
                    count: 0,
                    error: Some("The tracker is unavailable.".to_string()),
                },
            ],
            truncated: None,
        };
        // One tracker answered, so an empty list means "no releases matched",
        // not "the search failed".
        assert!(!answered.all_failed());
        assert!(answered.first_error().is_some());

        let failed = SearchOutcome {
            indexers: vec![
                IndexerSearchState {
                    indexer_id: "a".to_string(),
                    indexer_name: "A".to_string(),
                    count: 0,
                    error: Some("The tracker rejected the API key.".to_string()),
                },
                IndexerSearchState {
                    indexer_id: "b".to_string(),
                    indexer_name: "B".to_string(),
                    count: 0,
                    error: Some("The tracker is unavailable.".to_string()),
                },
            ],
            ..SearchOutcome::default()
        };
        assert!(failed.all_failed());
        // Asking nobody is not the same as everybody failing.
        assert!(!SearchOutcome::default().all_failed());
    }
}
