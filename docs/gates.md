# Gate catalogue

The gate ids are stable: `G1` through `G14`. `PLAN.md` §6 names them, this file
indexes them, `scripts/gate.sh` labels its steps with them, and every guard test
named here exists in this repository. `tests/doc_guard.rs` (G9) fails when this
index and the guard tests disagree in either direction, so adding, renaming or
deleting a guard test means updating this file in the same change.

`scripts/gate.sh` is the single definition of done. `--fast` runs G1, G2/G3 and
the `cargo test --all-targets` step that carries G10–G14 (plus G4–G9 through
`tests/architecture_guard.rs` and `tests/doc_guard.rs`); the full mode adds a
release build and the release-only budget test (G13). The script writes
`target/gate-report.md` — gitignored, uploaded by CI as an artifact — and exits
non-zero on the first failing gate.

## The gates

| gate | what it prevents | enforcement point | failure-message shape | fix |
| --- | --- | --- | --- | --- |
| `G1` | Formatting drift: a diff nobody reviewed because rustfmt was never run. | `scripts/gate.sh` step `G1-fmt`: `cargo fmt --all -- --check`. | Console prints `==> [G1-fmt] cargo fmt --all -- --check` then `    FAIL`; the report gets `\| G1-fmt \| FAIL \| ... \|`, a `## FAIL: G1-fmt` section with the last 60 log lines, and stderr says `gate G1-fmt FAILED; see target/gate-report.md`; exit 1. | Run `cargo fmt --all`, re-read the diff, re-run the gate. Never format unrelated files in the same change. |
| `G2` | Lint debt and warning fatigue: warnings that are tolerated until the next warning hides a real one. | `scripts/gate.sh` step `G2-G3-clippy`: `cargo clippy --all-targets --offline -- -D warnings`. | Same script shape as G1 with the step name `G2-G3-clippy`; inside the log every warning is promoted, so the text is `error: <lint message>`, a `-->` file:line:col, and `error: could not compile`. | Fix the lint. Suppress only with `#[expect(lint, reason = "...")]` and only where the lint is wrong (G4 re-checks the reason). |
| `G3` | Production panic surface: `unwrap`/`expect`/`panic!`/`unreachable!`/`todo!`/`unimplemented!` and stray prints reaching shipped code. | Crate-root `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable, clippy::todo, clippy::unimplemented, clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]` in `src/lib.rs` and `src/main.rs`; enforced by the G2/G3 clippy step. | Inside the `G2-G3-clippy` log: `error: used \`unwrap()\` on a \`Result\` value` (or the corresponding lint), with `--> src/...:line:col` and `note: \`-D clippy::unwrap_used\``. | Return the error, or handle it with `match` and a real consequence. `tracing` instead of `println!`. Tests keep `unwrap` because the deny is `not(test)`. |
| `G4` | Permission slips in the form of `#[allow(...)]`, and `#[expect]` attributes with no reason. | `tests/architecture_guard.rs::no_allow_attributes_in_src`, `tests/architecture_guard.rs::every_expect_carries_a_reason` (negative controls: `an_allow_attribute_is_flagged`). | `G4: no \`#[allow(...)]\` anywhere under src/` (or `G4: every \`#[expect(...)]\` under src/ carries a non-empty reason`), then `{n} violation(s):`, then one line per hit: `[R-ALLOW] src/ui/table.rs:537: detail -> fix: ...`. | Fix the lint, or use `#[expect(lint, reason = "why this lint is wrong here")]`; the expectation self-revokes when the lint stops firing. |
| `G5` | Permission-slip prose ("for now", "workaround", "TODO"), comment growth past the ratchet, `/* */` blocks the phrase scan cannot see, and `#[ignore]` with no reason. | `tests/architecture_guard.rs::permission_slip_phrases_are_absent`, `tests/architecture_guard.rs::production_comment_count_stays_within_ratchet`, `tests/architecture_guard.rs::ignored_tests_carry_a_reason` (negative control: `a_permission_slip_comment_is_flagged`). | `G5: production comments contain no permission-slip phrase` + `[R-COMMENT-SLIP] path:line: ... -> fix: ...`; the ratchet prints `[R-COMMENT-BUDGET] measured {n} production comments, ratchet is {m} (over by {k}) -> fix: ...`; block comments print `[R-COMMENT-BLOCK]`; test opt-outs print `[R-IGNORE-REASON]`. | Say what the code does and why it stops there. Delete or merge a comment; lowering `MAX_PRODUCTION_COMMENTS` is always allowed, raising it needs a `docs/DECISIONS.md` entry. Give every `#[ignore]` a reason string. |
| `G6` | Layer erosion: the view reaching the network, secrets or the OS; transport naming the view; the disk layer reaching up; the pure layer becoming impure; an unlisted cross-layer edge. | `tests/architecture_guard.rs::layer_never_edges_hold`, `tests/architecture_guard.rs::only_sanctioned_cross_layer_edges_exist`, `tests/architecture_guard.rs::every_sanctioned_edge_is_still_observed`, `tests/architecture_guard.rs::the_guard_sees_the_real_tree` (negative controls: `a_network_import_in_the_view_is_flagged`, `an_unlisted_edge_is_flagged`, `the_rules_flag_the_pure_leak_and_the_view_map_shape`). | `G6: hard layer never-edges (view network/os/secrets, transport/view, disk upward, pure leaks)` + `[R-VIEW-NET] src/ui/search.rs:1: ... -> fix: ...` (also `R-NET-TRANSPORT`, `R-PLATFORM-OS`, `R-SUBPROCESS-OS`, `R-DISK-UP`, `R-TRANSPORT-VIEW`, `R-PURE-LEAK`). Unlisted edges print `G6: every cross-layer edge is listed in ALLOWED_EDGES` + `[R-EDGE-UNLISTED]`; a stale allowlist entry prints `[R-EDGE-UNLISTED] ALLOWED_EDGES sanctions ... but no production file has that edge -> fix: delete the stale entry`; an unclassified module prints `[R-LAYER-UNKNOWN]`. | Move the call behind the sanctioned layer (`crate::transmission::types`, `crate::transmission::session::CommandSender`, `crate::platform`) or invert the dependency. A genuinely new edge needs an `AllowedEdge` with a one-line `why` **and** a `docs/DECISIONS.md` entry; a stale entry is deleted, never kept. |
| `G7` | Feature-map drift: a `src/ui/**` file that no row covers, a row pointing at a file that moved, a covering test that was renamed or deleted, or a file covered twice. | `tests/doc_guard.rs::g7_every_ui_file_appears_once_in_the_feature_map` (negative control: `g7_the_checker_rejects_a_missing_row`). | Starts with `G7: the feature map and src/ui disagree:`, then one `path: problem` line per violation (`src/ui/x.rs: no row in docs/feature-map.md`, `... appears twice`, `... does not exist`, `tests/a.rs::name does not resolve`). | Add or fix the row in `docs/feature-map.md`; `none` is an acknowledged gap, not a waiver. When a gap closes, replace `none` with the test that closed it. |
| `G8` | Documentation claims that rot: a `VALIDATED` row citing a test that no longer exists, or a backticked repository path that moved. | `tests/doc_guard.rs::g8_every_validated_claim_resolves` (negative control: `g8_the_checker_rejects_a_dangling_claim`). | Starts with `G8: a VALIDATED claim in docs/validation.md or docs/acceptance.md does not resolve:`, then one `docs/validation.md:line: ...` line per violation. Probe labels (`m2.status-4`) are ignored by design. | Restore the test the row cites, or downgrade the row to `MANUAL`/`MISS` with a `Findings` line explaining why. Never delete the claim and never invent a test name. |
| `G9` | Gate-catalogue drift: a guard test that exists but is not indexed, an index entry that names a test that is gone, or a gate id outside the catalogue. | `tests/doc_guard.rs::g9_the_gate_document_indexes_exactly_the_guard_tests` (negative control: `g9_the_checker_rejects_an_unknown_gate_id`). | Starts with `G9: docs/gates.md does not index the guard tests exactly:`, then lines such as `tests/worker_poll.rs::new_test is not indexed in docs/gates.md`, `docs/gates.md renames ... which does not exist`, `docs/gates.md lists unknown gate id G15`. | Register the new or renamed test in the guard test index below, or delete the stale row. New gates get a new id only when `PLAN.md` §6 and this catalogue change together. |
| `G10` | Poll-cadence regressions: a missed tick queued as a burst, a full reconcile on every poll, an action that waits a whole tick, a details poll that outlives the panel. The suite's `auto_remove` test is the FR-082 companion: it drives the same worker and proves a successful add removes the local `.torrent` only when the setting is on, so the worker's add path is covered here even though the rule it enforces is not cadence. | `tests/worker_poll.rs::the_connect_poll_is_full_then_recently_active_with_a_thirty_second_reconcile`, `tests/worker_poll.rs::missed_ticks_produce_one_catch_up_request_not_one_per_missed_tick`, `tests/worker_poll.rs::a_torrent_action_refreshes_its_ids_before_the_next_tick`, `tests/worker_poll.rs::the_details_poll_targets_only_the_open_hash_and_stops_on_close`, `tests/worker_poll.rs::auto_remove_deletes_the_source_torrent_only_after_a_successful_add`. | Ordinary test failures: `thread '...' panicked at tests/worker_poll.rs:NNN:` followed by the assertion text; the binary line is `test result: FAILED.`. | Fix the worker cadence, not the test. The test drives the real worker over a mock daemon; a timing assertion means the loop changed behaviour. |
| `G11` | Parser and mapper crashes on hostile input, and invariants that only held for the examples someone typed. | `tests/property.rs` — see the guard test index below. | Ordinary proptest-style failure: `thread '...' panicked at tests/property.rs:NNN: <assertion>` with the failing generated value printed. | Make the function total (parse errors instead of panics), or fix the invariant and its generator together; a shrunk counterexample is the bug report. |
| `G12` | UI behaviour that is only reasoned about: rendering a state, switching a tab, opening a modal, filtering rows. | `tests/ui_behavior.rs` — see the guard test index below. | Ordinary test failure naming the assertion and the rendered text that differed. | Fix the component or the event handling; add the row's covering test to `docs/feature-map.md` when the gap closes. |
| `G13` | Budget regressions: applying a 2,000-row snapshot slower than a frame, and OS-level budgets (RSS, payload, binary size) drifting unnoticed. | `tests/budgets.rs::snapshot_application_stays_within_the_frame_budget` under `--release` (gate.sh step `G13-budgets` in full mode); OS-level numbers via `scripts/measure_budgets.sh --compare` against `docs/budget-baseline.json` on the release cadence. The debug run prints `budget:debug_build=1` and asserts nothing. | The in-process check prints `budget:snapshot_full_apply_ms_median=...` (with the delta, p95, max and verdict lines) and fails with `a 2,000-row snapshot frame took ... ms of main-thread work (budget 16 ms)` when the median is over the limit; `measure_budgets.sh` exits 1 naming each missed budget and the baseline age; gate.sh reports the baseline date in its `## Budget baseline` section. | Remove work before adding threads: stop cloning, stop rendering off-screen rows, stop widening the payload. A deliberate budget change updates `docs/budget-baseline.json` and `docs/DECISIONS.md` together. |
| `G14` | Scope creep the product forbids (FR-138 – FR-142): client/server type pickers, a built-in torrent engine, a dormant client-plugin abstraction, unsupported upload or speed options, a bundled browser engine or Node runtime. | `tests/scope_guard.rs` — see the guard test index below. | `paths/tokens found` list from `common::repo::assert_no_hits`: the rule text, `found {n} forbidden occurrence(s):`, then `path:line: token in code`. | Delete the feature. These rules have no allowlist. If the requirement itself changed, change `SPEC.md` first — this gate then follows. |

Gate ids G4–G9 ride inside the `cargo test --all-targets` step of
`scripts/gate.sh` (labelled `tests-G10-G14`, because that step is where the
guard suites run); G10–G14 are ordinary tests. The script also reports the age
of `docs/budget-baseline.json` so a stale OS baseline is visible in the report
even when it is not someone's current failure.

## Guard test index

Every `#[test]` in the seven guard files is listed here once. G9 parses this
table and the files, so the list is both documentation and the registry.

| gate | test | what it proves |
| --- | --- | --- |
| `G4` | `tests/architecture_guard.rs::no_allow_attributes_in_src` | No `#[allow(...)]` exists under `src/`. |
| `G4` | `tests/architecture_guard.rs::every_expect_carries_a_reason` | Every `#[expect(...)]` names why the lint is wrong here. |
| `G4` | `tests/architecture_guard.rs::an_allow_attribute_is_flagged` | Negative control: the detector fires on a synthetic `#[allow]`. |
| `G5` | `tests/architecture_guard.rs::permission_slip_phrases_are_absent` | No production comment says for now / workaround / TODO / in practice. |
| `G5` | `tests/architecture_guard.rs::production_comment_count_stays_within_ratchet` | Production `//` comments stay at or below the ratchet. |
| `G5` | `tests/architecture_guard.rs::ignored_tests_carry_a_reason` | Every `#[ignore]` says what must be true before it runs. |
| `G5` | `tests/architecture_guard.rs::a_permission_slip_comment_is_flagged` | Negative control: a synthetic slip phrase is caught. |
| `G6` | `tests/architecture_guard.rs::layer_never_edges_hold` | View/transport/disk/pure never-edges hold on real source. |
| `G6` | `tests/architecture_guard.rs::only_sanctioned_cross_layer_edges_exist` | Every observed cross-layer edge is allowlisted with a why. |
| `G6` | `tests/architecture_guard.rs::every_sanctioned_edge_is_still_observed` | No stale allowlist entry survives a deleted edge. |
| `G6` | `tests/architecture_guard.rs::the_guard_sees_the_real_tree` | Every top-level `src/` module is classified; the walk is non-empty. |
| `G6` | `tests/architecture_guard.rs::a_network_import_in_the_view_is_flagged` | Negative control: `reqwest` in the view is caught. |
| `G6` | `tests/architecture_guard.rs::an_unlisted_edge_is_flagged` | Negative control: an unlisted layer edge is caught. |
| `G6` | `tests/architecture_guard.rs::the_rules_flag_the_pure_leak_and_the_view_map_shape` | Negative control: a pure leak and a view import of `transmission::map`. |
| `G7` | `tests/doc_guard.rs::g7_every_ui_file_appears_once_in_the_feature_map` | Every `src/ui/**` file has exactly one resolvable row. |
| `G7` | `tests/doc_guard.rs::g7_the_checker_rejects_a_missing_row` | Negative control: a missing or duplicated row is rejected. |
| `G7` | `tests/doc_guard.rs::the_scanned_documents_are_above_their_floor` | Positive control: all three documents are read and non-trivial. |
| `G8` | `tests/doc_guard.rs::g8_every_validated_claim_resolves` | Every `VALIDATED` row cites a real file and a real function. |
| `G8` | `tests/doc_guard.rs::g8_the_checker_rejects_a_dangling_claim` | Negative control: a dangling claim and a missing path are rejected. |
| `G9` | `tests/doc_guard.rs::g9_the_gate_document_indexes_exactly_the_guard_tests` | This file indexes the guard tests exactly, and only G1–G14. |
| `G9` | `tests/doc_guard.rs::g9_the_checker_rejects_an_unknown_gate_id` | Negative control: an unknown gate id and an unregistered test are rejected. |
| `G10` | `tests/worker_poll.rs::the_connect_poll_is_full_then_recently_active_with_a_thirty_second_reconcile` | Connect is a full poll; steady state is recently-active plus a 30 s reconcile. |
| `G10` | `tests/worker_poll.rs::missed_ticks_produce_one_catch_up_request_not_one_per_missed_tick` | A slow poll skips ticks instead of queuing a burst. |
| `G10` | `tests/worker_poll.rs::a_torrent_action_refreshes_its_ids_before_the_next_tick` | An action refreshes its ids immediately, not after the interval. |
| `G10` | `tests/worker_poll.rs::the_details_poll_targets_only_the_open_hash_and_stops_on_close` | The details poll requests one hash and stops when the panel closes. |
| `G10` | `tests/worker_poll.rs::auto_remove_deletes_the_source_torrent_only_after_a_successful_add` | `auto_remove_torrents` removes the local `.torrent` after success only. |
| `G11` | `tests/property.rs::torrent_parser_never_panics_on_arbitrary_bytes` | The `.torrent` parser is total over arbitrary bytes. |
| `G11` | `tests/property.rs::torrent_parser_accepts_generated_metainfo` | Generated valid metainfo round-trips through the parser. |
| `G11` | `tests/property.rs::base64_round_trips_arbitrary_bytes` | Metainfo base64 encode/decode is lossless. |
| `G11` | `tests/property.rs::base64_decoder_never_panics_on_arbitrary_strings` | The base64 decoder rejects rather than panics. |
| `G11` | `tests/property.rs::magnet_parser_never_panics_and_stays_in_shape` | Magnet parsing is total and its fields stay sane. |
| `G11` | `tests/property.rs::status_text_precedence_is_total` | Status text and sidebar buckets cover every status/error combination. |
| `G11` | `tests/property.rs::torrent_row_maps_generated_slim_documents` | Slim RPC documents map to rows without loss or panic. |
| `G11` | `tests/property.rs::formatting_is_monotone_in_the_numeric_value` | Speed/size formatting is monotone and never panics. |
| `G11` | `tests/property.rs::file_tree_invariants_hold_for_generated_entries` | The file tree keeps one root and stable ordering for generated entries. |
| `G11` | `tests/property.rs::settings_from_json_never_panics_on_arbitrary_values` | Settings parsing is total over arbitrary JSON. |
| `G11` | `tests/property.rs::settings_unknown_keys_are_ignored` | Unknown settings keys are dropped, not fatal. |
| `G11` | `tests/property.rs::settings_load_save_is_idempotent` | Save→load→save is stable. |
| `G11` | `tests/property.rs::settings_recovers_and_stabilises_arbitrary_documents` | A corrupt document recovers to defaults and then stabilises. |
| `G11` | `tests/property.rs::prng_is_deterministic_and_seed_sensitive` | The seeded generator behind these properties is itself deterministic. |
| `G12` | `tests/ui_behavior.rs::empty_state_after_connect_before_any_snapshot` | Connecting renders the empty state before the first list. |
| `G12` | `tests/ui_behavior.rs::windowed_row_count_renders_only_the_visible_slice` | Only the visible slice plus overscan is rendered. |
| `G12` | `tests/ui_behavior.rs::search_filter_narrows_the_rendered_rows` | The search filter changes what the table renders. |
| `G12` | `tests/ui_behavior.rs::connection_events_render_status_banners` | Connection events produce the documented banners. |
| `G12` | `tests/ui_behavior.rs::a_startup_server_renders_the_torrent_page_not_the_welcome_form` | A resolved startup server opens the torrent page, not the welcome form. |
| `G12` | `tests/ui_behavior.rs::a_missing_startup_server_renders_the_welcome_form` | A startup preference that resolves to nothing opens the welcome form. |
| `G12` | `tests/ui_behavior.rs::details_payload_then_tab_switch_renders_the_files_view` | A details payload plus a tab switch renders the files view. |
| `G12` | `tests/ui_behavior.rs::add_modal_reports_an_unreadable_torrent_file` | The add dialog reports an unreadable file. |
| `G12` | `tests/ui_behavior.rs::add_modal_without_a_source_disables_the_add_button` | Add is disabled until a source exists. |
| `G12` | `tests/ui_behavior.rs::bad_magnet_is_accepted_with_a_placeholder_name` | A bad magnet still opens the dialog with a placeholder name. |
| `G12` | `tests/ui_behavior.rs::malformed_magnet_renders_no_parse_error_and_stays_submittable` | A malformed magnet shows no parse error and the add action stays available. |
| `G12` | `tests/ui_behavior.rs::column_headers_re_sort_the_rendered_rows_and_persist_per_server` | Header clicks re-sort the rendered table, flip on a second click, and a reconnect restores the saved sort. |
| `G12` | `tests/ui_behavior.rs::tracker_search_footer_stays_compact_until_expanded` | The tracker status footer renders a compact summary bar and hides the per-indexer list until expanded. |
| `G13` | `tests/budgets.rs::snapshot_application_stays_within_the_frame_budget` | Release: applying 2,000 rows stays inside the 16 ms frame budget. |
| `G14` | `tests/scope_guard.rs::walked_tree_is_complete_and_non_empty` | The scope scan sees real files and real comments. |
| `G14` | `tests/scope_guard.rs::guard_can_see_every_comment` | Comment stripping cannot hide a forbidden token. |
| `G14` | `tests/scope_guard.rs::no_client_or_server_type_picker` | No client/server type picker exists. |
| `G14` | `tests/scope_guard.rs::no_built_in_torrent_engine` | No libtorrent or equivalent engine is bundled. |
| `G14` | `tests/scope_guard.rs::no_mock_or_dormant_client_plugin_abstraction` | No dormant client-plugin abstraction remains. |
| `G14` | `tests/scope_guard.rs::no_unsupported_upload_or_speed_options` | No upload/speed option Transmission does not support. |
| `G14` | `tests/scope_guard.rs::no_bundled_browser_engine_or_node_runtime` | No bundled browser engine or Node runtime. |

## Reading a failure

1. Read `target/gate-report.md`: the table names the first failing gate and the
   `## FAIL:` section carries the log tail; the full log is `target/gate-<gate>.log`.
2. Guard failures name the rule id and the exact `file:line`; the `-> fix:`
   suffix is the sanctioned alternative, not a suggestion.
3. Never weaken a gate, a test or a threshold to make a change land. If the rule
   itself is wrong, change the rule and record why in `docs/DECISIONS.md`.

## Adding a gate

A correction that repeats twice becomes a test in `tests/`, not a paragraph in
`AGENTS.md`. Add the test, register it in the guard test index above, and — for
a genuinely new rule rather than a new test of an existing rule — give it a new
id in `PLAN.md` §6 and this catalogue first. G9 fails until the registration is
complete; that failure is the point.
