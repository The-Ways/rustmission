# PLAN.md — rustmission agent-trust environment

**Status:** approved plan, handed off for implementation in another DSH session. Written 2026-11-19 against baseline commit `78dbc39` ("feat(indexer): manage Torznab trackers and search them from the app (#10)"), clean tree, measured on 2026-11-18. This file is intentionally uncommitted; commit it as the first step of implementation if you want it in history.

---

## 0. How to use this file (for the implementing session)

This document is self-contained. You need nothing from the session that produced it.

1. Re-verify the baseline (§2) — run `cargo fmt --all -- --check`, `cargo clippy --all-targets --offline -- -D warnings`, `cargo test --all-targets --offline` and confirm the facts still hold. If the tree has drifted, re-measure before proceeding; every file:line below was exact at the baseline.
2. Execute the work packages WP0–WP5 (§4) in the dependency order given in §9. They have disjoint write scopes, so they parallelize across an agent team.
3. Each gate must start green the moment it lands (a gate that is red on day one is a broken gate — see the five findings in §3 for why that matters).
4. Before the PR: run the sabotage acceptance test (§7.4) — it is the acceptance test for the whole design.
5. Open one PR (or a small stack by WP), with the gate report attached and the PR template filled in (WP4.5).

**Constraints you inherit** (verified, do not re-derive): the machine is offline — no new crates can be fetched; the cargo registry cache has no `proptest`/`quickcheck`/`insta` (only `arbitrary-1.5.0.crate` and `libfuzzer-sys-0.4.13`, both unused). Everything below works with existing dependencies plus one dev-feature addition on the already-locked `tokio` (§4, WP3.1). `dx` (Dioxus CLI) is absent, and FR-142 forbids bundling a browser engine — so "agent watches the app run" is capped at headless `VirtualDom` + HTTP against wiremock/mock daemon/opt-in live daemon. Anything that cannot be automated is recorded as MANUAL, never faked.

---

## 1. Origin and goal

Origin: Lauren Tan's "All Code Is Slop Except Mine" (Grok Bot agent-environment design talk). The core device is the inverse **trust pyramid**:

1. codebase design / architecture (best),
2. static analysis — lint rules, types, compilers, tests, dependency-graph analyzer,
3. verification — runtime, property-based, formal,
4. prose — rules, skills, AGENTS.md,
5. human review (worst).

The method: move every repeated correction **down** the pyramid into an executable check; prefer "context through directory structure"; comments are permission slips for workarounds (they rot and cannot be enforced — prefer an API that removes the wrong option, or a lint error naming the root cause); verification should read artifacts, not diffs; and the ordering matters — improve the code agents learn from → make constraints executable → strong behavior testing → only then automate the outer loop.

**Goal for rustmission:** an agent's change is trustworthy because the repository mechanically proves it, not because the diff looked fine. Every rule that today exists as prose (`docs/`, `.specify/memory/constitution.md`, the `src/ui/mod.rs` doc comment) becomes either an executable gate or an explicitly recorded human-only gap. `scripts/gate.sh` becomes the single definition of done.

**Success criteria:**

1. `scripts/gate.sh` exits 0 on a clean checkout; `--fast` under 3 minutes locally.
2. `cargo test --all-targets`: 0 failed (today 1 environmental failure), ignored = exactly the 6 live-daemon tests; no test writes outside the workspace.
3. Every gate has a positive control (must scan ≥ N real files) and a negative self-test (a synthetic violation must be detected) — no gate can pass vacuously.
4. The sabotage acceptance test (§7.4): each injected violation fails the gate suite with a message naming rule + `file:line`.
5. `docs/validation.md` F4 becomes VALIDATED with a resolving test; every unprovable row is downgraded to MANUAL with a Findings entry — never deleted.

Pyramid mapping (what this plan builds):

| Layer | Today | After this plan |
| --- | --- | --- |
| 1. Codebase design | layers in prose only; `transmission/map.rs` mixes RPC mapping, request builders, and user-input parsing; clipboard calls leak into UI | `src/domain/` extracted; import-graph gate over real source |
| 2. Static analysis | fmt+clippy green; bans by habit only | crate-root deny lints; `#[expect(reason)]`; comment ratchet; architecture guard; clippy.toml for verified-unused methods |
| 3. Verification | wiremock transport tests, headless `VirtualDom` budget test, 6 ignored live tests; poll cadence untested; F4 open | poll-cadence tests, F4 closed, seeded property tests, headless UI behaviour tests, claims gate |
| 4. Prose | rich docs, no `AGENTS.md` | `AGENTS.md`, `docs/gates.md`, `docs/feature-map.md`, `.agents/skills/`, all gated |
| 5. Human review | reads diffs | reads `target/gate-report.md` + feature-map coverage |

---

## 2. Verified baseline (2026-11-18, commit 78dbc39)

All numbers below were measured, not assumed. Re-verify before implementing.

- **Toolchain:** rustc/cargo 1.99.0 (`b940084d7` / `5f94df478`). `dx` absent. Offline: `cargo metadata --offline` works; no proptest/quickcheck/insta available.
- **fmt/clippy:** `cargo fmt --all -- --check` clean; `cargo clippy --all-targets -- -D warnings` clean (one benign future-incompat note about `block v0.1.6`).
- **Tests:** `cargo test --all-targets` — exactly **one** failure, environmental: `tests/settings.rs::removing_the_active_profile_forgets_its_certificate_and_pem` panics at `tests/settings.rs:518` (`std::fs::write` to `persist::settings::certs_dir()` — the real `~/Library/Application Support/info.theways.rustmission/certs`, blocked by a workspace-write sandbox). Not a product bug; WP0 removes the class. Everything else passes (settings round-trips, indexer priority/order, certs round-trip, window bounds clamp, debounce, watch-folder/update flags). Historical full-suite size per docs: 265 passed / 6 ignored.
- **Production panic surface** (src/, truncated at first `#[cfg(test)]`): `.unwrap()` = 0; `.expect(` = 1 — `src/runtime.rs:47` `.expect("the worker runtime must start")`; `panic!`/`unreachable!`/`println!`/`eprintln!`/`dbg!` = 0. All 170 unwraps live inside `#[cfg(test)]` modules. → a hard production ban costs one fix.
- **`#[allow(...)]` in src:** 3 — `src/ui/table.rs:537`, `src/transmission/session.rs:961` (both `clippy::too_many_arguments`), `src/transmission/types.rs:784` (`clippy::large_enum_variant`).
- **Comments:** 359 production `//` comments (excluding `//!`, `///`, `// reason:`, `// SAFETY:`). Permission-slip phrases: 2 real hits — `src/transmission/session.rs:358` ("The profile already trusts the certificate that just failed"), `src/transmission/client.rs:776` ("The directory string types are UTF-8-compatible in practice"). No TODO/FIXME/HACK/XXX anywhere in src/tests.
- **Existing constitution violation:** `arboard::Clipboard::new()` called directly in the view layer — `src/ui/details/info.rs:89`, `src/ui/menu.rs:565`, `src/ui/search.rs:296`. The constitution says "Platform-specific calls MUST stay in `platform/`" and `platform/` has wrappers for dialogs (`pick_torrent_file`, `pick_folder`, `open_path`, `reveal_path`) but none for the clipboard. Prose has been silently tolerating this — exactly the slop this plan exists to kill.
- **Subprocess use (all legitimate, all in `platform/`):** `src/platform/magnet.rs:78` (`Command::new("reg")`, Windows), `src/platform/files.rs:24` (`Command::new("open")`, macOS), `src/platform/files.rs:33` (`Command::new("explorer")`, Windows). → a global clippy ban on `Command::new` would be wrong; it must be a layer rule.
- **Verified unused everywhere (safe for clippy.toml `disallowed-methods`):** `std::env::set_var`, `std::env::remove_var`, `std::mem::transmute` — zero hits in src and tests.
- **tokio:** `Cargo.toml` has `tokio = { version = "1.53.3", features = ["rt-multi-thread", "macros", "sync", "time", "net", "io-util"] }` — no `test-util`. `tokio-macros` is already locked and cached, so adding a dev-dependency feature on the same locked version resolves offline.
- **Parse/view types:** `MetainfoView` at `src/transmission/types.rs:639–650` (holds `Vec<TorrentFileEntry>`); `TorrentFileEntry` also in `types.rs`; `parse_torrent_bytes` (`src/transmission/map.rs:1053`) and `parse_magnet` (`src/transmission/map.rs:1100`) both return `Result<MetainfoView, String>`. → the domain extraction must move these types, not just the functions (§3, Finding 4).
- **Worker loop:** `src/transmission/session.rs` — `start()` at :109–117 spawns on the shared `runtime()`; `poll_loop` at :962; `FULL_RECONCILE` = 30 s at :37; `DETAILS_INTERVAL` = 2 s at :40; `MissedTickBehavior::Delay` at :974 and :1121; `list_poll_shape` at :941; `RefreshChannel` (manual refresh hand-off) around :117–141; command dispatch in `Worker::handle`. The cadence behaviour has **no automated test** today.
- **F4 (open finding):** `auto_remove_torrents` success path untestable because the mock `torrent-add` omits the added id; a wiremock test closes it (WP3.2).
- **Budgets:** F1 idle RSS 104.27 MiB > 80; F2 loaded RSS 155–157 MiB > 150; F3 payload 2,185,443 B > 2,097,152 B. `tests/budgets.rs` measures in-process `apply_snapshot(full/delta)` + `visible()` with `VirtualDom` + `NoOpMutations`, asserts the 16 ms bound in release only, prints `budget:debug_build=1` in debug. OS-level numbers come from `scripts/measure_budgets.sh` running the real app. These are two different kinds of measurement and are handled differently (§3, Finding 3).
- **CI:** `.github/workflows/ci.yml` — one ubuntu job (apt webkit2gtk-4.1/gtk3/appiator/xdo/ssl/dbus; fmt --check; clippy -D warnings; cargo test --all-targets). No cache, no macOS job (the product is macOS-first and `src/platform/**` is CI-untested), no report artifact.
- **Existing executable-prose precedent:** `tests/scope_guard.rs` (572 lines) walks src/tests/assets/manifests/workflows and enforces FR-138..142 with helpers `walk_tree`, `collect_dir`, `read_file`, `code_lines`, `strip_slash_comment`, `token_hits`, `substring_hits`, `path_component_hits`, `command_program`, `assert_no_hits`, plus a positive control (`walked_tree_is_complete_and_non_empty`) and `guard_can_see_every_comment` (no block comments allowed). It does NOT enforce layer boundaries, banned APIs, comment policy, or doc↔code consistency — that is this plan's job.
- **Live tests:** 6 `#[ignore = "requires a live Transmission daemon; run scripts/live_tests.sh"]` in `tests/live_daemon.rs`; `scripts/live_tests.sh` exits 2 without `TRANSMISSION_HOST`. They stay opt-in forever.
- **Missing files:** `AGENTS.md`, `clippy.toml`, `rust-toolchain.toml` (deliberately not created — see WP0.2), `Makefile`/`xtask`. The manifest references `.dsh/skills` but files live in `.agents/skills` (cosmetic drift, fixed in WP4.3).
- **`Cargo.toml` `rust-version = "1.76"`** is a stale claim — the dependency set needs 1.89 (documented in the repo's own decisions).
- **Import graph facts** (needed to make the layer gate start green):
  - `src/ui/**` → `crate::transmission::session::CommandSender` (17 sites); `crate::transmission::types::{Command, ConnectionState, TorrentAction, TorrentId, TorrentSource, DetailsPayload, DetailsView, InfoRow, InfoSection, NoticeKind, MetainfoView, UploadOptions, Tracker, CertificateDescription, Bucket, TorrentRow, TorrentStatus, Peer}`; `crate::transmission::map::{file_tree, FileTreeRow}` (`src/ui/details/files.rs:15`); `crate::transmission::map::{file_tree, parse_magnet, parse_torrent_bytes, FileTreeRow}` and `crate::transmission::map::decode_metainfo_base64` (production, `src/ui/modals/add.rs:12` and `:41`); `crate::persist::settings::{Settings, SettingsStore, ServerProfile, TlsSecurity, SavedLocation, Column, ColumnKey, ResizeMode}`; `crate::indexer::{types::{Command, Secret, IndexerCaps, IndexerState, CapsLimits}, session::CommandSender, catalog::PRESETS}`; `crate::platform` (4 sites) + `crate::platform::chrome`.
  - `src/ui/table.rs:923` `use crate::transmission::map::torrent_row` is inside `#[cfg(test)]` at :918 (test-only edge, allowed to keep).
  - `src/state.rs` → indexer::types, persist::settings, transmission::session::CommandSender, transmission::types (torrent_row/torrent_rows only in its test module at :1321).
  - `src/app.rs` → indexer::session, indexer::types::Event, persist::settings, platform (+platform::magnet), route::Route, state, transmission::session::{CommandSender, EventStream}, transmission::types, ui.
  - `src/platform/{magnet.rs:89, mod.rs:32}` call `crate::transmission::map::{parse_magnet, encode_metainfo_base64}` — becomes `crate::domain` after WP2.1.
  - Only `src/transmission` and `src/indexer` name `reqwest`. `src/main.rs` names platform crates (legitimately — it is the process wrapper).
  - `src/transmission/map.rs` (1725 lines) mixes: RPC-doc→view mapping (`torrent_row(s)`, `info_details`, `details_payload`, `file_entries` :665, peers, trackers), request builders (`action_request`, `add_request`, `add_metainfo_request`, `add_follow_up`, `tracker_*_request`, `unwanted_indexes` :1459), and user-input parsing (moves to domain in WP2.1).

---

## 3. Review findings (defects found in the first draft — do not reintroduce them)

1. **A hard gate contradicted measured reality.** "Only `platform/` may name platform crates" fails on day one: three UI files call `arboard` directly (§2). Fix: add `platform::copy_to_clipboard`, migrate the 3 sites, THEN turn the hard edge on. This removes the wrong option rather than blessing the drift with an allowlist entry, and it repairs a live constitution violation.
2. **A global clippy ban on `std::process::Command::new` would fail.** It is used legitimately inside `platform/` (§2). `clippy.toml` only bans what is verified unused everywhere (`env::set_var`, `env::remove_var`, `mem::transmute`); subprocess spawning becomes a layer-scoped rule in the architecture guard (only `src/platform/**` may spawn).
3. **The budget "ratchet" conflated in-process and OS-level measurement.** CI can assert main-thread work (`tests/budgets.rs`, 16 ms) but cannot observe RSS/payload of the real app. Fix: split — in-process bound stays in `tests/budgets.rs`; OS-level baselines go to a committed `docs/budget-baseline.json` compared by `scripts/measure_budgets.sh --compare` on the release cadence, never claimed by CI.
4. **The domain extraction had a backwards type dependency.** `parse_magnet`/`parse_torrent_bytes` return `MetainfoView` (`transmission/types.rs:639`), which holds `Vec<TorrentFileEntry>`. Moving only the functions would make the pure layer import from transport. Fix: `MetainfoView` and `TorrentFileEntry` move INTO `src/domain/`; `transmission::{types,map}` import them from `crate::domain` (transport → pure is an allowed edge); UI import sites switch to `crate::domain`. No re-exports — the old door closes.
5. **An env-var test override would be a race and a self-ban violation.** `std::env::set_var` from parallel test threads is UB-adjacent, and the plan simultaneously bans `set_var` via clippy. Fix: `config_dir()` checks an in-process `OnceLock<PathBuf>` override first (set once by a test helper), then an optional read-only `RUSTMISSION_CONFIG_DIR` env var (for manual throwaway-HOME runs, as documented in `docs/validation.md`), then `directories::ProjectDirs`. Nothing ever calls `set_var`.

Smaller corrections already folded in: paused-clock tests need tokio `test-util` (add as a dev-dependency feature on the locked version — resolves offline; contingency: inject a `PollTiming` struct into the worker for tests); the PR template must not ask to paste `target/gate-report.md` (gitignored — ask for the CI run or local summary); N1 (0-byte lock file `info.theways.rustmission` left in CWD by non-bundled runs) is recorded as a known issue, not fixed here.

---

## 4. Work packages

### WP0 — green baseline, hermetic, one command

- **0.1 Hermetic config dir.** `src/persist/settings.rs::config_dir()` (:34): check in-process `static CONFIG_OVERRIDE: OnceLock<PathBuf>` first, then the `RUSTMISSION_CONFIG_DIR` env var (read-only, `std::env::var`), then `directories::ProjectDirs`. Test helper `tests/common::hermetic_config()` sets the override once to a tempdir kept alive for the process. Fixes the one failing test (`tests/settings.rs:518`) and guarantees the suite never writes to the real config dir on any machine or sandbox.
- **0.2 Truthful MSRV.** `Cargo.toml`: `rust-version = "1.89"`. Deliberately do NOT add `rust-toolchain.toml` (the offline machine's installed toolchain wins; a pin to a not-installed version would break `cargo` entirely). Record the decision in `docs/DECISIONS.md`.
- **0.3 `scripts/gate.sh`.** The single definition of done: `cargo fmt --all -- --check` → `cargo clippy --all-targets --offline -- -D warnings` → `cargo test --all-targets --offline` → write `target/gate-report.md` (git sha, toolchain, per-gate PASS/FAIL, test counts, ignored list, budget-baseline age). `--fast` skips budgets and the release build. Always writes the report; exits non-zero on first failure.

### WP1 — static analysis that cannot rot

- **1.1 Panic ban (production only).** `src/lib.rs` and `src/main.rs` gain `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable, clippy::todo, clippy::unimplemented, clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro))]`. Unit-test compilation runs under `cfg(test)` so the 170 test unwraps are untouched; integration-test compilation denies production code. Measured cost: one fix (1.2).
- **1.2 Fix the lone production expect.** `src/runtime.rs:47` `.expect("the worker runtime must start")` → `match` + `tracing::error!` + `std::process::exit(70)`. A runtime that cannot start must fail loudly as a process, not masquerade as a test-only unwrap.
- **1.3 `#[allow]` → `#[expect(lint, reason = "…")]`** at the three sites (§2). `#[expect]` self-revokes: when the lint stops firing, `-D warnings` fails the build on `unfulfilled_lint_expectations`, so stale permissions cannot rot. New gate: no `#[allow(` anywhere in `src/`.
- **1.4 `clippy.toml`** with `disallowed-methods` = `std::env::set_var`, `std::env::remove_var`, `std::mem::transmute` — all verified unused, including tests. Nothing else: subprocess and platform-crate rules are layer-scoped and belong to the architecture guard (Finding 2).
- **1.5 Comment policy (ratchet, not churn).** In the architecture guard: deny permission-slip phrases in production `//` comments (case-insensitive: `for now`, `temporar(y|ily)`, `workaround`, `hack`, `should be fine`, `in practice`, `TODO`, `FIXME`, `XXX`, `probably`, `hopefully`, `at some point`) — fix the two real hits (`src/transmission/session.rs:358`, `src/transmission/client.rs:776`) by rewording, not by deleting information. `MAX_PRODUCTION_COMMENTS = 366` ratchet asserted `<=`; `AGENTS.md` states: lower it when you remove a comment; raising it requires a `docs/DECISIONS.md` entry. `#[ignore]` in tests/src must carry `= "reason"` (already true; the gate keeps it true).

### WP2 — the boundary becomes code

- **2.0 Clipboard wrapper (Finding 1).** Add `platform::copy_to_clipboard(&str) -> Result<(), String>` wrapping `arboard`; migrate `src/ui/details/info.rs:89`, `src/ui/menu.rs:565`, `src/ui/search.rs:296`; `arboard`'s only remaining user is `src/platform/`. Record the fixed constitution violation in `docs/DECISIONS.md`.
- **2.1 Extract `src/domain/`** (pure: no reqwest, no tokio, no dioxus, no I/O). Move from `src/transmission/map.rs` into `src/domain/{mod,bencode,magnet,metainfo,tree}.rs`: `parse_magnet` (:1100), `parse_torrent_bytes` (:1053), `is_torrent_bytes`, `link_kind` (:1185), `hex` (:959), `base32_decode` (:967), `skip_bencode` (:906), `info_span` (:934), `torrent_files` (:988), `decode_metainfo_base64` (:1706), `encode_metainfo_base64` (:1714), `file_tree` (:1694), plus types `FileTreeRow` (:1556), `MetainfoView`, `TorrentFileEntry` (Finding 4 — the types move WITH the parsers). `map.rs` keeps the RPC-doc→view mapping and request builders, importing the shared types from `crate::domain`; `unwanted_indexes` stays in map (transport concern, consumed by add_follow_up). Update production call sites — `src/ui/details/files.rs:15,18`, `src/ui/modals/add.rs:12,14,41`, `src/platform/magnet.rs:89`, `src/platform/mod.rs:32` — and tests — `tests/add_parse.rs:7–10`, `tests/transmission_map.rs:6–8`. Pure code motion, no logic edits: `tests/add_parse.rs` and `tests/transmission_map.rs` are the exact behavioural harness; full suite green before and after.
- **2.2 `tests/architecture_guard.rs`.** Extract the walking/scanning harness from `tests/scope_guard.rs` (`walk_tree`, `collect_dir`, `read_file`, `code_lines`, `strip_slash_comment`, `token_hits`, `substring_hits`, `path_component_hits`, `command_program`, `assert_no_hits`) into `tests/common/repo.rs` (`#![allow(dead_code)]` like `tests/common/mod.rs`); keep scope_guard's six existing tests behaviourally identical. New guard tests:
  - Classify each `src/**/*.rs` by top-level module into layers: **view** (ui, state, app, route), **pure** (format, domain), **transport** (transmission, indexer), **disk** (persist), **os** (platform), **wrapper** (main, lib, runtime). Production region only — truncate each file at the first `#[cfg(test)]`, same rule as the baseline measurement.
  - **Hard never-edges** (no allowlist escape): view may not name `reqwest`, `tokio::sync`, `keyring`, `directories`, `rfd`, `arboard`, `notify_rust`, `single_instance`, `auto_launch`, `open`, `std::process::Command`, `crate::transmission::{map,client,fetch}`, `crate::persist::secrets`; only transport may name `reqwest`; only os may name platform crates and `std::process::Command`; disk may not name transport/view/os; transport may not name view; pure may not name anything outside `crate::domain`/`crate::format`.
  - **Observed-edge allowlist ratchet**: every sanctioned edge is listed with a one-line justification (`ui → transmission::session::CommandSender` "the UI sends commands"; `ui → transmission::types` "view models only"; `ui → persist::settings` "the settings store is the sanctioned disk API"; `ui → indexer::{types,session,catalog}`; `ui → platform` "the wrapper layer"; `state → persist::settings`, `state → transmission::session::CommandSender`, `state → transmission::types`, `state → indexer::types`; `app → …` same family; `platform → domain` "pure parsing"; `transport → pure` …). A NEW edge fails until a human adds it with a justification — the default is closed. This is the mechanism that actually stops slop.
  - Positive control (must scan > 40 real files), negative self-test (a synthetic in-memory `use reqwest::Client;` classified as view MUST be flagged; an unlisted synthetic edge MUST be flagged), and every failure message names rule + `file:line` + the sanctioned alternative.
- **2.3 `docs/architecture.md` layer matrix** sourced from the guard's constants, with the note "source of truth: `tests/architecture_guard.rs`" — prose and code cannot drift silently.
- **2.4 `docs/feature-map.md` + gate.** Every file under `src/ui/**` mapped to: user-facing surface name, owning component, state slice, event source, covering test(s) — the talk's "shared vocabulary" device, so "the thingy in the left sidebar" resolves to `sidebar.rs::filter_row`. Gate: every `src/ui/**` file appears exactly once; every referenced path exists; every referenced test name resolves to a real `fn`.

### WP3 — prove behaviour

- **3.1 Poll-cadence tests (the biggest gap).** Add `pub fn start_in(handle: tokio::runtime::Handle, store: SettingsStore) -> (CommandSender, EventStream)` to `src/transmission/session.rs`; `start()` delegates with `runtime()`. New `tests/worker_poll.rs`, `#[tokio::test(start_paused = true)]` + wiremock, against the REAL loop:
  - full list on connect; recently-active slice every `refresh_rate_ms`; full reconcile ≈ every 30 s (`FULL_RECONCILE` :37);
  - never two list requests in flight; advancing time past three ticks produces at most one catch-up request (`MissedTickBehavior::Delay` :974);
  - a mutation (pause/remove) triggers an immediate refresh before the next tick (the `RefreshChannel` path);
  - details poll every 2 s (`DETAILS_INTERVAL` :40) for the open hash only; stops on `DetailsClose`/`DetailsViewChanged`.
  - Dev-dependencies: `tokio = { version = "1.53.3", features = ["test-util"] }` — same locked version, `tokio-macros` already cached, resolves offline. Use a settings store with `automatic_updates` off so the worker never phones home in tests. Contingency if paused-time proves unworkable: inject a `PollTiming` struct into the worker for tests instead.
- **3.2 Close F4.** wiremock `torrent-add` returning a recorded-shaped `torrent-added` carrying an id + `auto_remove_torrents` on ⇒ assert the follow-up `torrent-remove` POST fires. Keep the existing "success without an id is reported as missing" test. Update `docs/validation.md` F4 → VALIDATED with the new test name.
- **3.3 Seeded property tests.** `tests/common/prng.rs` (splitmix64, fixed seeds, ~256 cases per property; zero new dependencies). `tests/property.rs`:
  - parsers never panic on arbitrary bytes/strings; on `Ok`, info hash is 40-char hex / 20 bytes, and `decode(encode(x))` round-trips;
  - `torrent_row` over generated slim documents: `percent` ∈ [0,100], status precedence total (error > paused > checking > active), speeds/ratios never negative, formatting monotone in the numeric value;
  - `file_tree`: child sizes sum ≤ parent, no row escapes the root, depth bounded;
  - `Settings::from_value` never panics on arbitrary JSON, unknown keys ignored, `load∘save` idempotent.
- **3.4 Headless UI behaviour tests.** `tests/ui_behavior.rs` using the pattern proven by `tests/budgets.rs` (`VirtualDom` + `NoOpMutations` + the real `App` root component and `AppState::new`): push `Event`s (connect → snapshot → notice → details payload) and assert on rendered markup: empty state, windowed row count, search filtering, error banner/notice toast, details tab switch, add-modal validation text. This is the closest thing to Bombadil that FR-142 permits without `dx`.
- **3.5 Budgets, honestly split (Finding 3).** In-process 16 ms bound stays in `tests/budgets.rs` (release-only; debug prints `budget:debug_build=1`, as today). Commit `docs/budget-baseline.json` = `{idle_rss_mib: 104.27, loaded_rss_mib: 156.0, payload_bytes: 2185443, measured: "2026-10-16", machine: "M3 Max, macOS 26.5.2"}`; extend `scripts/measure_budgets.sh` with `--compare docs/budget-baseline.json` exiting non-zero above baseline × 1.10; release-cadence on the same OS family, never CI. `scripts/gate.sh` reports the baseline file's age. The aspirational targets stay in the constitution; the honest baseline lives in the JSON; the delta is a recorded DECISIONS entry.

### WP4 — prose that points at the gates

- **4.1 `AGENTS.md`** (repo root): repo map, the five layers, the one command, the rule table (rule → gate id → how it fails → the fix), comment policy ("doc comments or `// reason:` only"), "`#[expect(reason)]`, never `#[allow]`", "when a correction repeats twice, add a gate in `tests/` and register it in `docs/gates.md`".
- **4.2 `docs/gates.md`**: gate id / what it prevents / enforcement point / exact failure message / fix recipe. Gated bidirectionally: every guard test appears in the index; every gate id in the index exists.
- **4.3 `.agents/skills/`**: `rustmission-gates/SKILL.md` (run + interpret `scripts/gate.sh`), `rustmission-add-protocol-method/SKILL.md` (types → map → session → event → UI → fixture + test checklist, each step naming its gate), `rustmission-feature-map/SKILL.md`. Fix the `.dsh`/`.agents` skills-path drift in the manifest.
- **4.4 Claims gate (`tests/doc_guard.rs`).** Every backticked `*.rs::name` token in a VALIDATED row of `docs/validation.md` and `docs/acceptance.md` must resolve to an existing file and a real `fn name` (search `fn <name>` in the named file, or anywhere under src/ for `module::tests::name` forms); every backticked `path.md`/`path.rs`/`path.sh` must exist; probe labels (like `` `m2.status-4` ``) are ignored by design. First run will surface drift — reconcile by DOWNGRADING unprovable rows to MANUAL/MISS with a Findings entry, never by deleting the claim.
- **4.5 `.github/pull_request_template.md`**: asks for the CI gate run (or local `scripts/gate.sh` summary — the report file itself is gitignored), the feature-map rows touched, and any new architecture-allowlist entry with its justification.

### WP5 — CI and evidence

`.github/workflows/ci.yml`: add `Swatinem/rust-cache`; split fmt / clippy / test steps with `--no-fail-fast`; add a macOS job (the product is macOS-first and `src/platform/**` is currently CI-untested); upload `target/gate-report.md` as an artifact; `concurrency: cancel-in-progress`. Linux stays the fast gate; macOS is the truth for platform code.

---

## 5. Public API / schema changes

| Change | Impact |
| --- | --- |
| `config_dir()` honours in-process override + `RUSTMISSION_CONFIG_DIR` (read-only) | Test hermeticity; documented escape hatch for throwaway runs |
| New public `src/domain/` (`MetainfoView`, `TorrentFileEntry`, parsers, `file_tree`) | Moves out of `transmission::{types,map}`; no re-exports, the old door is gone |
| `platform::copy_to_clipboard` (new fn) | `arboard` confined to `src/platform/**` |
| `transmission::session::start_in(Handle, SettingsStore)` | Additive; `start()` unchanged |
| `Cargo.toml` `rust-version` 1.76 → 1.89 | Truthful MSRV |
| dev-dep tokio `test-util` | Paused-clock tests; same locked version, offline-resolvable |
| Crate-root deny lints; `#[expect(reason)]` | Production code can no longer unwrap/expect/panic/print |
| `docs/budget-baseline.json` + `--compare` | Aspiration → honest ratchet |

No data-flow changes: the `Command`/`Event` protocol, settings schema, and RPC shapes are untouched.

---

## 6. Gate catalogue (each: positive control + negative self-test)

| G | Rule | Enforcement |
| --- | --- | --- |
| G1 | fmt clean | `scripts/gate.sh` |
| G2 | clippy `-D warnings` clean | `scripts/gate.sh` |
| G3 | no `unwrap`/`expect`/`panic`/`unreachable`/`todo`/prints in production | crate-root `cfg_attr(not(test), deny(...))` |
| G4 | no `#[allow(` in `src/`; `#[expect]` carries `reason` | architecture guard + rustc |
| G5 | no permission-slip comment phrases; comment count ≤ ratchet; `#[ignore]` carries a reason | architecture guard |
| G6 | layer never-edges hold (reqwest/platform-crates/subprocess/secrets confined to their layers); new edges need a justified allowlist entry | `tests/architecture_guard.rs` |
| G7 | every `src/ui/**` file is in the feature map with resolvable tests | `tests/doc_guard.rs` |
| G8 | VALIDATED claims resolve to real tests | `tests/doc_guard.rs` |
| G9 | `docs/gates.md` indexes exactly the guard tests that exist | `tests/doc_guard.rs` |
| G10 | poll cadence / one-in-flight / immediate refresh / details cadence | `tests/worker_poll.rs` |
| G11 | parsing + mapping + file-tree + settings invariants (seeded) | `tests/property.rs` |
| G12 | rendered UI behaves on real events | `tests/ui_behavior.rs` |
| G13 | in-process budgets (release-only bound); OS-level baseline compared on release cadence, staleness reported | `tests/budgets.rs` + `scripts/measure_budgets.sh --compare` |
| G14 | FR-138..142 scope rules (existing) | `tests/scope_guard.rs` (unchanged behaviour) |

---

## 7. Edge cases, failure modes, acceptance

### 7.1 Guard quality
- Vacuous gates are impossible: every guard asserts a minimum scan size and includes an in-memory negative fixture; a walker that returns nothing fails instead of passing.
- Mass churn is avoided: comment rules are phrase-based + ratchet (359 legitimate comments are not rewritten).

### 7.2 Environmental
- Sandbox PermissionDenied disappears via WP0.1 (nothing under the real config dir is ever written again).
- Domain-move regressions: pure code motion; `add_parse`/`transmission_map`/`budgets` suites are the harness; WP2 starts only after WP0 is green.
- Paused-time vs real sockets: wiremock serves on a real listener; tokio auto-advance fires only when the runtime parks. Contingency documented (WP3.1).

### 7.3 Claims honesty
- Claims-gate false positives avoided by resolving only backticked `*.rs::name` tokens and file paths; probe labels ignored.
- Linux/macOS divergence: the guard is path-based (works on both); platform code is covered by the new macOS CI job.
- The 6 live-daemon tests stay `#[ignore = "…"]`, never run in CI, never claimed as VALIDATED.

### 7.4 Sabotage acceptance test (run before the PR)
Inject, one at a time, and confirm each fails `scripts/gate.sh` with rule + `file:line`:
1. `use reqwest::Client;` into a `src/ui/**` file → G6.
2. `// TODO fix later` into `src/state.rs` → G5.
3. `.unwrap()` into a production fn in `src/format.rs` → G3.
4. `arboard::Clipboard::new()` into `src/ui/search.rs` → G6 (proves Finding 1's fix).
5. `#[allow(clippy::too_many_arguments)]` into `src/ui/table.rs` → G4.
6. Change a VALIDATED row's test name in `docs/validation.md` to a nonexistent one → G8.
7. Add a `use crate::persist::secrets::…;` line to a `src/ui/**` file → G6.
Revert each injection after confirming the failure message.

---

## 8. Assumptions and out of scope

**Assumptions:** offline machine (no new crates; property PRNG hand-rolled; tokio dev-feature resolves offline because the version is locked and cached); `dx` unavailable, so runtime app-watching stays MANUAL and is recorded honestly; the three budget misses become the honest baseline rather than being fixed here; the Notion page that inspired this is inaccessible to the integration — the principles come from the public talk page and its description.

**Out of scope:** new UI features; TLA+/Lean/statecharts; DevTools/CDP runtime verification (no `dx`, FR-142 forbids a bundled browser); replacing `mock_daemon.py`; real-keychain integration tests; packaging/signing; the N1 lock-file leftover (recorded, not fixed).

---

## 9. Agent-team execution guide

Dependency order and disjoint write scopes (Lead splits these across teammates; the scopes never overlap, so no locking is needed):

1. **WP0 first, alone** (files: `scripts/gate.sh`, `src/persist/settings.rs`, `tests/common/mod.rs`, `tests/settings.rs`, `Cargo.toml`, `docs/DECISIONS.md`). Everything else builds on the green baseline. Verify: full `cargo test --all-targets` green including the previously failing test.
2. **WP1** (files: `src/lib.rs`, `src/main.rs`, `src/runtime.rs`, the 3 `#[allow]` sites, `clippy.toml`, `tests/architecture_guard.rs` comment/allow portions) **‖ WP2.0** (files: `src/platform/mod.rs`, the 3 UI clipboard sites, DECISIONS) — two parallel tracks, disjoint.
3. **WP2.1 domain move** (files: new `src/domain/*`, `src/transmission/{map,types}.rs`, 4 production call-site files, 2 test files) → then **WP2.2 guard** (files: `tests/architecture_guard.rs`, `tests/common/repo.rs`, `tests/scope_guard.rs`) → then **WP2.3/2.4** (files: `docs/architecture.md`, `docs/feature-map.md`). Verify after each step: full suite + the guard itself green.
4. **WP3.1–3.2** (files: `src/transmission/session.rs`, `tests/worker_poll.rs`, `tests/rpc_client.rs`, `docs/validation.md` F4 row) **‖ WP3.3** (files: `tests/property.rs`, `tests/common/prng.rs`) **‖ WP3.4** (files: `tests/ui_behavior.rs`) **‖ WP3.5** (files: `tests/budgets.rs`, `scripts/measure_budgets.sh`, `docs/budget-baseline.json`) — four parallel tracks, disjoint file sets.
5. **WP4** (files: `AGENTS.md`, `docs/gates.md`, `tests/doc_guard.rs`, `.agents/skills/*`, manifest fix, `.github/pull_request_template.md`) — after all gate names exist (G-numbers from §6).
6. **WP5** (files: `.github/workflows/ci.yml`) last.

**Verification loop per teammate:** implement scope → run `scripts/gate.sh` (or the targeted `cargo test --test <guard>`) → fix within scope → report PASS/FAIL per gate to the Lead. **Lead before PR:** run the full `scripts/gate.sh`, run the sabotage acceptance test (§7.4), read `target/gate-report.md`, then open the PR (single PR or small stack by WP) using the WP4.5 template. If CI is available, the Linux job is the fast gate and the macOS job is the truth for `src/platform/**`.

**The one principle to keep while executing:** every rule lands as an executable check or is explicitly recorded as MANUAL — never as prose that promises something the repository cannot prove. If you find yourself writing a comment to explain a workaround, you have found a gate that is missing.
