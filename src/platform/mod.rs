//! The platform facade (T020).
//!
//! Everything that is not portable lives behind this module, so `src/ui/` never
//! contains a `cfg` and never names a platform API. Each submodule picks its own
//! implementation with `cfg` and exposes the same signature on every target.

use std::path::PathBuf;

use crate::transmission::types::TorrentSource;

pub mod chrome;
pub mod files;
pub mod magnet;
pub mod notify;
pub mod startup;
pub mod tray;

/// Turn a command-line argument or forwarded launch value into an add source
/// (FR-126, FR-127).
pub fn torrent_source_from(argument: &str) -> Option<TorrentSource> {
    if magnet::is_magnet(argument) {
        return Some(TorrentSource::Magnet(argument.to_string()));
    }
    if argument.starts_with("http://") || argument.starts_with("https://") {
        return Some(TorrentSource::Url(argument.to_string()));
    }
    let path = PathBuf::from(argument);
    if !files::is_torrent_file(&path) {
        return None;
    }
    let bytes = files::read_bytes(&path).ok()?;
    let metainfo_base64 = crate::domain::metainfo::encode_metainfo_base64(&bytes);
    Some(TorrentSource::File {
        path,
        metainfo_base64,
    })
}

/// True on targets where the application can register itself as the `magnet:`
/// handler (FR-125). Linux hides the control entirely.
pub fn magnet_registration_supported() -> bool {
    magnet::supported()
}

/// True on targets where the tray icon is available (FR-124).
pub fn tray_supported() -> bool {
    tray::supported()
}

/// True on targets where the system-startup toggle is offered (FR-123).
pub fn system_startup_supported() -> bool {
    startup::supported()
}

/// True when OS notifications can be delivered (FR-121).
pub fn notifications_supported() -> bool {
    notify::supported()
}

/// Open a URL in the operating system's default browser (FR-129).
///
/// Nothing is downloaded and nothing is replaced: the browser owns the
/// request, so the update link stays an install step the user performs.
pub fn open_url(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|error| format!("Could not open {url}: {error}"))
}

/// Copy text to the system clipboard (FR-083, FR-091).
///
/// The caller shows the outcome, so a failure keeps the clipboard crate's own
/// description: the notice already names the action that failed, and the cause
/// is the part worth adding. `arboard` stays behind this module so no interface
/// file has to name it.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set_text(text.to_string()))
        .map_err(|error| error.to_string())
}

/// Read the clipboard's text (FR-083).
///
/// `None` covers both an unavailable clipboard and a clipboard holding
/// something that is not text; the paste path treats both as "nothing to add".
pub fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_text())
        .ok()
}
