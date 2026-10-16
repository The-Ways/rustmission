//! System startup registration (FR-123).
//!
//! Linux hides the control because a distribution package owns autostart.

use crate::persist::settings::SystemStartup;

/// True when the platform offers a system-startup toggle.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// The application name registered with the operating system.
pub const APP_NAME: &str = "rustmission";

/// The argument that starts the application with its window hidden (FR-124).
///
/// `src/main.rs` parses it and builds the window invisible; the tray is what
/// the user reopens the window with.
pub const BACKGROUND_ARG: &str = "--background";

/// The arguments the login item launches the binary with, by mode (FR-124).
///
/// `open` passes none, so the login item behaves like a normal launch.
/// `background` passes [`BACKGROUND_ARG`], so the window starts hidden with
/// the tray present. `disabled` never has an entry to pass them to.
pub fn launch_args(mode: SystemStartup) -> &'static [&'static str] {
    match mode {
        SystemStartup::Background => &[BACKGROUND_ARG],
        SystemStartup::Open | SystemStartup::Disabled => &[],
    }
}

/// Build the launcher for the current executable, with `mode`'s arguments.
fn launcher(mode: SystemStartup) -> Result<auto_launch::AutoLaunch, String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not find the application path: {error}"))?;
    let path = executable.to_string_lossy().to_string();
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name(APP_NAME)
        .set_app_path(&path)
        .set_args(launch_args(mode))
        .build()
        .map_err(|error| format!("Could not prepare the startup entry: {error}"))
}

/// Apply the saved startup preference.
///
/// The two enabled modes differ only in their arguments, so the entry is
/// re-asserted on every launch: `auto_launch` cannot read a stored entry's
/// arguments back, and rewriting it is what keeps a switch from `open` to
/// `background` (or back) from leaving the previous mode in place. Disabling
/// only touches the entry when one is actually enabled.
pub fn apply(mode: SystemStartup) -> Result<(), String> {
    if !supported() {
        return Ok(());
    }
    let launcher = launcher(mode)?;
    if matches!(mode, SystemStartup::Disabled) {
        let enabled = launcher
            .is_enabled()
            .map_err(|error| format!("Could not read the startup setting: {error}"))?;
        if !enabled {
            return Ok(());
        }
        return launcher
            .disable()
            .map_err(|error| format!("Could not disable startup: {error}"));
    }
    launcher
        .enable()
        .map_err(|error| format!("Could not enable startup: {error}"))
}

/// True when the application is currently registered to start with the system.
pub fn is_enabled() -> bool {
    if !supported() {
        return false;
    }
    launcher(SystemStartup::Disabled)
        .and_then(|launcher| {
            launcher
                .is_enabled()
                .map_err(|error| format!("Could not read the startup setting: {error}"))
        })
        .unwrap_or(false)
}

/// The watched folder (FR-085, FR-086).
///
/// The folder is polled rather than hooked into a platform notification API:
/// one thread that reads the directory listing every 100 ms costs nothing
/// next to the download traffic, behaves identically on all three platforms,
/// and has no dependency to keep current.
pub mod watch {
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::{Duration, Instant};

    /// How long a file's size has to hold still before it counts as finished.
    pub const STABLE_FOR: Duration = Duration::from_millis(400);

    /// How often the folder is re-read.
    pub const POLL_INTERVAL: Duration = Duration::from_millis(100);

    /// A running folder watcher. Dropping it stops the thread.
    pub struct Watcher {
        incoming: Receiver<PathBuf>,
        stop: mpsc::Sender<()>,
    }

    impl Watcher {
        /// Every `.torrent` file that finished being written since the last
        /// call, in the order it was noticed.
        pub fn poll(&self) -> Vec<PathBuf> {
            self.incoming.try_iter().collect()
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            let _ = self.stop.send(());
        }
    }

    /// Start watching `dir`. Subfolders are deliberately not followed.
    pub fn start(dir: &Path) -> Watcher {
        let (tx, incoming) = mpsc::channel();
        let (stop, stop_rx) = mpsc::channel();
        let dir = dir.to_path_buf();
        let _ = thread::Builder::new()
            .name("rustmission-watch".to_string())
            .spawn(move || run(dir, tx, stop_rx));
        Watcher { incoming, stop }
    }

    fn run(dir: PathBuf, tx: mpsc::Sender<PathBuf>, stop: Receiver<()>) {
        // Size and the moment that size was first seen.
        let mut seen: HashMap<PathBuf, (u64, Instant)> = HashMap::new();
        // The size that was uploaded, so a file is never uploaded twice.
        let mut uploaded: HashMap<PathBuf, u64> = HashMap::new();
        loop {
            if stop.try_recv().is_ok() {
                return;
            }
            let now = Instant::now();
            let mut present: Vec<(PathBuf, u64)> = Vec::new();
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !path.is_file() || !crate::platform::files::is_torrent_file(&path) {
                        continue;
                    }
                    let size = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                    present.push((path, size));
                }
            }
            for (path, size) in &present {
                match seen.get(path) {
                    Some((last_size, since)) if last_size == size => {
                        let settled = now.duration_since(*since) >= STABLE_FOR;
                        let done = uploaded.get(path) == Some(size);
                        if settled && !done && *size > 0 {
                            uploaded.insert(path.clone(), *size);
                            if tx.send(path.clone()).is_err() {
                                return;
                            }
                        }
                    }
                    _ => {
                        // New, or still growing: restart the stability clock.
                        seen.insert(path.clone(), (*size, now));
                    }
                }
            }
            // A file that disappeared may be recreated later, and then it is a
            // fresh upload again (FR-086).
            let live: HashSet<&PathBuf> = present.iter().map(|(path, _)| path).collect();
            seen.retain(|path, _| live.contains(path));
            uploaded.retain(|path, _| live.contains(path));
            thread::sleep(POLL_INTERVAL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_background_mode_passes_an_argument() {
        assert_eq!(
            launch_args(SystemStartup::Background),
            &[BACKGROUND_ARG][..]
        );
        assert_eq!(BACKGROUND_ARG, "--background");
        assert!(launch_args(SystemStartup::Open).is_empty());
        assert!(launch_args(SystemStartup::Disabled).is_empty());
    }

    #[test]
    fn linux_is_the_only_target_without_the_control() {
        assert_eq!(supported(), !cfg!(target_os = "linux"));
    }
}
