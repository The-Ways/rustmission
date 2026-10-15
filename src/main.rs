//! The application entry point (T018, FR-120, FR-127).

use std::io::Write;
use std::path::PathBuf;

use dioxus::desktop::tao::dpi::{LogicalPosition, LogicalSize};
use dioxus::desktop::tao::window::WindowBuilder;
use dioxus::desktop::{Config, WindowCloseBehaviour};
use dioxus::prelude::*;
use single_instance::SingleInstance;
use tracing_subscriber::fmt::MakeWriter;

use rustmission::app::{App, EventStreamContext, StartupArgument};
use rustmission::persist::settings::{
    config_dir, load_from, settings_path, Settings, SettingsStore, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
};
use rustmission::platform;
use rustmission::transmission::session::{self, CommandSender};
use rustmission::transmission::types::{Command, UploadOptions};

/// The name the single-instance guard and the startup entry share.
const INSTANCE_NAME: &str = "info.theways.rustmission";

/// The window title.
const WINDOW_TITLE: &str = "rustmission";

fn main() {
    let argument = std::env::args().nth(1).filter(|arg| !arg.starts_with('-'));
    init_logging();

    let guard = SingleInstance::new(INSTANCE_NAME).ok();
    let is_first = guard
        .as_ref()
        .map(|guard| guard.is_single())
        .unwrap_or(true);
    if !is_first {
        // A second launch hands its magnet or .torrent to the running window
        // and exits without opening anything (FR-127).
        forward_to_running(argument.as_deref());
        return;
    }
    let _guard = guard;

    let loaded = load_from(&settings_path());
    let settings = loaded.settings.clone();
    let store = SettingsStore::new(settings_path(), settings.clone());

    let (commands, events) = session::start(store.clone());
    start_instance_listener(commands.clone());

    if let Err(message) = platform::startup::apply(settings.system_startup) {
        tracing::warn!("{message}");
    }

    // The menu is native and not Send, so it is built here and kept for the
    // interface through a thread-local rather than through the launch context.
    let menu = rustmission::ui::menu::build_menu(&settings, false);

    let config = Config::new()
        .with_menu(menu)
        .with_window(window_builder(&settings))
        .with_close_behaviour(if settings.close_to_tray {
            WindowCloseBehaviour::WindowHides
        } else {
            WindowCloseBehaviour::WindowCloses
        })
        .with_exits_when_last_window_closes(!settings.close_to_tray)
        .with_disable_context_menu(!settings.debug_mode);

    LaunchBuilder::desktop()
        .with_cfg(config)
        .with_context(store)
        .with_context(commands)
        .with_context(EventStreamContext::new(events))
        .with_context(StartupArgument(argument))
        .launch(App);
}

/// Build the window from the saved bounds (FR-112).
fn window_builder(settings: &Settings) -> WindowBuilder {
    let bounds = &settings.window;
    let mut builder = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(
            bounds.width.max(MIN_WINDOW_WIDTH) as f64,
            bounds.height.max(MIN_WINDOW_HEIGHT) as f64,
        ))
        .with_min_inner_size(LogicalSize::new(
            MIN_WINDOW_WIDTH as f64,
            MIN_WINDOW_HEIGHT as f64,
        ));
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

/// Hand an argument to the running instance, reporting whether it was accepted.
fn forward_to_running(argument: Option<&str>) -> bool {
    let Ok(port) = std::fs::read_to_string(instance_port_path())
        .map_err(|_| ())
        .and_then(|text| text.trim().parse::<u16>().map_err(|_| ()))
    else {
        return false;
    };
    match std::net::TcpStream::connect(("127.0.0.1", port)) {
        Ok(mut stream) => {
            if let Some(argument) = argument {
                let _ = stream.write_all(argument.as_bytes());
                let _ = stream.write_all(b"\n");
            }
            true
        }
        Err(_) => false,
    }
}

/// Listen for later launches and turn their argument into an add (FR-127).
fn start_instance_listener(commands: CommandSender) {
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) else {
        return;
    };
    if let Ok(address) = listener.local_addr() {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(instance_port_path(), address.port().to_string());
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
            let argument = text.trim();
            if argument.is_empty() {
                continue;
            }
            if let Some(source) = platform::torrent_source_from(argument) {
                commands.send(Command::AddTorrent {
                    source,
                    options: UploadOptions::default(),
                });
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
