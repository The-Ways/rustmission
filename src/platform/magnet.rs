//! Magnet-link handling, the `magnet:` protocol registration, and the inbound
//! handoff queue (FR-125, FR-126, FR-127).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// True when the current target offers a runtime magnet registration.
pub fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        // Linux packaging registers the scheme through the desktop entry instead.
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Register or unregister this application as the `magnet:` handler.
///
/// Windows gets the per-user URL protocol: the class default names the
/// protocol, `URL Protocol` marks the key as one, and
/// `shell\open\command` is the executable that receives the link as `%1`.
/// macOS is a genuine no-op here - there is no runtime registration to make,
/// the *bundle* declares the scheme with `CFBundleURLTypes` (see
/// docs/DECISIONS.md: the 0.7.10 bundler does not declare it yet). Linux hides
/// the control and never calls this.
pub fn register_handler(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if enabled {
            let executable = std::env::current_exe()
                .map_err(|error| format!("Could not find the application path: {error}"))?
                .to_string_lossy()
                .to_string();
            reg(&["add", MAGNET_KEY, "/ve", "/d", "URL:magnet protocol", "/f"])?;
            reg(&["add", MAGNET_KEY, "/v", "URL Protocol", "/d", "", "/f"])?;
            reg(&[
                "add",
                MAGNET_COMMAND_KEY,
                "/ve",
                "/d",
                &open_command(&executable),
                "/f",
            ])
        } else {
            reg(&["delete", MAGNET_KEY, "/f"])
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
        Ok(())
    }
}

/// The per-user class the `magnet:` URL protocol lives under.
#[cfg(target_os = "windows")]
const MAGNET_KEY: &str = r"HKCU\Software\Classes\magnet";

/// The key whose default value is the command that opens a magnet link.
#[cfg(target_os = "windows")]
const MAGNET_COMMAND_KEY: &str = r"HKCU\Software\Classes\magnet\shell\open\command";

/// The `shell\open\command` value: this executable, quoted, with the quoted
/// `%1` placeholder Windows replaces with the URL.
#[cfg(any(target_os = "windows", test))]
fn open_command(executable: &str) -> String {
    format!("\"{executable}\" \"%1\"")
}

/// Run one `reg.exe` invocation, reporting its failure with the verb it was
/// asked to perform.
#[cfg(target_os = "windows")]
fn reg(args: &[&str]) -> Result<(), String> {
    let action = args.first().copied().unwrap_or("");
    match std::process::Command::new("reg").args(args).status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!(
            "The magnet registration ({action}) exited with {status}"
        )),
        Err(error) => Err(format!("Could not change the magnet registration: {error}")),
    }
}

/// The info hash carried by a magnet link, upper-case hex when it can be read.
pub fn magnet_hash(magnet: &str) -> Option<String> {
    crate::transmission::map::parse_magnet(magnet)
        .ok()
        .map(|metainfo| metainfo.info_hash)
}

/// True when the argument looks like a magnet link.
pub fn is_magnet(argument: &str) -> bool {
    argument
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("magnet:")
}

/// The instance handoff's "show the window" message (FR-127).
///
/// A second launch with nothing to add - a double click on the application
/// icon - raises the running window instead of adding anything. The word
/// cannot collide with a real source: `platform::torrent_source_from` refuses
/// it, because it is neither a magnet, nor a URL, nor a `.torrent` file.
pub const SHOW_MESSAGE: &str = "show";

/// One handoff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Incoming {
    /// A magnet link, URL, or `.torrent` path to add through the shared path.
    Add(String),
    /// Bring the window to the front.
    Show,
}

/// The inbound handoff queue (FR-125, FR-126, FR-127).
///
/// Every source that reaches the process outside the user's own clicks lands
/// here first: the launch argument, a URL the operating system opens while the
/// application runs (macOS delivers those as Apple Events), and the message a
/// second launch sends to the running instance. The root component drains the
/// queue and parks what it finds in `AppState::pending_magnet`, so that an add
/// is never attempted against a server that is not connected yet - the magnet
/// waits, in this process, until the next successful connection (FR-126).
#[derive(Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<VecDeque<Incoming>>>,
}

impl Inbox {
    /// Queue one handoff. Called from `main` and from the listener thread.
    pub fn push(&self, incoming: Incoming) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push_back(incoming);
        }
    }

    /// Take everything queued so far, in arrival order.
    pub fn drain(&self) -> Vec<Incoming> {
        self.queue
            .lock()
            .map(|mut queue| queue.drain(..).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inbox_hands_off_in_arrival_order() {
        let inbox = Inbox::default();
        assert_eq!(inbox.drain(), Vec::new());
        inbox.push(Incoming::Add("magnet:?xt=urn:btih:abc".to_string()));
        inbox.push(Incoming::Show);
        assert_eq!(
            inbox.drain(),
            vec![
                Incoming::Add("magnet:?xt=urn:btih:abc".to_string()),
                Incoming::Show,
            ]
        );
        // Draining empties the queue.
        assert_eq!(inbox.drain(), Vec::new());
    }

    #[test]
    fn a_clone_shares_the_one_queue() {
        let inbox = Inbox::default();
        let listener = inbox.clone();
        listener.push(Incoming::Add("/tmp/example.torrent".to_string()));
        assert_eq!(
            inbox.drain(),
            vec![Incoming::Add("/tmp/example.torrent".to_string())]
        );
    }

    #[test]
    fn the_show_message_is_never_a_source() {
        assert_eq!(SHOW_MESSAGE, "show");
        assert!(!is_magnet(SHOW_MESSAGE));
        assert!(!SHOW_MESSAGE.contains("://"));
    }

    #[test]
    fn magnet_arguments_are_recognised() {
        assert!(is_magnet("magnet:?xt=urn:btih:abc"));
        assert!(is_magnet("  MAGNET:?xt=urn:btih:abc"));
        assert!(!is_magnet("/tmp/example.torrent"));
        assert!(!is_magnet("https://example.test/a.torrent"));
    }

    #[test]
    fn the_windows_command_quotes_the_executable_and_the_url() {
        assert_eq!(
            open_command(r"C:\Program Files\rustmission.exe"),
            "\"C:\\Program Files\\rustmission.exe\" \"%1\""
        );
    }

    #[test]
    fn linux_is_the_only_target_without_a_runtime_registration() {
        assert_eq!(supported(), !cfg!(target_os = "linux"));
    }
}
