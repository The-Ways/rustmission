//! Executable architecture: gates G4, G5 and G6 of the gate catalogue
//! (PLAN.md §6), implementing §4 WP2.2.
//!
//! The constants below are the source of truth for `docs/architecture.md`
//! (WP2.3): the layer table, the default-closed edge allowlist, the rule
//! catalogue and the comment ratchet are data here, so prose cannot silently
//! drift from code.
//!
//! # Measurement rules
//!
//! * Every scan is **production-only**: each file is truncated at its first
//!   `#[cfg(test)]` line, the same rule the §2 baseline used. A test-only
//!   import (`src/ui/table.rs:923` inside `#[cfg(test)]` at `:918`) can
//!   therefore never trip a layer rule.
//! * Comments and string bodies are masked before paths are read, so a doc
//!   comment or an error string that *names* `reqwest` is not an import.
//! * A production comment is one `//` comment (trailing or full-line) whose
//!   text does not start with `!` (`//!`), `/` (`///`), `reason:` or
//!   `SAFETY:`. This is the metric the §2 baseline reported as 359.
//! * Cross-layer edges are checked at module granularity: the first two path
//!   segments after `crate::` (`transmission::session`). Hard never-edges are
//!   checked at symbol granularity (`transmission::map`).
//!
//! # How to respond to a failure
//!
//! * `R-VIEW-NET` / `R-NET-TRANSPORT` / `R-PLATFORM-OS` / `R-SUBPROCESS-OS`:
//!   move the call behind the sanctioned layer. These rules have no allowlist
//!   escape; adding one would defeat the whole exercise.
//! * `R-PURE-LEAK` / `R-DISK-UP` / `R-TRANSPORT-VIEW`: invert the dependency
//!   or move the shared type into the layer both sides may name.
//! * `R-EDGE-UNLISTED`: a new cross-layer edge. Either remove it, or add an
//!   `AllowedEdge` with a one-line `why` **and** a `docs/DECISIONS.md` entry.
//! * `R-COMMENT-BUDGET`: delete or merge a comment. Lowering the constant is
//!   always allowed; raising it needs a `docs/DECISIONS.md` entry.

mod common;

use common::repo::{collect_dir, find_fragment, RepoFile, ROOT};
use std::fmt;
use std::path::Path;

// ---------------------------------------------------------------------------
// Layer table (source of truth for docs/architecture.md).
// ---------------------------------------------------------------------------

/// One layer of the shipping tree, keyed by top-level module name.
pub struct Layer {
    /// Layer name used in every failure message and in the docs.
    pub name: &'static str,
    /// Top-level `src/` modules that belong to this layer.
    pub modules: &'static [&'static str],
    /// One-line responsibility, quoted by `docs/architecture.md`.
    pub responsibility: &'static str,
}

/// Every top-level module under `src/` must be classified here. An
/// unclassified module fails [`the_guard_sees_the_real_tree`] instead of
/// silently escaping every layer rule.
pub const LAYERS: &[Layer] = &[
    Layer {
        name: "view",
        modules: &["ui", "state", "app", "route"],
        responsibility: "renders and routes; owns no socket, no disk handle and no subprocess",
    },
    Layer {
        name: "pure",
        modules: &["format", "domain"],
        responsibility: "deterministic data work: parsing, metainfo, file trees, formatting",
    },
    Layer {
        name: "transport",
        modules: &["transmission", "indexer"],
        responsibility: "the only network layer: RPC, HTTP indexers, poll cadence",
    },
    Layer {
        name: "disk",
        modules: &["persist"],
        responsibility: "the only disk layer: settings, secrets, certificates, log paths",
    },
    Layer {
        name: "os",
        modules: &["platform"],
        responsibility: "the only OS layer: dialogs, clipboard, tray, subprocesses, notifications",
    },
    Layer {
        name: "wrapper",
        modules: &["main", "lib", "runtime"],
        responsibility: "the process wrapper: entry point, module wiring, shared async runtime",
    },
];

/// Extern crates that only the transport layer may name.
pub const NETWORK_CRATES: &[&str] = &["reqwest"];

/// Extern crates that only the os layer (and the process wrapper, see
/// PLAN.md §2: "`src/main.rs` names platform crates, legitimately - it is the
/// process wrapper") may name.
pub const PLATFORM_CRATES: &[&str] = &[
    "rfd",
    "arboard",
    "notify_rust",
    "single_instance",
    "auto_launch",
    "open",
];

/// Extern crates that belong to the disk layer alone.
pub const DISK_CRATES: &[&str] = &["keyring", "directories"];

/// Extern crates the pure layer may not name (PLAN.md §4 WP2.1: "pure: no
/// reqwest, no tokio, no dioxus, no I/O").
pub const PURE_FORBIDDEN_CRATES: &[&str] =
    &["reqwest", "tokio", "dioxus", "keyring", "directories"];

/// `std` modules the pure layer may not name: I/O, process state and threads
/// make a module impure. `std::sync` and `std::collections` stay allowed.
pub const PURE_FORBIDDEN_STD: &[&str] = &["fs", "env", "process", "net", "io", "thread"];

/// Permission-slip phrases that may not appear in a production comment.
/// `temporar` covers the plan's `temporar(y|ily)`. Matching starts at an
/// identifier boundary (`probably` matches, `improbably` does not).
pub const SLIP_PHRASES: &[&str] = &[
    "for now",
    "temporar",
    "workaround",
    "hack",
    "should be fine",
    "in practice",
    "todo",
    "fixme",
    "xxx",
    "probably",
    "hopefully",
    "at some point",
];

// ---------------------------------------------------------------------------
// Rule ids and their machine-readable catalogue.
// ---------------------------------------------------------------------------

pub const R_ALLOW: &str = "R-ALLOW";
pub const R_EXPECT_REASON: &str = "R-EXPECT-REASON";
pub const R_COMMENT_SLIP: &str = "R-COMMENT-SLIP";
pub const R_COMMENT_BUDGET: &str = "R-COMMENT-BUDGET";
pub const R_COMMENT_BLOCK: &str = "R-COMMENT-BLOCK";
pub const R_IGNORE_REASON: &str = "R-IGNORE-REASON";
pub const R_VIEW_NET: &str = "R-VIEW-NET";
pub const R_NET_TRANSPORT: &str = "R-NET-TRANSPORT";
pub const R_PLATFORM_OS: &str = "R-PLATFORM-OS";
pub const R_SUBPROCESS_OS: &str = "R-SUBPROCESS-OS";
pub const R_DISK_UP: &str = "R-DISK-UP";
pub const R_TRANSPORT_VIEW: &str = "R-TRANSPORT-VIEW";
pub const R_PURE_LEAK: &str = "R-PURE-LEAK";
pub const R_EDGE_UNLISTED: &str = "R-EDGE-UNLISTED";
pub const R_LAYER_UNKNOWN: &str = "R-LAYER-UNKNOWN";

/// One gate rule, documented for `docs/architecture.md` and `docs/gates.md`.
pub struct Rule {
    /// Stable id printed in every failure message.
    pub id: &'static str,
    /// Gate it enforces (G4, G5 or G6 of the gate catalogue).
    pub gate: &'static str,
    /// What the rule forbids.
    pub rule: &'static str,
    /// The sanctioned alternative, repeated in failure messages.
    pub fix: &'static str,
}

/// Every rule id the checks below can emit. [`assert_clean`] refuses to report
/// an undocumented id, so a new check cannot exist without a catalogue entry.
pub const RULES: &[Rule] = &[
    Rule {
        id: R_ALLOW,
        gate: "G4",
        rule: "no `#[allow(...)]` anywhere under src/",
        fix: "fix the lint, or use `#[expect(lint, reason = \"...\")]` so the suppression is re-checked",
    },
    Rule {
        id: R_EXPECT_REASON,
        gate: "G4",
        rule: "every `#[expect(...)]` under src/ carries a non-empty `reason = \"...\"`",
        fix: "add `reason = \"why the lint is wrong here\"` to the attribute",
    },
    Rule {
        id: R_COMMENT_SLIP,
        gate: "G5",
        rule: "production comments contain no permission-slip phrase (for now, temporarily, workaround, hack, should be fine, in practice, TODO, FIXME, XXX, probably, hopefully, at some point)",
        fix: "say what the code does and why it stops there; a permission slip is not a reason",
    },
    Rule {
        id: R_COMMENT_BUDGET,
        gate: "G5",
        rule: "the number of production `//` comments stays at or below MAX_PRODUCTION_COMMENTS",
        fix: "delete or merge a comment; lowering the ratchet is always allowed, raising it needs a docs/DECISIONS.md entry",
    },
    Rule {
        id: R_COMMENT_BLOCK,
        gate: "G5",
        rule: "production comments are `//` lines, never slash-star blocks, so the phrase scan can see all of them",
        fix: "rewrite the block comment as `//` lines",
    },
    Rule {
        id: R_IGNORE_REASON,
        gate: "G5",
        rule: "every `#[ignore]` under src/ or tests/ carries a non-empty `= \"...\"` reason",
        fix: "add `#[ignore = \"what has to be true before this runs\"]`",
    },
    Rule {
        id: R_VIEW_NET,
        gate: "G6",
        rule: "the view may not name reqwest, tokio::sync, keyring, directories, a platform crate, std::process::Command, crate::transmission::{map, client, fetch} or crate::persist::secrets",
        fix: "use crate::transmission::types for view models, crate::transmission::session::CommandSender for commands, and the wrappers in crate::platform for the OS",
    },
    Rule {
        id: R_NET_TRANSPORT,
        gate: "G6",
        rule: "only the transport layer names reqwest",
        fix: "move the HTTP call into crate::transmission or crate::indexer",
    },
    Rule {
        id: R_PLATFORM_OS,
        gate: "G6",
        rule: "only the os layer (and the process wrapper) names a platform crate",
        fix: "call the wrapper in crate::platform instead of the platform crate directly",
    },
    Rule {
        id: R_SUBPROCESS_OS,
        gate: "G6",
        rule: "only the os layer spawns subprocesses (std::process::Command)",
        fix: "put the spawn behind the crate::platform modules",
    },
    Rule {
        id: R_DISK_UP,
        gate: "G6",
        rule: "the disk layer may not name the transport, view or os layers",
        fix: "take the value as a parameter, or publish it through crate::persist::settings",
    },
    Rule {
        id: R_TRANSPORT_VIEW,
        gate: "G6",
        rule: "the transport layer may not name the view layer",
        fix: "publish an event through crate::transmission::session and let the view subscribe",
    },
    Rule {
        id: R_PURE_LEAK,
        gate: "G6",
        rule: "the pure layer names nothing outside crate::domain and crate::format",
        fix: "move the shared type into crate::domain, or invert the dependency",
    },
    Rule {
        id: R_EDGE_UNLISTED,
        gate: "G6",
        rule: "a cross-layer edge must be listed in ALLOWED_EDGES with a justification",
        fix: "remove the edge, or add an AllowedEdge with a one-line why and a docs/DECISIONS.md entry",
    },
    Rule {
        id: R_LAYER_UNKNOWN,
        gate: "G6",
        rule: "every top-level src/ module is classified in LAYERS",
        fix: "add the module to LAYERS with its layer and responsibility",
    },
];

// ---------------------------------------------------------------------------
// Observed-edge allowlist: default closed.
// ---------------------------------------------------------------------------

/// One sanctioned cross-layer edge.
pub struct AllowedEdge {
    /// Layer the reference starts in.
    pub from: &'static str,
    /// Module path the reference targets, matched at a `::` boundary:
    /// `"platform"` covers `crate::platform::tray`, `"transmission::session"`
    /// covers `crate::transmission::session::CommandSender`.
    pub to: &'static str,
    /// Why the edge exists and cannot be removed.
    pub why: &'static str,
}

/// Every cross-layer edge the tree is allowed to have. A new edge fails
/// [`only_sanctioned_cross_layer_edges_exist`] until a human adds an entry
/// here with a justification, and an entry that no longer matches a real
/// production edge fails [`every_sanctioned_edge_is_still_observed`].
pub const ALLOWED_EDGES: &[AllowedEdge] = &[
    AllowedEdge {
        from: "view",
        to: "domain::magnet",
        why: "the add dialog parses a magnet link with the pure parser",
    },
    AllowedEdge {
        from: "view",
        to: "domain::metainfo",
        why: "the add dialog renders the metainfo view model",
    },
    AllowedEdge {
        from: "view",
        to: "domain::tree",
        why: "the Files tab renders the pure file tree",
    },
    AllowedEdge {
        from: "view",
        to: "format",
        why: "dates, sizes and speeds are formatted by the pure formatter",
    },
    AllowedEdge {
        from: "view",
        to: "indexer::catalog",
        why: "the add-indexer form lists the built-in presets",
    },
    AllowedEdge {
        from: "view",
        to: "indexer::session",
        why: "the indexer tab sends commands and subscribes to events",
    },
    AllowedEdge {
        from: "view",
        to: "indexer::types",
        why: "indexer view models and commands",
    },
    AllowedEdge {
        from: "view",
        to: "persist::settings",
        why: "the settings store is the sanctioned disk API",
    },
    AllowedEdge {
        from: "view",
        to: "platform",
        why: "the OS wrapper layer: dialogs, clipboard, tray, notifications",
    },
    AllowedEdge {
        from: "view",
        to: "transmission::session",
        why: "the UI sends commands and subscribes to events",
    },
    AllowedEdge {
        from: "view",
        to: "transmission::types",
        why: "view models only",
    },
    AllowedEdge {
        from: "transport",
        to: "domain::metainfo",
        why: "transport maps RPC documents onto the pure metainfo view",
    },
    AllowedEdge {
        from: "transport",
        to: "format",
        why: "transport formats dates and reads SpeedUnit from the pure formatter",
    },
    AllowedEdge {
        from: "transport",
        to: "persist::secrets",
        why: "the worker loads the profile secret from the keyring store",
    },
    AllowedEdge {
        from: "transport",
        to: "persist::settings",
        why: "the worker reads profiles, certificate directories and settings",
    },
    AllowedEdge {
        from: "transport",
        to: "platform::notify",
        why: "the worker raises the completion notification through the OS wrapper",
    },
    AllowedEdge {
        from: "transport",
        to: "runtime",
        why: "the workers spawn on the shared runtime and initialise the crypto provider once",
    },
    AllowedEdge {
        from: "disk",
        to: "format",
        why: "settings persist the speed unit and the row sizes owned by the pure formatter",
    },
    AllowedEdge {
        from: "os",
        to: "domain::magnet",
        why: "the platform layer parses a magnet with the pure parser before handing it over",
    },
    AllowedEdge {
        from: "os",
        to: "domain::metainfo",
        why: "the clipboard and torrent hand-off encode metainfo with the pure codec",
    },
    AllowedEdge {
        from: "os",
        to: "persist::settings",
        why: "the OS layer mirrors the persisted startup setting",
    },
    AllowedEdge {
        from: "os",
        to: "transmission::types",
        why: "TorrentSource is a plain data carrier the OS marshaller must build",
    },
    AllowedEdge {
        from: "wrapper",
        to: "app",
        why: "the process wrapper starts the app",
    },
    AllowedEdge {
        from: "wrapper",
        to: "indexer::session",
        why: "the wrapper starts the indexer worker",
    },
    AllowedEdge {
        from: "wrapper",
        to: "persist::log_dir",
        why: "the wrapper owns the log file location",
    },
    AllowedEdge {
        from: "wrapper",
        to: "persist::settings",
        why: "the wrapper loads settings and certificates before any UI exists",
    },
    AllowedEdge {
        from: "wrapper",
        to: "platform",
        why: "the wrapper parses startup arguments and magnet hand-offs through the OS layer",
    },
    AllowedEdge {
        from: "wrapper",
        to: "transmission::session",
        why: "the wrapper starts the transmission worker",
    },
    AllowedEdge {
        from: "wrapper",
        to: "ui::menu",
        why: "the wrapper builds the native menu from settings before any window exists",
    },
];

/// Ratchet: the measured number of production `//` comments. Lower it when a
/// comment is removed; raising it needs a `docs/DECISIONS.md` entry.
/// Measured 366 on 2026-11-19 against the tree merged with main's 131404c;
/// the ratchet sits at the measurement, so the only way it moves is down.
pub const MAX_PRODUCTION_COMMENTS: usize = 366;

/// The scanner must see at least this many comments, so a broken mask cannot
/// pass the phrase gate vacuously.
const MIN_SCANNED_COMMENTS: usize = 1000;

// ---------------------------------------------------------------------------
// Findings.
// ---------------------------------------------------------------------------

/// One rule violation, printed as `[rule] file:line: detail -> fix: ...`.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    rule: &'static str,
    location: String,
    detail: String,
    fix: &'static str,
}

impl Hit {
    fn new(
        rule: &'static str,
        location: &str,
        detail: impl Into<String>,
        fix: &'static str,
    ) -> Self {
        Self {
            rule,
            location: location.to_owned(),
            detail: detail.into(),
            fix,
        }
    }
}

impl fmt::Display for Hit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "[{}] {}: {} -> fix: {}",
            self.rule, self.location, self.detail, self.fix
        )
    }
}

/// Asserts no rule fired, listing every `file:line` with its rule id and the
/// sanctioned alternative. Also refuses an undocumented rule id.
fn assert_clean(what: &str, hits: &[Hit]) {
    for hit in hits {
        assert!(
            RULES.iter().any(|rule| rule.id == hit.rule),
            "undocumented rule id `{}` at {}: add it to RULES before emitting it",
            hit.rule,
            hit.location
        );
    }
    let listing = hits
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        hits.is_empty(),
        "{what}\n{} violation(s):\n{listing}",
        hits.len()
    );
}

/// Sorts and removes duplicate findings, so one bad line is reported once.
fn dedupe(mut hits: Vec<Hit>) -> Vec<Hit> {
    hits.sort();
    hits.dedup();
    hits
}

// ---------------------------------------------------------------------------
// Scanning: comments, strings and path references.
// ---------------------------------------------------------------------------

/// The production region: everything before the first `#[cfg(test)]` line.
fn production_region(text: &str) -> &str {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("#[cfg(test)]") {
            return &text[..offset];
        }
        offset += line.len();
    }
    text
}

/// Masked source: same byte length as the input, with every `//` comment and
/// every string body replaced by spaces (newlines are preserved).
struct Masked {
    code: String,
    /// `(1-based line, text after `//`)` for every comment.
    comments: Vec<(usize, String)>,
}

fn mask(text: &str) -> Masked {
    let bytes = text.as_bytes();
    let mut code = vec![b' '; bytes.len()];
    let mut comments = Vec::new();
    let mut line = 1usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\n' {
            code[index] = b'\n';
            line += 1;
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'/') {
            let start = index + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'\n' {
                end += 1;
            }
            comments.push((
                line,
                String::from_utf8_lossy(&bytes[start..end]).into_owned(),
            ));
            index = end;
            continue;
        }
        if let Some(end) = raw_string_end(bytes, index) {
            blank_span(bytes, &mut code, &mut line, index, end);
            index = end;
            continue;
        }
        if byte == b'"' {
            let mut end = index + 1;
            while end < bytes.len() {
                if bytes[end] == b'\\' {
                    end += 2;
                    continue;
                }
                if bytes[end] == b'"' {
                    end += 1;
                    break;
                }
                end += 1;
            }
            let end = end.min(bytes.len());
            blank_span(bytes, &mut code, &mut line, index, end);
            index = end;
            continue;
        }
        if byte == b'\'' {
            if let Some(end) = char_literal_end(bytes, index) {
                blank_span(bytes, &mut code, &mut line, index, end);
                index = end;
                continue;
            }
        }
        code[index] = byte;
        index += 1;
    }
    Masked {
        code: String::from_utf8(code).unwrap_or_default(),
        comments,
    }
}

/// Blanks `from..to`, preserving newlines and counting them.
fn blank_span(bytes: &[u8], code: &mut [u8], line: &mut usize, from: usize, to: usize) {
    for index in from..to.min(bytes.len()) {
        if bytes[index] == b'\n' {
            code[index] = b'\n';
            *line += 1;
        }
    }
}

/// `Some(end)` when `start` begins a raw string (`r"..."`, `r#"..."#`,
/// `br#"..."#`), where `end` is the index just past the closing literal.
fn raw_string_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start;
    if bytes.get(index) == Some(&b'b') {
        index += 1;
    }
    if bytes.get(index) != Some(&b'r') {
        return None;
    }
    index += 1;
    let mut hashes = 0usize;
    while bytes.get(index) == Some(&b'#') {
        hashes += 1;
        index += 1;
    }
    if bytes.get(index) != Some(&b'"') {
        return None;
    }
    index += 1;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let mut closing = 0usize;
            let mut probe = index + 1;
            while closing < hashes && bytes.get(probe) == Some(&b'#') {
                closing += 1;
                probe += 1;
            }
            if closing == hashes {
                return Some(probe);
            }
        }
        index += 1;
    }
    None
}

/// `Some(end)` when `start` begins a char literal (`'a'`, `'\n'`, `'\''`).
/// A lifetime (`'a`) returns `None` so it is scanned as ordinary code.
fn char_literal_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start + 1;
    if bytes.get(index) == Some(&b'\\') {
        index += 2;
        while bytes.get(index).is_some_and(|byte| *byte != b'\'') {
            index += 1;
        }
        return bytes.get(index).map(|_| index + 1);
    }
    index += 1;
    if bytes.get(index) == Some(&b'\'') {
        return Some(index + 1);
    }
    None
}

/// Reads every `a::b::c` path in masked code.
fn path_segments(code: &str) -> Vec<Vec<String>> {
    let bytes = code.as_bytes();
    let mut paths = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if is_ident_start(bytes[index]) {
            let (segments, next) = read_path(bytes, index);
            paths.push(segments);
            index = next;
        } else {
            index += 1;
        }
    }
    paths
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn read_path(bytes: &[u8], start: usize) -> (Vec<String>, usize) {
    let mut segments = Vec::new();
    let mut index = start;
    loop {
        let mut end = index;
        while end < bytes.len() && is_ident_continue(bytes[end]) {
            end += 1;
        }
        segments.push(String::from_utf8_lossy(&bytes[index..end]).into_owned());
        index = end;
        let mut probe = index;
        while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
            probe += 1;
        }
        if bytes.get(probe) == Some(&b':') && bytes.get(probe + 1) == Some(&b':') {
            let mut next = probe + 2;
            while bytes.get(next).is_some_and(u8::is_ascii_whitespace) {
                next += 1;
            }
            if bytes.get(next).is_some_and(|byte| is_ident_start(*byte)) {
                index = next;
                continue;
            }
        }
        return (segments, index);
    }
}

// ---------------------------------------------------------------------------
// Layer classification.
// ---------------------------------------------------------------------------

fn module_of(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("src/")?;
    let first = rest.split('/').next()?;
    Some(first.strip_suffix(".rs").unwrap_or(first))
}

fn layer_of_module(module: &str) -> Option<&'static str> {
    LAYERS
        .iter()
        .find(|layer| layer.modules.contains(&module))
        .map(|layer| layer.name)
}

fn layer_of(path: &str) -> Option<&'static str> {
    module_of(path).and_then(layer_of_module)
}

// ---------------------------------------------------------------------------
// G6: hard never-edges.
// ---------------------------------------------------------------------------

fn production_files() -> Vec<RepoFile> {
    collect_dir(&Path::new(ROOT).join("src"), &["rs"])
}

fn test_files() -> Vec<RepoFile> {
    collect_dir(&Path::new(ROOT).join("tests"), &["rs"])
}

fn reference_hits(layer: &str, path: &str, line: usize, segments: &[String]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let first = segments[0].as_str();
    let named = segments.join("::");
    let location = format!("{path}:{line}");
    // A bare identifier is a name, not a path: `open` as a field is not the
    // `open` crate, and only `open::...` (or a `use`) can be the crate.
    let qualified = segments.len() >= 2;

    if qualified && NETWORK_CRATES.contains(&first) {
        if layer == "view" {
            hits.push(Hit::new(
                R_VIEW_NET,
                &location,
                format!("the view names `{named}`, the network layer's crate"),
                "send the work through crate::transmission::session::CommandSender",
            ));
        } else if layer != "transport" {
            hits.push(Hit::new(
                R_NET_TRANSPORT,
                &location,
                format!("`{first}` may only be named by the transport layer, not by `{layer}`"),
                "move the HTTP call into crate::transmission or crate::indexer",
            ));
        }
    }
    if qualified && PLATFORM_CRATES.contains(&first) {
        if layer == "view" {
            hits.push(Hit::new(
                R_VIEW_NET,
                &location,
                format!("the view names `{named}`, a platform crate"),
                "call the wrapper in crate::platform",
            ));
        } else if layer != "os" && layer != "wrapper" {
            hits.push(Hit::new(
                R_PLATFORM_OS,
                &location,
                format!("`{first}` may only be named by the os layer, not by `{layer}`"),
                "call the wrapper in crate::platform",
            ));
        }
    }
    if qualified && DISK_CRATES.contains(&first) && layer == "view" {
        hits.push(Hit::new(
            R_VIEW_NET,
            &location,
            format!("the view names `{named}`, a disk-layer crate"),
            "go through crate::persist::settings or crate::persist::secrets",
        ));
    }
    if qualified && first == "tokio" && segments[1] == "sync" && layer == "view" {
        hits.push(Hit::new(
            R_VIEW_NET,
            &location,
            "the view names `tokio::sync`, an async primitive",
            "use crate::transmission::session::CommandSender",
        ));
    }
    if layer == "pure" && qualified {
        if PURE_FORBIDDEN_CRATES.contains(&first) {
            hits.push(Hit::new(
                R_PURE_LEAK,
                &location,
                format!("the pure layer names `{named}`, an impure crate"),
                "keep the module deterministic; move the I/O into transport, disk or platform",
            ));
        }
        if first == "std" && PURE_FORBIDDEN_STD.contains(&segments[1].as_str()) {
            hits.push(Hit::new(
                R_PURE_LEAK,
                &location,
                format!("the pure layer names `{named}`, which touches the outside world"),
                "keep the pure layer deterministic; pass the data in and return the result",
            ));
        }
    }
    if first == "std" && segments.len() >= 3 && segments[1] == "process" && segments[2] == "Command"
    {
        if layer != "os" {
            hits.push(Hit::new(
                R_SUBPROCESS_OS,
                &location,
                format!("`{named}` spawns a subprocess outside the os layer"),
                "put the spawn behind the crate::platform modules",
            ));
        }
        return hits;
    }
    if (first == "crate" || first == "rustmission") && segments.len() >= 2 {
        hits.extend(crate_path_hits(layer, &location, &segments[1..]));
    }
    hits
}

/// Rules that apply to a crate-internal path such as `crate::persist::secrets`
/// (the path after `crate::`).
fn crate_path_hits(layer: &str, location: &str, target: &[String]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let top = target[0].as_str();
    let named = format!("crate::{}", target.join("::"));
    let Some(target_layer) = layer_of_module(top) else {
        hits.push(Hit::new(
            R_LAYER_UNKNOWN,
            location,
            format!("`{named}` names `src/{top}`, which LAYERS does not classify"),
            "classify the module in LAYERS before using it",
        ));
        return hits;
    };

    if layer == "pure" && target_layer != "pure" {
        hits.push(Hit::new(
            R_PURE_LEAK,
            location,
            format!("the pure layer names `{named}` ({target_layer})"),
            "move the shared type into crate::domain, or invert the dependency",
        ));
    }
    if layer == "disk" && matches!(target_layer, "transport" | "view" | "os") {
        hits.push(Hit::new(
            R_DISK_UP,
            location,
            format!("the disk layer names `{named}` ({target_layer})"),
            "take the value as a parameter, or publish it through crate::persist::settings",
        ));
    }
    if layer == "transport" && target_layer == "view" {
        hits.push(Hit::new(
            R_TRANSPORT_VIEW,
            location,
            format!("the transport layer names `{named}`"),
            "publish an event through crate::transmission::session and let the view subscribe",
        ));
    }
    if layer == "view" {
        if top == "transmission" && target.len() >= 2 {
            let module = target[1].as_str();
            if matches!(module, "map" | "client" | "fetch") {
                hits.push(Hit::new(
                    R_VIEW_NET,
                    location,
                    format!("the view names `{named}`"),
                    "use crate::transmission::types for view models and crate::transmission::session::CommandSender for commands",
                ));
            }
        }
        if top == "persist" && target.len() >= 2 && target[1] == "secrets" {
            hits.push(Hit::new(
                R_VIEW_NET,
                location,
                format!("the view names `{named}`"),
                "keep the secret in crate::persist::secrets and pass only the profile",
            ));
        }
    }
    hits
}

fn never_edge_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for file in files {
        let Some(layer) = layer_of(&file.path) else {
            continue;
        };
        let masked = mask(production_region(&file.text));
        for (number, text) in masked.code.lines().enumerate() {
            if text.trim().is_empty() {
                continue;
            }
            for segments in path_segments(text) {
                hits.extend(reference_hits(layer, &file.path, number + 1, &segments));
            }
        }
    }
    dedupe(hits)
}

// ---------------------------------------------------------------------------
// G6: default-closed observed-edge ratchet.
// ---------------------------------------------------------------------------

/// The allowlist key for a crate-internal path: the first two segments after
/// `crate::` (one when the path names a module directly).
fn edge_target(from_layer: &str, segments: &[String]) -> Option<String> {
    if segments.len() < 2 {
        return None;
    }
    let first = segments[0].as_str();
    if first != "crate" && first != "rustmission" {
        return None;
    }
    let target = &segments[1..];
    let target_layer = layer_of_module(&target[0])?;
    if target_layer == from_layer {
        return None;
    }
    let mut key = target[0].clone();
    if target.len() > 1 {
        key.push_str("::");
        key.push_str(&target[1]);
    }
    Some(key)
}

fn edge_allowed(from: &str, target: &str) -> bool {
    ALLOWED_EDGES.iter().any(|edge| {
        edge.from == from && (target == edge.to || target.starts_with(&format!("{}::", edge.to)))
    })
}

/// Every cross-layer edge in the tree as `(from layer, target key)`.
fn observed_edges(files: &[RepoFile]) -> Vec<(String, String)> {
    let mut edges = Vec::new();
    for file in files {
        let Some(layer) = layer_of(&file.path) else {
            continue;
        };
        let masked = mask(production_region(&file.text));
        for text in masked.code.lines() {
            if text.trim().is_empty() {
                continue;
            }
            for segments in path_segments(text) {
                if let Some(target) = edge_target(layer, &segments) {
                    edges.push((layer.to_owned(), target));
                }
            }
        }
    }
    edges.sort();
    edges.dedup();
    edges
}

fn unlisted_edge_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for file in files {
        let Some(layer) = layer_of(&file.path) else {
            continue;
        };
        let masked = mask(production_region(&file.text));
        for (number, text) in masked.code.lines().enumerate() {
            if text.trim().is_empty() {
                continue;
            }
            for segments in path_segments(text) {
                let Some(target) = edge_target(layer, &segments) else {
                    continue;
                };
                if !reference_hits(layer, &file.path, number + 1, &segments).is_empty() {
                    // A hard never-edge is already reported by
                    // `layer_never_edges_hold`; reporting it twice would only
                    // double the noise on one defect.
                    continue;
                }
                if !edge_allowed(layer, &target) {
                    hits.push(Hit::new(
                        R_EDGE_UNLISTED,
                        &format!("{}:{}", file.path, number + 1),
                        format!("`{layer}` names `crate::{target}` and ALLOWED_EDGES does not sanction that edge"),
                        "remove the edge, or add an AllowedEdge with a one-line why and a docs/DECISIONS.md entry",
                    ));
                }
            }
        }
    }
    dedupe(hits)
}

// ---------------------------------------------------------------------------
// G4: attribute policy.
// ---------------------------------------------------------------------------

fn allow_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for file in files {
        let masked = mask(&file.text);
        for (number, text) in masked.code.lines().enumerate() {
            for marker in ["#[allow(", "#![allow("] {
                if text.contains(marker) {
                    hits.push(Hit::new(
                        R_ALLOW,
                        &format!("{}:{}", file.path, number + 1),
                        format!("`{marker}...)` suppresses a lint"),
                        "fix the lint, or use `#[expect(lint, reason = \"...\")]` so the suppression is re-checked",
                    ));
                }
            }
        }
    }
    dedupe(hits)
}

/// `Some(value)` when the attribute text carries a non-empty
/// `reason = "..."`.
fn reason_literal(attribute: &str) -> Option<String> {
    let bytes = attribute.as_bytes();
    let mut index = 0usize;
    while index + 6 <= bytes.len() {
        if &bytes[index..index + 6] == b"reason" {
            let before_ok = index == 0
                || (!bytes[index - 1].is_ascii_alphanumeric() && bytes[index - 1] != b'_');
            if before_ok {
                let mut probe = index + 6;
                while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
                    probe += 1;
                }
                if bytes.get(probe) == Some(&b'=') {
                    probe += 1;
                    while bytes.get(probe).is_some_and(u8::is_ascii_whitespace) {
                        probe += 1;
                    }
                    if bytes.get(probe) == Some(&b'"') {
                        let start = probe + 1;
                        let mut end = start;
                        while end < bytes.len() {
                            if bytes[end] == b'\\' {
                                end += 2;
                                continue;
                            }
                            if bytes[end] == b'"' {
                                break;
                            }
                            end += 1;
                        }
                        let value = String::from_utf8_lossy(&bytes[start..end.min(bytes.len())])
                            .into_owned();
                        return if value.trim().is_empty() {
                            None
                        } else {
                            Some(value)
                        };
                    }
                }
            }
        }
        index += 1;
    }
    None
}

/// Index of the `)` matching the `(` at `open`, on masked text.
fn matching_paren(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

fn expect_reason_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let marker = "#[expect(";
    for file in files {
        let masked = mask(&file.text);
        let mut from = 0usize;
        while let Some(offset) = masked.code[from..].find(marker) {
            let start = from + offset;
            let open = start + marker.len() - 1;
            let Some(close) = matching_paren(&masked.code, open) else {
                break;
            };
            let original = &file.text[start..=close];
            let line = 1 + masked.code[..start].matches('\n').count();
            if reason_literal(original).is_none() {
                hits.push(Hit::new(
                    R_EXPECT_REASON,
                    &format!("{}:{line}", file.path),
                    "`#[expect(...)]` has no non-empty `reason = \"...\"`",
                    "add `reason = \"why the lint is wrong here\"` to the attribute",
                ));
            }
            from = close + 1;
        }
    }
    dedupe(hits)
}

fn ignore_reason_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let marker = "#[ignore";
    for file in files {
        let masked = mask(&file.text);
        let mut from = 0usize;
        while let Some(offset) = masked.code[from..].find(marker) {
            let start = from + offset;
            let Some(close_offset) = masked.code[start..].find(']') else {
                break;
            };
            let close = start + close_offset;
            let original = &file.text[start..=close];
            let line = 1 + masked.code[..start].matches('\n').count();
            if !ignore_has_reason(original) {
                hits.push(Hit::new(
                    R_IGNORE_REASON,
                    &format!("{}:{line}", file.path),
                    "`#[ignore]` has no non-empty `= \"...\"` reason",
                    "add `#[ignore = \"what has to be true before this runs\"]`",
                ));
            }
            from = close + 1;
        }
    }
    dedupe(hits)
}

fn ignore_has_reason(attribute: &str) -> bool {
    let Some(rest) = attribute.strip_prefix("#[ignore") else {
        return false;
    };
    let Some(rest) = rest.trim_start().strip_prefix('=') else {
        return false;
    };
    let Some(rest) = rest.trim_start().strip_prefix('"') else {
        return false;
    };
    match rest.find('"') {
        Some(end) => !rest[..end].trim().is_empty(),
        None => false,
    }
}

// ---------------------------------------------------------------------------
// G5: comment policy.
// ---------------------------------------------------------------------------

fn counted_comment(text: &str) -> bool {
    let text = text.trim_start();
    !(text.starts_with('!')
        || text.starts_with('/')
        || text.starts_with("reason:")
        || text.starts_with("SAFETY:"))
}

/// `(file, counted production comments)` per file that has any.
fn comment_counts(files: &[RepoFile]) -> Vec<(String, usize)> {
    let mut counts = Vec::new();
    for file in files {
        let total = mask(production_region(&file.text))
            .comments
            .iter()
            .filter(|(_, text)| counted_comment(text))
            .count();
        if total > 0 {
            counts.push((file.path.clone(), total));
        }
    }
    counts.sort();
    counts
}

/// Number of production comments the scan can see, so the phrase gate cannot
/// pass vacuously when the mask breaks.
fn scanned_comments(files: &[RepoFile]) -> usize {
    files
        .iter()
        .map(|file| mask(production_region(&file.text)).comments.len())
        .sum()
}

fn comment_phrase_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for file in files {
        let masked = mask(production_region(&file.text));
        for (number, text) in &masked.comments {
            let lower = text.to_ascii_lowercase();
            if let Some(phrase) = SLIP_PHRASES
                .iter()
                .copied()
                .find(|phrase| find_fragment(&lower, phrase).is_some())
            {
                hits.push(Hit::new(
                    R_COMMENT_SLIP,
                    &format!("{}:{number}", file.path),
                    format!("comment says `{}` (matched `{phrase}`)", text.trim()),
                    "say what the code does and why it stops there; a permission slip is not a reason",
                ));
            }
        }
    }
    dedupe(hits)
}

/// The two characters that open a block comment, built with `concat!` so this
/// file never contains one itself (the scope guard walks for that sequence).
const BLOCK_OPEN: &str = concat!("/", "*");

fn block_comment_hits(files: &[RepoFile]) -> Vec<Hit> {
    let mut hits = Vec::new();
    for file in files {
        let masked = mask(production_region(&file.text));
        for (number, text) in masked.code.lines().enumerate() {
            if text.contains(BLOCK_OPEN) {
                hits.push(Hit::new(
                    R_COMMENT_BLOCK,
                    &format!("{}:{}", file.path, number + 1),
                    "a slash-star block comment hides its text from the phrase scan",
                    "rewrite the block comment as `//` lines",
                ));
            }
        }
    }
    dedupe(hits)
}

// ---------------------------------------------------------------------------
// Tests: the gates themselves.
// ---------------------------------------------------------------------------

#[test]
fn the_guard_sees_the_real_tree() {
    let files = production_files();
    assert!(
        files.len() > 40,
        "{}: the walk collected {} src files, so every layer rule below would pass vacuously",
        R_LAYER_UNKNOWN,
        files.len()
    );
    let unclassified = files
        .iter()
        .filter(|file| layer_of(&file.path).is_none())
        .map(|file| file.path.clone())
        .collect::<Vec<_>>();
    assert!(
        unclassified.is_empty(),
        "[{R_LAYER_UNKNOWN}] unclassified top-level module(s) {unclassified:?} -> fix: add each module to LAYERS with its layer and responsibility"
    );
    for layer in LAYERS {
        assert!(
            files
                .iter()
                .any(|file| layer_of(&file.path) == Some(layer.name)),
            "{}: layer `{}` owns no file; a typo in LAYERS would make its rules vacuous",
            R_LAYER_UNKNOWN,
            layer.name
        );
    }
    let tests = test_files();
    assert!(
        !tests.is_empty(),
        "{R_IGNORE_REASON}: the tests/ walk collected no files"
    );
}

#[test]
fn no_allow_attributes_in_src() {
    assert_clean(
        "G4: no `#[allow(...)]` anywhere under src/",
        &allow_hits(&production_files()),
    );
}

#[test]
fn every_expect_carries_a_reason() {
    assert_clean(
        "G4: every `#[expect(...)]` under src/ carries a non-empty reason",
        &expect_reason_hits(&production_files()),
    );
    let synthetic = synthetic(
        "src/ui/scratch.rs",
        "#[expect(clippy::too_many_arguments)]\nfn row_element() {}\n",
    );
    let hits = expect_reason_hits(&synthetic);
    assert_eq!(
        hits.len(),
        1,
        "a `#[expect]` without `reason` must be flagged, got {hits:?}"
    );
    assert_eq!(hits[0].rule, R_EXPECT_REASON);
    assert_eq!(hits[0].location, "src/ui/scratch.rs:1");
}

#[test]
fn permission_slip_phrases_are_absent() {
    let files = production_files();
    let scanned = scanned_comments(&files);
    assert!(
        scanned >= MIN_SCANNED_COMMENTS,
        "{}: the phrase scan saw only {scanned} comments; a mask that hides comments must not pass",
        R_COMMENT_SLIP
    );
    assert_clean(
        "G5: production comments contain no permission-slip phrase",
        &comment_phrase_hits(&files),
    );
    assert_clean(
        "G5: production comments are `//` lines, not slash-star blocks",
        &block_comment_hits(&files),
    );
}

#[test]
fn production_comment_count_stays_within_ratchet() {
    let counts = comment_counts(&production_files());
    let total: usize = counts.iter().map(|(_, count)| count).sum();
    assert!(
        total >= 300,
        "{}: the scan found {total} production comments; a mask that hides comments must not pass",
        R_COMMENT_BUDGET
    );
    let largest = counts
        .iter()
        .rev()
        .take(6)
        .map(|(path, count)| format!("{count:3} {path}"))
        .collect::<Vec<_>>()
        .join(", ");
    assert!(
        total <= MAX_PRODUCTION_COMMENTS,
        "[{R_COMMENT_BUDGET}] measured {total} production comments, ratchet is {MAX_PRODUCTION_COMMENTS} (over by {}) -> fix: delete or merge a comment; largest files: {largest}",
        total.saturating_sub(MAX_PRODUCTION_COMMENTS)
    );
}

#[test]
fn ignored_tests_carry_a_reason() {
    let mut files = production_files();
    files.extend(test_files());
    assert_clean(
        "G5: every `#[ignore]` carries a non-empty reason",
        &ignore_reason_hits(&files),
    );
    let synthetic = synthetic("tests/scratch.rs", "#[ignore]\nfn slow() {}\n");
    let hits = ignore_reason_hits(&synthetic);
    assert_eq!(
        hits.len(),
        1,
        "a bare `#[ignore]` must be flagged, got {hits:?}"
    );
    assert_eq!(hits[0].rule, R_IGNORE_REASON);
}

#[test]
fn layer_never_edges_hold() {
    assert_clean(
        "G6: hard layer never-edges (view network/os/secrets, transport/view, disk upward, pure leaks)",
        &never_edge_hits(&production_files()),
    );
}

#[test]
fn only_sanctioned_cross_layer_edges_exist() {
    assert_clean(
        "G6: every cross-layer edge is listed in ALLOWED_EDGES",
        &unlisted_edge_hits(&production_files()),
    );
}

#[test]
fn every_sanctioned_edge_is_still_observed() {
    let observed = observed_edges(&production_files());
    for edge in ALLOWED_EDGES {
        let present = observed.iter().any(|(from, target)| {
            from == edge.from && edge_allowed(edge.from, target) && {
                target == edge.to || target.starts_with(&format!("{}::", edge.to))
            }
        });
        assert!(
            present,
            "{}: ALLOWED_EDGES sanctions `{} -> {}` but no production file has that edge -> fix: delete the stale entry",
            R_EDGE_UNLISTED, edge.from, edge.to
        );
    }
    let mut pairs = ALLOWED_EDGES
        .iter()
        .map(|edge| (edge.from, edge.to))
        .collect::<Vec<_>>();
    pairs.sort();
    pairs.dedup();
    assert_eq!(
        pairs.len(),
        ALLOWED_EDGES.len(),
        "ALLOWED_EDGES has a duplicate (from, to) pair"
    );
}

// ---------------------------------------------------------------------------
// Negative self-tests: the flagging functions are exercised on in-memory
// content, so a checker that silently stopped matching cannot pass.
// ---------------------------------------------------------------------------

fn synthetic(path: &str, text: &str) -> Vec<RepoFile> {
    vec![RepoFile {
        path: path.to_owned(),
        text: text.to_owned(),
    }]
}

#[test]
fn a_network_import_in_the_view_is_flagged() {
    let files = synthetic("src/ui/scratch.rs", "use reqwest::Client;\n");
    let hits = never_edge_hits(&files);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    let printed = hits[0].to_string();
    assert_eq!(hits[0].rule, R_VIEW_NET);
    assert!(printed.contains("src/ui/scratch.rs:1"), "{printed}");
    assert!(
        printed.contains("crate::transmission::session::CommandSender"),
        "the message must name the sanctioned alternative: {printed}"
    );
}

#[test]
fn an_unlisted_edge_is_flagged() {
    let files = synthetic(
        "src/ui/scratch.rs",
        "fn label() -> &'static str {\n    crate::runtime::shared()\n}\n",
    );
    assert!(
        never_edge_hits(&files).is_empty(),
        "a view -> wrapper edge is not a hard never-edge; this test isolates the ratchet"
    );
    let hits = unlisted_edge_hits(&files);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_EDGE_UNLISTED);
    assert_eq!(hits[0].location, "src/ui/scratch.rs:2");
    assert!(hits[0].to_string().contains("ALLOWED_EDGES"), "{hits:?}");
}

#[test]
fn a_permission_slip_comment_is_flagged() {
    let files = synthetic("src/state.rs", "// TODO fix later\nfn later() {}\n");
    let hits = comment_phrase_hits(&files);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_COMMENT_SLIP);
    assert_eq!(hits[0].location, "src/state.rs:1");
}

#[test]
fn an_allow_attribute_is_flagged() {
    let files = synthetic(
        "src/ui/table.rs",
        "#[allow(clippy::too_many_arguments)]\nfn row_element() {}\n",
    );
    let hits = allow_hits(&files);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_ALLOW);
    assert_eq!(hits[0].location, "src/ui/table.rs:1");
}

/// The two shapes the tree is currently red on, in memory: the pure layer
/// re-exporting a disk type, and the view naming `crate::transmission::map`.
/// These prove the rules that report them actually fire on their exact
/// content, without editing `src/`.
#[test]
fn the_rules_flag_the_pure_leak_and_the_view_map_shape() {
    let pure = synthetic(
        "src/format.rs",
        "pub use crate::persist::settings::SpeedUnit;\n",
    );
    let hits = never_edge_hits(&pure);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_PURE_LEAK);
    assert_eq!(hits[0].location, "src/format.rs:1");

    let impure = synthetic(
        "src/domain/tree.rs",
        "fn spawn() {\n    tokio::spawn(async {});\n}\n",
    );
    let hits = never_edge_hits(&impure);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_PURE_LEAK);

    let view = synthetic(
        "src/state.rs",
        "fn message() -> String {\n    crate::transmission::map::MISSING_TORRENT_ID.to_string()\n}\n",
    );
    let hits = never_edge_hits(&view);
    assert_eq!(hits.len(), 1, "expected one finding, got {hits:?}");
    assert_eq!(hits[0].rule, R_VIEW_NET);
    assert_eq!(hits[0].location, "src/state.rs:2");
}
