//! Walking and scanning helpers shared by the repository guards.
//!
//! `tests/scope_guard.rs` (FR-138 - FR-142) and `tests/architecture_guard.rs`
//! (G4 - G6) both read the shipping tree from `CARGO_MANIFEST_DIR`. The
//! matching rules are documented in `tests/scope_guard.rs`; they are
//! unchanged by living here: matches are case-insensitive, start at an
//! identifier boundary, and `//`/`#` comments are stripped before matching.
//!
//! This module is compiled into every integration-test binary that declares
//! `mod common;`, so it allows dead code for the binaries that use only part
//! of it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// Crate root, captured at compile time so the walk never depends on the
/// process's current directory.
pub const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// One walked file: path relative to the crate root, and its text.
pub struct RepoFile {
    pub path: String,
    pub text: String,
}

/// The walked groups the guard cares about.
pub struct Tree {
    pub src: Vec<RepoFile>,
    pub tests: Vec<RepoFile>,
    pub assets: Vec<RepoFile>,
    pub manifests: Vec<RepoFile>,
    pub workflows: Vec<RepoFile>,
}

/// Walks the shipping tree and asserts every group is non-empty, so no check
/// below can pass vacuously when a path moves.
pub fn walk_tree() -> Tree {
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
pub fn collect_dir(dir: &Path, extensions: &[&str]) -> Vec<RepoFile> {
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
pub fn read_file(path: &Path) -> RepoFile {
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
pub fn code_lines(text: &str, strip: fn(&str) -> &str) -> Vec<(usize, &str)> {
    text.lines()
        .enumerate()
        .map(|(index, line)| (index + 1, strip(line)))
        .filter(|(_, code)| !code.trim().is_empty())
        .collect()
}

/// Strips a `//` line comment, respecting double-quoted string literals so
/// `"https://..."` is not cut in half.
pub fn strip_slash_comment(line: &str) -> &str {
    line_without_comment(line, |bytes, index| {
        bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'/')
    })
}

/// Strips a `#` line comment, respecting double-quoted strings (`"a#b"`).
pub fn strip_hash_comment(line: &str) -> &str {
    line_without_comment(line, |bytes, index| bytes[index] == b'#')
}

/// The part of `line` before a comment starts, using `starts_comment` to
/// recognize the marker at a byte index.
pub fn line_without_comment(line: &str, starts_comment: fn(&[u8], usize) -> bool) -> &str {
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
pub fn find_fragment(haystack_lower: &str, needle_lower: &str) -> Option<usize> {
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
pub fn token_hits(files: &[RepoFile], strip: fn(&str) -> &str, tokens: &[&str]) -> Vec<String> {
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
pub fn substring_hits(
    files: &[RepoFile],
    strip: fn(&str) -> &str,
    needles: &[&str],
) -> Vec<String> {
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
pub fn path_component_hits(files: &[RepoFile], components: &[&str]) -> Vec<String> {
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
pub fn command_program(line: &str) -> Option<&str> {
    let call = line.to_ascii_lowercase().find("command::new")?;
    let rest = line[call + "command::new".len()..].trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// Asserts the rule holds, listing every offending `path:line` when it does
/// not.
pub fn assert_no_hits(rule: &str, hits: &[String]) {
    assert!(
        hits.is_empty(),
        "{rule}\nfound {} forbidden occurrence(s):\n{}",
        hits.len(),
        hits.join("\n")
    );
}
