//! File and folder actions performed by the operating system (FR-079, FR-080, FR-082).

use std::path::{Path, PathBuf};

/// Read a whole file, mapping the io error to a message a person can act on.
pub fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("Could not read {}: {error}", path.display()))
}

/// True when the path exists.
pub fn exists(path: &Path) -> bool {
    path.exists()
}

/// Open a file or folder with the operating system's default handler.
pub fn open_path(path: &Path) -> Result<(), String> {
    open::that_detached(path).map_err(|error| format!("Could not open {}: {error}", path.display()))
}

/// Reveal a file inside the operating system's file manager (FR-080).
pub fn reveal_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not reveal {}: {error}", path.display()))
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not reveal {}: {error}", path.display()))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = path.parent().unwrap_or(path);
        open::that_detached(parent)
            .map_err(|error| format!("Could not reveal {}: {error}", parent.display()))
    }
}

/// Delete a local file, treating an already-missing file as success (FR-082).
pub fn delete_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not delete {}: {error}", path.display())),
    }
}

/// The user's home directory, used for the default watch folder.
pub fn home_dir() -> Option<PathBuf> {
    directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
}

/// True when a path looks like a torrent file this application can read.
pub fn is_torrent_file(path: &Path) -> bool {
    path.extension()
        .map(|extension| extension.eq_ignore_ascii_case("torrent"))
        .unwrap_or(false)
}

/// Pick one or more `.torrent` files with the operating system's dialog
/// (FR-128). Returns the chosen paths in the order the picker reported them.
pub fn pick_torrent_files() -> Vec<PathBuf> {
    let files = rfd::FileDialog::new()
        .set_title("Add Torrent")
        .add_filter("Torrent files", &["torrent"])
        .pick_files();
    files.unwrap_or_default()
}

/// Pick a folder with the operating system's dialog (FR-128), starting at
/// `start` when it exists.
pub fn pick_folder(start: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title("Choose Folder");
    if let Some(directory) = start.filter(|path| path.is_dir()) {
        dialog = dialog.set_directory(directory);
    }
    dialog.pick_folder()
}

/// Pick a single `.torrent` file (FR-128).
pub fn pick_torrent_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Add Torrent")
        .add_filter("Torrent files", &["torrent"])
        .pick_file()
}
