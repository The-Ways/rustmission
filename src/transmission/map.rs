//! The one place raw Transmission documents become UI types (FR-024, FR-030, FR-033).
//!
//! Nothing here keeps a response around: a list poll is reduced to TorrentRow
//! values built from the single 40-field slim constant, and a details payload is
//! reduced to the four view shapes. The worker is the only caller.

use bendy::decoding::{Decoder, FromBencode};
use bendy::value::Value as Bencode;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};

use super::types::{
    DetailsPayload, DetailsView, FilePriority, InfoDetails, InfoRow, InfoSection, MetainfoView,
    Peer, StatusText, TorrentAction, TorrentFileEntry, TorrentId, TorrentRow, TorrentSource,
    TorrentStatus, Tracker, TrackerSummary, UploadOptions,
};
use crate::format::{self, SpeedUnit};

/// The slim list fields a poll may request - never a heavyweight one (FR-024).
///
/// Matches the 40-name field list in `contracts/transmission-rpc.md` §3. There
/// is deliberately no `file-count`: Transmission has no such field and
/// zero-fills an unknown one, so the file count is derived from a real `files`
/// array instead (see [`file_count`] and docs/DECISIONS.md).
pub const SLIM_FIELDS: &[&str] = &[
    "activityDate",
    "addedDate",
    "bandwidthPriority",
    "corruptEver",
    "doneDate",
    "downloadDir",
    "downloadedEver",
    "downloadLimit",
    "downloadLimited",
    "error",
    "errorString",
    "eta",
    "group",
    "hashString",
    "id",
    "isPrivate",
    "isStalled",
    "labels",
    "leftUntilDone",
    "name",
    "peersConnected",
    "peersGettingFromUs",
    "peersSendingToUs",
    "percentDone",
    "queuePosition",
    "rateDownload",
    "rateUpload",
    "recheckProgress",
    "secondsDownloading",
    "secondsSeeding",
    "seedRatioLimit",
    "seedRatioMode",
    "startDate",
    "status",
    "totalSize",
    "trackers",
    "uploadedEver",
    "uploadLimit",
    "uploadLimited",
    "uploadRatio",
];

/// The extra fields the Info view adds to the slim set (FR-090).
///
/// `files` is requested so the Content section can derive the real file count:
/// the daemon has no `file-count` field, so the count is the length of this
/// array. It is the same reason [`FILES_FIELDS`] asks for it.
pub const INFO_EXTRA_FIELDS: [&str; 28] = [
    "comment",
    "creator",
    "dateCreated",
    "desiredAvailable",
    "editDate",
    "etaIdle",
    "files",
    "haveUnchecked",
    "haveValid",
    "honorsSessionLimits",
    "isFinished",
    "magnetLink",
    "manualAnnounceTime",
    "maxConnectedPeers",
    "metadataPercentComplete",
    "peer-limit",
    "peersFrom",
    "percentComplete",
    "pieceCount",
    "pieceSize",
    "primary-mime-type",
    "seedIdleLimit",
    "seedIdleMode",
    "sizeWhenDone",
    "torrentFile",
    "webseeds",
    "webseedsSendingToUs",
    "availability",
];

/// Fields the Files view requests.
pub const FILES_FIELDS: [&str; 4] = ["files", "fileStats", "priorities", "wanted"];

/// Fields the Peers view requests.
pub const PEERS_FIELDS: [&str; 1] = ["peers"];

/// Fields the Trackers view requests.
pub const TRACKERS_FIELDS: [&str; 1] = ["trackerStats"];

/// Fields the tracker identity lookup requests.
pub const TRACKER_LOOKUP_FIELDS: [&str; 1] = ["trackers"];

/// A torrent counts as complete at 99.9 % (FR-031).
pub const COMPLETE_THRESHOLD: f64 = 0.999;

/// An ETA beyond this is shown blank (FR-035).
pub const MAX_ETA_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Shown when a .torrent file cannot be read locally.
pub const INVALID_METAINFO: &str = "The selected .torrent file could not be read.";

/// Shown when the clipboard holds neither a magnet nor a torrent URL (FR-083).
pub const NOT_A_TORRENT_LINK: &str =
    "The clipboard does not contain a magnet link or a torrent URL.";

// ---------------------------------------------------------------- accessors

fn int(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn uint(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn float(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn boolean(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn opt_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

// ------------------------------------------------------------- pure mapping

/// The documented status_text precedence (FR-030).
pub fn status_text(status: i64, error: i64, percent: f64) -> StatusText {
    match status {
        2 => StatusText::Verifying,
        1 => StatusText::QueuedToVerify,
        3 | 5 => StatusText::Queued,
        6 => StatusText::Seeding,
        4 => StatusText::Downloading,
        _ => {
            if error != 0 {
                StatusText::Error
            } else if status == 0 {
                if percent >= COMPLETE_THRESHOLD {
                    StatusText::Completed
                } else {
                    StatusText::Stopped
                }
            } else {
                StatusText::Unknown
            }
        }
    }
}

/// An ETA is shown only between one second and thirty days (FR-035).
pub fn eta_seconds(raw: i64) -> Option<u64> {
    if (1..=MAX_ETA_SECONDS).contains(&raw) {
        Some(raw as u64)
    } else {
        None
    }
}

/// RPC speed limits are KB/s; the UI stores bytes/s.
pub fn kb_to_bytes(kb: u64) -> u64 {
    kb.saturating_mul(1024)
}

/// The inverse conversion, for sending a limit back to the daemon.
pub fn bytes_to_kb(bytes: u64) -> u32 {
    (bytes / 1024).min(u64::from(u32::MAX)) as u32
}

/// Availability percent: the share of pieces at least one peer has (FR-026).
pub fn availability_percent(values: &[Value]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let available = values
        .iter()
        .filter(|value| value.as_i64().unwrap_or(0) != 0)
        .count();
    Some(available as f64 * 100.0 / values.len() as f64)
}

/// The availability percent of a torrent document, when it carries one.
pub fn availability_of(document: &Value) -> Option<f64> {
    let array = document.get("availability").and_then(Value::as_array)?;
    availability_percent(array)
}

/// The number of files a torrent document reports, from a real `files` array.
///
/// Transmission has no `file-count` field - it silently zero-fills an unknown
/// name - so the count is the length of the `files` array a caller explicitly
/// asked for. `None` means the document carries no `files` array, which the UI
/// shows blank rather than as a false zero (FR-033).
pub fn file_count(document: &Value) -> Option<u32> {
    document
        .get("files")
        .and_then(Value::as_array)
        .map(|files| files.len().min(u32::MAX as usize) as u32)
}

/// A limit is unlimited when the daemon says so or the value is zero.
fn limit(document: &Value, limited_key: &str, value_key: &str) -> Option<u64> {
    if !boolean(document, limited_key) {
        return None;
    }
    match int(document, value_key) {
        Some(kb) if kb > 0 => Some(kb_to_bytes(kb as u64)),
        _ => None,
    }
}

/// Reduce one torrent-get entry to the compact row the UI renders (FR-033).
pub fn torrent_row(document: &Value, clean_names: bool) -> Option<TorrentRow> {
    let hash = document.get("hashString").and_then(Value::as_str)?;
    if hash.is_empty() {
        return None;
    }
    let name = string(document, "name");
    let status_code = int(document, "status").unwrap_or(0);
    let error = int(document, "error").unwrap_or(0);
    let verifying = status_code == 2;
    let percent_done = if verifying {
        float(document, "recheckProgress")
    } else {
        float(document, "percentDone")
    };
    let seed_ratio_mode = int(document, "seedRatioMode").unwrap_or(0);
    let trackers = document
        .get("trackers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|tracker| TrackerSummary {
                    announce: string(tracker, "announce"),
                    sitename: opt_string(tracker, "sitename"),
                })
                .collect()
        })
        .unwrap_or_default();

    Some(TorrentRow {
        id: TorrentId::new(hash),
        display_name: if clean_names {
            format::clean_name(&name)
        } else {
            name.clone()
        },
        name,
        status: TorrentStatus::from_code(status_code),
        error: error.clamp(0, i64::from(u8::MAX)) as u8,
        error_string: string(document, "errorString"),
        status_text: status_text(status_code, error, percent_done),
        percent_done,
        total_size: uint(document, "totalSize"),
        downloaded_ever: uint(document, "downloadedEver"),
        uploaded_ever: uint(document, "uploadedEver"),
        left_until_done: uint(document, "leftUntilDone"),
        corrupt_ever: uint(document, "corruptEver"),
        upload_ratio: document
            .get("uploadRatio")
            .and_then(Value::as_f64)
            .unwrap_or(-1.0),
        rate_download: uint(document, "rateDownload"),
        rate_upload: uint(document, "rateUpload"),
        download_limit: limit(document, "downloadLimited", "downloadLimit"),
        upload_limit: limit(document, "uploadLimited", "uploadLimit"),
        seed_ratio_limit: if seed_ratio_mode > 0 {
            document.get("seedRatioLimit").and_then(Value::as_f64)
        } else {
            None
        },
        eta: eta_seconds(int(document, "eta").unwrap_or(-1)),
        labels: strings(document, "labels"),
        peers_connected: uint(document, "peersConnected").min(u64::from(u32::MAX)) as u32,
        peers_sending_to_us: uint(document, "peersSendingToUs").min(u64::from(u32::MAX)) as u32,
        peers_getting_from_us: uint(document, "peersGettingFromUs").min(u64::from(u32::MAX)) as u32,
        queue_position: int(document, "queuePosition").unwrap_or(-1),
        added_date: int(document, "addedDate").unwrap_or(0),
        done_date: int(document, "doneDate").unwrap_or(0),
        start_date: int(document, "startDate").unwrap_or(0),
        activity_date: int(document, "activityDate").unwrap_or(0),
        seconds_downloading: uint(document, "secondsDownloading"),
        seconds_seeding: uint(document, "secondsSeeding"),
        download_dir: string(document, "downloadDir"),
        trackers,
        file_count: file_count(document),
        group: string(document, "group"),
        bandwidth_priority: int(document, "bandwidthPriority").unwrap_or(0).clamp(-1, 1) as i8,
        is_private: boolean(document, "isPrivate"),
        is_stalled: boolean(document, "isStalled"),
        availability_percent: None,
    })
}

/// Map every entry of a torrent-get response.
pub fn torrent_rows(document: &Value, clean_names: bool) -> Vec<TorrentRow> {
    document
        .get("torrents")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| torrent_row(item, clean_names))
                .collect()
        })
        .unwrap_or_default()
}

// ------------------------------------------------------------------- Info

fn row(label: &str, value: Option<String>) -> InfoRow {
    InfoRow {
        label: label.to_string(),
        value,
        is_path: false,
        is_magnet: false,
        copyable: true,
    }
}

fn path_row(label: &str, value: Option<String>) -> InfoRow {
    InfoRow {
        is_path: true,
        ..row(label, value)
    }
}

fn magnet_row(label: &str, value: Option<String>) -> InfoRow {
    InfoRow {
        is_magnet: true,
        ..row(label, value)
    }
}

fn count_row(label: &str, value: Option<i64>) -> InfoRow {
    row(label, value.map(|number| number.to_string()))
}

fn bytes_row(label: &str, value: u64) -> InfoRow {
    row(label, Some(format::format_bytes(value)))
}

fn speed_row(label: &str, bytes_per_second: u64, unit: SpeedUnit) -> InfoRow {
    row(label, Some(format::format_speed(bytes_per_second, unit)))
}

/// A limit is blank when the daemon reports it as unlimited.
fn limit_row(label: &str, kb: Option<i64>, unit: SpeedUnit) -> InfoRow {
    match kb {
        Some(value) if value > 0 => row(
            label,
            Some(format::format_speed(kb_to_bytes(value as u64), unit)),
        ),
        _ => row(label, None),
    }
}

fn date_row(label: &str, unix_seconds: i64) -> InfoRow {
    row(label, Some(format::format_date_local(unix_seconds)))
}

/// The five documented Info sections, in order (FR-091).
pub fn info_details(document: &Value, unit: SpeedUnit) -> InfoDetails {
    let status_code = int(document, "status").unwrap_or(0);
    let error = int(document, "error").unwrap_or(0);
    let percent_done = if status_code == 2 {
        float(document, "recheckProgress")
    } else {
        float(document, "percentDone")
    };
    let labels = strings(document, "labels");
    let queue_position = int(document, "queuePosition").unwrap_or(-1);
    let seed_ratio_mode = int(document, "seedRatioMode").unwrap_or(0);
    let seed_idle_mode = int(document, "seedIdleMode").unwrap_or(0);
    let peers_from = document.get("peersFrom");
    let peers_from_count = |key: &str| {
        peers_from
            .and_then(|value| int(value, key))
            .map(|number| number.to_string())
    };

    let overview = InfoSection {
        title: "Overview".to_string(),
        rows: vec![
            row("Name", opt_string(document, "name")),
            row("Hash", opt_string(document, "hashString")),
            row(
                "Status",
                Some(
                    status_text(status_code, error, percent_done)
                        .label()
                        .to_string(),
                ),
            ),
            row("Label", labels.first().cloned()),
            path_row("Save Path", opt_string(document, "downloadDir")),
            bytes_row("Total Size", uint(document, "totalSize")),
            bytes_row("Size When Done", uint(document, "sizeWhenDone")),
            count_row(
                "Queue Position",
                if queue_position >= 0 {
                    Some(queue_position)
                } else {
                    None
                },
            ),
            row("Bandwidth Group", opt_string(document, "group")),
            path_row("Torrent File", opt_string(document, "torrentFile")),
        ],
    };

    let transfer = InfoSection {
        title: "Transfer".to_string(),
        rows: vec![
            bytes_row("Downloaded", uint(document, "downloadedEver")),
            bytes_row("Uploaded", uint(document, "uploadedEver")),
            row(
                "Share Ratio",
                Some(format::format_ratio(
                    document
                        .get("uploadRatio")
                        .and_then(Value::as_f64)
                        .unwrap_or(-1.0),
                )),
            ),
            row(
                "Ratio Limit",
                if seed_ratio_mode > 0 {
                    document
                        .get("seedRatioLimit")
                        .and_then(Value::as_f64)
                        .map(format::format_ratio)
                } else {
                    None
                },
            ),
            speed_row("Download Speed", uint(document, "rateDownload"), unit),
            speed_row("Upload Speed", uint(document, "rateUpload"), unit),
            limit_row(
                "Download Limit",
                if boolean(document, "downloadLimited") {
                    int(document, "downloadLimit")
                } else {
                    None
                },
                unit,
            ),
            limit_row(
                "Upload Limit",
                if boolean(document, "uploadLimited") {
                    int(document, "uploadLimit")
                } else {
                    None
                },
                unit,
            ),
            row(
                "ETA",
                Some(format::format_eta(eta_seconds(
                    int(document, "eta").unwrap_or(-1),
                ))),
            ),
            row(
                "Seeding ETA",
                Some(format::format_eta(eta_seconds(
                    int(document, "etaIdle").unwrap_or(-1),
                ))),
            ),
            row(
                "Active Time",
                Some(format::format_duration(
                    uint(document, "secondsDownloading") + uint(document, "secondsSeeding"),
                )),
            ),
            row(
                "Downloading Time",
                Some(format::format_duration(uint(
                    document,
                    "secondsDownloading",
                ))),
            ),
            row(
                "Seeding Time",
                Some(format::format_duration(uint(document, "secondsSeeding"))),
            ),
            bytes_row("Remaining", uint(document, "leftUntilDone")),
            bytes_row("Available To Download", uint(document, "desiredAvailable")),
            bytes_row("Verified Data", uint(document, "haveValid")),
            bytes_row("Unchecked Data", uint(document, "haveUnchecked")),
            bytes_row("Wasted", uint(document, "corruptEver")),
            row(
                "Bandwidth Priority",
                Some(
                    format::format_priority(int(document, "bandwidthPriority").unwrap_or(0) as i8)
                        .to_string(),
                ),
            ),
            row(
                "Honor Session Limits",
                Some(format::format_bool(boolean(document, "honorsSessionLimits")).to_string()),
            ),
            row(
                "Seed Idle Limit",
                if seed_idle_mode == 2 {
                    None
                } else {
                    int(document, "seedIdleLimit")
                        .map(|minutes| format::format_duration(minutes.max(0) as u64 * 60))
                },
            ),
            row(
                "Seed Idle Mode",
                Some(
                    match seed_idle_mode {
                        0 => "Global",
                        1 => "Torrent",
                        _ => "Unlimited",
                    }
                    .to_string(),
                ),
            ),
        ],
    };

    let content = InfoSection {
        title: "Content".to_string(),
        rows: vec![
            bytes_row("Piece Size", uint(document, "pieceSize")),
            count_row("Pieces", int(document, "pieceCount")),
            count_row("Files", file_count(document).map(i64::from)),
            row(
                "Metadata Complete",
                Some(format::format_percent(float(
                    document,
                    "metadataPercentComplete",
                ))),
            ),
            row(
                "Content Complete",
                Some(format::format_percent(float(document, "percentComplete"))),
            ),
            row(
                "Availability",
                Some(format::format_availability(availability_of(document))),
            ),
            row(
                "Sequential Download",
                document
                    .get("sequentialDownload")
                    .and_then(Value::as_bool)
                    .map(|value| format::format_bool(value).to_string()),
            ),
            row(
                "Private Torrent",
                Some(format::format_bool(boolean(document, "isPrivate")).to_string()),
            ),
            row(
                "Finished",
                Some(format::format_bool(boolean(document, "isFinished")).to_string()),
            ),
            row(
                "Stalled",
                Some(format::format_bool(boolean(document, "isStalled")).to_string()),
            ),
            row("Content Type", opt_string(document, "primary-mime-type")),
            magnet_row("Magnet Link", opt_string(document, "magnetLink")),
            row("Created By", opt_string(document, "creator")),
            row("Comment", opt_string(document, "comment")),
        ],
    };

    let swarm = InfoSection {
        title: "Swarm".to_string(),
        rows: vec![
            count_row("Connected Peers", int(document, "peersConnected")),
            count_row("Peer Limit", int(document, "peer-limit")),
            count_row("Peers Sending To Us", int(document, "peersSendingToUs")),
            count_row("Peers Getting From Us", int(document, "peersGettingFromUs")),
            count_row("Web Seeds", int(document, "webseeds")),
            count_row("Active Web Seeds", int(document, "webseedsSendingToUs")),
            row("Peers From Tracker", peers_from_count("fromTracker")),
            row("Peers From DHT", peers_from_count("fromDht")),
            row("Peers From PEX", peers_from_count("fromPex")),
            row("Peers From LPD", peers_from_count("fromLpd")),
            row("Peers From LTEP", peers_from_count("fromLtep")),
            row("Incoming Peers", peers_from_count("fromIncoming")),
            row("Peers From Cache", peers_from_count("fromCache")),
            row("Error", opt_string(document, "errorString")),
        ],
    };

    let dates = InfoSection {
        title: "Dates".to_string(),
        rows: vec![
            date_row("Added On", int(document, "addedDate").unwrap_or(0)),
            date_row("Completed On", int(document, "doneDate").unwrap_or(0)),
            date_row("Created On", int(document, "dateCreated").unwrap_or(0)),
            date_row("Started On", int(document, "startDate").unwrap_or(0)),
            date_row("Last Activity", int(document, "activityDate").unwrap_or(0)),
            date_row("Last Edited", int(document, "editDate").unwrap_or(0)),
        ],
    };

    InfoDetails {
        sections: vec![overview, transfer, content, swarm, dates],
    }
}

// ------------------------------------------------------------------ Files

/// Map the Files view fields into per-file entries (FR-092).
pub fn file_entries(document: &Value) -> Vec<TorrentFileEntry> {
    let empty: Vec<Value> = Vec::new();
    let files = document
        .get("files")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let stats = document
        .get("fileStats")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let priorities = document
        .get("priorities")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let wanted = document
        .get("wanted")
        .and_then(Value::as_array)
        .unwrap_or(&empty);

    files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let path = string(file, "name");
            let name = path.rsplit(['/', '\\']).next().unwrap_or(&path).to_string();
            let size = uint(file, "length");
            let completed = stats
                .get(index)
                .and_then(|stat| stat.get("bytesCompleted"))
                .and_then(Value::as_u64)
                .or_else(|| file.get("bytesCompleted").and_then(Value::as_u64))
                .unwrap_or(0);
            let progress = if size == 0 {
                0.0
            } else {
                (completed as f64 / size as f64).clamp(0.0, 1.0)
            };
            let priority = stats
                .get(index)
                .and_then(|stat| int(stat, "priority"))
                .or_else(|| priorities.get(index).and_then(Value::as_i64))
                .map(FilePriority::from_rpc)
                .unwrap_or(FilePriority::Normal);
            let is_wanted = stats
                .get(index)
                .and_then(|stat| stat.get("wanted"))
                .and_then(Value::as_bool)
                .or_else(|| wanted.get(index).and_then(Value::as_bool))
                .unwrap_or(true);
            TorrentFileEntry {
                index,
                path,
                name,
                size,
                progress,
                priority,
                wanted: is_wanted,
            }
        })
        .collect()
}

// ------------------------------------------------------------------ Peers

/// Map the Peers view field (FR-094).
pub fn peers(document: &Value) -> Vec<Peer> {
    document
        .get("peers")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|peer| Peer {
                    address: string(peer, "address"),
                    port: int(peer, "port").unwrap_or(0).clamp(0, i64::from(u16::MAX)) as u16,
                    client: string(peer, "clientName"),
                    progress: float(peer, "progress"),
                    rate_to_client: uint(peer, "rateToClient"),
                    rate_to_peer: uint(peer, "rateToPeer"),
                    incoming: boolean(peer, "isIncoming"),
                    flags: string(peer, "flagStr"),
                    country: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

// --------------------------------------------------------------- Trackers

/// Map the Trackers view field (FR-095).
pub fn trackers(document: &Value) -> Vec<Tracker> {
    document
        .get("trackerStats")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|tracker| {
                    let url =
                        opt_string(tracker, "announce").or_else(|| opt_string(tracker, "host"))?;
                    let status = opt_string(tracker, "lastAnnounceResult")
                        .or_else(|| opt_string(tracker, "lastScrapeResult"))
                        .unwrap_or_default();
                    Some(Tracker {
                        id: int(tracker, "id"),
                        url,
                        status,
                        tier: int(tracker, "tier").filter(|value| *value >= 0),
                        peers: int(tracker, "lastAnnouncePeerCount"),
                        seeds: int(tracker, "seederCount"),
                        leeches: int(tracker, "leecherCount"),
                        downloaded: int(tracker, "downloadCount"),
                        last_announce: int(tracker, "lastAnnounceTime").filter(|value| *value >= 0),
                        next_announce: int(tracker, "nextAnnounceTime"),
                        message: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The daemon's tracker id for an announce URL, resolved by URL (FR-096).
pub fn tracker_id_for_url(document: &Value, url: &str) -> Option<i64> {
    document
        .get("trackers")
        .and_then(Value::as_array)?
        .iter()
        .find(|tracker| tracker.get("announce").and_then(Value::as_str) == Some(url))
        .and_then(|tracker| int(tracker, "id"))
}

/// The `fields` list a details view asks for (FR-090, FR-093).
///
/// The Info view extends the slim set with the documented additions, including
/// the `files` array the Content section needs to count files. It still never
/// asks for `fileStats`, `peers`, `priorities`, or `wanted`: those are the
/// expensive per-file and per-peer arrays and belong to their own views.
pub fn details_fields(view: DetailsView) -> Vec<String> {
    let mut fields: Vec<String> = match view {
        DetailsView::Info => SLIM_FIELDS
            .iter()
            .chain(INFO_EXTRA_FIELDS.iter())
            .map(|field| field.to_string())
            .collect(),
        DetailsView::Files => FILES_FIELDS.iter().map(|f| f.to_string()).collect(),
        DetailsView::Peers => PEERS_FIELDS.iter().map(|f| f.to_string()).collect(),
        DetailsView::Trackers => TRACKERS_FIELDS.iter().map(|f| f.to_string()).collect(),
    };
    let mut seen = std::collections::HashSet::new();
    fields.retain(|field| seen.insert(field.clone()));
    fields
}

/// The message every unresolved tracker command reports (FR-096).
pub const TRACKER_NOT_FOUND: &str = "Transmission tracker was not found";

/// `torrent-set` addressed at one torrent, carrying `trackerAdd` (FR-095).
///
/// The contract writes these three requests without `ids`, but a `torrent-set`
/// with no `ids` is applied by the daemon to *every* torrent it holds, so the
/// torrent the command came from is always named. See docs/DECISIONS.md.
pub fn tracker_add_request(torrent: &TorrentId, url: &str) -> (String, Value) {
    (
        "torrent-set".to_string(),
        json!({ "ids": [torrent.as_str()], "trackerAdd": [url] }),
    )
}

/// `torrent-set` addressed at one torrent, carrying `trackerReplace` (FR-095).
///
/// `tracker_id` is the tracker's own id inside that torrent, not the torrent
/// id: it is what `tracker_id_for_url` reads out of the tracker list.
pub fn tracker_replace_request(
    torrent: &TorrentId,
    tracker_id: i64,
    new_url: &str,
) -> (String, Value) {
    (
        "torrent-set".to_string(),
        json!({ "ids": [torrent.as_str()], "trackerReplace": [tracker_id, new_url] }),
    )
}

/// `torrent-set` addressed at one torrent, carrying `trackerRemove` (FR-095).
pub fn tracker_remove_request(torrent: &TorrentId, tracker_id: i64) -> (String, Value) {
    (
        "torrent-set".to_string(),
        json!({ "ids": [torrent.as_str()], "trackerRemove": [tracker_id] }),
    )
}

/// Resolve a tracker by its announce URL and build the edit or remove request
/// (FR-096). Nothing matches when the URL is not in the torrent's list, which
/// is the documented failure rather than a silent no-op.
pub fn tracker_edit_request(
    torrent: &TorrentId,
    document: &Value,
    url: &str,
    new_url: Option<&str>,
) -> Result<(String, Value), String> {
    let tracker_id =
        tracker_id_for_url(document, url).ok_or_else(|| TRACKER_NOT_FOUND.to_string())?;
    Ok(match new_url {
        Some(new_url) => tracker_replace_request(torrent, tracker_id, new_url),
        None => tracker_remove_request(torrent, tracker_id),
    })
}

/// Pick the view payload out of a torrent-get response (FR-090).
pub fn details_payload(view: DetailsView, document: &Value, unit: SpeedUnit) -> DetailsPayload {
    match view {
        DetailsView::Info => DetailsPayload::Info(info_details(document, unit)),
        DetailsView::Files => DetailsPayload::Files(file_entries(document)),
        DetailsView::Peers => DetailsPayload::Peers(peers(document)),
        DetailsView::Trackers => DetailsPayload::Trackers(trackers(document)),
    }
}

// --------------------------------------------------------------- Metainfo

fn bencode_bytes(value: &Bencode<'_>) -> Option<Vec<u8>> {
    match value {
        Bencode::Bytes(bytes) => Some(bytes.to_vec()),
        _ => None,
    }
}

fn bencode_text(value: &Bencode<'_>) -> Option<String> {
    bencode_bytes(value).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn bencode_dict_get<'a>(dict: &'a Bencode<'a>, key: &[u8]) -> Option<&'a Bencode<'a>> {
    match dict {
        Bencode::Dict(map) => map.get(key),
        _ => None,
    }
}

/// Skip one bencoded value and return the offset just past it.
fn skip_bencode(bytes: &[u8], mut index: usize) -> Option<usize> {
    match *bytes.get(index)? {
        b'i' => {
            let end = bytes[index..].iter().position(|byte| *byte == b'e')? + index;
            Some(end + 1)
        }
        b'l' | b'd' => {
            index += 1;
            loop {
                if *bytes.get(index)? == b'e' {
                    return Some(index + 1);
                }
                index = skip_bencode(bytes, index)?;
            }
        }
        b'0'..=b'9' => {
            let colon = bytes[index..].iter().position(|byte| *byte == b':')? + index;
            let length: usize = std::str::from_utf8(&bytes[index..colon])
                .ok()?
                .parse()
                .ok()?;
            Some(colon + 1 + length)
        }
        _ => None,
    }
}

/// The byte range of the top-level info dictionary, whose SHA-1 is the hash.
fn info_span(bytes: &[u8]) -> Option<(usize, usize)> {
    if *bytes.first()? != b'd' {
        return None;
    }
    let mut index = 1;
    loop {
        if *bytes.get(index)? == b'e' {
            return None;
        }
        let colon = bytes[index..].iter().position(|byte| *byte == b':')? + index;
        let length: usize = std::str::from_utf8(&bytes[index..colon])
            .ok()?
            .parse()
            .ok()?;
        let key = bytes.get(colon + 1..colon + 1 + length)?;
        let value_start = colon + 1 + length;
        let value_end = skip_bencode(bytes, value_start)?;
        if key == b"info" {
            return Some((value_start, value_end));
        }
        index = value_end;
    }
}

/// Lower-case hex of a byte slice.
pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn base32_decode(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut buffer: u64 = 0;
    let mut bits = 0;
    let mut out = Vec::new();
    for character in input.bytes() {
        let upper = character.to_ascii_uppercase();
        if upper == b'=' {
            break;
        }
        let value = ALPHABET.iter().position(|item| *item == upper)? as u64;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn torrent_files(info: &Bencode<'_>, single_name: &str) -> Vec<TorrentFileEntry> {
    let mut entries = Vec::new();
    match bencode_dict_get(info, b"files") {
        Some(Bencode::List(files)) => {
            for (index, file) in files.iter().enumerate() {
                let length = match bencode_dict_get(file, b"length") {
                    Some(Bencode::Integer(length)) => (*length).max(0) as u64,
                    _ => 0,
                };
                let path = match bencode_dict_get(file, b"path") {
                    Some(Bencode::List(segments)) => segments
                        .iter()
                        .filter_map(bencode_text)
                        .collect::<Vec<_>>()
                        .join("/"),
                    _ => String::new(),
                };
                let name = path.rsplit('/').next().unwrap_or(&path).to_string();
                entries.push(TorrentFileEntry {
                    index,
                    path,
                    name,
                    size: length,
                    progress: 0.0,
                    priority: FilePriority::Normal,
                    wanted: true,
                });
            }
        }
        _ => {
            let length = match bencode_dict_get(info, b"length") {
                Some(Bencode::Integer(length)) => (*length).max(0) as u64,
                _ => 0,
            };
            entries.push(TorrentFileEntry {
                index: 0,
                path: single_name.to_string(),
                name: single_name.to_string(),
                size: length,
                progress: 0.0,
                priority: FilePriority::Normal,
                wanted: true,
            });
        }
    }
    entries
}

/// Deepest nesting a .torrent file may use before we give up on it.
const MAX_BENCODE_DEPTH: usize = 64;

/// Decode a whole bencoded document.
///
/// `Value` declares a statically unknown depth, so it cannot use the trait's
/// convenience entry point; the decoder has to carry an explicit limit.
fn decode_bencode(bytes: &[u8]) -> Result<Bencode<'_>, String> {
    let mut decoder = Decoder::new(bytes).with_max_depth(MAX_BENCODE_DEPTH);
    let object = decoder
        .next_object()
        .map_err(|_| INVALID_METAINFO.to_string())?
        .ok_or_else(|| INVALID_METAINFO.to_string())?;
    Bencode::decode_bencode_object(object).map_err(|_| INVALID_METAINFO.to_string())
}

/// Parse .torrent bytes locally, without contacting the daemon (FR-075).
pub fn parse_torrent_bytes(bytes: &[u8]) -> Result<MetainfoView, String> {
    let root = decode_bencode(bytes)?;
    let info = match bencode_dict_get(&root, b"info") {
        Some(info) => info,
        None => return Err(INVALID_METAINFO.to_string()),
    };
    let display_name = bencode_dict_get(info, b"name.utf-8")
        .and_then(bencode_text)
        .or_else(|| bencode_dict_get(info, b"name").and_then(bencode_text))
        .unwrap_or_default();

    let mut announce_urls = Vec::new();
    if let Some(url) = bencode_dict_get(&root, b"announce").and_then(bencode_text) {
        if !url.is_empty() {
            announce_urls.push(url);
        }
    }
    if let Some(Bencode::List(tiers)) = bencode_dict_get(&root, b"announce-list") {
        for tier in tiers {
            if let Bencode::List(items) = tier {
                for item in items {
                    if let Some(url) = bencode_text(item) {
                        if !url.is_empty() && !announce_urls.contains(&url) {
                            announce_urls.push(url);
                        }
                    }
                }
            }
        }
    }

    let files = torrent_files(info, &display_name);
    let total_size = files.iter().map(|file| file.size).sum();
    let info_hash = info_span(bytes)
        .map(|(start, end)| hex(&Sha1::digest(&bytes[start..end])))
        .unwrap_or_default();

    Ok(MetainfoView {
        display_name,
        info_hash,
        total_size,
        announce_urls,
        files,
    })
}

/// Parse a magnet link locally (FR-075).
pub fn parse_magnet(link: &str) -> Result<MetainfoView, String> {
    let query = link
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    let mut display_name = String::new();
    let mut info_hash = String::new();
    let mut announce_urls: Vec<String> = Vec::new();
    for pair in query.split('&') {
        let (key, raw) = match pair.split_once('=') {
            Some(parts) => parts,
            None => continue,
        };
        let decoded = percent_decode(raw);
        match key {
            "dn" if display_name.is_empty() => display_name = decoded,
            "xt" => {
                if let Some(hash) = decoded.strip_prefix("urn:btih:") {
                    if hash.len() == 40 {
                        info_hash = hash.to_ascii_lowercase();
                    } else if hash.len() == 32 {
                        if let Some(bytes) = base32_decode(hash) {
                            info_hash = hex(&bytes);
                        }
                    }
                }
            }
            "tr" if !decoded.is_empty() && !announce_urls.contains(&decoded) => {
                announce_urls.push(decoded);
            }
            _ => {}
        }
    }
    Ok(MetainfoView {
        display_name,
        info_hash,
        total_size: 0,
        announce_urls,
        files: Vec::new(),
    })
}

fn percent_decode(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let high = (bytes[index + 1] as char).to_digit(16);
                let low = (bytes[index + 2] as char).to_digit(16);
                match (high, low) {
                    (Some(high), Some(low)) => {
                        out.push((high * 16 + low) as u8);
                        index += 3;
                    }
                    _ => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The two link shapes the add path understands (FR-083).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A magnet link.
    Magnet,
    /// An http or https torrent URL.
    Url,
}

/// Classify pasted or dropped text; None means "not a torrent link" (FR-083).
pub fn link_kind(link: &str) -> Option<LinkKind> {
    let trimmed = link.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("magnet:?") {
        Some(LinkKind::Magnet)
    } else if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(LinkKind::Url)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Actions (FR-063 - FR-066, FR-093)
// ---------------------------------------------------------------------------

/// The method and arguments one `TorrentAction` turns into.
///
/// Ids are info-hash strings. An empty id list omits `ids` entirely, which is
/// what Pause All and Resume All rely on: the daemon then acts on everything,
/// selection or not (FR-062, FR-093).
pub fn action_request(action: &TorrentAction, ids: &[TorrentId]) -> (String, Value) {
    let method = match action {
        TorrentAction::Start => "torrent-start",
        TorrentAction::Stop => "torrent-stop",
        TorrentAction::Verify => "torrent-verify",
        TorrentAction::QueueUp => "queue-move-up",
        TorrentAction::QueueDown => "queue-move-down",
        TorrentAction::Remove | TorrentAction::RemoveWithData => "torrent-remove",
        TorrentAction::SetLocation { .. } => "torrent-set-location",
        TorrentAction::SetLabel { .. }
        | TorrentAction::SetSpeedLimits { .. }
        | TorrentAction::SetRatio { .. }
        | TorrentAction::SetFilePriorities { .. } => "torrent-set",
    };

    let mut arguments = serde_json::Map::new();
    if !ids.is_empty() {
        arguments.insert(
            "ids".to_string(),
            Value::Array(
                ids.iter()
                    .map(|id| Value::String(id.as_str().to_string()))
                    .collect(),
            ),
        );
    }

    match action {
        TorrentAction::RemoveWithData => {
            arguments.insert("delete-local-data".to_string(), Value::Bool(true));
        }
        TorrentAction::SetLocation { location } => {
            arguments.insert("location".to_string(), Value::String(location.clone()));
            // Moving the data is what the dialog asks for (FR-070).
            arguments.insert("move".to_string(), Value::Bool(true));
        }
        TorrentAction::SetLabel { label } => {
            let labels = match label {
                Some(label) if !label.is_empty() => vec![Value::String(label.clone())],
                _ => Vec::new(),
            };
            arguments.insert("labels".to_string(), Value::Array(labels));
        }
        TorrentAction::SetSpeedLimits {
            download_kbps,
            upload_kbps,
        } => {
            // A blank field leaves that direction alone; zero clears it (FR-065).
            if let Some(kbps) = download_kbps {
                arguments.insert("downloadLimit".to_string(), Value::from(*kbps));
                arguments.insert("downloadLimited".to_string(), Value::Bool(*kbps > 0));
            }
            if let Some(kbps) = upload_kbps {
                arguments.insert("uploadLimit".to_string(), Value::from(*kbps));
                arguments.insert("uploadLimited".to_string(), Value::Bool(*kbps > 0));
            }
        }
        TorrentAction::SetRatio { limit } => {
            arguments.insert("seedRatioMode".to_string(), Value::from(1));
            arguments.insert("seedRatioLimit".to_string(), Value::from(*limit));
        }
        TorrentAction::SetFilePriorities {
            wanted,
            unwanted,
            low,
            normal,
            high,
        } => {
            // Skip sends files-unwanted and no priority value at all (FR-093).
            let wanted_indexes: Vec<Value> = wanted
                .iter()
                .chain(low)
                .chain(normal)
                .chain(high)
                .map(|index| Value::from(*index as u64))
                .collect();
            if !wanted_indexes.is_empty() {
                arguments.insert("files-wanted".to_string(), Value::Array(wanted_indexes));
            }
            if !unwanted.is_empty() {
                arguments.insert(
                    "files-unwanted".to_string(),
                    Value::Array(
                        unwanted
                            .iter()
                            .map(|index| Value::from(*index as u64))
                            .collect(),
                    ),
                );
            }
            for (key, indexes) in [
                ("priority-low", low),
                ("priority-normal", normal),
                ("priority-high", high),
            ] {
                if !indexes.is_empty() {
                    arguments.insert(
                        key.to_string(),
                        Value::Array(
                            indexes
                                .iter()
                                .map(|index| Value::from(*index as u64))
                                .collect(),
                        ),
                    );
                }
            }
        }
        TorrentAction::Start
        | TorrentAction::Stop
        | TorrentAction::Verify
        | TorrentAction::QueueUp
        | TorrentAction::QueueDown
        | TorrentAction::Remove => {}
    }

    (method.to_string(), Value::Object(arguments))
}

// ---------------------------------------------------------------------------
// Adding torrents (FR-075 - FR-082)
// ---------------------------------------------------------------------------

/// The message shown when the daemon accepted the add but returned no id for
/// the follow-up `torrent-set` (FR-081).
pub const MISSING_TORRENT_ID: &str = "Transmission did not return the added torrent id";

/// The add request: the method, its arguments, and the follow-up `torrent-set`
/// arguments that only exist when one of the follow-up options was set.
#[derive(Debug, Clone, PartialEq)]
pub struct AddRequest {
    /// `torrent-add`.
    pub method: String,
    /// The arguments, with either `filename` or `metainfo`.
    pub arguments: Value,
    /// `torrent-set` arguments without `ids`, when a follow-up is needed.
    pub follow_up: Option<Value>,
}

/// Build the add request for a source and its options (FR-077, FR-079, FR-080).
///
/// A magnet or an http(s) URL travels as `filename`; a local file travels as
/// `metainfo`, base64 of the raw bytes. Optional arguments are only present
/// when they were actually set, because the daemon treats an explicit `false`
/// differently from an absent key.
pub fn add_request(source: &TorrentSource, options: &UploadOptions) -> AddRequest {
    let mut arguments = serde_json::Map::new();
    match source {
        TorrentSource::Magnet(link) | TorrentSource::Url(link) => {
            arguments.insert("filename".to_string(), Value::String(link.clone()));
        }
        TorrentSource::File {
            metainfo_base64, ..
        } => {
            arguments.insert(
                "metainfo".to_string(),
                Value::String(metainfo_base64.clone()),
            );
        }
    }

    if let Some(location) = options.location.as_deref() {
        if !location.is_empty() {
            arguments.insert(
                "download-dir".to_string(),
                Value::String(location.to_string()),
            );
        }
    }
    if let Some(label) = options.label.as_deref() {
        if !label.is_empty() {
            arguments.insert(
                "labels".to_string(),
                Value::Array(vec![Value::String(label.to_string())]),
            );
        }
    }
    arguments.insert("paused".to_string(), Value::Bool(!options.start_torrent));
    if !options.unwanted_indexes.is_empty() {
        arguments.insert(
            "files-unwanted".to_string(),
            Value::Array(
                options
                    .unwanted_indexes
                    .iter()
                    .map(|index| Value::from(*index as u64))
                    .collect(),
            ),
        );
    }

    AddRequest {
        method: "torrent-add".to_string(),
        arguments: Value::Object(arguments),
        follow_up: add_follow_up(options),
    }
}

/// The add request for metainfo this process downloaded itself (FR-079).
///
/// It is a `.torrent` file source in every way that matters to the daemon -
/// base64 `metainfo` plus the same upload options - but with no local path,
/// because there is no file on disk for `auto_remove_torrents` to delete.
pub fn add_metainfo_request(metainfo_base64: &str, options: &UploadOptions) -> AddRequest {
    add_request(
        &TorrentSource::File {
            path: std::path::PathBuf::new(),
            metainfo_base64: metainfo_base64.to_string(),
        },
        options,
    )
}

/// The follow-up `torrent-set` arguments, when the peer limit, sequential
/// download, or either speed limit was set (FR-081).
pub fn add_follow_up(options: &UploadOptions) -> Option<Value> {
    let mut arguments = serde_json::Map::new();
    if let Some(limit) = options.peer_limit {
        arguments.insert("peer-limit".to_string(), Value::from(limit));
    }
    if options.sequential {
        arguments.insert("sequentialDownload".to_string(), Value::Bool(true));
        // The daemon has accepted both spellings across versions.
        arguments.insert("sequential_download".to_string(), Value::Bool(true));
    }
    if let Some(limit) = options.download_limit_kbps {
        arguments.insert("downloadLimit".to_string(), Value::from(limit));
        arguments.insert("downloadLimited".to_string(), Value::Bool(true));
    }
    if let Some(limit) = options.upload_limit_kbps {
        arguments.insert("uploadLimit".to_string(), Value::from(limit));
        arguments.insert("uploadLimited".to_string(), Value::Bool(true));
    }
    if arguments.is_empty() {
        None
    } else {
        Some(Value::Object(arguments))
    }
}

/// The numeric id of the torrent `torrent-add` just created.
///
/// The daemon has used both `torrent-added` and `torrent_added`; both are
/// accepted so a follow-up is not lost to a spelling difference (FR-081).
pub fn added_torrent_id(arguments: &Value) -> Option<i64> {
    let added = arguments
        .get("torrent-added")
        .or_else(|| arguments.get("torrent_added"))?;
    added.get("id").and_then(Value::as_i64)
}

/// The `files-unwanted` indexes for the add dialog: every file the user left
/// unchecked, in file order (FR-076).
pub fn unwanted_indexes(entries: &[TorrentFileEntry]) -> Vec<usize> {
    entries
        .iter()
        .filter(|entry| !entry.wanted)
        .map(|entry| entry.index)
        .collect()
}

/// What the daemon's answer to a torrent-add means (FR-079 - FR-081).
///
/// The follow-up request is built here rather than in the worker so the whole
/// add handshake can be asserted without a running session.
#[derive(Debug, Clone, PartialEq)]
pub enum AddStep {
    /// The torrent is already there; nothing else is sent.
    Duplicate,
    /// The add succeeded and the options still have to be applied with this
    /// torrent-set body.
    FollowUp(Value),
    /// The add succeeded and nothing else is needed.
    Done,
    /// The options were asked for but the daemon reported no id (FR-081).
    MissingId,
    /// The daemon refused the add.
    Failed,
}

/// Read one torrent-add reply against the request that produced it.
pub fn add_step(request: &AddRequest, result: &str, arguments: &Value) -> AddStep {
    if is_duplicate(result, arguments) {
        return AddStep::Duplicate;
    }
    if result != "success" {
        return AddStep::Failed;
    }
    match (&request.follow_up, added_torrent_id(arguments)) {
        (Some(follow_up), Some(id)) => AddStep::FollowUp(add_follow_up_arguments(follow_up, id)),
        (Some(_), None) => AddStep::MissingId,
        (None, _) => AddStep::Done,
    }
}

/// True when a torrent-add reply says the daemon already holds the torrent.
///
/// Transmission 4 answers `"result": "success"` and puts a `torrent-duplicate`
/// object in the arguments; older builds replied with a `"duplicate"` (or
/// `"torrent-duplicate"`) result instead. Both shapes are recognised so a
/// duplicate is never mistaken for a fresh add (FR-080).
pub fn is_duplicate(result: &str, arguments: &Value) -> bool {
    duplicate_torrent(arguments).is_some() || matches!(result, "duplicate" | "torrent-duplicate")
}

/// The name and info hash of the torrent the daemon already holds, read from
/// the `torrent-duplicate` object of a torrent-add reply.
///
/// Either field is empty when the daemon did not name it, so the notice can
/// fall back to the other (FR-080).
pub fn duplicate_torrent(arguments: &Value) -> Option<(String, String)> {
    let duplicate = arguments
        .get("torrent-duplicate")
        .or_else(|| arguments.get("torrent_duplicate"))?;
    let name = duplicate
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let hash_string = duplicate
        .get("hashString")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Some((name.to_string(), hash_string.to_string()))
}

/// True when a torrent-add result says the daemon could not fetch the URL.
///
/// Transmission reports a failed URL fetch as `gotMetadataFromURL: ...`; that
/// is the one refusal the application answers by downloading the URL itself
/// (FR-079). Every other result is a real failure and is reported as it came.
pub fn is_fetch_failure(result: &str) -> bool {
    result.starts_with("gotMetadataFromURL")
}

/// The follow-up torrent-set body: the requested options addressed at the
/// numeric id the daemon just reported.
pub fn add_follow_up_arguments(follow_up: &Value, id: i64) -> Value {
    let mut arguments = follow_up.clone();
    if let Value::Object(fields) = &mut arguments {
        fields.insert("ids".to_string(), serde_json::json!([id]));
    }
    arguments
}

// ---------------------------------------------------------------------------
// The file tree (FR-076, FR-097)
// ---------------------------------------------------------------------------

/// One row of a flattened file tree, in display order.
#[derive(Debug, Clone, PartialEq)]
pub struct FileTreeRow {
    /// Nesting depth; 0 for an entry directly under the torrent.
    pub depth: usize,
    /// The leaf or folder name shown on the row.
    pub name: String,
    /// The full path inside the torrent; folders carry no trailing slash.
    pub path: String,
    /// A folder's rolled-up size, a leaf's own length.
    pub size: u64,
    /// The size-weighted progress over the row's leaves.
    pub progress: f64,
    /// The leaf's flat index; None on a folder row.
    pub index: Option<usize>,
    /// True when every leaf under the row is wanted.
    pub wanted: bool,
    /// True when only some leaves under the row are wanted.
    pub mixed: bool,
}

#[derive(Default)]
struct TreeFolder {
    name: String,
    path: String,
    size: u64,
    wanted_bytes: u64,
    done_bytes: f64,
    folders: Vec<TreeFolder>,
    leaves: Vec<(usize, String, String, u64, f64, bool)>,
}

impl TreeFolder {
    fn insert(&mut self, entry: &TorrentFileEntry) {
        let segments: Vec<&str> = entry
            .path
            .split(['/', '\\'])
            .filter(|segment| !segment.is_empty())
            .collect();
        let mut folder = self;
        for segment in &segments[..segments.len().saturating_sub(1)] {
            let path = if folder.path.is_empty() {
                (*segment).to_string()
            } else {
                format!("{}/{segment}", folder.path)
            };
            let position = match folder
                .folders
                .iter()
                .position(|child| child.name == *segment)
            {
                Some(position) => position,
                None => {
                    folder.folders.push(TreeFolder {
                        name: (*segment).to_string(),
                        path,
                        ..TreeFolder::default()
                    });
                    folder.folders.len() - 1
                }
            };
            folder = &mut folder.folders[position];
        }
        // A torrent with no path at all still has to show one row.
        let name = segments
            .last()
            .map(|segment| (*segment).to_string())
            .unwrap_or_else(|| entry.name.clone());
        folder.leaves.push((
            entry.index,
            name,
            entry.path.clone(),
            entry.size,
            entry.progress,
            entry.wanted,
        ));
    }

    fn roll_up(&mut self) {
        for folder in &mut self.folders {
            folder.roll_up();
        }
        self.folders
            .sort_by(|left, right| left.name.cmp(&right.name));
        self.leaves.sort_by(|left, right| left.1.cmp(&right.1));
        for folder in &self.folders {
            self.size += folder.size;
            self.wanted_bytes += folder.wanted_bytes;
            self.done_bytes += folder.done_bytes;
        }
        for leaf in &self.leaves {
            self.size += leaf.3;
            self.done_bytes += leaf.3 as f64 * leaf.4;
            if leaf.5 {
                self.wanted_bytes += leaf.3;
            }
        }
    }

    fn flatten(&self, depth: usize, rows: &mut Vec<FileTreeRow>) {
        let push_folder = |folder: &TreeFolder, rows: &mut Vec<FileTreeRow>| {
            rows.push(FileTreeRow {
                depth,
                name: folder.name.clone(),
                path: folder.path.clone(),
                size: folder.size,
                progress: if folder.size == 0 {
                    0.0
                } else {
                    (folder.done_bytes / folder.size as f64).clamp(0.0, 1.0)
                },
                index: None,
                wanted: folder.wanted_bytes == folder.size,
                mixed: folder.wanted_bytes != 0 && folder.wanted_bytes != folder.size,
            });
            folder.flatten(depth + 1, rows);
        };
        for folder in &self.folders {
            push_folder(folder, rows);
        }
        for (index, name, path, size, progress, wanted) in &self.leaves {
            rows.push(FileTreeRow {
                depth,
                name: name.clone(),
                path: path.clone(),
                size: *size,
                progress: progress.clamp(0.0, 1.0),
                index: Some(*index),
                wanted: *wanted,
                mixed: false,
            });
        }
    }
}

/// Flatten the metainfo file list into the tree the dialog and the Files tab
/// both draw (FR-076, FR-097).
///
/// Folders sort before leaves and both sort by name, so the same tree is drawn
/// every time it is built.
pub fn file_tree(entries: &[TorrentFileEntry]) -> Vec<FileTreeRow> {
    let mut root = TreeFolder::default();
    for entry in entries {
        root.insert(entry);
    }
    root.roll_up();
    let mut rows = Vec::new();
    root.flatten(0, &mut rows);
    rows
}

/// Decode the base64 metainfo the add dialog carries for a local file.
pub fn decode_metainfo_base64(encoded: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| INVALID_METAINFO.to_string())
}

/// Base64-encode raw `.torrent` bytes for the `metainfo` RPC argument.
pub fn encode_metainfo_base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// True when the bytes are a bencoded `.torrent` document (FR-079).
///
/// A downloaded body is only retried as `metainfo` when it reads as a torrent;
/// the HTML page a link pointed at does not, and is reported as such.
pub fn is_torrent_bytes(bytes: &[u8]) -> bool {
    parse_torrent_bytes(bytes).is_ok()
}
