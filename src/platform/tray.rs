//! The optional tray icon (FR-124).
//!
//! The icon itself is installed through `dioxus_desktop::Config` in `src/app.rs`,
//! so this module only reports whether the target offers one and names the
//! commands the tray menu uses.

/// True when the platform offers a tray icon.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        // AppIndicator is optional on Linux; the window is the only surface there.
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// The tray menu command identifiers, shared with the window menu.
pub mod command {
    /// Bring the window to the front.
    pub const SHOW: &str = "tray-show";
    /// Hide the window, leaving the process running.
    pub const HIDE: &str = "tray-hide";
    /// Pause every torrent.
    pub const PAUSE_ALL: &str = "tray-pause-all";
    /// Resume every torrent.
    pub const RESUME_ALL: &str = "tray-resume-all";
    /// Quit the application.
    pub const QUIT: &str = "tray-quit";
}
