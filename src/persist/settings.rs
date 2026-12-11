//! The persisted settings document (contracts/settings-schema.md).
//!
//! Missing keys take their default, unknown keys are ignored, and a document
//! that cannot be parsed is preserved as settings.json.bak before defaults are
//! used (FR-101, FR-102).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};

/// The window's minimum width (FR-113).
pub const MIN_WINDOW_WIDTH: u32 = 800;
/// The window's minimum height (FR-113).
pub const MIN_WINDOW_HEIGHT: u32 = 500;
/// The default window width (FR-112).
pub const DEFAULT_WINDOW_WIDTH: u32 = 1100;
/// The default window height (FR-112).
pub const DEFAULT_WINDOW_HEIGHT: u32 = 720;
/// Text-field saves are debounced by this much (FR-104).
pub const SAVE_DEBOUNCE: Duration = Duration::from_millis(200);
/// The document file name.
const SETTINGS_FILE: &str = "settings.json";
/// The transient write target.
const SETTINGS_TMP_FILE: &str = "settings.json.tmp";
/// The preserved copy of an unparsable document.
const SETTINGS_BAK_FILE: &str = "settings.json.bak";

/// A process-wide configuration-directory override, set once by a test helper.
static CONFIG_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// The configuration directory from the application id info.theways.rustmission.
///
/// An in-process override wins (tests use it so the suite never touches the
/// real per-user directory), then the read-only `RUSTMISSION_CONFIG_DIR`
/// environment variable (a manual escape hatch for throwaway runs), then the
/// platform directory from `directories`.
pub fn config_dir() -> PathBuf {
    if let Some(dir) = CONFIG_OVERRIDE.get() {
        return dir.clone();
    }
    if let Ok(dir) = std::env::var("RUSTMISSION_CONFIG_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    directories::ProjectDirs::from("info", "theways", "rustmission")
        .map(|dirs| dirs.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Point [`config_dir`] at `dir` for the rest of the process.
///
/// The first call wins and later calls are ignored, so a test binary can set
/// its private directory from more than one test without racing. Production
/// code never calls this.
pub fn override_config_dir(dir: PathBuf) -> bool {
    CONFIG_OVERRIDE.set(dir).is_ok()
}

/// The settings document path.
pub fn settings_path() -> PathBuf {
    config_dir().join(SETTINGS_FILE)
}

/// The trusted-certificate directory.
pub fn certs_dir() -> PathBuf {
    config_dir().join("certs")
}

/// Read a trusted certificate's PEM, so a client can merge it as an
/// additional root (FR-018).
///
/// The message names the fingerprint because the connect failure shows it
/// unchanged when the PEM cannot be read.
pub fn read_certificate_pem(fingerprint: &str) -> Result<Vec<u8>, String> {
    std::fs::read(certs_dir().join(format!("{fingerprint}.pem")))
        .map_err(|_| format!("The trusted certificate {fingerprint} could not be read."))
}

/// Delete a trusted certificate's PEM file (FR-011).
///
/// A file that is already gone is not an error: only the document's reference
/// has to disappear with the profile.
pub fn delete_certificate_file(fingerprint: &str) -> std::io::Result<()> {
    match std::fs::remove_file(certs_dir().join(format!("{fingerprint}.pem"))) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// The release log directory.
pub fn log_dir() -> PathBuf {
    config_dir().join("logs")
}

/// How the application chooses a server on launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartupMode {
    /// Connect to the server flagged default; welcome when there is none.
    #[default]
    Default,
    /// Always open the welcome screen, listing saved servers.
    Ask,
    /// Connect to the greatest last_used_unix_ms.
    Latest,
}

/// The login-item mode; the control is hidden on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemStartup {
    /// No login item.
    #[default]
    Disabled,
    /// Start at login with the window shown.
    Open,
    /// Start at login hidden, with the tray present.
    Background,
}

/// The theme choice; System follows the operating system live (FR-115).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    /// Force the light palette.
    Light,
    /// Force the dark palette.
    Dark,
}

/// Table resize behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResizeMode {
    /// Pixel widths with horizontal scroll.
    #[default]
    Overflow,
    /// Pixel widths that ignore the window size.
    Fixed,
    /// Fractions of the viewport that reflow.
    Relative,
}

/// Display size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplaySize {
    /// Smaller rows.
    Small,
    /// The default row height.
    #[default]
    Normal,
    /// Larger rows.
    Large,
}

/// The speed unit is a formatting concern, so it lives in the pure formatting
/// layer and `crate::format` need not name the disk layer; settings persist it
/// and the UI selects it.
pub use crate::format::SpeedUnit;

/// Per-server transport security.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsSecurity {
    /// Verify with the platform roots plus any trusted certificate.
    #[default]
    Default,
    /// Explicit per-server opt-in that disables verification.
    Insecure,
}

/// One of the thirty table columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ColumnKey {
    /// Name.
    #[serde(rename = "Name")]
    Name,
    /// Size.
    #[serde(rename = "Size")]
    Size,
    /// Down.
    #[serde(rename = "Down")]
    Down,
    /// Up.
    #[serde(rename = "Up")]
    Up,
    /// Upload total.
    #[serde(rename = "Upload total")]
    UploadTotal,
    /// Progress.
    #[serde(rename = "Progress")]
    Progress,
    /// Label.
    #[serde(rename = "Label")]
    Label,
    /// Date Added.
    #[serde(rename = "Date Added")]
    DateAdded,
    /// Date Completed.
    #[serde(rename = "Date Completed")]
    DateCompleted,
    /// Peers.
    #[serde(rename = "Peers")]
    Peers,
    /// Seeds.
    #[serde(rename = "Seeds")]
    Seeds,
    /// Queue.
    #[serde(rename = "Queue")]
    Queue,
    /// ETA.
    #[serde(rename = "ETA")]
    Eta,
    /// Ratio.
    #[serde(rename = "Ratio")]
    Ratio,
    /// Ratio Limit.
    #[serde(rename = "Ratio Limit")]
    RatioLimit,
    /// Down Limit.
    #[serde(rename = "Down Limit")]
    DownLimit,
    /// Up Limit.
    #[serde(rename = "Up Limit")]
    UpLimit,
    /// Availability.
    #[serde(rename = "Availability")]
    Availability,
    /// Remaining.
    #[serde(rename = "Remaining")]
    Remaining,
    /// Files.
    #[serde(rename = "Files")]
    Files,
    /// Active Time.
    #[serde(rename = "Active Time")]
    ActiveTime,
    /// Seeding Time.
    #[serde(rename = "Seeding Time")]
    SeedingTime,
    /// Last Activity.
    #[serde(rename = "Last Activity")]
    LastActivity,
    /// Started On.
    #[serde(rename = "Started On")]
    StartedOn,
    /// Group.
    #[serde(rename = "Group")]
    Group,
    /// Tracker.
    #[serde(rename = "Tracker")]
    Tracker,
    /// Wasted.
    #[serde(rename = "Wasted")]
    Wasted,
    /// Bandwidth Priority.
    #[serde(rename = "Bandwidth Priority")]
    BandwidthPriority,
    /// Private.
    #[serde(rename = "Private")]
    Private,
    /// Stalled.
    #[serde(rename = "Stalled")]
    Stalled,
}

/// How a column sorts when its header is clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKind {
    /// Alphabetical on the rendered value.
    Alpha,
    /// Numeric.
    Numeric,
    /// Numeric ascending with blanks last.
    NumericBlanksLast,
}

impl ColumnKey {
    /// Every column, in the documented table order.
    pub const ALL: [ColumnKey; 30] = [
        ColumnKey::Name,
        ColumnKey::Size,
        ColumnKey::Down,
        ColumnKey::Up,
        ColumnKey::UploadTotal,
        ColumnKey::Progress,
        ColumnKey::Label,
        ColumnKey::DateAdded,
        ColumnKey::DateCompleted,
        ColumnKey::Peers,
        ColumnKey::Seeds,
        ColumnKey::Queue,
        ColumnKey::Eta,
        ColumnKey::Ratio,
        ColumnKey::RatioLimit,
        ColumnKey::DownLimit,
        ColumnKey::UpLimit,
        ColumnKey::Availability,
        ColumnKey::Remaining,
        ColumnKey::Files,
        ColumnKey::ActiveTime,
        ColumnKey::SeedingTime,
        ColumnKey::LastActivity,
        ColumnKey::StartedOn,
        ColumnKey::Group,
        ColumnKey::Tracker,
        ColumnKey::Wasted,
        ColumnKey::BandwidthPriority,
        ColumnKey::Private,
        ColumnKey::Stalled,
    ];

    /// The persisted and displayed name.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Size => "Size",
            Self::Down => "Down",
            Self::Up => "Up",
            Self::UploadTotal => "Upload total",
            Self::Progress => "Progress",
            Self::Label => "Label",
            Self::DateAdded => "Date Added",
            Self::DateCompleted => "Date Completed",
            Self::Peers => "Peers",
            Self::Seeds => "Seeds",
            Self::Queue => "Queue",
            Self::Eta => "ETA",
            Self::Ratio => "Ratio",
            Self::RatioLimit => "Ratio Limit",
            Self::DownLimit => "Down Limit",
            Self::UpLimit => "Up Limit",
            Self::Availability => "Availability",
            Self::Remaining => "Remaining",
            Self::Files => "Files",
            Self::ActiveTime => "Active Time",
            Self::SeedingTime => "Seeding Time",
            Self::LastActivity => "Last Activity",
            Self::StartedOn => "Started On",
            Self::Group => "Group",
            Self::Tracker => "Tracker",
            Self::Wasted => "Wasted",
            Self::BandwidthPriority => "Bandwidth Priority",
            Self::Private => "Private",
            Self::Stalled => "Stalled",
        }
    }

    /// Whether the column is enabled by default.
    pub const fn default_enabled(self) -> bool {
        matches!(
            self,
            Self::Name
                | Self::Size
                | Self::Down
                | Self::Up
                | Self::Progress
                | Self::Label
                | Self::DateAdded
                | Self::DateCompleted
        )
    }

    /// The sort behaviour for this column.
    pub const fn sort_kind(self) -> SortKind {
        match self {
            Self::Queue | Self::Eta | Self::Files => SortKind::NumericBlanksLast,
            Self::Name
            | Self::Label
            | Self::Group
            | Self::Tracker
            | Self::Private
            | Self::Stalled => SortKind::Alpha,
            _ => SortKind::Numeric,
        }
    }

    /// Resolve a persisted name; unknown names are dropped (settings-schema 4).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|key| key.label() == name)
    }
}

/// One persisted column entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    /// The column.
    pub name: ColumnKey,
    /// Whether the column is shown.
    #[serde(default)]
    pub enabled: bool,
}

/// A saved download location offered by the Set Location modal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedLocation {
    /// The directory.
    pub path: String,
    /// One of folder, download, film, music, server.
    pub icon: String,
}

impl Default for SavedLocation {
    fn default() -> Self {
        Self {
            path: String::new(),
            icon: "folder".to_string(),
        }
    }
}

/// The add dialog's fields, minus the file tree, as per-server defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UploadDefaults {
    /// download-dir.
    pub location: Option<String>,
    /// labels.
    pub label: Option<String>,
    /// paused: false when true.
    pub start_torrent: bool,
    /// sequentialDownload and sequential_download.
    pub sequential: bool,
    /// downloadLimit + downloadLimited.
    pub download_limit_kbps: Option<u32>,
    /// uploadLimit + uploadLimited.
    pub upload_limit_kbps: Option<u32>,
    /// peer-limit.
    pub peer_limit: Option<u32>,
}

impl Default for UploadDefaults {
    fn default() -> Self {
        Self {
            location: None,
            label: None,
            start_torrent: true,
            sequential: false,
            download_limit_kbps: None,
            upload_limit_kbps: None,
            peer_limit: None,
        }
    }
}

/// One saved server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerProfile {
    /// UUID v4; keys the keychain account and the certificate reference.
    pub id: String,
    /// Optional display name; empty means Transmission @ host.
    pub name: String,
    /// Host or IP, IPv6 unbracketed.
    pub host: String,
    /// http or https.
    pub protocol: String,
    /// Default 9091.
    pub port: u16,
    /// Default /transmission/rpc.
    pub path: String,
    /// Empty allowed.
    pub username: String,
    /// At most one server is true.
    #[serde(rename = "default")]
    pub is_default: bool,
    /// Updated on connect; drives startup: latest.
    pub last_used_unix_ms: i64,
    /// default or insecure.
    pub tls_security: TlsSecurity,
    /// Selects the PEM loaded as an additional root.
    pub certificate_fingerprint: Option<String>,
    /// Ordered columns; empty means the documented defaults.
    #[serde(deserialize_with = "deserialize_columns", default)]
    pub columns: Vec<Column>,
    /// Column name to pixel width.
    pub column_widths: BTreeMap<ColumnKey, u32>,
    /// None means queue position ascending.
    pub sort_key: Option<ColumnKey>,
    /// Sort direction.
    pub sort_desc: bool,
    /// Saved download locations.
    pub saved_locations: Vec<SavedLocation>,
    /// Per-server toggle for silent-add options.
    pub default_upload_options_enabled: bool,
    /// Used for silent adds and to prefill the dialog.
    pub default_upload_options: UploadDefaults,
    /// Label to hue degrees 0-359.
    pub label_colors: BTreeMap<String, u16>,
}

impl Default for ServerProfile {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            host: "127.0.0.1".to_string(),
            protocol: "http".to_string(),
            port: 9091,
            path: "/transmission/rpc".to_string(),
            username: String::new(),
            is_default: false,
            last_used_unix_ms: 0,
            tls_security: TlsSecurity::Default,
            certificate_fingerprint: None,
            columns: Vec::new(),
            column_widths: BTreeMap::new(),
            sort_key: None,
            sort_desc: true,
            saved_locations: Vec::new(),
            default_upload_options_enabled: false,
            default_upload_options: UploadDefaults::default(),
            label_colors: BTreeMap::new(),
        }
    }
}

fn deserialize_columns<'de, D>(deserializer: D) -> Result<Vec<Column>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw = Vec::<RawColumn>::deserialize(deserializer)?;
    Ok(raw
        .into_iter()
        .filter_map(|entry| {
            ColumnKey::from_name(&entry.name).map(|name| Column {
                name,
                enabled: entry.enabled,
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct RawColumn {
    name: String,
    #[serde(default)]
    enabled: bool,
}

/// The pieces of a pasted server URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerUrlParts {
    /// http or https.
    pub protocol: String,
    /// The host, without brackets even for IPv6.
    pub host: String,
    /// The port, defaulting to 9091.
    pub port: u16,
    /// The path, defaulting to /transmission/rpc.
    pub path: String,
}

/// Split a pasted URL such as https://host:9091/transmission/rpc into the
/// individual welcome-form fields (FR-001, ui-contract.md section 1).
pub fn split_server_url(input: &str) -> Option<ServerUrlParts> {
    let trimmed = input.trim();
    let (protocol, rest) = if let Some(rest) = trimmed.strip_prefix("https://") {
        ("https", rest)
    } else {
        ("http", trimmed.strip_prefix("http://")?)
    };
    let (authority, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/transmission/rpc"),
    };
    let authority = authority.trim_end_matches('/');
    if authority.is_empty() {
        return None;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, tail) = bracketed.split_once(']')?;
        let port = match tail.strip_prefix(':') {
            Some(port) => port.parse::<u16>().ok()?,
            None => 9091,
        };
        (host.to_string(), port)
    } else if let Some((host, port)) = authority.rsplit_once(':') {
        if host.contains(':') {
            // A bare IPv6 address without brackets.
            (authority.to_string(), 9091)
        } else {
            (host.to_string(), port.parse::<u16>().ok()?)
        }
    } else {
        (authority.to_string(), 9091)
    };
    if host.trim().is_empty() {
        return None;
    }
    Some(ServerUrlParts {
        protocol: protocol.to_string(),
        host,
        port,
        path: normalize_rpc_path(path),
    })
}

/// The RPC path every profile starts with.
pub const DEFAULT_RPC_PATH: &str = "/transmission/rpc";

/// Collapse duplicate slashes and apply the documented default path.
pub fn normalize_rpc_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return DEFAULT_RPC_PATH.to_string();
    }
    let mut collapsed = String::with_capacity(trimmed.len() + 1);
    for character in trimmed.chars() {
        if character == '/' && collapsed.ends_with('/') {
            continue;
        }
        collapsed.push(character);
    }
    if !collapsed.starts_with('/') {
        collapsed.insert(0, '/');
    }
    if collapsed == "/" {
        return DEFAULT_RPC_PATH.to_string();
    }
    collapsed
}

/// Bracket an IPv6 host for use inside a URL.
pub fn bracketed_host(host: &str) -> String {
    let host = host.trim();
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

impl ServerProfile {
    /// The full RPC endpoint, with the host bracketed when it is IPv6 and
    /// duplicate slashes collapsed (transmission-rpc.md section 1).
    pub fn endpoint(&self) -> String {
        let protocol = if self.protocol == "https" {
            "https"
        } else {
            "http"
        };
        format!(
            "{protocol}://{}:{}{}",
            bracketed_host(&self.host),
            self.port,
            normalize_rpc_path(&self.path)
        )
    }

    /// The label shown in menus and the window title.
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            format!("Transmission @ {}", self.host)
        } else {
            self.name.clone()
        }
    }

    /// The column layout, with the documented defaults when nothing is stored
    /// and newly added columns appended disabled (settings-schema 4).
    pub fn resolved_columns(&self) -> Vec<Column> {
        if self.columns.is_empty() {
            return ColumnKey::ALL
                .into_iter()
                .map(|name| Column {
                    name,
                    enabled: name.default_enabled(),
                })
                .collect();
        }
        let mut columns = self.columns.clone();
        for name in ColumnKey::ALL {
            if !columns.iter().any(|column| column.name == name) {
                columns.push(Column {
                    name,
                    enabled: false,
                });
            }
        }
        columns
    }

    /// The persisted width for a column, if any.
    pub fn column_width(&self, name: ColumnKey) -> Option<u32> {
        self.column_widths.get(&name).copied()
    }

    /// Whether this profile uses https.
    pub fn is_secure(&self) -> bool {
        self.protocol == "https"
    }
}

/// One saved Torznab indexer.
///
/// An indexer is a read-only search source, not a client (SPEC.md non-negotiable
/// 1). It has no password field: the API key lives in the OS keychain under
/// `indexer:<id>` and never in this document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexerProfile {
    /// UUID v4; keys the keychain account.
    pub id: String,
    /// Display name, for example "Anime Tosho".
    pub name: String,
    /// Scheme, host, and optional path prefix.
    pub base_url: String,
    /// Default /api.
    pub api_path: String,
    /// Whether searches include this indexer.
    pub enabled: bool,
    /// 1 to 50; lower wins when two indexers return the same release.
    pub priority: u32,
    /// Torznab category ids to send; empty means every category.
    pub categories: Vec<u32>,
    /// default or insecure.
    pub tls_security: TlsSecurity,
}

impl Default for IndexerProfile {
    /// A new indexer is ready to search: enabled, at the middle priority, at
    /// the default API path, with certificate verification on.
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base_url: String::new(),
            api_path: DEFAULT_API_PATH.to_string(),
            enabled: true,
            priority: DEFAULT_INDEXER_PRIORITY,
            categories: Vec::new(),
            tls_security: TlsSecurity::default(),
        }
    }
}

impl IndexerProfile {
    /// The label shown in the manager and in search rows.
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            self.base_url.clone()
        } else {
            self.name.clone()
        }
    }

    /// Coerce a stored record into something usable, or drop it.
    ///
    /// A record is dropped when it has no id (nothing could key its keychain
    /// entry) or no usable base URL (nothing could be searched). The URL is
    /// rewritten into its normalized form so the manager shows what will be
    /// dialled.
    pub fn normalized(mut self) -> Option<Self> {
        if self.id.trim().is_empty() {
            return None;
        }
        self.id = self.id.trim().to_string();
        self.base_url = normalize_base_url(&self.base_url)?;
        self.api_path = normalize_api_path(&self.api_path);
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            if let Ok(url) = url::Url::parse(&self.base_url) {
                if let Some(host) = url.host_str() {
                    self.name = host.to_string();
                }
            }
        }
        self.priority = self
            .priority
            .clamp(MIN_INDEXER_PRIORITY, MAX_INDEXER_PRIORITY);
        let mut seen: Vec<u32> = Vec::with_capacity(self.categories.len());
        for category in &self.categories {
            if !seen.contains(category) {
                seen.push(*category);
            }
        }
        self.categories = seen;
        Some(self)
    }
}

/// The lowest priority an indexer may have.
pub const MIN_INDEXER_PRIORITY: u32 = 1;

/// The highest priority an indexer may have.
pub const MAX_INDEXER_PRIORITY: u32 = 50;

/// The priority a new indexer starts at.
pub const DEFAULT_INDEXER_PRIORITY: u32 = 25;

/// The default Torznab API path.
pub const DEFAULT_API_PATH: &str = "/api";

/// Normalize a tracker base URL, or `None` when it cannot be one.
///
/// A user types `tracker.example.org` as often as `https://tracker.example.org`,
/// so a missing scheme means https. A trailing slash is dropped because the API
/// path always starts with one.
///
/// The query and fragment are cleared, and a URL that carries a credential is
/// refused outright. The endpoint is built by appending the API path, so
/// `https://h/?x=1` would become `https://h/?x=1/api?t=caps`, and a
/// `user:pass@host` base URL would write a plaintext password into
/// settings.json, which SPEC.md's fourth non-negotiable forbids.
pub fn normalize_base_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let url = url::Url::parse(&with_scheme).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if url.host_str().unwrap_or_default().is_empty() {
        return None;
    }
    // A non-empty username, or a password of any length, means someone meant to
    // send a credential, and settings.json must never hold one. A bare
    // `https://@host` is not refused: the parser drops empty userinfo, so
    // nothing would be stored and the endpoint still builds.
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let mut url = url;
    url.set_query(None);
    url.set_fragment(None);
    let normalized = url.as_str().trim_end_matches('/').to_string();
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

/// Normalize a tracker API path: a leading slash, and a default when empty.
pub fn normalize_api_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_API_PATH.to_string();
    }
    let with_slash = if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    };
    let without_trailing = with_slash.trim_end_matches('/');
    if without_trailing.is_empty() {
        DEFAULT_API_PATH.to_string()
    } else {
        without_trailing.to_string()
    }
}

/// One trusted certificate reference.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrustedCertificate {
    /// SHA-256 of the DER encoding, lower-case hex.
    pub fingerprint_sha256: String,
    /// certs/fingerprint.pem.
    pub pem_path: String,
    /// Subject line shown in the trust modal.
    pub subject: String,
    /// Issuer line.
    pub issuer: String,
    /// Unix seconds.
    pub not_before: i64,
    /// Unix seconds.
    pub not_after: i64,
    /// Whether the certificate is self-signed.
    pub self_signed: bool,
}

/// Interface preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings {
    /// Table resize behaviour.
    pub resize_mode: ResizeMode,
    /// Completion notifications.
    pub notifications: bool,
    /// Row size.
    pub display_size: DisplaySize,
    /// Compact listings.
    pub display_compact: bool,
    /// Clean names.
    pub clean_names: bool,
    /// Fixed header.
    pub fixed_header: bool,
    /// Theme.
    pub theme: Theme,
    /// Sidebar collapsed.
    pub sidebar_collapsed: bool,
    /// Speed unit.
    pub speed_unit: SpeedUnit,
    /// Details panel height in pixels.
    pub details_height_px: u32,
    /// The last details tab.
    pub details_tab: String,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            resize_mode: ResizeMode::Overflow,
            notifications: true,
            display_size: DisplaySize::Normal,
            display_compact: false,
            clean_names: true,
            fixed_header: false,
            theme: Theme::System,
            sidebar_collapsed: false,
            speed_unit: SpeedUnit::Bytes,
            details_height_px: 280,
            details_tab: "info".to_string(),
        }
    }
}

/// The window's last known geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowBounds {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Maximized.
    pub maximized: bool,
    /// Full screen.
    pub fullscreen: bool,
}

impl Default for WindowBounds {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: DEFAULT_WINDOW_WIDTH,
            height: DEFAULT_WINDOW_HEIGHT,
            maximized: false,
            fullscreen: false,
        }
    }
}

/// The whole settings document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Startup behaviour.
    pub startup: StartupMode,
    /// Login item.
    pub system_startup: SystemStartup,
    /// Poll interval: 1000, 2000, or 4000.
    pub refresh_rate_ms: u64,
    /// Close hides to the tray.
    pub close_to_tray: bool,
    /// Devtools and info logs.
    pub debug_mode: bool,
    /// Delete the local .torrent after a successful upload.
    pub auto_remove_torrents: bool,
    /// Always open the add dialog.
    pub always_prompt_upload_options: bool,
    /// Confirm remove-with-data.
    pub confirm_torrent_deletion: bool,
    /// Watched folder; empty disables.
    pub watch_directory: String,
    /// Registered as the OS magnet handler.
    pub magnet_protocol: bool,
    /// Check the release feed at most once a day.
    pub automatic_updates: bool,
    /// Interface preferences.
    pub ui: UiSettings,
    /// Saved servers.
    pub servers: Vec<ServerProfile>,
    /// Saved Torznab indexers. Global, not per server.
    pub indexers: Vec<IndexerProfile>,
    /// Trusted certificates.
    pub certificates: Vec<TrustedCertificate>,
    /// Window geometry.
    pub window: WindowBounds,
}

impl Default for Settings {
    /// Every field takes the default documented in contracts/settings-schema.md
    /// section 3, which is what makes a partial document merge with defaults
    /// instead of with zeroes (FR-101).
    fn default() -> Self {
        Self {
            startup: StartupMode::Default,
            system_startup: SystemStartup::Disabled,
            refresh_rate_ms: 2000,
            close_to_tray: true,
            debug_mode: false,
            auto_remove_torrents: false,
            always_prompt_upload_options: false,
            confirm_torrent_deletion: true,
            watch_directory: String::new(),
            magnet_protocol: false,
            automatic_updates: true,
            ui: UiSettings::default(),
            servers: Vec::new(),
            indexers: Vec::new(),
            certificates: Vec::new(),
            window: WindowBounds::default(),
        }
    }
}

impl Settings {
    /// Coerce a loaded document into the documented value ranges.
    pub fn normalize(&mut self) {
        if !matches!(self.refresh_rate_ms, 1000 | 2000 | 4000) {
            self.refresh_rate_ms = 2000;
        }
        self.ui.details_height_px = self.ui.details_height_px.clamp(160, 4000);
        if !matches!(
            self.ui.details_tab.as_str(),
            "info" | "files" | "peers" | "trackers"
        ) {
            self.ui.details_tab = "info".to_string();
        }
        self.window.width = self.window.width.max(MIN_WINDOW_WIDTH);
        self.window.height = self.window.height.max(MIN_WINDOW_HEIGHT);
        let mut unique: Vec<IndexerProfile> = Vec::with_capacity(self.indexers.len());
        for profile in std::mem::take(&mut self.indexers) {
            let Some(profile) = profile.normalized() else {
                continue;
            };
            if unique.iter().any(|existing| existing.id == profile.id) {
                continue;
            }
            unique.push(profile);
        }
        self.indexers = unique;

        let mut seen_default = false;
        for server in &mut self.servers {
            if server.protocol != "https" {
                server.protocol = "http".to_string();
            }
            if server.port == 0 {
                server.port = 9091;
            }
            if server.path.trim().is_empty() {
                server.path = "/transmission/rpc".to_string();
            }
            if server.is_default {
                if seen_default {
                    server.is_default = false;
                } else {
                    seen_default = true;
                }
            }
        }
    }

    /// The profile flagged default, if exactly one is.
    pub fn default_server(&self) -> Option<&ServerProfile> {
        self.servers.iter().find(|server| server.is_default)
    }

    /// The profile used by startup: latest.
    pub fn latest_server(&self) -> Option<&ServerProfile> {
        self.servers
            .iter()
            .max_by_key(|server| server.last_used_unix_ms)
    }

    /// Mutable access to a profile by id.
    pub fn server_mut(&mut self, id: &str) -> Option<&mut ServerProfile> {
        self.servers.iter_mut().find(|server| server.id == id)
    }

    /// Immutable access to a profile by id.
    pub fn server(&self, id: &str) -> Option<&ServerProfile> {
        self.servers.iter().find(|server| server.id == id)
    }

    /// Mutable access to an indexer by id.
    pub fn indexer_mut(&mut self, id: &str) -> Option<&mut IndexerProfile> {
        self.indexers.iter_mut().find(|indexer| indexer.id == id)
    }

    /// Immutable access to an indexer by id.
    pub fn indexer(&self, id: &str) -> Option<&IndexerProfile> {
        self.indexers.iter().find(|indexer| indexer.id == id)
    }

    /// The indexers a search would contact: enabled, in priority order.
    pub fn searchable_indexers(&self) -> Vec<&IndexerProfile> {
        let mut indexers: Vec<&IndexerProfile> = self
            .indexers
            .iter()
            .filter(|indexer| indexer.enabled)
            .collect();
        indexers.sort_by_key(|indexer| (indexer.priority, indexer.display_name()));
        indexers
    }

    /// Remove a profile and every reference to it (FR-011).
    ///
    /// The profile's trusted-certificate entry goes with it; the keychain item is
    /// the caller's business because this module never touches secrets.
    pub fn remove_server(&mut self, id: &str) {
        let fingerprint = self
            .servers
            .iter()
            .find(|server| server.id == id)
            .and_then(|server| server.certificate_fingerprint.clone())
            .filter(|value| !value.is_empty());
        self.servers.retain(|server| server.id != id);
        if let Some(fingerprint) = fingerprint {
            self.certificates
                .retain(|certificate| certificate.fingerprint_sha256 != fingerprint);
        }
        if !self.servers.iter().any(|server| server.is_default) {
            if let Some(first) = self.servers.first_mut() {
                first.is_default = true;
            }
        }
    }
}

/// The result of reading the document.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadOutcome {
    /// The settings to use.
    pub settings: Settings,
    /// True when an unparsable document was moved to settings.json.bak.
    pub reset_from_corrupt: bool,
}

/// Read the document, merging with defaults.
pub fn load_from(path: &Path) -> LoadOutcome {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(_) => {
            return LoadOutcome {
                settings: Settings::default(),
                reset_from_corrupt: false,
            }
        }
    };
    match serde_json::from_str::<Settings>(&raw) {
        Ok(mut settings) => {
            settings.normalize();
            LoadOutcome {
                settings,
                reset_from_corrupt: false,
            }
        }
        Err(_) => {
            let backup = path.with_file_name(SETTINGS_BAK_FILE);
            let _ = std::fs::rename(path, &backup);
            LoadOutcome {
                settings: Settings::default(),
                reset_from_corrupt: true,
            }
        }
    }
}

/// Write the document atomically: .tmp then rename over the live file.
pub fn save_to(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)?;
    let tmp = path.with_file_name(SETTINGS_TMP_FILE);
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

enum WriteRequest {
    Save(Box<Settings>),
    Stop,
}

/// Owns the settings document path and coalesces writes.
///
/// Every control change may call the save method; the worker thread waits out
/// SAVE_DEBOUNCE and writes only the newest document (FR-104).
#[derive(Clone)]
pub struct SettingsStore {
    path: Arc<PathBuf>,
    tx: mpsc::Sender<WriteRequest>,
    latest: Arc<Mutex<Settings>>,
}

impl SettingsStore {
    /// Create a store for the given document path and start its writer thread.
    pub fn new(path: PathBuf, initial: Settings) -> Self {
        let (tx, rx) = mpsc::channel::<WriteRequest>();
        let latest = Arc::new(Mutex::new(initial));
        let worker_path = path.clone();
        std::thread::Builder::new()
            .name("rustmission-settings".to_string())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut pending = match first {
                        WriteRequest::Save(settings) => Some(settings),
                        WriteRequest::Stop => break,
                    };
                    while let Ok(next) = rx.recv_timeout(SAVE_DEBOUNCE) {
                        match next {
                            WriteRequest::Save(settings) => pending = Some(settings),
                            WriteRequest::Stop => {
                                pending = None;
                                break;
                            }
                        }
                    }
                    if let Some(settings) = pending {
                        let _ = save_to(&worker_path, &settings);
                    }
                }
            })
            .ok();
        Self {
            path: Arc::new(path),
            tx,
            latest,
        }
    }

    /// The document path.
    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    /// The most recent document handed to the save method.
    pub fn latest(&self) -> Settings {
        self.latest
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Queue a debounced write.
    ///
    /// The newest document is remembered straight away, so \`latest\` and
    /// \`flush\` never fall behind a queued write.
    pub fn save(&self, settings: Settings) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = settings.clone();
        }
        let _ = self.tx.send(WriteRequest::Save(Box::new(settings)));
    }

    /// Write immediately, bypassing the debounce.
    pub fn save_now(&self, settings: &Settings) -> std::io::Result<()> {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = settings.clone();
        }
        save_to(&self.path, settings)
    }

    /// Flush anything still queued and stop the writer thread.
    pub fn flush(&self) {
        let settings = self.latest();
        let _ = save_to(&self.path, &settings);
        let _ = self.tx.send(WriteRequest::Stop);
    }
}
