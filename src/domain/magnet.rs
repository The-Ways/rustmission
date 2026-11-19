//! Magnet-link parsing and link classification (FR-075, FR-083).

use super::bencode::{base32_decode, hex};
use super::metainfo::MetainfoView;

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
