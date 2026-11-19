//! Executable documentation: gates G7, G8 and G9 of the gate catalogue
//! (PLAN.md §6), implementing §4 WP4.4.
//!
//! * **G7** — every Rust file under `src/ui/` appears exactly once in
//!   `docs/feature-map.md` as a backticked repository-relative path, every path
//!   in that column exists, and every covering test named in the last column
//!   resolves to a real `fn`.
//! * **G8** — every backticked `*.rs::name` claim in a `VALIDATED` row of
//!   `docs/validation.md` resolves, every module-form `::tests::name` claim
//!   resolves to a real test function, and every backticked path claim in a
//!   `VALIDATED` row or in `docs/acceptance.md` exists. Bare function names,
//!   type paths (`Theme::Dark`) and probe labels (`m2.status-4`) are not claims
//!   and are ignored by design.
//! * **G9** — `docs/gates.md` catalogues exactly `G1`..`G14` and indexes
//!   exactly the test functions that constitute the guards, in both
//!   directions.
//!
//! Each gate has a positive control over the real tree and an in-memory
//! negative control that feeds the same checker a synthetic document, so a
//! checker that stops finding anything cannot pass unnoticed.
//!
//! Resolution rules, in full:
//!
//! * A covering-test token is `<path>.rs::<fn>`; the path must exist and the
//!   file must contain `fn <fn>`.
//! * A claim inside a `VALIDATED` row may also be `module::tests::<fn>` with no
//!   file part; that name must exist as a test function anywhere under `src/`
//!   or `tests/`.
//! * Path claims are tokens containing `/` whose extension is one of
//!   `rs`, `md`, `sh`, `toml`, `json`, `py`, `yml`, `yaml`, `css` or `svg`.
//!   A runtime artifact such as `settings.json` has no slash and is ignored.
//! * Duplicate paths and stale index entries are violations, because the
//!   catalogue is only trustworthy if it is exact in both directions.

mod common;

use common::repo::{collect_dir, read_file, RepoFile, ROOT};
use std::collections::BTreeSet;
use std::path::Path;

const FEATURE_MAP: &str = "docs/feature-map.md";
const VALIDATION: &str = "docs/validation.md";
const ACCEPTANCE: &str = "docs/acceptance.md";
const GATES_DOC: &str = "docs/gates.md";

/// The closed gate id range: `G1` through `G14` (PLAN.md §6).
const GATE_COUNT: usize = 14;

/// The test files whose functions constitute the guards. This is the one
/// machine-readable list G9 indexes against; adding a guard file means adding
/// it here and indexing its tests in `docs/gates.md`.
const GUARD_FILES: &[&str] = &[
    "tests/architecture_guard.rs",
    "tests/doc_guard.rs",
    "tests/worker_poll.rs",
    "tests/property.rs",
    "tests/ui_behavior.rs",
    "tests/budgets.rs",
    "tests/scope_guard.rs",
];

fn doc(path: &str) -> String {
    read_file(&Path::new(ROOT).join(path)).text
}

fn repo_has(path: &str) -> bool {
    Path::new(ROOT).join(path).exists()
}

fn file_defines(path: &str, name: &str) -> bool {
    if !repo_has(path) {
        return false;
    }
    source_defines(&doc(path), name)
}

fn source_defines(text: &str, name: &str) -> bool {
    text.match_indices("fn ").any(|(at, _)| {
        let ident: String = text[at + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        ident == name
    })
}

/// The cells of one markdown table row, or `None` for prose and separator
/// rows.
fn table_cells(line: &str) -> Option<Vec<&str>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') || !trimmed.ends_with('|') || trimmed.len() < 2 {
        return None;
    }
    let cells: Vec<&str> = trimmed[1..trimmed.len() - 1]
        .split('|')
        .map(str::trim)
        .collect();
    let separator = cells
        .iter()
        .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':'));
    if separator {
        return None;
    }
    Some(cells)
}

fn backticked(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// A `<path>.rs::<fn>` covering-test token.
fn test_token(token: &str) -> Option<(&str, &str)> {
    let (file, name) = token.rsplit_once("::")?;
    if !file.ends_with(".rs") || name.is_empty() {
        return None;
    }
    let identifier = name.chars().all(|c| c.is_alphanumeric() || c == '_');
    if identifier {
        Some((file, name))
    } else {
        None
    }
}

fn is_path_token(token: &str) -> bool {
    const EXTENSIONS: &[&str] = &[
        "rs", "md", "sh", "toml", "json", "py", "yml", "yaml", "css", "svg",
    ];
    token.contains('/')
        && token
            .rsplit_once('.')
            .is_some_and(|(_, extension)| EXTENSIONS.contains(&extension))
}

fn is_claim_token(token: &str) -> bool {
    token.contains(".rs::") || token.contains("::tests::") || is_path_token(token)
}

fn ui_files() -> Vec<String> {
    let root = Path::new(ROOT).join("src/ui");
    collect_dir(&root, &["rs"])
        .into_iter()
        .map(|file| file.path)
        .collect()
}

fn source_tree() -> Vec<RepoFile> {
    let mut files = collect_dir(&Path::new(ROOT).join("src"), &["rs"]);
    files.extend(collect_dir(&Path::new(ROOT).join("tests"), &["rs"]));
    files
}

/// `(path, line, covering-test tokens)` for each feature-map row.
fn feature_map_rows(map: &str) -> Vec<(String, usize, Vec<String>)> {
    let mut rows = Vec::new();
    for (index, line) in map.lines().enumerate() {
        let Some(cells) = table_cells(line) else {
            continue;
        };
        let Some(path) = cells
            .first()
            .and_then(|cell| backticked(cell).first().copied())
        else {
            continue;
        };
        if !path.starts_with("src/ui/") || !path.ends_with(".rs") {
            continue;
        }
        let tests = cells
            .last()
            .map(|cell| {
                backticked(cell)
                    .into_iter()
                    .filter(|token| test_token(token).is_some())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        rows.push((path.to_string(), index + 1, tests));
    }
    rows
}

fn feature_map_violations(
    ui: &[String],
    map: &str,
    file_exists: &dyn Fn(&str) -> bool,
    test_resolves: &dyn Fn(&str, &str) -> bool,
) -> Vec<String> {
    let rows = feature_map_rows(map);
    let mut violations = Vec::new();
    for path in ui {
        let count = rows.iter().filter(|row| &row.0 == path).count();
        if count == 0 {
            violations.push(format!("{path}: no row in {FEATURE_MAP}"));
        } else if count > 1 {
            violations.push(format!("{path}: appears {count} times in {FEATURE_MAP}"));
        }
    }
    for (path, line, tests) in &rows {
        if !file_exists(path) {
            violations.push(format!("{FEATURE_MAP}:{line}: `{path}` does not exist"));
            continue;
        }
        for token in tests {
            let Some((file, name)) = test_token(token) else {
                violations.push(format!(
                    "{FEATURE_MAP}:{line}: `{token}` is not a `<path>.rs::<fn>` covering test"
                ));
                continue;
            };
            if !test_resolves(file, name) {
                violations.push(format!(
                    "{FEATURE_MAP}:{line}: `{token}` does not name a function in {file}"
                ));
            }
        }
    }
    violations
}

struct Claim {
    line: usize,
    text: String,
}

/// Every table row whose status cell is exactly `VALIDATED` or
/// `VALIDATED-VIA-MOCK`. Rows with any other status are not claims.
fn validated_claims(markdown: &str) -> Vec<Claim> {
    let mut claims = Vec::new();
    for (index, line) in markdown.lines().enumerate() {
        let Some(cells) = table_cells(line) else {
            continue;
        };
        let validated = cells
            .iter()
            .any(|cell| matches!(*cell, "VALIDATED" | "VALIDATED-VIA-MOCK"));
        if validated {
            claims.push(Claim {
                line: index + 1,
                text: line.to_string(),
            });
        }
    }
    claims
}

/// Every line of a document that carries at least one claim-shaped token.
fn backtick_claims(markdown: &str) -> Vec<Claim> {
    markdown
        .lines()
        .enumerate()
        .map(|(index, line)| Claim {
            line: index + 1,
            text: line.to_string(),
        })
        .filter(|claim| {
            backticked(&claim.text)
                .iter()
                .any(|token| is_claim_token(token))
        })
        .collect()
}

/// `defines("", name)` means "anywhere under `src/` or `tests/`"; a non-empty
/// path restricts the search to that file.
fn claim_violations(
    document: &str,
    claims: &[Claim],
    file_exists: &dyn Fn(&str) -> bool,
    defines: &dyn Fn(&str, &str) -> bool,
) -> Vec<String> {
    let mut violations = Vec::new();
    for claim in claims {
        for token in backticked(&claim.text) {
            if let Some((file, rest)) = token.split_once(".rs::") {
                let file = format!("{file}.rs");
                let name = rest.rsplit("::").next().unwrap_or(rest);
                if !file_exists(&file) {
                    violations.push(format!(
                        "{document}:{}: `{token}` names `{file}`, which does not exist",
                        claim.line
                    ));
                } else if !defines(&file, name) {
                    violations.push(format!(
                        "{document}:{}: `{token}` names no `fn {name}` in `{file}`",
                        claim.line
                    ));
                }
            } else if token.contains("::tests::") {
                let name = token.rsplit("::").next().unwrap_or(token);
                if !defines("", name) {
                    violations.push(format!(
                        "{document}:{}: `{token}` names no test function `fn {name}`",
                        claim.line
                    ));
                }
            } else if is_path_token(token) && !file_exists(token) {
                violations.push(format!(
                    "{document}:{}: `{token}` does not exist",
                    claim.line
                ));
            }
        }
    }
    violations
}

struct GateDocument {
    catalogue: BTreeSet<String>,
    index: BTreeSet<(String, String)>,
    unknown: BTreeSet<String>,
}

fn gate_id_cell(cell: &str) -> Option<String> {
    let tokens = backticked(cell);
    let [token] = tokens.as_slice() else {
        return None;
    };
    let rest = token.strip_prefix('G')?;
    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        Some((*token).to_string())
    } else {
        None
    }
}

fn gate_document(markdown: &str) -> GateDocument {
    let mut parsed = GateDocument {
        catalogue: BTreeSet::new(),
        index: BTreeSet::new(),
        unknown: BTreeSet::new(),
    };
    for line in markdown.lines() {
        let Some(cells) = table_cells(line) else {
            continue;
        };
        let Some(id) = cells.first().and_then(|cell| gate_id_cell(cell)) else {
            continue;
        };
        let number: usize = id[1..].parse().unwrap_or(0);
        if number == 0 || number > GATE_COUNT {
            parsed.unknown.insert(id.clone());
        }
        let indexed: Vec<String> = cells
            .get(1)
            .map(|cell| {
                backticked(cell)
                    .into_iter()
                    .filter(|token| test_token(token).is_some())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if indexed.is_empty() {
            parsed.catalogue.insert(id);
        } else {
            for token in indexed {
                parsed.index.insert((id.clone(), token));
            }
        }
    }
    parsed
}

fn gate_document_violations(markdown: &str, actual: &BTreeSet<String>) -> Vec<String> {
    let parsed = gate_document(markdown);
    let mut violations = Vec::new();
    for id in &parsed.unknown {
        violations.push(format!("{GATES_DOC}: lists unknown gate id {id}"));
    }
    for number in 1..=GATE_COUNT {
        let id = format!("G{number}");
        if !parsed.catalogue.contains(&id) {
            violations.push(format!("{GATES_DOC}: does not catalogue gate id {id}"));
        }
    }
    for (id, token) in &parsed.index {
        if !actual.contains(token) {
            violations.push(format!(
                "{GATES_DOC}: indexes {token} for {id}, which does not exist"
            ));
        }
    }
    for token in actual {
        if !parsed.index.iter().any(|(_, indexed)| indexed == token) {
            violations.push(format!("{token} is not indexed in {GATES_DOC}"));
        }
    }
    violations.sort();
    violations
}

/// A `#[test]` / `#[tokio::test]` function name, allowing `async` and
/// attribute lines between the attribute and the `fn`.
fn test_functions(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut names = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let test_attribute = trimmed.starts_with("#[test]") || trimmed.starts_with("#[tokio::test");
        if !test_attribute {
            continue;
        }
        for candidate in lines.iter().skip(index + 1).take(6) {
            if let Some((_, after)) = candidate.split_once("fn ") {
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    names.push(name);
                }
                break;
            }
            if candidate.trim().starts_with('}') {
                break;
            }
        }
    }
    names
}

fn guard_tests() -> BTreeSet<String> {
    let mut tests = BTreeSet::new();
    for path in GUARD_FILES {
        for name in test_functions(&doc(path)) {
            tests.insert(format!("{path}::{name}"));
        }
    }
    tests
}

#[test]
fn g7_every_ui_file_appears_once_in_the_feature_map() {
    let ui = ui_files();
    assert!(!ui.is_empty(), "src/ui/ has no Rust files to map");
    let map = doc(FEATURE_MAP);
    let violations = feature_map_violations(&ui, &map, &repo_has, &file_defines);
    assert!(
        violations.is_empty(),
        "G7: the feature map and src/ui disagree:\n{}",
        violations.join("\n")
    );
}

#[test]
fn g7_the_checker_rejects_a_missing_row() {
    let ui = vec!["src/ui/a.rs".to_string(), "src/ui/b.rs".to_string()];
    let map = "\
| file | surface | component | state slice | event source | covering tests |
| --- | --- | --- | --- | --- | --- |
| `src/ui/a.rs` | s | c | st | ev | `tests/x.rs::real` |
";
    let exists = |path: &str| path == "src/ui/a.rs" || path == "tests/x.rs";
    let resolves = |file: &str, name: &str| file == "tests/x.rs" && name == "real";
    let violations = feature_map_violations(&ui, map, &exists, &resolves);
    assert_eq!(
        violations,
        vec!["src/ui/b.rs: no row in docs/feature-map.md".to_string()]
    );

    let duplicated = format!("{map}| `src/ui/a.rs` | s | c | st | ev | `tests/x.rs::real` |\n");
    let violations = feature_map_violations(&ui[..1], &duplicated, &exists, &resolves);
    assert!(
        violations
            .iter()
            .any(|line| line.contains("src/ui/a.rs: appears 2 times")),
        "a duplicate row must be rejected, got {violations:?}"
    );

    let dangling = map.replace("::real", "::ghost");
    let violations = feature_map_violations(&ui[..1], &dangling, &exists, &resolves);
    assert!(
        violations
            .iter()
            .any(|line| line.contains("`tests/x.rs::ghost` does not name a function")),
        "a dangling covering test must be rejected, got {violations:?}"
    );
}

#[test]
fn g8_every_validated_claim_resolves() {
    let validation = doc(VALIDATION);
    let claims = validated_claims(&validation);
    assert!(
        claims.len() >= 40,
        "docs/validation.md has {} VALIDATED rows; the scanner cannot be trusted",
        claims.len()
    );

    let sources = source_tree();
    let defines = |file: &str, name: &str| {
        if file.is_empty() {
            sources
                .iter()
                .any(|source| source_defines(&source.text, name))
        } else {
            file_defines(file, name)
        }
    };
    let violations = claim_violations(VALIDATION, &claims, &repo_has, &defines);
    assert!(
        violations.is_empty(),
        "G8: a VALIDATED claim in docs/validation.md or docs/acceptance.md does not resolve:\n{}",
        violations.join("\n")
    );

    let acceptance = doc(ACCEPTANCE);
    let claims = backtick_claims(&acceptance);
    assert!(
        !claims.is_empty(),
        "docs/acceptance.md names no path or test claim at all"
    );
    let violations = claim_violations(ACCEPTANCE, &claims, &repo_has, &defines);
    assert!(
        violations.is_empty(),
        "G8: a VALIDATED claim in docs/validation.md or docs/acceptance.md does not resolve:\n{}",
        violations.join("\n")
    );
}

#[test]
fn g8_the_checker_rejects_a_dangling_claim() {
    let markdown = "\
| Check | Status | Evidence |
| --- | --- | --- |
| thing | VALIDATED | `tests/nowhere.rs::ghost` and `docs/nowhere.md` |
| other | MANUAL | `tests/nowhere.rs::ghost` |
";
    let claims = validated_claims(markdown);
    assert_eq!(
        claims.len(),
        1,
        "only the VALIDATED row is a claim; a MANUAL row is not"
    );
    let violations = claim_violations(VALIDATION, &claims, &|_| false, &|_, _| false);
    assert_eq!(
        violations.len(),
        2,
        "expected the dangling test and the dangling path, got {violations:?}"
    );
    assert!(violations
        .iter()
        .any(|line| line.contains("tests/nowhere.rs::ghost")));
    assert!(violations
        .iter()
        .any(|line| line.contains("docs/nowhere.md")));
}

#[test]
fn g9_the_gate_document_indexes_exactly_the_guard_tests() {
    let document = doc(GATES_DOC);
    let actual = guard_tests();
    assert!(
        actual.len() >= 49,
        "the guard files expose only {} tests; the scanner cannot be trusted",
        actual.len()
    );
    let violations = gate_document_violations(&document, &actual);
    assert!(
        violations.is_empty(),
        "G9: docs/gates.md does not index the guard tests exactly:\n{}",
        violations.join("\n")
    );
}

#[test]
fn g9_the_checker_rejects_an_unknown_gate_id() {
    let mut actual = BTreeSet::new();
    actual.insert("tests/x.rs::present".to_string());
    let markdown = "\
| gate | test | proves |
| --- | --- | --- |
| `G1` | command | fmt |
| `G15` | `tests/x.rs::ghost` | extra |
| `G2` | `tests/x.rs::present` | ok |
";
    let violations = gate_document_violations(markdown, &actual);
    assert!(
        violations
            .iter()
            .any(|line| line.contains("unknown gate id G15")),
        "an unknown gate id must be rejected, got {violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|line| line.contains("tests/x.rs::ghost") && line.contains("does not exist")),
        "a stale index entry must be rejected, got {violations:?}"
    );

    actual.insert("tests/x.rs::unindexed".to_string());
    let violations = gate_document_violations(markdown, &actual);
    assert!(
        violations
            .iter()
            .any(|line| line.contains("tests/x.rs::unindexed") && line.contains("not indexed")),
        "an unindexed guard test must be rejected, got {violations:?}"
    );
}

#[test]
fn the_scanned_documents_are_above_their_floor() {
    let gates = doc(GATES_DOC);
    let parsed = gate_document(&gates);
    assert_eq!(
        parsed.catalogue.len(),
        GATE_COUNT,
        "docs/gates.md must catalogue exactly G1..G14, found {:?}",
        parsed.catalogue
    );
    assert!(
        parsed.index.len() >= 50,
        "docs/gates.md indexes only {} guard tests",
        parsed.index.len()
    );

    let validation = doc(VALIDATION);
    assert!(
        validation.lines().count() >= 400,
        "docs/validation.md shrank below its floor"
    );
    let acceptance = doc(ACCEPTANCE);
    assert!(
        acceptance.lines().count() >= 80,
        "docs/acceptance.md shrank below its floor"
    );

    let map = doc(FEATURE_MAP);
    assert_eq!(
        feature_map_rows(&map).len(),
        ui_files().len(),
        "the feature map must have exactly one row per src/ui file"
    );
}
