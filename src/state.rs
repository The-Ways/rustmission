//! Application state shared by every view (T015, FR-013, FR-041 - FR-047, FR-069).
//!
//! The signals here are the UI's whole memory. The worker owns everything that
//! talks to the daemon, so nothing in this module can reach the network.

use std::collections::BTreeSet;
use std::ops::Range;
use std::time::Duration;

use dioxus::prelude::*;
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;

use crate::indexer::types::{IndexerSearchState, IndexerState, Release, SearchKind, Truncation};
use crate::persist::settings::{
    ColumnKey, DisplaySize, ServerProfile, Settings, SettingsStore, SortKind, StartupMode, Theme,
    UploadDefaults,
};
use crate::transmission::session::CommandSender;
use crate::transmission::types::{
    AddOutcome, Bucket, CertificateDescription, Command, ConnectionState, DetailsPayload,
    DetailsView, ListSnapshot, Notice, NoticeKind, TorrentId, TorrentRow, TorrentSource,
    TrackerSummary, UploadOptions,
};

/// How many rows beyond the viewport are rendered (FR-040).
pub const OVERSCAN: usize = 8;

/// The \`data-theme\` value the shell puts on the root element (FR-114).
///
/// \`system\` is the value the stylesheet's \`prefers-color-scheme\` block reacts
/// to, so following the operating system live needs no code here.
pub fn theme_attribute(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    }
}

/// The \`data-size\` value the shell puts on the root element (FR-114).
///
/// Compact listings force the small metrics whatever the display size says.
pub fn size_attribute(size: DisplaySize, compact: bool) -> &'static str {
    if compact {
        return "small";
    }
    match size {
        DisplaySize::Small => "small",
        DisplaySize::Normal => "normal",
        DisplaySize::Large => "large",
    }
}

/// Push an edited document into the interface and onto disk (FR-104).
///
/// There is no Save button: every control calls this and the store coalesces
/// the writes.
pub fn persist(state: &mut AppState, store: &SettingsStore, settings: Settings) {
    let mut settings = settings;
    settings.normalize();
    state.settings.set(settings.clone());
    store.save(settings);
}

/// How long the search field waits before it narrows the list (FR-048).
pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// The status, label, tracker, and search filters of the torrent list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filters {
    /// The status bucket, \`All\` by default.
    pub bucket: Bucket,
    /// Only torrents carrying this label.
    pub label: Option<String>,
    /// Only torrents announcing to this tracker.
    pub tracker: Option<String>,
    /// The raw search field contents.
    pub search: String,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            bucket: Bucket::All,
            label: None,
            tracker: None,
            search: String::new(),
        }
    }
}

impl Filters {
    /// True when any filter is narrowing the list.
    pub fn is_narrowed(&self) -> bool {
        self.bucket != Bucket::All
            || self.label.is_some()
            || self.tracker.is_some()
            || !self.search.trim().is_empty()
    }

    /// Drop every narrowing filter, keeping the list itself.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// The sort column and direction (FR-043).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    /// The column being sorted by.
    pub key: ColumnKey,
    /// True for descending.
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            key: ColumnKey::Name,
            desc: false,
        }
    }
}

impl Sort {
    /// Build the sort order stored on a server profile.
    pub fn from_profile(profile: &ServerProfile) -> Self {
        match profile.sort_key {
            Some(key) => Self {
                key,
                desc: profile.sort_desc,
            },
            None => Self::default(),
        }
    }

    /// The next state when a header is clicked (FR-043).
    pub fn toggled(&self, key: ColumnKey) -> Self {
        if self.key == key {
            Self {
                key,
                desc: !self.desc,
            }
        } else {
            Self {
                key,
                desc: matches!(key.sort_kind(), SortKind::Numeric),
            }
        }
    }
}

/// The selection model: a set of ids plus the anchor shift-click extends from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    /// The selected torrents.
    pub ids: BTreeSet<TorrentId>,
    /// The row a shift-click measures from.
    pub anchor: Option<TorrentId>,
}

impl Selection {
    /// True when nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// How many torrents are selected.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// True when this torrent is part of the selection.
    pub fn contains(&self, id: &TorrentId) -> bool {
        self.ids.contains(id)
    }

    /// The selected ids as an ordered vector, for commands and dialogs.
    pub fn ordered(&self) -> Vec<TorrentId> {
        self.ids.iter().cloned().collect()
    }

    /// Replace the selection with a single row.
    pub fn select_only(&mut self, id: &TorrentId) {
        self.ids.clear();
        self.ids.insert(id.clone());
        self.anchor = Some(id.clone());
    }

    /// Add or remove a single row without disturbing the rest.
    pub fn toggle(&mut self, id: &TorrentId) {
        if self.ids.contains(id) {
            self.ids.remove(id);
        } else {
            self.ids.insert(id.clone());
            self.anchor = Some(id.clone());
        }
    }

    /// Select every row between the anchor and \`id\` in list order (FR-045).
    pub fn extend_to(&mut self, id: &TorrentId, order: &[TorrentId]) {
        let Some(anchor) = self.anchor.clone() else {
            self.select_only(id);
            return;
        };
        let from = order.iter().position(|candidate| candidate == &anchor);
        let to = order.iter().position(|candidate| candidate == id);
        match (from, to) {
            (Some(from), Some(to)) => {
                let (low, high) = if from <= to { (from, to) } else { (to, from) };
                for candidate in &order[low..=high] {
                    self.ids.insert(candidate.clone());
                }
            }
            _ => self.select_only(id),
        }
    }

    /// Select every row.
    pub fn select_all(&mut self, order: &[TorrentId]) {
        self.ids = order.iter().cloned().collect();
        self.anchor = order.first().cloned();
    }

    /// The row keyboard movement treats as the current row.
    pub fn focus_index(&self, order: &[TorrentId]) -> Option<usize> {
        self.anchor
            .as_ref()
            .and_then(|anchor| order.iter().position(|id| id == anchor))
            .or_else(|| {
                self.ids
                    .iter()
                    .next()
                    .and_then(|id| order.iter().position(|candidate| candidate == id))
            })
    }

    /// Move the current row by `delta`, replacing the selection or extending it
    /// from the anchor when shift is held (FR-045).
    pub fn move_by(&mut self, order: &[TorrentId], delta: i64, extend: bool) -> Option<TorrentId> {
        if order.is_empty() {
            return None;
        }
        let next = match self.focus_index(order) {
            Some(index) => (index as i64 + delta).clamp(0, order.len() as i64 - 1) as usize,
            None if delta < 0 => order.len() - 1,
            None => 0,
        };
        let id = order[next].clone();
        if !extend {
            self.select_only(&id);
            return Some(id);
        }
        let anchor = self.anchor.clone().unwrap_or_else(|| id.clone());
        self.anchor = Some(anchor.clone());
        match (
            order.iter().position(|candidate| candidate == &anchor),
            order.iter().position(|candidate| candidate == &id),
        ) {
            (Some(from), Some(to)) => {
                let (low, high) = if from <= to { (from, to) } else { (to, from) };
                self.ids = order[low..=high].iter().cloned().collect();
            }
            _ => self.select_only(&id),
        }
        Some(id)
    }

    /// Forget everything.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Drop ids that no longer exist, keeping the rest across a refresh (FR-046).
    pub fn retain_existing(&mut self, order: &[TorrentId]) {
        self.ids.retain(|id| order.contains(id));
        if let Some(anchor) = &self.anchor {
            if !order.contains(anchor) {
                self.anchor = None;
            }
        }
    }
}

/// What the details panel is showing (FR-088).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DetailsState {
    /// The torrent whose details are open.
    pub open: Option<TorrentId>,
    /// The visible tab.
    pub view: Option<DetailsView>,
    /// The last payload the worker sent for that torrent.
    pub payload: Option<(TorrentId, DetailsPayload)>,
    /// True while the first payload for the current torrent is outstanding.
    pub loading: bool,
    /// The daemon's message when the request failed.
    pub error: Option<String>,
}

impl DetailsState {
    /// Open the panel for a torrent, asking for a payload when the id changed.
    pub fn open(&mut self, id: &TorrentId, view: DetailsView) {
        let same = self.open.as_ref() == Some(id);
        if !same {
            self.payload = None;
            self.loading = true;
        } else if self
            .payload
            .as_ref()
            .map(|(payload_id, _)| payload_id != id)
            != Some(false)
        {
            self.loading = true;
        }
        self.open = Some(id.clone());
        self.view = Some(view);
        self.error = None;
    }

    /// Close the panel and forget the payload.
    pub fn close(&mut self) {
        self.open = None;
        self.view = None;
        self.payload = None;
        self.loading = false;
        self.error = None;
    }

    /// True when the panel is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The payload for the currently open torrent, if it has arrived.
    pub fn current(&self) -> Option<&DetailsPayload> {
        match (&self.open, &self.payload) {
            (Some(open), Some((id, payload))) if open == id => Some(payload),
            _ => None,
        }
    }

    /// The tab to draw, defaulting to Info.
    pub fn view(&self) -> DetailsView {
        self.view.unwrap_or(DetailsView::Info)
    }

    /// Forget the payload when its torrent leaves the list.
    pub fn retain_in(&mut self, order: &[TorrentId]) {
        if let Some(open) = &self.open {
            if !order.contains(open) {
                self.close();
            }
        }
    }
}

/// The tracker search overlay's state.
///
/// The query field is a plain string: the overlay is closed between searches,
/// so there is nothing to debounce and nothing to persist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchUi {
    /// What the user typed.
    pub query: String,
    /// Which content type to ask for.
    pub kind: SearchKind,
    /// One Torznab category id, or every category when None.
    pub category: Option<u32>,
    /// True between sending a search and receiving its answer.
    pub running: bool,
    /// The merged rows, newest search wins.
    pub results: Vec<Release>,
    /// One line per tracker that was asked.
    pub indexers: Vec<IndexerSearchState>,
    /// The one sentence shown when every tracker failed.
    pub error: Option<String>,
    /// How many rows the answer held beyond the cap the overlay shows, if any.
    pub truncated: Option<Truncation>,
}

impl SearchUi {
    /// True before the first answer arrives, so the empty state can say so.
    pub fn is_empty(&self) -> bool {
        self.results.is_empty() && !self.running && self.error.is_none()
    }
}

/// The whole UI state, provided as a context by the root component.
#[derive(Clone, Copy)]
pub struct AppState {
    /// The connection the worker last reported.
    pub connection: Signal<ConnectionState>,
    /// The list exactly as the worker sent it, in list order.
    pub rows: Signal<Vec<TorrentRow>>,
    /// The selection.
    pub selection: Signal<Selection>,
    /// The filters.
    pub filters: Signal<Filters>,
    /// The sort order.
    pub sort: Signal<Sort>,
    /// The details panel.
    pub details: Signal<DetailsState>,
    /// The stacked toasts.
    pub notices: Signal<Vec<Notice>>,
    /// The live settings document.
    pub settings: Signal<Settings>,
    /// Free space on the daemon's download directory.
    pub free_space: Signal<Option<u64>>,
    /// The server the current list belongs to.
    pub active_server: Signal<Option<String>>,
    /// The server this process last connected to, or tried to, so a full page
    /// can offer Retry after startup without falling back to the welcome form.
    pub last_server_id: Signal<Option<String>>,
    /// Whether the search field should take focus on the next frame.
    pub focus_search: Signal<bool>,
    /// Set when a connection attempt failed, so the welcome form can show it.
    pub connect_error: Signal<Option<String>>,
    /// A magnet received before a successful connection (FR-126).
    pub pending_magnet: Signal<Option<String>>,
    /// True while the settings layer is drawn over the current route.
    pub settings_open: Signal<bool>,
    /// The settings tab the layer should open on (FR-057 routes the menu here).
    pub settings_tab: Signal<String>,
    /// True while a list request is outstanding, so the status area can say
    /// that synchronization is slow without blocking the interface (FR-029).
    pub syncing: Signal<bool>,
    /// The modal dialog currently on screen, if any (FR-070 - FR-078).
    pub modal: Signal<Option<Modal>>,
    /// The indexers as the worker last reported them.
    pub indexers: Signal<Vec<IndexerState>>,
    /// True while the tracker search overlay is drawn over the current route.
    pub search_open: Signal<bool>,
    /// The tracker search overlay's state.
    pub search: Signal<SearchUi>,
}

impl AppState {
    /// Create the state. Must run inside a component scope.
    pub fn new(settings: Settings) -> Self {
        Self {
            connection: Signal::new(ConnectionState::Disconnected),
            rows: Signal::new(Vec::new()),
            selection: Signal::new(Selection::default()),
            filters: Signal::new(Filters::default()),
            sort: Signal::new(Sort::default()),
            details: Signal::new(DetailsState::default()),
            notices: Signal::new(Vec::new()),
            settings: Signal::new(settings),
            free_space: Signal::new(None),
            active_server: Signal::new(None),
            last_server_id: Signal::new(None),
            focus_search: Signal::new(false),
            connect_error: Signal::new(None),
            pending_magnet: Signal::new(None),
            settings_open: Signal::new(false),
            settings_tab: Signal::new("general".to_string()),
            syncing: Signal::new(false),
            modal: Signal::new(None),
            indexers: Signal::new(Vec::new()),
            search_open: Signal::new(false),
            search: Signal::new(SearchUi::default()),
        }
    }

    /// Open a modal dialog, replacing whatever was open (FR-070).
    pub fn open_modal(&mut self, modal: Modal) {
        self.modal.set(Some(modal));
    }

    /// Close the modal dialog.
    pub fn close_modal(&mut self) {
        self.modal.set(None);
    }

    /// Show a status bucket, clearing a selection the filter would hide (FR-052).
    pub fn set_bucket(&mut self, bucket: Bucket) {
        if self.filters.read().bucket == bucket {
            return;
        }
        self.filters.write().bucket = bucket;
        self.selection.write().clear();
    }

    /// Show one label, or every label when given None (FR-050, FR-052).
    pub fn set_label(&mut self, label: Option<String>) {
        if self.filters.read().label == label {
            return;
        }
        self.filters.write().label = label;
        self.selection.write().clear();
    }

    /// Show one tracker, or every tracker when given None (FR-053, FR-052).
    pub fn set_tracker(&mut self, tracker: Option<String>) {
        if self.filters.read().tracker == tracker {
            return;
        }
        self.filters.write().tracker = tracker;
        self.selection.write().clear();
    }

    /// Record the debounced search text; a search never changes the selection
    /// (FR-048, FR-052).
    pub fn set_search(&mut self, text: impl Into<String>) {
        self.filters.write().search = text.into();
    }

    /// Drop every narrowing filter (FR-047).
    pub fn clear_filters(&mut self) {
        self.filters.write().clear();
        self.selection.write().clear();
    }

    /// The torrents the table should draw, in order (FR-047).
    pub fn visible(&self) -> Vec<TorrentRow> {
        let filters = self.filters.read().clone();
        let sort = self.sort.read().clone();
        let rows = self.rows.read();
        visible_rows(&rows, &filters, &sort)
    }

    /// The ids of the visible rows, in the order they appear.
    pub fn visible_ids(&self) -> Vec<TorrentId> {
        self.visible().into_iter().map(|row| row.id).collect()
    }

    /// How many torrents each status filter would show (FR-049).
    pub fn bucket_counts(&self) -> Vec<(Bucket, usize)> {
        let rows = self.rows.read();
        Bucket::ALL
            .iter()
            .map(|bucket| {
                (
                    *bucket,
                    rows.iter().filter(|row| row.in_bucket(*bucket)).count(),
                )
            })
            .collect()
    }

    /// Every label that exists on this server, sorted (FR-050).
    pub fn labels(&self) -> Vec<String> {
        let rows = self.rows.read();
        let mut labels: Vec<String> = rows
            .iter()
            .flat_map(|row| row.labels.iter().cloned())
            .collect();
        labels.sort();
        labels.dedup();
        labels
    }

    /// Every tracker host that exists on this server, sorted (FR-051).
    pub fn tracker_hosts(&self) -> Vec<String> {
        let rows = self.rows.read();
        let mut hosts: Vec<String> = rows
            .iter()
            .flat_map(|row| row.trackers.iter())
            .map(tracker_host_label)
            .filter(|host| !host.is_empty())
            .collect();
        hosts.sort();
        hosts.dedup();
        hosts
    }

    /// The summed download and upload rates of the visible rows (FR-059).
    pub fn footer_totals(&self) -> (u64, u64) {
        let rows = self.visible();
        let down = rows.iter().map(|row| row.rate_download).sum();
        let up = rows.iter().map(|row| row.rate_upload).sum();
        (down, up)
    }

    /// Replace the list, keeping the selection on rows that still exist (FR-046).
    pub fn apply_snapshot(&mut self, snapshot: &ListSnapshot) {
        let mut rows = self.rows.write();
        let mut next: Vec<TorrentRow> = if snapshot.full {
            Vec::new()
        } else {
            rows.clone()
        };
        for removed in &snapshot.removed {
            next.retain(|row| &row.id != removed);
        }
        for row in &snapshot.rows {
            match next.iter_mut().find(|existing| existing.id == row.id) {
                Some(existing) => {
                    // A slim poll carries no `files` array, so the row it
                    // replaces has no file count. Keep the one the visible-rows
                    // request already resolved instead of wiping it on every
                    // poll (FR-033, docs/DECISIONS.md).
                    let file_count = row.file_count.or(existing.file_count);
                    *existing = row.clone();
                    existing.file_count = file_count;
                }
                None => next.push(row.clone()),
            }
        }
        *rows = next;
        let order: Vec<TorrentId> = rows.iter().map(|row| row.id.clone()).collect();
        drop(rows);
        self.selection.write().retain_existing(&order);
        self.details.write().retain_in(&order);
        if let Some(free) = snapshot.free_disk_space {
            self.free_space.set(Some(free));
        }
    }

    /// Open the details panel for a torrent, on the tab the session last used
    /// (FR-088).
    ///
    /// Every entry point - the double-click, the context menu, the Details
    /// command - comes through here, so the remembered tab cannot be bypassed.
    pub fn open_details(&mut self, commands: &CommandSender, id: TorrentId) {
        let view = DetailsView::from_key(&self.settings.read().ui.details_tab);
        self.details.write().open(&id, view);
        commands.send(Command::DetailsOpen { id, view });
    }

    /// Push a toast, dismissing an identical one first (FR-058).
    pub fn notify(&mut self, kind: NoticeKind, title: impl Into<String>, body: impl Into<String>) {
        let title = title.into();
        let body = body.into();
        let mut notices = self.notices.write();
        notices.retain(|notice| notice.title != title || notice.body != body);
        let id = notices.iter().map(|notice| notice.id).max().unwrap_or(0) + 1;
        notices.push(Notice {
            id,
            kind,
            title,
            body,
        });
    }

    /// Remove one toast.
    pub fn dismiss(&mut self, id: u64) {
        self.notices.write().retain(|notice| notice.id != id);
    }
}

/// Reduce, filter, and order the list for the table (FR-041 - FR-048).
pub fn visible_rows(rows: &[TorrentRow], filters: &Filters, sort: &Sort) -> Vec<TorrentRow> {
    let matcher = SkimMatcherV2::default();
    let mut result: Vec<TorrentRow> = rows
        .iter()
        .filter(|row| matches_filters(row, filters, &matcher))
        .cloned()
        .collect();
    sort_rows(&mut result, sort);
    result
}

/// True when a row survives every active filter.
pub fn matches_filters(row: &TorrentRow, filters: &Filters, matcher: &SkimMatcherV2) -> bool {
    if !row.in_bucket(filters.bucket) {
        return false;
    }
    if let Some(label) = &filters.label {
        // An empty label is the sidebar's "No label" entry.
        if label.is_empty() {
            if !row.labels.is_empty() {
                return false;
            }
        } else if !row.labels.iter().any(|candidate| candidate == label) {
            return false;
        }
    }
    if let Some(tracker) = &filters.tracker {
        if !row
            .trackers
            .iter()
            .any(|candidate| &tracker_host_label(candidate) == tracker)
        {
            return false;
        }
    }
    let query = filters.search.trim();
    if query.is_empty() {
        return true;
    }
    if row
        .id
        .as_str()
        .to_ascii_lowercase()
        .contains(&query.to_ascii_lowercase())
    {
        return true;
    }
    matcher
        .fuzzy_match(&row.display_name, query)
        .map(|score| score > 0)
        .unwrap_or(false)
}

/// The tracker label used by the sidebar and the Tracker column (FR-036).
pub fn tracker_host_label(tracker: &TrackerSummary) -> String {
    if let Some(sitename) = tracker.sitename.as_deref() {
        if !sitename.is_empty() {
            return sitename.to_string();
        }
    }
    crate::format::tracker_host(&tracker.announce).unwrap_or_default()
}

/// Sort in place; blank values always trail, whichever the direction (FR-043).
pub fn sort_rows(rows: &mut [TorrentRow], sort: &Sort) {
    rows.sort_by(|left, right| {
        let left_value = sort_value(left, sort.key);
        let right_value = sort_value(right, sort.key);
        let has_blank = matches!(
            (&left_value, &right_value),
            (SortValue::Blank, _) | (_, SortValue::Blank)
        );
        let ordering = match (&left_value, &right_value) {
            (SortValue::Blank, SortValue::Blank) => std::cmp::Ordering::Equal,
            (SortValue::Blank, _) => std::cmp::Ordering::Greater,
            (_, SortValue::Blank) => std::cmp::Ordering::Less,
            (SortValue::Text(left), SortValue::Text(right)) => {
                left.to_lowercase().cmp(&right.to_lowercase())
            }
            (SortValue::Number(left), SortValue::Number(right)) => {
                left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
            }
            (SortValue::Text(left), SortValue::Number(right)) => {
                left.to_lowercase().cmp(&right.to_string())
            }
            (SortValue::Number(left), SortValue::Text(right)) => {
                left.to_string().cmp(&right.to_lowercase())
            }
        };
        let ordering = if sort.desc && !has_blank {
            ordering.reverse()
        } else {
            ordering
        };
        ordering.then_with(|| left.id.as_str().cmp(right.id.as_str()))
    });
}

/// A sortable projection of one column of one row.
#[derive(Debug, Clone, PartialEq)]
pub enum SortValue {
    /// A text column.
    Text(String),
    /// A numeric column.
    Number(f64),
    /// A column with no value for this row.
    Blank,
}

/// Project one column of a row for sorting.
pub fn sort_value(row: &TorrentRow, key: ColumnKey) -> SortValue {
    let number = |value: f64| SortValue::Number(value);
    let optional = |value: Option<f64>| match value {
        Some(value) => SortValue::Number(value),
        None => SortValue::Blank,
    };
    match key {
        ColumnKey::Name => SortValue::Text(row.display_name.clone()),
        ColumnKey::Size => number(row.total_size as f64),
        ColumnKey::Down => number(row.rate_download as f64),
        ColumnKey::Up => number(row.rate_upload as f64),
        ColumnKey::UploadTotal => number(row.uploaded_ever as f64),
        ColumnKey::Progress => number(row.percent_done),
        ColumnKey::Label => match row.primary_label() {
            Some(label) => SortValue::Text(label.to_string()),
            None => SortValue::Blank,
        },
        ColumnKey::DateAdded => number(row.added_date as f64),
        ColumnKey::DateCompleted => {
            if row.done_date > 0 {
                number(row.done_date as f64)
            } else {
                SortValue::Blank
            }
        }
        ColumnKey::Peers => number(row.peers_connected as f64),
        ColumnKey::Seeds => number(row.peers_getting_from_us as f64),
        ColumnKey::Queue => {
            if row.queue_position >= 0 {
                number(row.queue_position as f64)
            } else {
                SortValue::Blank
            }
        }
        ColumnKey::Eta => optional(row.eta.map(|eta| eta as f64)),
        ColumnKey::Ratio => {
            if row.upload_ratio >= 0.0 {
                number(row.upload_ratio)
            } else {
                SortValue::Blank
            }
        }
        ColumnKey::RatioLimit => optional(row.seed_ratio_limit),
        ColumnKey::DownLimit => optional(row.download_limit.map(|limit| limit as f64)),
        ColumnKey::UpLimit => optional(row.upload_limit.map(|limit| limit as f64)),
        ColumnKey::Availability => optional(row.availability_percent),
        ColumnKey::Remaining => number(row.left_until_done as f64),
        ColumnKey::Files => optional(row.file_count.map(f64::from)),
        ColumnKey::ActiveTime => number((row.seconds_downloading + row.seconds_seeding) as f64),
        ColumnKey::SeedingTime => number(row.seconds_seeding as f64),
        ColumnKey::LastActivity => {
            if row.activity_date > 0 {
                number(row.activity_date as f64)
            } else {
                SortValue::Blank
            }
        }
        ColumnKey::StartedOn => {
            if row.start_date > 0 {
                number(row.start_date as f64)
            } else {
                SortValue::Blank
            }
        }
        ColumnKey::Group => {
            if row.group.is_empty() {
                SortValue::Blank
            } else {
                SortValue::Text(row.group.clone())
            }
        }
        ColumnKey::Tracker => match row.trackers.first() {
            Some(tracker) => {
                let label = tracker_host_label(tracker);
                if label.is_empty() {
                    SortValue::Blank
                } else {
                    SortValue::Text(label)
                }
            }
            None => SortValue::Blank,
        },
        ColumnKey::Wasted => number(row.corrupt_ever as f64),
        ColumnKey::BandwidthPriority => number(row.bandwidth_priority as f64),
        ColumnKey::Private => {
            SortValue::Text(if row.is_private { "Yes" } else { "No" }.to_string())
        }
        ColumnKey::Stalled => {
            SortValue::Text(if row.is_stalled { "Yes" } else { "No" }.to_string())
        }
    }
}

/// The window of rows a virtualized table draws (FR-040).
pub fn row_window(
    total: usize,
    row_height: f64,
    scroll_top: f64,
    viewport_height: f64,
) -> Range<usize> {
    if total == 0 || row_height <= 0.0 {
        return 0..0;
    }
    let first = (scroll_top.max(0.0) / row_height).floor() as usize;
    let visible = (viewport_height.max(0.0) / row_height).ceil() as usize + 1;
    let start = first.saturating_sub(OVERSCAN).min(total);
    let end = (first + visible + OVERSCAN).min(total);
    start..end.max(start)
}

/// The value shared by every selected torrent, or None when they disagree (FR-069).
pub fn common_value<T: PartialEq + Clone>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut iterator = values.into_iter();
    let first = iterator.next()?;
    if iterator.all(|value| value == first) {
        Some(first)
    } else {
        None
    }
}

/// Where a launch should go (FR-012).
#[derive(Debug, Clone, PartialEq)]
pub enum StartupDecision {
    /// Open the torrent list against this profile.
    Connect(Box<ServerProfile>),
    /// Open the welcome form.
    Welcome,
}

/// Resolve the startup preference against the saved profiles (FR-012).
pub fn resolve_startup(settings: &Settings) -> StartupDecision {
    match settings.startup {
        StartupMode::Ask => StartupDecision::Welcome,
        StartupMode::Latest => match settings.latest_server() {
            Some(server) => StartupDecision::Connect(Box::new(server.clone())),
            None => StartupDecision::Welcome,
        },
        StartupMode::Default => match settings.default_server() {
            Some(server) => StartupDecision::Connect(Box::new(server.clone())),
            None => StartupDecision::Welcome,
        },
    }
}

/// True when a column sorts numerically, so the header can label the arrow (FR-043).
pub fn is_numeric_sort(key: ColumnKey) -> bool {
    !matches!(key.sort_kind(), SortKind::Alpha)
}

// ---------------------------------------------------------------------------
// The add plan (FR-078, FR-079)
// ---------------------------------------------------------------------------

/// Whether an add opens the dialog, and which options to prefill (FR-078).
#[derive(Debug, Clone, PartialEq)]
pub struct AddPlan {
    /// True when the dialog must be shown before anything is uploaded.
    pub dialog: bool,
    /// The options the dialog opens with, or the options used directly.
    pub options: UploadOptions,
}

impl From<&UploadDefaults> for UploadOptions {
    fn from(defaults: &UploadDefaults) -> Self {
        Self {
            location: defaults.location.clone(),
            label: defaults.label.clone(),
            start_torrent: defaults.start_torrent,
            sequential: defaults.sequential,
            download_limit_kbps: defaults.download_limit_kbps,
            upload_limit_kbps: defaults.upload_limit_kbps,
            peer_limit: defaults.peer_limit,
            unwanted_indexes: Vec::new(),
        }
    }
}

/// True when the platform's advanced modifier was held (FR-078).
///
/// Alt on macOS, Shift on Windows and Linux - the same modifier the platform
/// uses for "show me the details" during a drag.
pub fn advanced_modifier(shift: bool, alt: bool) -> bool {
    if cfg!(target_os = "macos") {
        alt
    } else {
        shift
    }
}

/// Decide what happens to an incoming torrent (FR-078, FR-079).
///
/// The dialog opens when the user asked for the advanced command, when the
/// platform's advanced modifier was held, or when the setting says to always
/// ask. Otherwise the upload starts immediately, using the profile's default
/// upload options when that switch is on and nothing but start-torrent on
/// when it is off.
pub fn add_plan(settings: &Settings, profile: Option<&ServerProfile>, advanced: bool) -> AddPlan {
    let options = match profile {
        Some(profile) if profile.default_upload_options_enabled => {
            UploadOptions::from(&profile.default_upload_options)
        }
        _ => UploadOptions::default(),
    };
    AddPlan {
        dialog: advanced || settings.always_prompt_upload_options,
        options,
    }
}

/// The launch-style argument a source can be replayed from (FR-126).
pub fn source_argument(source: &TorrentSource) -> Option<String> {
    match source {
        TorrentSource::Magnet(link) => Some(link.clone()),
        TorrentSource::Url(url) => Some(url.clone()),
        TorrentSource::File { path, .. } => Some(path.to_string_lossy().to_string()),
    }
}

/// Route an incoming torrent through the one path every entry point shares
/// (FR-074, FR-078, FR-084).
///
/// Either the add dialog opens with the source already parsed, or the upload
/// starts right away with the planned options. Drag-and-drop, the file picker,
/// the clipboard, the operating system's magnet protocol, and the watched
/// folder all funnel through here so they cannot drift apart.
pub fn begin_add(
    state: &mut AppState,
    commands: &CommandSender,
    source: TorrentSource,
    advanced: bool,
) {
    // Nothing can be added before there is a session, so the request waits as
    // the pending argument until the connection is up (FR-126). The wait is
    // never silent: the user is told the torrent is queued rather than left
    // wondering why nothing happened.
    if !state.connection.read().is_connected() {
        if let Some(argument) = source_argument(&source) {
            state.pending_magnet.set(Some(argument));
        }
        state.notify(NoticeKind::Warning, QUEUED_TITLE, QUEUED_NOTICE);
        return;
    }
    let settings = state.settings.read().clone();
    let profile = state
        .active_server
        .read()
        .clone()
        .and_then(|id| settings.server(&id).cloned());
    let plan = add_plan(&settings, profile.as_ref(), advanced);
    if plan.dialog {
        state.open_modal(Modal::Add {
            source: Some(source),
            advanced,
        });
    } else {
        commands.send(Command::AddTorrent {
            source,
            options: plan.options,
        });
    }
}

/// The title of the notice a parked add raises (FR-126).
pub const QUEUED_TITLE: &str = "Torrent queued";

/// The body of the notice a parked add raises (FR-126).
pub const QUEUED_NOTICE: &str =
    "No server is connected. The torrent is queued and will be added once the server is back.";

/// The message shown when a torrent URL turned out to be an ordinary web page.
pub const NOT_A_TORRENT: &str =
    "That link is a web page, not a .torrent file. Use the page's magnet link or its .torrent download.";

/// The title of every add notice that reports a genuine failure.
const ADD_FAILED_TITLE: &str = "Could not add torrent";

/// The toast an add outcome becomes, or None when it needs none (FR-058).
///
/// `Added` is silent - the new row is the feedback. A duplicate is a warning
/// that names the torrent Transmission already holds, never an error, because
/// nothing went wrong. A refused add carries the daemon's own result string,
/// and a transport failure keeps the documented sentence (FR-080 - FR-082).
pub fn add_notice(outcome: &AddOutcome) -> Option<(NoticeKind, &'static str, String)> {
    match outcome {
        AddOutcome::Added => None,
        AddOutcome::Duplicate { name, hash_string } => {
            let body = if !name.is_empty() {
                format!("«{name}» is already in Transmission")
            } else if !hash_string.is_empty() {
                format!("{hash_string} is already in Transmission")
            } else {
                "This torrent is already in Transmission".to_string()
            };
            Some((NoticeKind::Warning, "Already in Transmission", body))
        }
        AddOutcome::MissingId => Some((
            NoticeKind::Error,
            ADD_FAILED_TITLE,
            crate::transmission::types::MISSING_TORRENT_ID.to_string(),
        )),
        AddOutcome::NotATorrent => Some((
            NoticeKind::Warning,
            ADD_FAILED_TITLE,
            NOT_A_TORRENT.to_string(),
        )),
        AddOutcome::Failed { kind, message } => {
            let body = if message.is_empty() {
                kind.sentence().to_string()
            } else {
                message.clone()
            };
            Some((NoticeKind::Error, ADD_FAILED_TITLE, body))
        }
    }
}

// ---------------------------------------------------------------------------
// Server profile operations (FR-007, FR-009, FR-010, FR-011, FR-013)
// ---------------------------------------------------------------------------

/// Add a profile to the document, returning its position in the list.
pub fn add_profile(settings: &mut Settings, profile: ServerProfile) -> usize {
    settings.servers.push(profile);
    settings.servers.len() - 1
}

/// Rename a profile. Returns false when the id is unknown.
pub fn rename_profile(settings: &mut Settings, id: &str, name: &str) -> bool {
    match settings.server_mut(id) {
        Some(profile) => {
            profile.name = name.trim().to_string();
            true
        }
        None => false,
    }
}

/// Move a profile to a new position in the list.
pub fn reorder_profile(settings: &mut Settings, from: usize, to: usize) -> bool {
    let len = settings.servers.len();
    if from >= len || to >= len {
        return false;
    }
    if from == to {
        return true;
    }
    let profile = settings.servers.remove(from);
    settings.servers.insert(to, profile);
    true
}

/// Mark one profile as the default, clearing every other flag (FR-009).
pub fn set_default_profile(settings: &mut Settings, id: &str) -> bool {
    if settings.server(id).is_none() {
        return false;
    }
    for server in &mut settings.servers {
        server.is_default = server.id == id;
    }
    true
}

/// Record that a profile was just used (FR-010).
pub fn mark_profile_used(settings: &mut Settings, id: &str, now_unix_ms: i64) -> bool {
    match settings.server_mut(id) {
        Some(profile) => {
            profile.last_used_unix_ms = now_unix_ms;
            true
        }
        None => false,
    }
}

/// Remove a profile and everything that belonged to it: the trusted-certificate
/// reference with its PEM file (FR-011, constitution principle III). Returns the
/// removed profile.
///
/// The keychain item is the worker's to delete: the caller that removes a
/// profile sends `Command::ForgetStoredPassword`, so this module never touches
/// secrets and a removal succeeds even when the keychain is unavailable.
pub fn remove_profile(settings: &mut Settings, id: &str) -> Option<ServerProfile> {
    let index = settings.servers.iter().position(|server| server.id == id)?;
    let profile = settings.servers.remove(index);
    if let Some(fingerprint) = profile.certificate_fingerprint.as_deref() {
        if !fingerprint.is_empty() {
            let _ = crate::persist::settings::delete_certificate_file(fingerprint);
            settings
                .certificates
                .retain(|certificate| certificate.fingerprint_sha256 != fingerprint);
        }
    }
    Some(profile)
}

/// The accelerator for the profile at a position, for the first ten only (FR-013).
pub fn profile_accelerator(index: usize) -> Option<String> {
    let key = match index {
        0..=8 => (index + 1).to_string(),
        9 => "0".to_string(),
        _ => return None,
    };
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    Some(format!("{modifier}+{key}"))
}

/// The ordered profile list with the accelerator each one renders (FR-013).
pub fn profile_menu_entries(settings: &Settings) -> Vec<(String, String, Option<String>)> {
    settings
        .servers
        .iter()
        .enumerate()
        .map(|(index, profile)| {
            (
                profile.id.clone(),
                profile.display_name(),
                profile_accelerator(index),
            )
        })
        .collect()
}

/// The modal dialog on screen (FR-070 - FR-078).
///
/// Every variant carries the ids it applies to, because the dialogs are opened
/// from the selection and the worker only ever receives those ids (FR-063).
#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    /// Set Location: a path field plus the server's saved locations (FR-070).
    Location {
        /// The torrents whose data moves.
        ids: Vec<TorrentId>,
    },
    /// Set Label: known labels plus a free-text field (FR-073).
    Label {
        /// The torrents that get the label.
        ids: Vec<TorrentId>,
    },
    /// Set Speed Limits: download and upload in KB/s (FR-065).
    SpeedLimits {
        /// The torrents whose limits change.
        ids: Vec<TorrentId>,
    },
    /// Set Ratio: the seed ratio limit (FR-066).
    Ratio {
        /// The torrents whose ratio limit changes.
        ids: Vec<TorrentId>,
    },
    /// The delete-with-data confirmation (FR-067, FR-068).
    RemoveWithData {
        /// The torrents about to lose their data.
        ids: Vec<TorrentId>,
    },
    /// The add dialog (FR-076 - FR-081).
    Add {
        /// The source being added; None while a file is still being parsed.
        source: Option<crate::transmission::types::TorrentSource>,
        /// Whether the advanced command opened it.
        advanced: bool,
    },
    /// The tracker removal confirmation (FR-096).
    TrackerRemove {
        /// The torrent that owns the tracker.
        id: TorrentId,
        /// The announce URL about to go away.
        url: String,
    },
    /// The certificate trust prompt raised by a TLS failure (FR-017, FR-018).
    CertificateTrust {
        /// The server whose certificate was rejected.
        server_id: String,
        /// Everything the modal shows about the certificate.
        description: CertificateDescription,
    },
}

impl AppState {
    /// The rows behind the current selection, in list order (FR-069).
    pub fn selected_rows(&self) -> Vec<TorrentRow> {
        let rows = self.rows.read();
        let selection = self.selection.read();
        rows.iter()
            .filter(|row| selection.contains(&row.id))
            .cloned()
            .collect()
    }

    /// The save path every selected torrent agrees on, if any (FR-069, FR-070).
    pub fn shared_location(&self) -> Option<String> {
        common_value(self.selected_rows().into_iter().map(|row| row.download_dir))
    }

    /// The first label every selected torrent agrees on, if any (FR-069, FR-073).
    pub fn shared_label(&self) -> Option<String> {
        common_value(
            self.selected_rows()
                .into_iter()
                .map(|row| row.primary_label().unwrap_or_default().to_string()),
        )
        .filter(|label| !label.is_empty())
    }

    /// The download cap every selected torrent agrees on, in KB/s (FR-065).
    pub fn shared_download_limit_kbps(&self) -> Option<u32> {
        common_value(
            self.selected_rows()
                .into_iter()
                .map(|row| row.download_limit.map(bytes_per_second_to_kbps)),
        )
        .flatten()
    }

    /// The upload cap every selected torrent agrees on, in KB/s (FR-065).
    pub fn shared_upload_limit_kbps(&self) -> Option<u32> {
        common_value(
            self.selected_rows()
                .into_iter()
                .map(|row| row.upload_limit.map(bytes_per_second_to_kbps)),
        )
        .flatten()
    }

    /// The seed ratio limit every selected torrent agrees on (FR-066).
    pub fn shared_ratio_limit(&self) -> Option<f64> {
        common_value(
            self.selected_rows()
                .into_iter()
                .map(|row| row.seed_ratio_limit),
        )
        .flatten()
    }
}

/// KB/s for a stored byte-per-second limit (the RPC speaks KB/s, FR-065).
pub fn bytes_per_second_to_kbps(bytes: u64) -> u32 {
    (bytes / 1024) as u32
}

/// Remember a folder as a saved location on a profile (FR-076).
///
/// The same path is never stored twice, and a blank icon is allowed - the
/// sidebar then falls back to its default glyph.
pub fn save_location(
    store: &crate::persist::settings::SettingsStore,
    state: &mut AppState,
    profile_id: &str,
    path: &str,
    icon: &str,
) {
    let mut settings = state.settings.read().clone();
    let Some(profile) = settings.server_mut(profile_id) else {
        return;
    };
    if !profile
        .saved_locations
        .iter()
        .any(|location| location.path == path)
    {
        profile
            .saved_locations
            .push(crate::persist::settings::SavedLocation {
                path: path.to_string(),
                icon: icon.to_string(),
            });
    }
    state.settings.set(settings.clone());
    store.save(settings);
}

#[cfg(test)]
mod tests {
    use super::{sort_rows, sort_value, visible_rows, ColumnKey, Filters, Sort, SortValue};
    use crate::persist::settings::ServerProfile;
    use crate::transmission::map::torrent_row;
    use crate::transmission::types::TorrentRow;
    use serde_json::json;

    /// One row with `files` present (`Some(n)`) or absent (`None`).
    fn row(hash: &str, files: Option<usize>) -> TorrentRow {
        let mut document = json!({ "hashString": hash, "name": hash });
        if let Some(count) = files {
            document["files"] = json!((0..count)
                .map(|index| json!({ "name": format!("file{index}") }))
                .collect::<Vec<_>>());
        }
        torrent_row(&document, false).expect("row")
    }

    /// An unknown file count projects as blank, so a count that has not
    /// arrived yet never takes the place of a real zero (FR-033, FR-043).
    #[test]
    fn sorting_by_files_treats_an_unknown_count_as_blank() {
        let known = row("aa", Some(3));
        let unknown = row("bb", None);
        assert_eq!(sort_value(&known, ColumnKey::Files), SortValue::Number(3.0));
        assert_eq!(sort_value(&unknown, ColumnKey::Files), SortValue::Blank);

        // Ascending, blank trails (docs/ui.md).
        let mut ascending = vec![unknown.clone(), known.clone()];
        sort_rows(
            &mut ascending,
            &Sort {
                key: ColumnKey::Files,
                desc: false,
            },
        );
        assert_eq!(ascending[0].id.as_str(), "aa");
        assert_eq!(ascending[1].id.as_str(), "bb", "blank trails ascending");

        // Descending also trails a blank instead of leading with it.
        let mut descending = vec![unknown, known];
        sort_rows(
            &mut descending,
            &Sort {
                key: ColumnKey::Files,
                desc: true,
            },
        );
        assert_eq!(descending[0].id.as_str(), "aa");
        assert_eq!(descending[1].id.as_str(), "bb", "blank trails descending");
    }

    #[test]
    fn toggled_flips_the_active_column_and_starts_numeric_columns_descending() {
        let name_ascending = Sort::default();
        let flipped = name_ascending.toggled(ColumnKey::Name);
        assert_eq!(
            flipped,
            Sort {
                key: ColumnKey::Name,
                desc: true,
            }
        );
        assert_eq!(
            flipped.toggled(ColumnKey::Name),
            Sort {
                key: ColumnKey::Name,
                desc: false,
            }
        );

        assert_eq!(
            name_ascending.toggled(ColumnKey::Size),
            Sort {
                key: ColumnKey::Size,
                desc: true,
            }
        );
        assert_eq!(
            name_ascending.toggled(ColumnKey::Label),
            Sort {
                key: ColumnKey::Label,
                desc: false,
            }
        );
        assert_eq!(
            name_ascending.toggled(ColumnKey::Eta),
            Sort {
                key: ColumnKey::Eta,
                desc: false,
            }
        );
    }

    #[test]
    fn from_profile_restores_a_saved_sort_or_falls_back_to_the_default() {
        let unsorted = ServerProfile::default();
        assert_eq!(Sort::from_profile(&unsorted), Sort::default());

        let saved = ServerProfile {
            sort_key: Some(ColumnKey::Size),
            sort_desc: true,
            ..ServerProfile::default()
        };
        assert_eq!(
            Sort::from_profile(&saved),
            Sort {
                key: ColumnKey::Size,
                desc: true,
            }
        );
    }

    /// A row whose count is still unknown is not dropped from the list.
    #[test]
    fn an_unknown_file_count_survives_filtering_and_sorting() {
        let rows = vec![row("aa", None), row("bb", Some(5))];
        let visible = visible_rows(
            &rows,
            &Filters::default(),
            &Sort {
                key: ColumnKey::Files,
                desc: false,
            },
        );
        assert_eq!(visible.len(), 2, "an unknown count is not filtered out");
        assert_eq!(visible[1].id.as_str(), "aa", "the unknown count trails");
    }
}
