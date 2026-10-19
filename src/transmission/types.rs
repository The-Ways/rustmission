//! The types that cross the worker/UI boundary (data-model.md §2).
//!
//! Nothing in this module holds a raw RPC document: a row is built from the 40
//! slim list fields and carries no file, peer, piece, or availability arrays
//! (FR-024).

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use super::error::{ErrorKind, RpcError};

/// The Transmission info hash. The only torrent identifier the UI uses (FR-063).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TorrentId(String);

impl TorrentId {
    /// Wrap an info-hash string as returned by the daemon.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The bare hash string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consume the wrapper and return the hash string.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl From<String> for TorrentId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for TorrentId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl AsRef<str> for TorrentId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl std::borrow::Borrow<str> for TorrentId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TorrentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The daemon's numeric status code, 0–6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub enum TorrentStatus {
    /// 0 — stopped.
    Stopped,
    /// 1 — queued to check.
    CheckWait,
    /// 2 — checking.
    Check,
    /// 3 — queued to download.
    DownloadWait,
    /// 4 — downloading.
    Download,
    /// 5 — queued to seed.
    SeedWait,
    /// 6 — seeding.
    Seed,
}

impl TorrentStatus {
    /// The daemon's numeric code.
    pub const fn code(self) -> i64 {
        match self {
            Self::Stopped => 0,
            Self::CheckWait => 1,
            Self::Check => 2,
            Self::DownloadWait => 3,
            Self::Download => 4,
            Self::SeedWait => 5,
            Self::Seed => 6,
        }
    }

    /// Interpret a daemon status code; anything unknown reads as stopped.
    pub const fn from_code(code: i64) -> Self {
        match code {
            1 => Self::CheckWait,
            2 => Self::Check,
            3 => Self::DownloadWait,
            4 => Self::Download,
            5 => Self::SeedWait,
            6 => Self::Seed,
            _ => Self::Stopped,
        }
    }
}

impl From<TorrentStatus> for i64 {
    fn from(value: TorrentStatus) -> Self {
        value.code()
    }
}

impl TryFrom<i64> for TorrentStatus {
    type Error = String;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        Ok(Self::from_code(value))
    }
}

/// The derived status label, in the documented precedence order (FR-030).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StatusText {
    /// status 2.
    Verifying,
    /// status 1.
    QueuedToVerify,
    /// status 3 or 5.
    Queued,
    /// status 6.
    Seeding,
    /// status 4, or a checking torrent that has not reached status 2.
    Downloading,
    /// error != 0.
    Error,
    /// status 0 and not complete.
    Stopped,
    /// status 0, complete, no error.
    Completed,
    /// None of the documented combinations.
    Unknown,
}

impl StatusText {
    /// The exact string the table and details panel render.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Verifying => "Verifying",
            Self::QueuedToVerify => "Queued to Verify",
            Self::Queued => "Queued",
            Self::Seeding => "Seeding",
            Self::Downloading => "Downloading",
            Self::Error => "Error",
            Self::Stopped => "Stopped",
            Self::Completed => "Completed",
            Self::Unknown => "Unknown",
        }
    }
}

impl fmt::Display for StatusText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// The sidebar status buckets; a row may belong to more than one (FR-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Bucket {
    /// Every torrent.
    All,
    /// Downloading or verifying.
    Downloading,
    /// Complete.
    Finished,
    /// Seeding.
    Seeding,
    /// Stopped and incomplete.
    Stopped,
    /// error != 0.
    Error,
}

impl Bucket {
    /// Every bucket in sidebar order.
    pub const ALL: [Bucket; 6] = [
        Bucket::All,
        Bucket::Downloading,
        Bucket::Finished,
        Bucket::Seeding,
        Bucket::Stopped,
        Bucket::Error,
    ];

    /// The sidebar label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Downloading => "Downloading",
            Self::Finished => "Finished",
            Self::Seeding => "Seeding",
            Self::Stopped => "Stopped",
            Self::Error => "Failed",
        }
    }
}

/// One announce URL on a torrent, reduced to the two fields the UI shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackerSummary {
    /// The announce URL.
    pub announce: String,
    /// The site name, when the daemon supplies one.
    pub sitename: Option<String>,
}

/// The compact per-torrent record the worker emits and the UI renders.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TorrentRow {
    /// info hash.
    pub id: TorrentId,
    /// The raw daemon name.
    pub name: String,
    /// The name after the clean-name transformation, when enabled (FR-037).
    pub display_name: String,
    /// The daemon status code.
    pub status: TorrentStatus,
    /// 0 ok, 1 tracker warning, 2 tracker error, 3 local error.
    pub error: u8,
    /// The daemon's error sentence.
    pub error_string: String,
    /// The derived status label.
    pub status_text: StatusText,
    /// 0..1; recheckProgress while verifying.
    pub percent_done: f64,
    /// Total size in bytes.
    pub total_size: u64,
    /// Bytes downloaded this session's lifetime.
    pub downloaded_ever: u64,
    /// Bytes uploaded.
    pub uploaded_ever: u64,
    /// Bytes still needed.
    pub left_until_done: u64,
    /// Wasted bytes.
    pub corrupt_ever: u64,
    /// Already a ratio, not per-mille; negative means unknown.
    pub upload_ratio: f64,
    /// Current download rate in bytes/s.
    pub rate_download: u64,
    /// Current upload rate in bytes/s.
    pub rate_upload: u64,
    /// Download cap in bytes/s after the KB/s conversion; None when unlimited.
    pub download_limit: Option<u64>,
    /// Upload cap in bytes/s after the KB/s conversion; None when unlimited.
    pub upload_limit: Option<u64>,
    /// The seed-ratio limit when seedRatioMode > 0.
    pub seed_ratio_limit: Option<f64>,
    /// Seconds remaining; None when missing, below 1, or beyond 30 days.
    pub eta: Option<u64>,
    /// Labels; the first is the row's label.
    pub labels: Vec<String>,
    /// Connected peers.
    pub peers_connected: u32,
    /// Peers sending to us.
    pub peers_sending_to_us: u32,
    /// Peers we send to.
    pub peers_getting_from_us: u32,
    /// Queue position; negative when the daemon omits it.
    pub queue_position: i64,
    /// Unix seconds.
    pub added_date: i64,
    /// Unix seconds; <= 0 means unknown.
    pub done_date: i64,
    /// Unix seconds; <= 0 means unknown.
    pub start_date: i64,
    /// Unix seconds.
    pub activity_date: i64,
    /// Active downloading seconds.
    pub seconds_downloading: u64,
    /// Active seeding seconds.
    pub seconds_seeding: u64,
    /// The save path.
    pub download_dir: String,
    /// Announce URLs, reduced to announce + sitename.
    pub trackers: Vec<TrackerSummary>,
    /// The number of files, derived from a real `files` array. None until the
    /// visible-rows count request answers, so the cell renders blank rather
    /// than a false zero (FR-033).
    pub file_count: Option<u32>,
    /// The bandwidth group.
    pub group: String,
    /// -1 Low, 0 Normal, 1 High.
    pub bandwidth_priority: i8,
    /// Private torrent.
    pub is_private: bool,
    /// Stalled.
    pub is_stalled: bool,
    /// Cached availability percent; only requested for visible rows (FR-026).
    pub availability_percent: Option<f64>,
}

impl TorrentRow {
    /// Complete means at least 99.9 % done (FR-031).
    pub fn is_complete(&self) -> bool {
        self.percent_done >= 0.999
    }

    /// status 2.
    pub fn is_verifying(&self) -> bool {
        self.status == TorrentStatus::Check
    }

    /// error != 0.
    pub fn is_failed(&self) -> bool {
        self.error != 0
    }

    /// Whether this row belongs to a sidebar bucket (FR-032).
    pub fn in_bucket(&self, bucket: Bucket) -> bool {
        match bucket {
            Bucket::All => true,
            Bucket::Downloading => self.status == TorrentStatus::Download || self.is_verifying(),
            Bucket::Finished => self.is_complete(),
            Bucket::Seeding => self.status == TorrentStatus::Seed,
            Bucket::Stopped => self.status == TorrentStatus::Stopped && !self.is_complete(),
            Bucket::Error => self.is_failed(),
        }
    }

    /// The label shown in the row's Label column, if any.
    pub fn primary_label(&self) -> Option<&str> {
        self.labels.first().map(String::as_str)
    }
}

/// The only list-shaped value that crosses from the worker to the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListSnapshot {
    /// The connection generation this response was issued under (FR-014).
    pub generation: u64,
    /// true replaces the map and applies removed; false merges the recent rows.
    pub full: bool,
    /// The compact rows.
    pub rows: Vec<TorrentRow>,
    /// Ids absent from a full reconcile.
    pub removed: Vec<TorrentId>,
    /// From the parallel session-get, when present.
    pub free_disk_space: Option<u64>,
    /// The daemon version; empty before the first successful connect.
    pub version: String,
}

/// One row of the Info details view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoRow {
    /// The row label.
    pub label: String,
    /// The row value; a None value hides the row.
    pub value: Option<String>,
    /// Whether the value is a path that renders on one line with a tooltip.
    pub is_path: bool,
    /// Whether the value is a magnet link that renders multiline.
    pub is_magnet: bool,
    /// Whether the value may be copied to the clipboard.
    pub copyable: bool,
}

/// One titled section of the Info view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoSection {
    /// The section title.
    pub title: String,
    /// The rows, in documented order.
    pub rows: Vec<InfoRow>,
}

/// The Info view's payload: five ordered sections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoDetails {
    /// Overview, Transfer, Content, Swarm, Dates.
    pub sections: Vec<InfoSection>,
}

/// Per-file priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilePriority {
    /// Not wanted.
    Skip,
    /// priority-low.
    Low,
    /// priority-normal.
    Normal,
    /// priority-high.
    High,
}

impl FilePriority {
    /// The priority control's label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Skip => "Skip",
            Self::Low => "Low",
            Self::Normal => "Normal",
            Self::High => "High",
        }
    }

    /// The RPC priority value, or None for Skip (FR-093).
    pub const fn rpc_value(self) -> Option<i64> {
        match self {
            Self::Skip => None,
            Self::Low => Some(-1),
            Self::Normal => Some(0),
            Self::High => Some(1),
        }
    }

    /// Interpret an RPC priority value.
    pub const fn from_rpc(value: i64) -> Self {
        match value {
            -1 => Self::Low,
            1 => Self::High,
            _ => Self::Normal,
        }
    }
}

/// One file inside a torrent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TorrentFileEntry {
    /// The array index, used verbatim in files-wanted/files-unwanted.
    pub index: usize,
    /// The full path as reported by the daemon.
    pub path: String,
    /// The last path segment.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// 0..1 completion.
    pub progress: f64,
    /// The per-file priority.
    pub priority: FilePriority,
    /// Whether the file is wanted.
    pub wanted: bool,
}

/// One swarm participant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Peer {
    /// Peer address.
    pub address: String,
    /// Peer port.
    pub port: u16,
    /// Client name and version.
    pub client: String,
    /// 0..1 progress reported by the peer.
    pub progress: f64,
    /// Bytes/s to the peer.
    pub rate_to_client: u64,
    /// Bytes/s from the peer.
    pub rate_to_peer: u64,
    /// Whether the peer connected to us.
    pub incoming: bool,
    /// The daemon's flag string.
    pub flags: String,
    /// Always None: no GeoIP database and no network geo service (FR-094).
    pub country: Option<String>,
}

/// One tracker row in the details panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tracker {
    /// The daemon's tracker id, required to edit or remove (FR-096).
    pub id: Option<i64>,
    /// The announce URL.
    pub url: String,
    /// lastAnnounceResult, else lastScrapeResult.
    pub status: String,
    /// The tier, when present and non-negative.
    pub tier: Option<i64>,
    /// Peers reported by the last announce.
    pub peers: Option<i64>,
    /// Seeder count.
    pub seeds: Option<i64>,
    /// Leecher count.
    pub leeches: Option<i64>,
    /// Completed downloads.
    pub downloaded: Option<i64>,
    /// Unix seconds; None when negative.
    pub last_announce: Option<i64>,
    /// Unix seconds until the next announce.
    pub next_announce: Option<i64>,
    /// Always blank; the reference mapper does not use it.
    pub message: Option<String>,
}

/// One details view's payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DetailsPayload {
    /// The Info rows.
    Info(InfoDetails),
    /// The file tree.
    Files(Vec<TorrentFileEntry>),
    /// The swarm.
    Peers(Vec<Peer>),
    /// The announce rows.
    Trackers(Vec<Tracker>),
}

/// The four details views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DetailsView {
    /// Info.
    Info,
    /// Files.
    Files,
    /// Peers.
    Peers,
    /// Trackers.
    Trackers,
}

impl DetailsView {
    /// Every view, in tab order.
    pub const ALL: [DetailsView; 4] = [
        DetailsView::Info,
        DetailsView::Files,
        DetailsView::Peers,
        DetailsView::Trackers,
    ];

    /// The tab label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Files => "Files",
            Self::Peers => "Peers",
            Self::Trackers => "Trackers",
        }
    }

    /// The settings key this view persists as.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Files => "files",
            Self::Peers => "peers",
            Self::Trackers => "trackers",
        }
    }

    /// Read a persisted key back, falling back to Info (FR-088).
    pub fn from_key(key: &str) -> Self {
        match key {
            "files" => Self::Files,
            "peers" => Self::Peers,
            "trackers" => Self::Trackers,
            _ => Self::Info,
        }
    }
}

/// The add dialog's and silent adds' shared option set (FR-076, FR-079).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UploadOptions {
    /// download-dir on add.
    pub location: Option<String>,
    /// labels: [label] on add.
    pub label: Option<String>,
    /// paused: false when true, paused: true when false.
    pub start_torrent: bool,
    /// Follow-up torrent-set with both sequentialDownload and sequential_download.
    pub sequential: bool,
    /// Follow-up downloadLimit + downloadLimited.
    pub download_limit_kbps: Option<u32>,
    /// Follow-up uploadLimit + uploadLimited.
    pub upload_limit_kbps: Option<u32>,
    /// Follow-up peer-limit.
    pub peer_limit: Option<u32>,
    /// files-unwanted on add.
    pub unwanted_indexes: Vec<usize>,
}

impl Default for UploadOptions {
    fn default() -> Self {
        Self {
            location: None,
            label: None,
            start_torrent: true,
            sequential: false,
            download_limit_kbps: None,
            upload_limit_kbps: None,
            peer_limit: None,
            unwanted_indexes: Vec::new(),
        }
    }
}

/// Where an add came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TorrentSource {
    /// A magnet URI.
    Magnet(String),
    /// An http(s) URL.
    Url(String),
    /// A local .torrent file and its bytes.
    File {
        /// The local path, which auto_remove_torrents may delete.
        path: PathBuf,
        /// The raw bencoded bytes.
        metainfo_base64: String,
    },
}

impl TorrentSource {
    /// The local path, when this source is a file.
    pub fn local_path(&self) -> Option<&PathBuf> {
        match self {
            Self::File { path, .. } => Some(path),
            _ => None,
        }
    }

    /// The RPC argument key this source uses.
    pub fn is_file(&self) -> bool {
        matches!(self, Self::File { .. })
    }
}

/// What the add dialog shows before uploading (FR-075).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetainfoView {
    /// The display name.
    pub display_name: String,
    /// The info hash, lower-case hex.
    pub info_hash: String,
    /// Total size in bytes.
    pub total_size: u64,
    /// Announce URLs.
    pub announce_urls: Vec<String>,
    /// The file list with sizes.
    pub files: Vec<TorrentFileEntry>,
}

/// The result of an add.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AddOutcome {
    /// The daemon accepted the torrent; the numeric id stays inside the worker.
    Added,
    /// The daemon already holds the torrent (FR-080), naming it when the reply
    /// carried a `torrent-duplicate` object.
    Duplicate {
        /// The existing torrent's display name; empty when the daemon did not
        /// name it.
        name: String,
        /// The existing torrent's info hash; empty when the daemon did not
        /// send one.
        hash_string: String,
    },
    /// Options required a follow-up but no id came back (FR-081).
    MissingId,
    /// A torrent URL carried a web page rather than a `.torrent` (FR-079).
    NotATorrent,
    /// Transport or result failure (FR-082). The daemon's own result string is
    /// shown verbatim; a transport failure carries an empty message and keeps
    /// the documented sentence.
    Failed {
        /// The reduced kind, for logging and the fallback sentence.
        kind: ErrorKind,
        /// The daemon's own result string, when it refused the add.
        message: String,
    },
}

/// The outcome of a mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionResult {
    /// The daemon answered success.
    Ok,
    /// The daemon refused or the transport failed.
    Failed(ErrorKind),
}

/// What a refresh request covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefreshTarget {
    /// Exactly these torrents.
    Ids(Vec<TorrentId>),
    /// The daemon's recently-active set.
    RecentlyActive,
    /// Every torrent, with reconcile.
    Full,
}

/// One mutation, carrying info hashes only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TorrentAction {
    /// torrent-start.
    Start,
    /// torrent-stop.
    Stop,
    /// torrent-verify.
    Verify,
    /// queue-move-up.
    QueueUp,
    /// queue-move-down.
    QueueDown,
    /// torrent-remove without delete-local-data.
    Remove,
    /// torrent-remove with delete-local-data: true.
    RemoveWithData,
    /// torrent-set-location with move: true.
    SetLocation {
        /// The target directory.
        location: String,
    },
    /// torrent-set with labels: [label], or [] to clear.
    SetLabel {
        /// The label, or None to clear.
        label: Option<String>,
    },
    /// torrent-set with downloadLimit/downloadLimited and uploadLimit/uploadLimited.
    SetSpeedLimits {
        /// Download cap in KB/s; None leaves it unchanged, Some(0) clears it.
        download_kbps: Option<u32>,
        /// Upload cap in KB/s; None leaves it unchanged, Some(0) clears it.
        upload_kbps: Option<u32>,
    },
    /// torrent-set with seedRatioMode: 1 and seedRatioLimit.
    SetRatio {
        /// The ratio limit.
        limit: f64,
    },
    /// torrent-set with files-wanted/files-unwanted and priority-*.
    SetFilePriorities {
        /// Indices to want, with the priority arrays below.
        wanted: Vec<usize>,
        /// Indices to skip.
        unwanted: Vec<usize>,
        /// Indices at priority-low.
        low: Vec<usize>,
        /// Indices at priority-normal.
        normal: Vec<usize>,
        /// Indices at priority-high.
        high: Vec<usize>,
    },
}

/// The peer-certificate facts the trust modal shows (FR-017).
///
/// The certificate's DER never crosses this boundary: the worker keeps the
/// bytes, writes the PEM, and only these six fields describe the certificate
/// to the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertificateDescription {
    /// The subject's commonName attribute (OID 2.5.4.3).
    pub subject_common_name: String,
    /// The issuer's commonName attribute.
    pub issuer_common_name: String,
    /// SHA-256 of the DER encoding, lower-case hex with no separators - it is
    /// also the PEM's file name (FR-018).
    pub fingerprint_sha256: String,
    /// notBefore as a short local date.
    pub valid_from: String,
    /// notAfter as a short local date.
    pub valid_to: String,
    /// Whether the subject and issuer DER bytes are identical.
    pub self_signed: bool,
}

/// UI → worker.
///
/// `Connect` carries a whole `ServerProfile`, which makes this enum the
/// largest value on the command channel. It is built once per user action and
/// sent fire-and-forget, so the size is deliberate and boxing it would only
/// add indirection on a path that is never hot.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Connect to a profile with an optional password.
    Connect {
        /// The profile to connect to.
        server: crate::persist::settings::ServerProfile,
        /// The password, read from the keychain by the caller.
        password: Option<String>,
    },
    /// Tear the connection down and clear the table.
    Disconnect,
    /// Trust the certificate the last `CertificateRejected` described: write
    /// its PEM, record the fingerprint on the server, and retry the connection
    /// exactly once with verification still on (FR-018).
    TrustCertificate {
        /// The server whose certificate to trust.
        server_id: String,
    },
    /// Forget a removed server's stored password: the worker owns the
    /// keychain, so the interface asks it to delete the entry instead of
    /// touching the keychain itself (FR-008, FR-011).
    ForgetStoredPassword {
        /// The server whose keychain entry to delete.
        server_id: String,
    },
    /// Poll the list.
    Refresh {
        /// What to refresh.
        target: RefreshTarget,
    },
    /// Change the poll interval.
    SetRefreshRate {
        /// The interval in milliseconds.
        millis: u64,
    },
    /// Mutate the given torrents.
    TorrentAction {
        /// The action to send.
        action: TorrentAction,
        /// The torrents it applies to.
        ids: Vec<TorrentId>,
    },
    /// Upload a torrent.
    AddTorrent {
        /// Where it came from.
        source: TorrentSource,
        /// The options to send.
        options: UploadOptions,
    },
    /// Add a tracker to a torrent.
    TrackerAdd {
        /// The torrent.
        id: TorrentId,
        /// The announce URL to add.
        url: String,
    },
    /// Replace a tracker's announce URL.
    TrackerEdit {
        /// The torrent.
        id: TorrentId,
        /// The announce URL identifying the tracker.
        url: String,
        /// The replacement URL.
        new_url: String,
    },
    /// Remove a tracker.
    TrackerRemove {
        /// The torrent.
        id: TorrentId,
        /// The announce URL identifying the tracker.
        url: String,
    },
    /// Subscribe to one torrent's details.
    DetailsOpen {
        /// The torrent.
        id: TorrentId,
        /// The view whose fields to request.
        view: DetailsView,
    },
    /// Switch the details view.
    DetailsViewChanged {
        /// The new view.
        view: DetailsView,
    },
    /// Cancel the details subscription.
    DetailsClose,
    /// Request availability for the given torrents.
    Availability {
        /// The torrents to ask about.
        ids: Vec<TorrentId>,
    },
    /// Request file counts for the given torrents.
    FileCounts {
        /// The torrents to ask about.
        ids: Vec<TorrentId>,
    },
    /// Ask the release feed whether a newer version exists.
    CheckForUpdates,
}

/// worker → UI.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The connection state changed.
    ConnectionStateChanged(ConnectionState),
    /// A list response.
    ListSnapshot(ListSnapshot),
    /// A details response.
    DetailsPayload {
        /// The torrent it belongs to.
        id: TorrentId,
        /// The generation it was produced under.
        generation: u64,
        /// The payload.
        payload: DetailsPayload,
    },
    /// Availability values for visible rows.
    Availability {
        /// The generation it was produced under.
        generation: u64,
        /// One entry per requested torrent.
        values: Vec<(TorrentId, Option<f64>)>,
    },
    /// File counts for visible rows.
    FileCounts {
        /// The generation it was produced under.
        generation: u64,
        /// One entry per requested torrent.
        values: Vec<(TorrentId, Option<u32>)>,
    },
    /// A mutation finished.
    ActionFinished {
        /// What was sent.
        action: TorrentAction,
        /// The torrents it applied to.
        ids: Vec<TorrentId>,
        /// The outcome.
        outcome: ActionResult,
    },
    /// An add finished.
    AddFinished {
        /// The outcome.
        outcome: AddOutcome,
        /// The local file the caller may delete.
        source_path: Option<PathBuf>,
    },
    /// Free space from the parallel session-get.
    FreeSpace(u64),
    /// A newer release exists.
    UpdateAvailable {
        /// The newer version.
        version: String,
        /// Its release page.
        url: String,
    },
    /// A transient notice.
    Notice(Notice),
    /// A details request failed, with the daemon's message (FR-097).
    DetailsFailed {
        /// The torrent it belongs to.
        id: TorrentId,
        /// The daemon's message.
        message: String,
    },
    /// A verified connection failed because of the peer certificate; the
    /// worker holds the DER and waits for a trust decision (FR-017).
    CertificateRejected {
        /// The server the failed attempt was for.
        server_id: String,
        /// Everything the trust modal shows.
        description: CertificateDescription,
    },
}

/// The connection state machine (data-model.md §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionState {
    /// No active server.
    Disconnected,
    /// An attempt is in flight.
    Connecting {
        /// The profile being tried.
        server_id: String,
    },
    /// Polling.
    Connected {
        /// The active profile.
        server_id: String,
        /// The daemon version.
        version: String,
        /// Free space, when reported.
        free_disk_space: Option<u64>,
    },
    /// Polls are failing; the last rows are retained.
    Lost {
        /// The active profile.
        server_id: String,
        /// Unix milliseconds when the loss began.
        since: i64,
    },
}

impl ConnectionState {
    /// The active profile's id, when there is one.
    pub fn server_id(&self) -> Option<&str> {
        match self {
            Self::Disconnected => None,
            Self::Connecting { server_id }
            | Self::Connected { server_id, .. }
            | Self::Lost { server_id, .. } => Some(server_id),
        }
    }

    /// Whether the action menus are enabled (FR-057).
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }

    /// The daemon version, once known.
    pub fn version(&self) -> Option<&str> {
        match self {
            Self::Connected { version, .. } => Some(version),
            _ => None,
        }
    }
}

/// The title every update notice carries; the toast matches on it to offer the
/// release page (FR-129, FR-130).
pub const UPDATE_NOTICE_TITLE: &str = "Update available";

/// A transient in-app notice (FR-058).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    /// The stack key.
    pub id: u64,
    /// The styling kind.
    pub kind: NoticeKind,
    /// The title.
    pub title: String,
    /// The body.
    pub body: String,
}

impl Notice {
    /// The release page this notice offers, when it is an update notice whose
    /// body names an http(s) URL (FR-129).
    ///
    /// `Notice` carries no action field of its own: it is built by
    /// `AppState::notify` and by the worker, so every construction site would
    /// have to spell the field out. The update body keeps its release URL as a
    /// whitespace-delimited token and the toast reads it back here instead.
    pub fn action_url(&self) -> Option<&str> {
        if self.title != UPDATE_NOTICE_TITLE {
            return None;
        }
        self.body
            .split_whitespace()
            .find(|token| token.starts_with("http://") || token.starts_with("https://"))
    }
}

/// Notice styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeKind {
    /// A failure.
    Error,
    /// A success.
    Success,
    /// A warning.
    Warning,
}

impl NoticeKind {
    /// The CSS class suffix.
    pub const fn css(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Success => "success",
            Self::Warning => "warning",
        }
    }
}
