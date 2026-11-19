# AGENTS.md

Operating manual for this repository. Read it before your first edit, and treat
the gates it names as the definition of done — not as advice.

`rustmission` is a native Rust desktop remote for a Transmission daemon: a
Dioxus 0.7 interface rendered by the OS webview, talking to `transmission-daemon`
over its JSON-RPC. There is no bundled browser, no Node, no Electron and no
second daemon. macOS is the primary target; Windows and Linux carry documented
per-capability differences in `docs/platform-parity.md`.

## The one command

```bash
scripts/gate.sh           # everything, including the release-only budget gate
scripts/gate.sh --fast    # format, lint, and the whole test suite
```

`scripts/gate.sh` is the single definition of done. It runs every gate in order,
stops at the first failure, and writes `target/gate-report.md` (gitignored)
with a pass/fail table, the failing log tail and a test summary. A failure also
prints `gate <id> FAILED; see target/gate-report.md` to stderr. Do not report a
change as done on a subset of the gates, and never weaken a gate, a threshold or
a test to make a change land.

Because this checkout is used offline, run Cargo with `--offline`. Do not add
dependencies, do not run `cargo update`, `cargo search` or `cargo publish`, and
do not start a replacement toolchain. Tests never need a live daemon.

## Repo map

| path | what lives there |
| --- | --- |
| `src/main.rs`, `src/lib.rs`, `src/runtime.rs` | Process wrapper: entry point, module wiring, the shared async runtime, crate-root lint policy. |
| `src/app.rs`, `src/state.rs`, `src/route.rs` | Application state, event handling, routing. |
| `src/ui/` | Components: window, table, sidebar, details panel, modals, settings, indexers. |
| `src/domain/` | Pure logic: bencode, `.torrent` metainfo, magnet links, file trees. |
| `src/format.rs` | Pure presentation helpers (speed, size, dates, status text). |
| `src/transmission/` | The only network layer: RPC client, session/poll loop, mappers, types. |
| `src/indexer/` | Torznab clients, parsing, indexer sessions (network, same layer as transmission). |
| `src/persist/` | The only disk layer: settings document, secrets, certificates, log paths. |
| `src/platform/` | The only OS layer: dialogs, clipboard, tray, notifications, subprocesses, autostart. |
| `tests/` | Behavioural suites, guard suites, fixtures and the mock daemon. |
| `tests/common/repo.rs` | Shared source-walking harness — reuse it, never duplicate it. |
| `scripts/` | `gate.sh`, packaging, budget measurement, fixture capture, live-daemon tests, and the pull-request body checker (`check_pr_body.py` with its pytest suite). |
| `docs/` | Architecture, gates, feature map, validation, acceptance, decisions. |

## Layers

`tests/architecture_guard.rs` is the source of truth (`LAYERS`, `ALLOWED_EDGES`).
The tree is partitioned into six layers; the first five are the product layers,
the wrapper exists only to start them.

| layer | modules | may | may not |
| --- | --- | --- | --- |
| view | `ui`, `state`, `app`, `route` | Render and route; own component state; send commands. | Open a socket, hold a disk handle, spawn a subprocess, read secrets. |
| pure | `format`, `domain` | Deterministic data work: parsing, metainfo, file trees, formatting. | Touch I/O, the network, the OS, or name any non-pure module. |
| transport | `transmission`, `indexer` | Be the only network layer: RPC, HTTP indexers, poll cadence. | Name the view layer. |
| disk | `persist` | Be the only disk layer: settings, secrets, certificates, log paths. | Reach upward into any other layer. |
| os | `platform` | Be the only OS layer: dialogs, clipboard, tray, subprocesses, notifications. | Import `reqwest` or reach around `transmission`. |
| wrapper | `main`, `lib`, `runtime` | Wire modules, build the runtime, start the app. | Contain product logic. |

Edges that legitimately cross layers are listed in `ALLOWED_EDGES` with a
one-line reason; anything else is a violation, and so is an allowlist entry with
no matching edge. Cross-layer hand-offs go through the sanctioned seams:
`crate::transmission::types` for shared shapes,
`crate::transmission::session::CommandSender` for view→worker commands, and
`crate::platform` for OS effects.

## Rules

Every rule has a gate id. When a rule fires, the failure names the rule and the
`file:line`; `docs/gates.md` carries the full catalogue, the failure shape and
the fix for each gate.

| rule | gate | how it fails | the fix |
| --- | --- | --- | --- |
| Formatting is rustfmt-clean. | `G1` | `cargo fmt --all -- --check` prints a diff. | Run `cargo fmt --all`, re-read the diff. Do not reformat unrelated files. |
| No clippy warnings, anywhere, at `-D warnings`. | `G2` | `error: <lint>` with a `-->` location inside the `G2-G3-clippy` log. | Fix the lint. Suppress only with `#[expect(lint, reason = "...")]`. |
| Production code cannot panic or print. | `G3` | `error: used \`unwrap()\` on a \`Result\` value` (or `expect_used`, `panic`, `unreachable`, `todo`, `unimplemented`, `print_stdout`, `print_stderr`, `dbg_macro`) from the crate-root `deny`. | Return the error or handle it; use `tracing` instead of printing. Tests keep `unwrap` (the deny is `not(test)`). |
| No `#[allow(...)]` under `src/`; every `#[expect(...)]` says why. | `G4` | `[R-ALLOW] src/...:line: ... -> fix: ...` or `[R-EXPECT-REASON]`. | Fix the lint, or `#[expect(lint, reason = "why this lint is wrong here")]`. The expectation self-revokes when the lint stops firing. |
| Comments carry no permission-slip prose; the production comment count never rises above the ratchet; no `/* */` blocks; every `#[ignore]` has a reason. | `G5` | `[R-COMMENT-SLIP]`, `[R-COMMENT-BUDGET] measured {n}, ratchet is {m}`, `[R-COMMENT-BLOCK]`, `[R-IGNORE-REASON]`. | Say what the code does and why it stops there. Delete or merge a comment; lowering the ratchet is always fine, raising it needs a `docs/DECISIONS.md` entry. |
| Layer never-edges hold; every cross-layer edge is allowlisted; no stale allowlist entry. | `G6` | `[R-VIEW-NET]`, `[R-NET-TRANSPORT]`, `[R-PLATFORM-OS]`, `[R-SUBPROCESS-OS]`, `[R-DISK-UP]`, `[R-TRANSPORT-VIEW]`, `[R-PURE-LEAK]`, `[R-EDGE-UNLISTED]`, `[R-LAYER-UNKNOWN]`. | Route the call through the sanctioned layer, or invert the dependency. A new edge needs an `AllowedEdge` with a reason **and** a decision record. |
| Every `src/ui/**` file appears exactly once in `docs/feature-map.md`, and each covering test resolves. | `G7` | `G7: the feature map and src/ui disagree:` + one `path: problem` line per violation. | Add or fix the row. `none` is an acknowledged gap; replace it with the test that closes it. |
| Every `VALIDATED` claim cites a test that exists and a path that exists. | `G8` | `G8: a VALIDATED claim in docs/validation.md or docs/acceptance.md does not resolve:` + `file:line`. | Restore the test, or downgrade the row to `MANUAL`/`MISS` with a `Findings` line. Never delete a claim; never invent a test name. |
| `docs/gates.md` indexes exactly the guard tests that exist, and only gate ids `G1`–`G14`. | `G9` | `G9: docs/gates.md does not index the guard tests exactly:` + the mismatched name or id. | Register the new or renamed test in the guard test index, or delete the stale row. |
| Poll cadence: full connect poll, then recently-active plus a 30 s reconcile; a slow poll skips ticks rather than queueing them; an action refreshes ids immediately; the details poll targets only the open hash. | `G10` | A `tests/worker_poll.rs` assertion names the cadence it observed. | Fix the worker loop, not the test. |
| Parsers and mappers stay total on hostile input. | `G11` | A `tests/property.rs` assertion with the failing generated value. | Make the function total; fix the invariant and its generator together. |
| Rendered behaviour is covered for real events. | `G12` | A `tests/ui_behavior.rs` assertion naming the rendered text. | Fix the component or the event handling. |
| Frame budget and OS budgets hold. | `G13` | `budget:apply_ms=... budget:limit_ms=16`, or `measure_budgets.sh` naming the missed budget. | Remove work before adding threads. A deliberate budget change updates `docs/budget-baseline.json` and `docs/DECISIONS.md` together. |
| Scope rules FR-138 – FR-142: no client/server type picker, no built-in torrent engine, no dormant client-plugin abstraction, no unsupported upload or speed options, no bundled browser engine or Node runtime. | `G14` | `found {n} forbidden occurrence(s):` + `path:line: token in code`. | Delete the feature. These have no allowlist; change `SPEC.md` first if the requirement changed. |

## Comment policy

- Prefer no comment. When a comment is needed, say what the code does and why
  it stops there — not that it is temporary.
- Doc comments (`///`, `//!`) are free. A *production comment* is a `//` line
  whose text does not start with `!`, `/`, `reason:` or `SAFETY:`. Only those are
  counted against `MAX_PRODUCTION_COMMENTS`.
- The ratchet only moves down without a `docs/DECISIONS.md` entry.
- Permission-slip vocabulary ("for now", "workaround", "TODO", "in practice",
  "temporarily") is banned in production comments; the gate lists the exact
  phrases it rejects.
- `#[allow(...)]` is never the answer; `#[expect(lint, reason = "...")]` is.

## Tests

- Tests are behavioural, hermetic and offline: the mock daemon and the
  `tests/fixtures/` documents stand in for a live Transmission.
- Configuration is redirected to a temporary directory by `tests/common`
  (`hermetic_config()`); never read or write the real user profile.
- No `sleep`-based synchronisation and no network access. A timing assertion
  means the loop changed behaviour, not that the machine was slow.
- Reuse `tests/common/repo.rs` when a guard needs to walk the tree; reuse
  `tests/common/prng.rs` for generated inputs. Do not duplicate helpers.
- A test opt-out is `#[ignore = "what must be true before this runs"]`.

## Docs

| document | role |
| --- | --- |
| `SPEC.md` | The product requirements. Change this before changing a scope rule. |
| `PLAN.md` | Work packages, gate catalogue (§6), sabotage drills (§7.4). |
| `docs/gates.md` | Canonical gate catalogue and guard test index (G9 keeps it honest). |
| `docs/architecture.md` | Layers, process model, poll loop, rendering rules, error surface. |
| `docs/feature-map.md` | Every UI file, its surface, and the tests covering it (G7). |
| `docs/validation.md` | Dated verification evidence: `VALIDATED`, `VALIDATED-VIA-MOCK`, `MANUAL`, `MISS`. |
| `docs/acceptance.md` | Milestone acceptance checklists. |
| `docs/DECISIONS.md` | The record of deliberate deviations. Only the Lead appends to it. |
| `.agents/skills/` | Speckit skills for spec-driven work; the hashes in `.specify/integrations/dsh.manifest.json` pin them. |

## Changing the rules

A correction that repeats twice becomes a test, not a paragraph. Add the test
under `tests/`, register it in `docs/gates.md`, and let `G9` prove the
registration. A genuinely new rule needs a new id in `PLAN.md` §6 and
`docs/gates.md` in the same change — ids `G1`–`G14` are closed, so an id beyond
them is itself a gate failure. If a rule turns out to be wrong, change the rule
and record why in `docs/DECISIONS.md`; never silence it.

## Work intake

Every significant change starts as an item on the
[Rustmission project](https://github.com/orgs/The-Ways/projects/1) before any
code is written: a feature, a bug fix, a refactor, a new gate, or a docs change
that alters a rule. Polish that cannot break anything — a typo, one comment, a
reworded sentence — does not need one.

1. Look for the item first (`gh project item-list 1 --owner The-Ways`) so two
   tasks do not become two cards.
2. When it is missing, create it, set `Status` to `In Progress`, and link the
   pull request to it once the PR exists.
3. Move it to `Done` when the pull request merges. A card that stays open after
   its change lands is a false claim about the repository.

```bash
gh project item-list 1 --owner The-Ways --limit 100 --format json
gh project item-create 1 --owner The-Ways --title "..." --body "..."   # draft issue
gh project item-add 1 --owner The-Ways --url <pull-request-or-issue-url>
gh project item-edit --id <item-id> --project-id PVT_kwDOEFVzoc4BsX8b \
  --field-id PVTSSF_lADOEFVzoc4BsX8bzhqmY04 --single-select-option-id 47fc9ee4
```

The ids above are the project's: `Status` options are `Todo` `f75ad846`,
`In Progress` `47fc9ee4`, `Done` `98236657`. Every `gh project` call needs a
project token scope: `read:project` to list, `project` to create or edit
(`gh auth refresh -s project` grants the write scope).

## Pull requests

Every pull request body must carry the shared template: the `Why`, `What
changed` and `Validation and proof` sections plus the four proof checkboxes in
`.github/pull_request_template.md`. `.github/workflows/pr-body.yml` runs
`scripts/check_pr_body.py` against the body on every open, edit, reopen and
push, and fails the check when a section or item is missing — a PR opened with a
one-line body is red until it is filled in, without needing a further push.

To check a body locally before opening the PR:

```bash
python3 scripts/check_pr_body.py --body my-body.md   # or --body-text "..." / --body-stdin
python3 -m pytest scripts/tests/test_check_pr_body.py -q    # the checker's own tests
```

The three shared sections and the four shared items keep their wording; add
repo-specific items below them. Requiring the `pr-body` check is a
branch-protection setting, not something the workflow itself can declare.
