//! Metainfo view types and the local `.torrent` parser (FR-075, FR-076).

use bendy::decoding::{Decoder, FromBencode};
use bendy::value::Value as Bencode;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use super::bencode::{bencode_dict_get, bencode_text, hex, info_span};

/// Shown when a .torrent file cannot be read locally.
pub const INVALID_METAINFO: &str = "The selected .torrent file could not be read.";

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
