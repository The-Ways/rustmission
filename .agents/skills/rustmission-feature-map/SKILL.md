---
name: "rustmission-feature-map"
description: "Add or repair a row in docs/feature-map.md — the one row per src/ui file that G7 checks in both directions."
compatibility: "Requires the rustmission repository and Cargo offline"
metadata:
  author: "rustmission"
  source: "docs/feature-map.md"
---

# Keep the feature map honest

`docs/feature-map.md` answers four questions for every file under `src/ui/`:
what it renders, what state it reads, what it sends, and what proves it works.
`tests/doc_guard.rs` (G7) fails when the map and the tree disagree, so a new UI
file is not finished until it has a row.

## The invariant

- One row per file, exactly once; every file under `src/ui/` (recursive,
  `*.rs`) has a row, and every row's path exists.
- The file cell is a repository-relative, backticked path:
  `` `src/ui/details/files.rs` ``.
- The last cell, **covering tests**, is the only cell G7 resolves. It holds
  either backticked `<path>::<fn>` tokens or `none — <reason>`.
- A token must name a file that exists and an `fn <name>` in it. In-file unit
  tests are written with their own path (`src/ui/indexers/form.rs::a_blank_url_…`);
  integration tests with their test file (`tests/ui_behavior.rs::add_modal_…`).
- `none` is an acknowledged gap, not a waiver: it must say what is missing, and
  it is expected to shrink.

## Add a row

1. Find the insertion point by path — rows are grouped by area (details,
   indexers, modals, settings, then the top-level files).
2. Fill the six cells as the intro describes:
   - **surface** — the user-visible thing the file owns; a module root says
     "declares submodules only".
   - **component** — the Dioxus `#[component]` names and any supporting items
     (draft struct, pure helper) defined in that file.
   - **state slice** — the `AppState` fields it reads or writes; file-local
     signals when the state is transient on purpose.
   - **event source** — the `Event`/`IndexerEvent` applied in `src/app.rs`, the
     `Command`/`IndexerCommand` a user action sends, or "no worker event".
   - **covering tests** — the real test(s) that render or exercise it. If none
     exists yet, `none — <what is not covered>`.
3. Do not invent a test name. A covering test is either already written or the
   row keeps its `none`.

## Repair a row when G7 fails

G7 prints one line per problem after
`G7: the feature map and src/ui disagree:`:

- `src/ui/x.rs: no row in docs/feature-map.md` — the file was added or the row
  was deleted. Add the row.
- `src/ui/x.rs: appears twice` — delete the duplicate; keep the fuller row.
- `src/ui/x.rs: does not exist` — the file moved or was deleted. Move the row to
  the new path, or delete it if the surface really is gone.
- `tests/a.rs::name does not resolve` — the covering test was renamed or
  removed. Point the row at the real test, or downgrade to `none — reason` if
  the coverage is genuinely gone. Never invent a replacement name.

Renaming a `#[component]` or moving a file is a map edit in the same change;
the guard does not care that the code compiles.

## Close a gap

When you write the behaviour test that covers a `none` row, replace `none — …`
with the test token in the same change and run:

```bash
cargo test --offline --test doc_guard -- --nocapture
```

That suite also carries G8 (VALIDATED claims) and G9 (gate index), so it is the
fastest way to know the documentation still agrees with the tree.
