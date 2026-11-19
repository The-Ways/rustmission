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

mod common;

use common::repo::*;
use std::path::Path;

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
