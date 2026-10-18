//! Repository-wide scope guards for the shipping tree (T097, FR-138 - FR-142).
//!
//! These tests walk the tree that actually ships and assert the product
//! exclusions hold:
//!
//! - no client/server-type picker and no rival daemon client (FR-139),
//! - no built-in torrent engine (FR-140),
//! - no mock or dormant client-plugin abstraction (FR-139, FR-142),
//! - no rename-on-add, skip-hash-check, first/last-piece priority, or
//!   alternative-speed surface (FR-141),
//! - no bundled browser engine, Node runtime, or separate renderer process
//!   (FR-138).
//!
//! # What is walked
//!
//! `src/`, `tests/`, `assets/`, `Cargo.toml`, `Dioxus.toml`, and
//! `.github/workflows/`, from `CARGO_MANIFEST_DIR`. `docs/`, `specs/`,
//! `target/`, and `Cargo.lock` are deliberately excluded: the design record is
//! allowed to name excluded features, and the lockfile names the whole
//! transitive dependency graph.
//!
//! # Matching rules
//!
//! Matches are case-insensitive and must start at an identifier boundary (the
//! byte before is not an ASCII letter or digit), so `get_client_type` and
//! `aria2c` are found while `output` never matches `utp`. There is no trailing
//! constraint: `peer_ids` still counts as `peer_id`.
//!
//! Rust `//` comments (including `///` and `//!`) and TOML/YAML `#` comments
//! are stripped before matching, because a comment may legitimately *name* an
//! excluded feature to say it is absent - `src/ui/modals/add.rs` does exactly
//! that. An identifier or string literal that mentions one still fails.
//! `guard_can_see_every_comment` fails if a slash-star block comment ever
//! appears, since these checks deliberately do not see inside one.
//!
//! # Scoping choices, and the false positives they avoid
//!
//! - The feature checks read `src/` and the manifests; `tests/` is walked only
//!   by the positive control and the comment guard. Tests legitimately write
//!   the forbidden names: `tests/add_parse.rs` feeds `skip-hash-check` to the
//!   add-request builder to prove it is dropped, and `tests/rpc_client.rs`
//!   runs a wiremock server standing in for the daemon. This guard file itself
//!   contains every forbidden token as data, so a content check over `tests/`
//!   would self-flag.
//! - `"Peers From DHT"` and `fromDht` in `src/transmission/map.rs` are
//!   documented Transmission RPC fields and remain allowed; the engine check
//!   looks for `dht_` identifiers, never bare `dht`.
//! - `src/ui/torrents.rs`, `src/ui/menu.rs`, and `src/state.rs` use the Alt
//!   keyboard modifier (`modifiers.alt()`, `"Cmd+Alt+O"`); the checks look for
//!   `alt_speed` / `alt-speed`, never bare `alt`.
//! - The word "client" is everywhere in `src/` and means the Transmission RPC
//!   client, which is the one allowed client; only picker-shaped names such as
//!   `client_type` are forbidden.

use std::fs;
use std::path::{Path, PathBuf};

/// Crate root, captured at compile time so the walk never depends on the
/// process's current directory.
const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// One walked file: path relative to the crate root, and its text.
struct RepoFile {
    path: String,
    text: String,
}

/// The walked groups the guard cares about.
struct Tree {
    src: Vec<RepoFile>,
    tests: Vec<RepoFile>,
    assets: Vec<RepoFile>,
    manifests: Vec<RepoFile>,
    workflows: Vec<RepoFile>,
}

/// Walks the shipping tree and asserts every group is non-empty, so no check
/// below can pass vacuously when a path moves.
fn walk_tree() -> Tree {
    let root = Path::new(ROOT);
    let tree = Tree {
        src: collect_dir(&root.join("src"), &["rs"]),
        tests: collect_dir(&root.join("tests"), &["rs"]),
        assets: collect_dir(&root.join("assets"), &["css", "svg"]),
        manifests: ["Cargo.toml", "Dioxus.toml"]
            .iter()
            .map(|name| read_file(&root.join(name)))
            .collect(),
        workflows: collect_dir(&root.join(".github/workflows"), &["yml", "yaml"]),
    };
    for (label, files) in [
        ("src/", &tree.src),
        ("tests/", &tree.tests),
        ("assets/", &tree.assets),
        ("Cargo.toml + Dioxus.toml", &tree.manifests),
        (".github/workflows/", &tree.workflows),
    ] {
        assert!(
            !files.is_empty(),
            "the walk collected no files under {label}; the scope guard must never run vacuously"
        );
    }
    tree
}

/// Recursively collects files with one of `extensions`, sorted for
/// deterministic failure output. Missing or unreadable paths panic.
fn collect_dir(dir: &Path, extensions: &[&str]) -> Vec<RepoFile> {
    let entries = fs::read_dir(dir).unwrap_or_else(|error| {
        panic!(
            "cannot walk {} ({error}); scope checks would pass vacuously",
            dir.display()
        )
    });
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.expect("a readable directory entry").path())
        .collect();
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            files.extend(collect_dir(&path, extensions));
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extensions.contains(&extension))
        {
            files.push(read_file(&path));
        }
    }
    files
}

/// Reads one file, panicking with its path when it cannot be read.
fn read_file(path: &Path) -> RepoFile {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read {} ({error})", path.display()));
    RepoFile {
        path: path
            .strip_prefix(ROOT)
            .unwrap_or(path)
            .display()
            .to_string(),
        text,
    }
}

/// Code lines of `text` as `(1-based line number, comment-free code)`.
fn code_lines(text: &str, strip: fn(&str) -> &str) -> Vec<(usize, &str)> {
    text.lines()
        .enumerate()
        .map(|(index, line)| (index + 1, strip(line)))
        .filter(|(_, code)| !code.trim().is_empty())
        .collect()
}

/// Strips a `//` line comment, respecting double-quoted string literals so
/// `"https://..."` is not cut in half.
fn strip_slash_comment(line: &str) -> &str {
    line_without_comment(line, |bytes, index| {
        bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'/')
    })
}

/// Strips a `#` line comment, respecting double-quoted strings (`"a#b"`).
fn strip_hash_comment(line: &str) -> &str {
    line_without_comment(line, |bytes, index| bytes[index] == b'#')
}

/// The part of `line` before a comment starts, using `starts_comment` to
/// recognize the marker at a byte index.
fn line_without_comment(line: &str, starts_comment: fn(&[u8], usize) -> bool) -> &str {
    let bytes = line.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if starts_comment(bytes, index) {
            return &line[..index];
        }
        index += 1;
    }
    line
}

/// Case-insensitive fragment search in an already-lowercased `haystack`.
///
/// The needle must start at an identifier boundary: the start of the text or
/// a preceding byte that is not an ASCII letter or digit. No trailing
/// constraint is applied on purpose - `choked` and `peer_ids` still count as
/// `choke` and `peer_id`, while `output` does not match `utp`.
fn find_fragment(haystack_lower: &str, needle_lower: &str) -> Option<usize> {
    let bytes = haystack_lower.as_bytes();
    let mut from = 0;
    while let Some(offset) = haystack_lower[from..].find(needle_lower) {
        let at = from + offset;
        if at == 0 || !bytes[at - 1].is_ascii_alphanumeric() {
            return Some(at);
        }
        let next = haystack_lower[at..].chars().next().expect("at is in range");
        from = at + next.len_utf8();
    }
    None
}

/// Every forbidden token found in the walked files, one message per line:
/// `path:line: token in code`. Comments are stripped first, so naming a
/// forbidden feature in a comment is not a hit.
fn token_hits(files: &[RepoFile], strip: fn(&str) -> &str, tokens: &[&str]) -> Vec<String> {
    let mut hits = Vec::new();
    for file in files {
        for (number, code) in code_lines(&file.text, strip) {
            let lower = code.to_ascii_lowercase();
            if let Some(token) = tokens
                .iter()
                .copied()
                .find(|token| find_fragment(&lower, token).is_some())
            {
                hits.push(format!(
                    "{}:{number}: `{token}` in `{}`",
                    file.path,
                    code.trim()
                ));
            }
        }
    }
    hits
}

/// Every forbidden full name found anywhere in the walked files. Fragment
/// matching is too strict for crate and binary names like `libtorrent`:
/// these needles match anywhere in a line.
fn substring_hits(files: &[RepoFile], strip: fn(&str) -> &str, needles: &[&str]) -> Vec<String> {
    let mut hits = Vec::new();
    for file in files {
        for (number, code) in code_lines(&file.text, strip) {
            let lower = code.to_ascii_lowercase();
            if let Some(needle) = needles
                .iter()
                .copied()
                .find(|needle| lower.contains(*needle))
            {
                hits.push(format!(
                    "{}:{number}: `{needle}` in `{}`",
                    file.path,
                    code.trim()
                ));
            }
        }
    }
    hits
}

/// Files under `src/` whose path contains one of the forbidden module names.
/// `backend` is not listed: a background-service module is not a client
/// abstraction, and the exact name `ClientBackend` is caught by the tokens.
fn path_component_hits(files: &[RepoFile], components: &[&str]) -> Vec<String> {
    let mut hits = Vec::new();
    for file in files {
        let lower = file.path.to_ascii_lowercase();
        for component in components {
            if lower.split('/').any(|part| part.contains(*component)) {
                hits.push(format!("{}: path names `{component}`", file.path));
                break;
            }
        }
    }
    hits
}

/// The literal program name in a `Command::new("...")` call on this line.
fn command_program(line: &str) -> Option<&str> {
    let call = line.to_ascii_lowercase().find("command::new")?;
    let rest = line[call + "command::new".len()..].trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Asserts the rule holds, listing every offending `path:line` when it does
/// not.
fn assert_no_hits(rule: &str, hits: &[String]) {
    assert!(
        hits.is_empty(),
        "{rule}\nfound {} forbidden occurrence(s):\n{}",
        hits.len(),
        hits.join("\n")
    );
}

/// The positive control: every walked path exists and yields files, so no
/// check below can pass by walking nothing.
#[test]
fn walked_tree_is_complete_and_non_empty() {
    let root = Path::new(ROOT);
    for path in [
        "src",
        "tests",
        "assets",
        "Cargo.toml",
        "Dioxus.toml",
        ".github/workflows",
    ] {
        assert!(root.join(path).exists(), "{path} must exist");
    }

    let tree = walk_tree();
    assert!(
        tree.src.len() >= 20,
        "src/ yielded only {} files; the walk is broken",
        tree.src.len()
    );
    assert!(
        tree.tests.len() >= 2,
        "tests/ yielded only {} files; the walk is broken",
        tree.tests.len()
    );
    assert_eq!(tree.manifests.len(), 2, "both manifests must be walked");
    assert!(
        tree.manifests
            .iter()
            .any(|file| file.path == "Cargo.toml" && file.text.contains("[package]")),
        "Cargo.toml must be read, not some other file"
    );
    assert!(
        tree.manifests
            .iter()
            .any(|file| file.path == "Dioxus.toml" && file.text.contains("[application]")),
        "Dioxus.toml must be read, not some other file"
    );
    assert!(
        tree.workflows
            .iter()
            .any(|file| file.path.ends_with("ci.yml")),
        "the CI workflow must be walked"
    );
    assert!(
        tree.tests
            .iter()
            .any(|file| file.path.ends_with("scope_guard.rs")),
        "the walk must include this test file"
    );
}

/// The feature checks strip `//` comments and do not look inside slash-star
/// block comments. Fail if any block comment appears in the walked Rust
/// sources, so the guard can never silently miss one.
#[test]
fn guard_can_see_every_comment() {
    let tree = walk_tree();
    let open = concat!("/", "*");
    let close = concat!("*", "/");
    let mut hits = Vec::new();
    for file in tree.src.iter().chain(&tree.tests) {
        for (index, line) in file.text.lines().enumerate() {
            if line.contains(open) || line.contains(close) {
                hits.push(format!(
                    "{}:{}: contains a block comment",
                    file.path,
                    index + 1
                ));
            }
        }
    }
    assert_no_hits(
        "walker strips `//` comments only; convert block comments to `//` or teach the guard",
        &hits,
    );
}

/// FR-139: Transmission is the only server; the UI must not offer a client or
/// server-type picker, and no rival daemon client may appear.
#[test]
fn no_client_or_server_type_picker() {
    let tree = walk_tree();
    let tokens = [
        // Picker-shaped names, in snake, kebab, and camel casings.
        "clienttype",
        "client-type",
        "client_type",
        "client_kind",
        "servertype",
        "server-type",
        "server_type",
        "daemonkind",
        "daemon_kind",
        // Rival daemon clients named in SPEC.md's out-of-scope list.
        "qbittorrent",
        "deluge",
        "utorrent",
        "rtorrent",
        "aria2",
    ];
    let hits = token_hits(&tree.src, strip_slash_comment, &tokens);
    assert_no_hits(
        "a client or server-type picker must not appear in src/ (FR-139)",
        &hits,
    );
}

/// FR-140: rustmission only issues RPC calls; it must not carry a torrent
/// engine (no peer/piece identifiers, no engine crate, no local daemon).
#[test]
fn no_built_in_torrent_engine() {
    let tree = walk_tree();
    let engine_tokens = [
        "peer_id",
        "piece_length",
        "choke",
        "bitfield",
        "dht_",
        "utp",
        "seed_peer",
    ];
    let hits = token_hits(&tree.src, strip_slash_comment, &engine_tokens);
    assert_no_hits(
        "torrent-engine identifiers must not appear in src/ (FR-140)",
        &hits,
    );

    let engine_names = [
        "librqbit",
        "libtorrent",
        "rust-torrent",
        "transmission-daemon",
        "transmission_daemon",
    ];
    let mut hits = substring_hits(&tree.src, strip_slash_comment, &engine_names);
    hits.extend(substring_hits(
        &tree.manifests,
        strip_hash_comment,
        &engine_names,
    ));
    assert_no_hits(
        "no torrent-engine dependency or bundled daemon may be named (FR-140)",
        &hits,
    );
}

/// FR-139, FR-142: no mock client and no dormant client-plugin abstraction,
/// by name or by module path.
#[test]
fn no_mock_or_dormant_client_plugin_abstraction() {
    let tree = walk_tree();
    let tokens = [
        "clientplugin",
        "pluginregistry",
        "dormantclient",
        "clientbackend",
    ];
    let hits = token_hits(&tree.src, strip_slash_comment, &tokens);
    assert_no_hits(
        "no client-plugin abstraction may appear in src/ (FR-139)",
        &hits,
    );

    let module_names = ["plugin", "dormant", "mock"];
    let hits = path_component_hits(&tree.src, &module_names);
    assert_no_hits(
        "no client-abstraction module may be named in src/ (FR-139)",
        &hits,
    );
}

/// FR-141: rename-on-add, skip-hash-check, first/last-piece priority, and an
/// alternative speed toggle must not be exposed anywhere in src/ - not as an
/// identifier, an RPC argument, or a user-visible string.
#[test]
fn no_unsupported_upload_or_speed_options() {
    let tree = walk_tree();
    let tokens = [
        "rename-on-add",
        "rename_on_add",
        "rename on add",
        "renameonadd",
        "skip-hash-check",
        "skip_hash_check",
        "skip hash check",
        "skiphashcheck",
        "first_piece_priority",
        "last_piece_priority",
        "first-piece-priority",
        "last-piece-priority",
        "first piece priority",
        "last piece priority",
        "firstpiecepriority",
        "lastpiecepriority",
        "first-and-last-piece",
        "alternative speed",
        "alternative-speed",
        "alternative_speed",
        "alternativespeed",
        "alt speed",
        "alt-speed",
        "alt_speed",
        "altspeed",
    ];
    let hits = token_hits(&tree.src, strip_slash_comment, &tokens);
    assert_no_hits(
        "no unsupported upload or alternative-speed option may appear in src/ (FR-141)",
        &hits,
    );
}

/// FR-138: rustmission uses the operating system webview; it must not bundle
/// a browser engine or a Node runtime, and must not spawn a second process
/// to render.
#[test]
fn no_bundled_browser_engine_or_node_runtime() {
    let tree = walk_tree();

    let engines = ["webview2", "chromium", "electron", "tauri"];
    let hits = substring_hits(&tree.manifests, strip_hash_comment, &engines);
    assert_no_hits(
        "the manifest must not pull a bundled browser engine (FR-138)",
        &hits,
    );

    let node_steps = ["npx", "npm", "yarn", "pnpm", "node"];
    let mut hits = token_hits(&tree.manifests, strip_hash_comment, &node_steps);
    hits.extend(token_hits(&tree.workflows, strip_hash_comment, &node_steps));
    assert_no_hits("no Node/npm build step may appear (FR-138)", &hits);

    let root = Path::new(ROOT);
    for name in [
        "package.json",
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "node_modules",
        ".node-version",
    ] {
        assert!(
            !root.join(name).exists(),
            "{name} must not exist at the repository root (FR-138)"
        );
    }

    let programs = ["node", "npx", "npm", "yarn", "pnpm"];
    let mut hits = Vec::new();
    for file in &tree.src {
        for (number, code) in code_lines(&file.text, strip_slash_comment) {
            let Some(program) = command_program(code) else {
                continue;
            };
            let lower = program.to_ascii_lowercase();
            let token = programs
                .iter()
                .copied()
                .find(|token| find_fragment(&lower, token).is_some());
            if let Some(token) = token {
                hits.push(format!(
                    "{}:{number}: Command::new(\"{program}\") spawns `{token}` (FR-138)",
                    file.path
                ));
            }
        }
    }
    assert_no_hits("src/ must not spawn a Node runtime (FR-138)", &hits);
}
