# Milestones

Work in order. Do not start a milestone until the previous one’s checks in `docs/acceptance.md` pass. Keep each milestone’s diff reviewable.

## M0 — App shell

- `dx` project on Dioxus 0.7 desktop, `dx serve` opens a window.
- Routes `/` and `/torrents`, settings layer, theme attribute, one CSS file.
- Settings load/save with defaults and keychain trait. A fake keychain is fine in tests.
- Window bounds restore.
- `docs/DECISIONS.md` created, empty except a heading.

Done when the window opens to welcome, survives restart, and stays under the idle RSS budget with no RPC.

## M1 — RPC and connect

- `TransmissionWorker`, session header retry, basic auth, timeouts, error kinds.
- Welcome form and Connection tab. Persist a server. Connect and show the version in the footer.
- Unit tests for URL building, 409 replay, and error mapping using a local mock HTTP server (`wiremock` or `httpmock`).

## M2 — Torrent list

- Slim poll, recently-active merge, 30-second reconcile, connection-lost banner.
- Sidebar filters, search, sort, virtualized table, selection model, keyboard navigation.
- Footer totals and free space.
- Fixture tests: status text, filters, speed and byte formatting, clean names, KB/s conversion.

## M3 — Mutations

- Header actions, context menu, native menu bar, shortcuts.
- Modals: location, label, speed, ratio, delete confirm.
- Pause all / resume all.
- Optimistic UI is unnecessary. Refresh the affected ids after success.

## M4 — Add torrents

- File dialog, drag-and-drop, paste, bencode parse, add dialog, silent add, default upload options, duplicate error, auto-remove local torrent file.
- File selection on add.

## M5 — Details

- Info, files, peers, trackers.
- File tree selection and priorities.
- Tracker add, edit, remove.
- Panel height persistence.

## M6 — Settings completeness

- Every control in `docs/settings.md`.
- Column layout editor.
- Label colors and saved locations.
- Watch folder.

## M7 — Desktop integration

- Tray and close-to-tray.
- Single instance and magnet handoff.
- Protocol registration on macOS and Windows.
- Login item on macOS and Windows.
- Certificate trust modal.
- Update check.
- Bundle scripts for the three desktops.

## M8 — Budget pass

- Load a fixture of 2,000 rows through the worker and confirm the RSS and frame budgets.
- Record the numbers in `docs/DECISIONS.md`.
- Fix anything over budget before calling the app done.

## M9 — Indexers and tracker search

- Torznab wire layer: caps and search parsing, error documents, magnet synthesis, URL building.
- A second worker and the runtime it shares with `TransmissionWorker`.
- The `indexers` array in settings, its normalisation, and the `indexer:<id>` keychain accounts.
- The `/indexers` page and its add/edit form, with Test connection.
- The tracker search overlay, its per-indexer status lines and the Add hand-off.

Done when each of these passes in `docs/acceptance.md` section M9:

- an indexer added from a preset or by hand saves without a key in `settings.json`, and Test connection
  prints the tracker's own title, limits and category count;
- a search fans out to every enabled indexer, shows a failing tracker beside the results the others
  returned, drops duplicate releases, and adds one to the connected server through the normal add path;
- the local “Search torrents…” field still filters only the list;
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, `tests/scope_guard.rs`
  and `scripts/measure_budgets.sh` pass with the budgets in `docs/architecture.md` unchanged.

## Agent rules while implementing

- Match RPC field names exactly, including `file-count`, `peer-limit`, `sequential_download`, and `download-dir-free-space`. Check each name against the [Transmission RPC specification](https://github.com/transmission/transmission/blob/main/docs/rpc-spec.md).
- Write the mapping tests before the UI for that mapping.
- Do not add a feature that is not in this spec. Write it down in `docs/DECISIONS.md` and stop if a 0.7 API cannot meet a requirement.
- Keep UI components free of `reqwest`, and out of `src/transmission/` and `src/indexer/`: a UI component speaks only in `Command` and `Event` values.
- Format with `rustfmt`. Lint with `clippy -D warnings` on the library and bins.
