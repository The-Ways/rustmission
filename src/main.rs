//! The application entry point (T018, FR-120, FR-124, FR-126, FR-127).

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::todo,
        clippy::unimplemented,
        clippy::print_stdout,
        clippy::print_stderr,
        clippy::dbg_macro
    )
)]

use std::io::Write;
use std::path::{Path, PathBuf};

use dioxus::desktop::tao::dpi::{LogicalPosition, LogicalSize};
use dioxus::desktop::tao::event::Event;
#[cfg(target_os = "macos")]
use dioxus::desktop::tao::platform::macos::WindowBuilderExtMacOS;
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{Config, WindowCloseBehaviour};
use dioxus::prelude::*;
use single_instance::SingleInstance;
use tracing_subscriber::fmt::MakeWriter;

use rustmission::app::{
    reset_notice, App, EventStreamContext, IndexerCommands, IndexerEventStreamContext,
    StartupNotice,
};
use rustmission::persist::settings::{
    config_dir, load_from, settings_path, Settings, SettingsStore, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use rustmission::platform;
use rustmission::platform::magnet::{Inbox, Incoming, SHOW_MESSAGE};
use rustmission::platform::startup::BACKGROUND_ARG;
use rustmission::transmission::session;
/// The name the single-instance guard and the startup entry share.
const INSTANCE_NAME: &str = "info.theways.rustmission";

/// The window title.
const WINDOW_TITLE: &str = "rustmission";

/// What the process was launched with (FR-124, FR-126).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// `--background`: start hidden with the tray, the login item's mode.
    pub background: bool,
    /// The magnet link, URL, or `.torrent` path the launch carried.
    pub source: Option<String>,
}

/// Read the launch arguments.
///
/// A flag may appear anywhere; the first argument that is not a flag is the
/// source. Arguments that start with `-` and are not understood are ignored,
/// so an unknown switch is never mistaken for a file name.
fn parse_launch(arguments: impl IntoIterator<Item = String>) -> Launch {
    let mut launch = Launch::default();
    for argument in arguments {
        if argument == BACKGROUND_ARG {
            launch.background = true;
        } else if !argument.starts_with('-') && launch.source.is_none() {
            launch.source = Some(argument);
        }
    }
    launch
}

fn main() {
    let launch = parse_launch(std::env::args().skip(1));
    init_logging();

    let guard = SingleInstance::new(INSTANCE_NAME).ok();
    let is_first = guard
        .as_ref()
        .map(|guard| guard.is_single())
        .unwrap_or(true);
    if !is_first {
        // A second launch hands its magnet or .torrent - or, with nothing to
        // add, the request to show the window - to the running instance and
        // exits without opening anything (FR-127).
        if !forward_to_running(&instance_port_path(), launch.source.as_deref()) {
            tracing::warn!("No running instance answered; nothing was forwarded");
        }
        return;
    }
    let _guard = guard;

    let loaded = load_from(&settings_path());
    // A corrupt document has already been preserved as settings.json.bak and
    // replaced by defaults (FR-102); the interface raises the one-time notice.
    let startup_notice = StartupNotice(loaded.reset_from_corrupt.then(reset_notice));
    let settings = loaded.settings.clone();
    let store = SettingsStore::new(settings_path(), settings.clone());

    let (commands, events) = session::start(store.clone());
    // Trackers are a second, independent worker: a slow or dead tracker must
    // never hold up a list refresh (SPEC.md §Indexers and tracker search).
    let (indexer_commands, indexer_events) = rustmission::indexer::session::start(store.clone());

    // Everything inbound that is not the user's own click lands in this queue:
    // the launch argument, a URL the operating system opens while the
    // application runs, and whatever a second launch forwards (FR-125 - FR-127).
    let inbox = Inbox::default();
    if let Some(source) = launch.source.clone() {
        inbox.push(Incoming::Add(source));
    }
    start_instance_listener(instance_port_path(), inbox.clone());

    if let Err(message) = platform::startup::apply(settings.system_startup) {
        tracing::warn!("{message}");
    }

    // The menu is native and not Send, so it is built here and kept for the
    // interface through a thread-local rather than through the launch context.
    let menu = rustmission::ui::menu::build_menu(&settings, false);

    let config = Config::new()
        .with_menu(menu)
        .with_window(window_builder(&settings, launch.background))
        .with_close_behaviour(close_behaviour(settings.close_to_tray))
        // Closing the last window for real is what lets Quit from the tray
        // exit while close-to-tray is on: hiding the window (the close-to-tray
        // path) never empties the window list, so this flag quits nothing by
        // itself and `platform::tray::quit` can always leave the event loop
        // (FR-122, FR-123).
        .with_exits_when_last_window_closes(true)
        // A left click on the tray icon shows the window (FR-122); the menu is
        // on the secondary button, which `init_tray_icon` requests.
        .with_tray_icon_show_window_on_click(true)
        .with_disable_context_menu(!settings.debug_mode)
        // A URL the operating system opens while the application is running
        // arrives as an Apple Event on macOS, never in `argv`, so it is
        // captured from the first event the loop sees and queued like any
        // other handoff (FR-125).
        .with_custom_event_handler({
            let inbox = inbox.clone();
            move |event, _| {
                if let Event::Opened { urls } = event {
                    for url in urls {
                        inbox.push(Incoming::Add(opened_argument(url)));
                    }
                }
            }
        });

    LaunchBuilder::desktop()
        .with_cfg(config)
        .with_context(store)
        .with_context(commands)
        .with_context(EventStreamContext::new(events))
        .with_context(IndexerCommands(indexer_commands))
        .with_context(IndexerEventStreamContext::new(indexer_events))
        .with_context(inbox)
        .with_context(startup_notice)
        .launch(App);
}

/// The close-to-tray preference as the window behaviour (FR-122).
fn close_behaviour(close_to_tray: bool) -> WindowCloseBehaviour {
    if close_to_tray {
        WindowCloseBehaviour::WindowHides
    } else {
        WindowCloseBehaviour::WindowCloses
    }
}

/// Build the window from the saved bounds (FR-112).
///
/// A background start (FR-124) builds exactly the same window, invisible:
/// dioxus desktop creates the window hidden and only shows it once the webview
/// has loaded, so `visible(false)` keeps it off screen until the tray - or a
/// second launch - brings it back. On Linux, where no tray is offered, a
/// second launch is the way back.
///
/// On macOS the window keeps its decorations but loses its title bar: the
/// traffic lights stay, the title text goes, and the web view fills the frame
/// so the application's own top row can sit on their line (docs/ui.md
/// §Window chrome). Resizing and the green button are untouched.
fn window_builder(settings: &Settings, background: bool) -> WindowBuilder {
    let bounds = &settings.window;
    let mut builder = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_visible(!background)
        .with_inner_size(LogicalSize::new(
            bounds.width.max(MIN_WINDOW_WIDTH) as f64,
            bounds.height.max(MIN_WINDOW_HEIGHT) as f64,
        ))
        .with_min_inner_size(LogicalSize::new(
            MIN_WINDOW_WIDTH as f64,
            MIN_WINDOW_HEIGHT as f64,
        ));
    #[cfg(target_os = "macos")]
    {
        builder = builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
    }
    if bounds.x != 0 || bounds.y != 0 {
        builder = builder.with_position(LogicalPosition::new(bounds.x as f64, bounds.y as f64));
    }
    if bounds.maximized {
        builder = builder.with_maximized(true);
    }
    if bounds.fullscreen {
        builder = builder.with_fullscreen(Some(
            dioxus::desktop::tao::window::Fullscreen::Borderless(None),
        ));
    }
    builder
}

/// Initialise logging: stderr while developing, a rotated file in release (FR-120).
fn init_logging() {
    use tracing_subscriber::fmt;
    if cfg!(debug_assertions) {
        let _ = fmt()
            .with_writer(std::io::stderr)
            .with_max_level(tracing::Level::DEBUG)
            .try_init();
    } else {
        let _ = std::fs::create_dir_all(rustmission::persist::log_dir());
        let _ = fmt()
            .with_writer(RotatingWriter::new(
                rustmission::persist::log_dir().join("rustmission.log"),
            ))
            .with_max_level(tracing::Level::WARN)
            .try_init();
    }
}

/// The port file a second launch reads to find the running window.
fn instance_port_path() -> PathBuf {
    config_dir().join("instance.port")
}

/// Turn a URL the operating system opened into a launch argument (FR-125).
///
/// macOS delivers both `magnet:` links and Finder-opened files through
/// `application:openURLs:`, so a `file://` URL becomes the path the shared add
/// path understands; any other scheme keeps its string form.
fn opened_argument(url: &url::Url) -> String {
    if url.scheme() == "file" {
        if let Ok(path) = url.to_file_path() {
            return path.to_string_lossy().to_string();
        }
    }
    url.to_string()
}

/// Hand a message to the running instance, reporting whether it was accepted
/// (FR-127).
///
/// The wire is one line: the magnet, URL, or `.torrent` path, or the show
/// sentinel when the launch had nothing to add. A second instance of this
/// application is the only expected caller, and it connects to the loopback
/// port the running instance wrote into the configuration directory - the
/// same trust boundary a socket in that directory would have.
fn forward_to_running(port_path: &Path, argument: Option<&str>) -> bool {
    let Ok(port) = std::fs::read_to_string(port_path)
        .map_err(|_| ())
        .and_then(|text| text.trim().parse::<u16>().map_err(|_| ()))
    else {
        return false;
    };
    // A path with a newline in it is truncated rather than allowed to forge a
    // second message.
    let message: String = argument
        .unwrap_or(SHOW_MESSAGE)
        .lines()
        .next()
        .unwrap_or(SHOW_MESSAGE)
        .to_string();
    match std::net::TcpStream::connect(("127.0.0.1", port)) {
        Ok(mut stream) => {
            let _ = stream.write_all(message.as_bytes());
            let _ = stream.write_all(b"\n");
            true
        }
        Err(_) => false,
    }
}

/// Listen for later launches and queue what they carry (FR-126, FR-127).
///
/// The listener publishes its port in the configuration directory and then
/// hands every message to the interface's inbox, so a forwarded magnet waits
/// for a connection exactly like a magnet in the launch argument does.
fn start_instance_listener(port_path: PathBuf, inbox: Inbox) {
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    if let Ok(address) = listener.local_addr() {
        if let Some(parent) = port_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&port_path, address.port().to_string());
    }
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            let mut text = String::new();
            if std::io::Read::read_to_string(&mut stream, &mut text).is_err() {
                continue;
            }
            let message = text.lines().next().unwrap_or("").trim();
            if message.is_empty() {
                continue;
            }
            tracing::debug!("a later launch forwarded {message}");
            if message == SHOW_MESSAGE {
                inbox.push(Incoming::Show);
            } else {
                inbox.push(Incoming::Add(message.to_string()));
            }
        }
    });
}

/// A \`MakeWriter\` that rotates the log file at one megabyte, keeping two (FR-120).
#[derive(Clone)]
struct RotatingWriter {
    path: PathBuf,
}

impl RotatingWriter {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

/// One megabyte, the documented rotation threshold.
const LOG_LIMIT_BYTES: u64 = 1024 * 1024;

impl<'a> MakeWriter<'a> for RotatingWriter {
    type Writer = RotatingFile;

    fn make_writer(&'a self) -> Self::Writer {
        RotatingFile {
            path: self.path.clone(),
            file: std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)
                .ok(),
            written: std::fs::metadata(&self.path)
                .map(|meta| meta.len())
                .unwrap_or(0),
        }
    }
}

/// The open log file, rotated when it grows past the limit.
struct RotatingFile {
    path: PathBuf,
    file: Option<std::fs::File>,
    written: u64,
}

impl RotatingFile {
    /// Move the current file aside and start a fresh one.
    fn rotate(&mut self) {
        self.file = None;
        let rotated = self.path.with_extension("log.1");
        let _ = std::fs::rename(&self.path, rotated);
        self.file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.written = 0;
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written + buf.len() as u64 > LOG_LIMIT_BYTES {
            self.rotate();
        }
        let Some(file) = self.file.as_mut() else {
            return Ok(buf.len());
        };
        let written = file.write(buf)?;
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

/// The default window size, used when a document is missing (FR-113).
pub const DEFAULT_SIZE: (u32, u32) = (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|argument| argument.to_string()).collect()
    }

    /// Poll `probe` until it answers or the deadline passes.
    fn wait_for<T>(mut probe: impl FnMut() -> Option<T>) -> Option<T> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(value) = probe() {
                return Some(value);
            }
            if Instant::now() > deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_plain_launch_carries_nothing() {
        assert_eq!(parse_launch(Vec::new()), Launch::default());
        assert_eq!(
            parse_launch(arguments(&["--background"])),
            Launch {
                background: true,
                source: None,
            }
        );
    }

    #[test]
    fn the_background_flag_is_recognised_anywhere() {
        let magnet = "magnet:?xt=urn:btih:abc";
        assert_eq!(
            parse_launch(arguments(&["--background", magnet])),
            Launch {
                background: true,
                source: Some(magnet.to_string()),
            }
        );
        assert_eq!(
            parse_launch(arguments(&[magnet, "--background"])),
            Launch {
                background: true,
                source: Some(magnet.to_string()),
            }
        );
    }

    #[test]
    fn the_first_non_flag_argument_is_the_source() {
        let launch = parse_launch(arguments(&["/tmp/a.torrent", "/tmp/b.torrent"]));
        assert_eq!(launch.source.as_deref(), Some("/tmp/a.torrent"));
        // An unknown switch is not a file name.
        let launch = parse_launch(arguments(&["--nonsense", "/tmp/a.torrent"]));
        assert_eq!(launch.source.as_deref(), Some("/tmp/a.torrent"));
    }

    #[test]
    fn opened_urls_become_arguments() {
        let magnet = url::Url::parse("magnet:?xt=urn:btih:abc").expect("a magnet URL");
        assert_eq!(opened_argument(&magnet), "magnet:?xt=urn:btih:abc");
        let file = url::Url::parse("file:///tmp/My%20Torrent.torrent").expect("a file URL");
        assert_eq!(opened_argument(&file), "/tmp/My Torrent.torrent");
    }

    #[test]
    fn a_forwarded_launch_reaches_the_listener_in_order() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let port_path = dir.path().join("instance.port");
        let inbox = Inbox::default();
        start_instance_listener(port_path.clone(), inbox.clone());
        assert!(
            wait_for(|| port_path.exists().then_some(())).is_some(),
            "the listener must publish its port before a launch can find it"
        );

        let magnet = "magnet:?xt=urn:btih:abc";
        assert!(forward_to_running(&port_path, Some(magnet)));
        let received = wait_for(|| {
            let drained = inbox.drain();
            (!drained.is_empty()).then_some(drained)
        });
        assert_eq!(received, Some(vec![Incoming::Add(magnet.to_string())]));

        // A launch with nothing to add asks for the window.
        assert!(forward_to_running(&port_path, None));
        let received = wait_for(|| {
            let drained = inbox.drain();
            (!drained.is_empty()).then_some(drained)
        });
        assert_eq!(received, Some(vec![Incoming::Show]));
        assert_eq!(inbox.drain(), Vec::new());
    }

    #[test]
    fn forwarding_without_a_reachable_instance_fails_cleanly() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let missing = dir.path().join("instance.port");
        assert!(!forward_to_running(
            &missing,
            Some("magnet:?xt=urn:btih:abc")
        ));
        let unreadable = dir.path().join("garbage.port");
        std::fs::write(&unreadable, "not a port").expect("the file is writable");
        assert!(!forward_to_running(&unreadable, None));
    }
}
