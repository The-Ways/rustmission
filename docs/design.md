# Visual design

**Status:** draft, for review. This document is the wireframe in words.

`docs/ui.md` fixes information architecture and behavior. This file fixes appearance. If the two
conflict, `docs/ui.md` wins on behavior and this file wins on appearance. Nothing here adds a
feature, screen, control, or setting: it only assigns values to things `docs/ui.md` already names.

Rendered reference: [`docs/mockup.html`](mockup.html) — one static file, no build step, no
dependencies. Open it in a browser or in the OS webview. **Token values in this document are
normative; the mockup must match them.** M0 extracts the mockup's `<style>` block into
`assets/app.css` and keeps the sprite as the single source SVG (constitution V).

## 1. Principles

- **Dense and quiet.** 26 px rows, hairline borders, no drop shadows except modals and toasts.
  Chrome recedes; the torrent name and the numbers carry the screen.
- **Color means status.** The saturated palette is spent on the six torrent states and the two
  action buttons. Everything else is neutral.
- **Numbers are tabular and right-aligned.** Every numeric column uses
  `font-variant-numeric: tabular-nums` so digits do not jitter between polls.
- **Text first, icons as anchors.** Icons are 16 px, 1.5 px stroke, `currentColor`, never the only
  label on an action in the header or a menu.
- **Light and dark are peers.** No affordance exists in one theme only. `system` resolves in Rust
  to `light` or `dark`; the attribute never holds the string `system`.
- **No runtime style injection** (FR-116). Every value is a custom property on `:root`. Components
  reference properties; no component writes a literal color.

## 2. Root attribute contract

The root element carries the four state attributes the settings drive, plus the state of the
window's own chrome. CSS keys off these only.

| Attribute | Values | Setting | Source |
| --- | --- | --- | --- |
| `data-theme` | `light` \| `dark` | `theme` (`system` resolved in Rust, live) | `docs/settings.md` |
| `data-size` | `small` \| `normal` \| `large` | `display_size` | `docs/settings.md` |
| `data-compact` | `true` \| `false` | `display_compact` | `docs/settings.md` |
| `data-sidebar` | `expanded` \| `collapsed` | `ui.sidebar_collapsed` | `docs/ui.md` |
| `data-titlebar` | `overlay` \| `plain` | the window, not a setting: macOS, and not full screen | `docs/ui.md` |

`data-size` sets the root font size (12 / 13 / 15 px). Row height is derived from `data-size` and
`data-compact` per §6. Column widths come from settings as inline custom properties on the
`<col>` elements, not from stylesheet rules.

`data-titlebar="overlay"` raises `--titlebar-inset` to `78px`; every other window leaves it at
`0px`. It is the leading space the window's top row and the settings header leave for the traffic
lights the system draws over them (`docs/ui.md` §Window chrome), so it follows the window's own
state: a full screen window, and every non-macOS window, reserves nothing.

## 3. Color tokens

Neutral surfaces and text.

| Token | Light | Dark | Used by |
| --- | --- | --- | --- |
| `--bg-app` | `#f6f7f9` | `#16181c` | window background behind panels |
| `--bg-panel` | `#eef0f3` | `#1c1f24` | sidebar, details panel, status footer |
| `--bg-surface` | `#ffffff` | `#212429` | table body, action header, modals, menus |
| `--bg-hover` | `#e8ebef` | `#2a2f36` | row hover, sidebar item hover, button hover |
| `--bg-active` | `#dee2e8` | `#333941` | pressed button, pressed menu item |
| `--bg-selected` | `#d8e6fb` | `#24384f` | selected rows while the table has focus |
| `--bg-selected-idle` | `#e6e9ee` | `#2a2f36` | selected rows while focus is elsewhere |
| `--bg-sunken` | `#eceff3` | `#191c20` | progress track, input backgrounds, code-ish fields |
| `--border` | `#d9dde3` | `#2f343b` | hairlines: row separators, panel edges, input borders |
| `--border-strong` | `#c2c8d0` | `#3d444d` | modal edges, menu edges, focused input border |
| `--text-primary` | `#1c2024` | `#e6e9ed` | torrent names, headings, values |
| `--text-secondary` | `#4a5259` | `#b3bac2` | column headers, labels, secondary metadata |
| `--text-muted` | `#737c85` | `#8b939c` | footer text, counts, timestamps, placeholder |
| `--text-disabled` | `#a3abb3` | `#5c646d` | disabled buttons and menu items |
| `--accent` | `#2f6fd0` | `#4d8df0` | focus ring, links, active sidebar item, checkbox fill |
| `--accent-text` | `#ffffff` | `#0d1117` | text on `--accent` |

Status colors. These are the only saturated colors in the UI. Mapping of state to token is fixed by
`docs/architecture.md` and is not a per-screen choice.

| Token | Light | Dark | State |
| --- | --- | --- | --- |
| `--st-downloading` | `#1f6feb` | `#58a6ff` | Downloading, Verifying |
| `--st-seeding` | `#b45309` | `#f0a04b` | Seeding |
| `--st-queued` | `#8a6d00` | `#e3b341` | Queued to Download, Queued to Verify, Queued to Seed |
| `--st-error` | `#c0392b` | `#f0836f` | any row with `error != 0` |
| `--st-complete` | `#1a7f4b` | `#56d364` | Completed and stopped |
| `--st-stopped` | `#6b7280` | `#9aa4af` | Stopped and incomplete |

Derived status surfaces.

| Token | Light | Dark | Used by |
| --- | --- | --- | --- |
| `--progress-track` | `--bg-sunken` | `--bg-sunken` | progress bar track |

The progress bar fill is `background: var(--row-status)` on the fill element. It is deliberately not
a `--progress-fill` token: a custom property declared at `:root` that references `--row-status`
substitutes on `:root`, where no row status exists, and then inherits as invalid.

Actions and feedback.

| Token | Light | Dark | Used by |
| --- | --- | --- | --- |
| `--action-start` | `#1f7a4d` | `#2ea043` | Start button background |
| `--action-stop` | `#b33a2e` | `#cf4033` | Pause button background |
| `--action-text` | `#ffffff` | `#ffffff` | text and icon on both action buttons |
| `--danger` | `#c0392b` | `#f0836f` | destructive menu item, delete confirm button |
| `--toast-bg` | `#ffffff` | `#24282e` | toast surface |
| `--toast-error` | `--st-error` | `--st-error` | toast left rule and icon |
| `--toast-success` | `--st-complete` | `--st-complete` | toast left rule and icon |
| `--banner-bg` | `#fdecea` | `#3a2320` | "Connection lost!" banner |
| `--banner-text` | `#8c2f22` | `#f0b0a4` | banner text and icon |
| `--chip-hue` | per label | per label | label chip; hue from the label string, overridable per server |

Label chip text is `hsl(<hue> 62% 30%)` on light and `hsl(<hue> 62% 72%)` on dark, over a
background of `hsl(<hue> 62% 45%)` at 14 % alpha. A per-server override replaces the hue only.

## 4. Typography

| Token | Value | Used by |
| --- | --- | --- |
| `--font-ui` | `system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif` | everything |
| `--font-mono` | `ui-monospace, SFMono-Regular, Menlo, Consolas, monospace` | info-hash display in the details panel, tracker URLs |
| `--fs-root` | `12px` \| `13px` \| `15px` | set by `data-size` |
| `--fs-body` | `1em` | torrent names, values |
| `--fs-meta` | `0.846em` (11 px at normal) | footer, counts, timestamps, chips |
| `--fs-title` | `1.077em` (14 px at normal) | modal titles, welcome heading |
| `--fw-regular` / `--fw-medium` / `--fw-semibold` | `400` / `500` / `600` | body / headers and buttons / headings |
| `--lh-tight` | `1.25` | table rows, buttons |
| `--lh-normal` | `1.45` | modal and settings body text |

Column headers, sidebar section headers, and the status footer are `--fs-meta` at
`--fw-semibold`/`--fw-medium` in `--text-secondary`/`--text-muted`. The welcome heading uses
`--fs-title` at `--fw-semibold`.

## 5. Space, radius, hairlines

| Token | Value | Used by |
| --- | --- | --- |
| `--sp-1` … `--sp-6` | `2px`, `4px`, `6px`, `8px`, `12px`, `16px` | all padding and gaps |
| `--sp-7` | `24px` | welcome form, settings section spacing |
| `--radius-sm` | `3px` | inputs, buttons, chips' containers |
| `--radius-md` | `5px` | modals, menus, toasts |
| `--radius-pill` | `999px` | label chips, count badges |
| `--hairline` | `1px solid var(--border)` | separators |
| `--focus-ring` | `2px solid var(--accent)` with `outline-offset: 1px` | keyboard focus on every interactive element |
| `--shadow-modal` | `0 8px 24px rgb(0 0 0 / 0.18)` light, `rgb(0 0 0 / 0.55)` dark | modals, menus, toasts |
| `--dur-fast` / `--dur-med` | `100ms` / `160ms` | hover and press transitions, modal fade |
| `--ease` | `cubic-bezier(0.2, 0, 0.2, 1)` | all transitions |
| `--icon-size` | `16px` | every icon |
| `--icon-stroke` | `1.5` | every icon |

No other component sets its own duration, radius, or shadow. Row hover and selection change
background only, with no transition (a transition on 2,000 windowed rows is visible jitter).

## 6. Metrics

Row height, derived from `data-size` × `data-compact`. Constant per combination, as
`docs/architecture.md` requires for windowing.

| `data-size` | normal rows | `data-compact="true"` rows |
| --- | --- | --- |
| `small` | 24 px | 20 px |
| `normal` | 26 px | 22 px |
| `large` | 30 px | 26 px |

| Token | Value | Notes |
| --- | --- | --- |
| `--header-h` | same as row height | action header; 40 px at `normal` non-compact |
| `--footer-h` | `24px` | status footer |
| `--sidebar-w` | `200px` | expanded |
| `--sidebar-w-collapsed` | `44px` | icon rail |
| `--col-min-w` | `48px` | minimum column width after a drag |
| `--resize-handle-w` | `5px` | column border drag target, wider than the hairline |
| `--details-min-h` | `160px` | from `docs/ui.md` |
| `--details-max-h` | `70vh` | from `docs/ui.md` |
| overscan | `8` rows | windowing overscan; a Rust constant, not a CSS token |

## 7. Component inventory

Every component below appears in the mockup. "States" lists what must be visibly distinct.

| Component | States | Key tokens |
| --- | --- | --- |
| Action button | default, hover, active, disabled, focus | `--bg-hover`, `--bg-active`, `--text-disabled`, `--focus-ring` |
| Start / Pause button | default, hover, active, disabled | `--action-start`, `--action-stop`, `--action-text` |
| Icon button | default, hover, active, focus | `--text-secondary`, `--bg-hover` |
| Menu button (More, Labels) | default, open, disabled | `--bg-active` when open |
| Context menu / dropdown | default, hover, disabled, destructive, separator, shortcut column | `--bg-surface`, `--border-strong`, `--shadow-modal`, `--danger` |
| Sidebar item | default, hover, active (current filter), focus | `--accent`, `--bg-hover`, `--bg-selected` |
| Sidebar section header | with and without a collapse chevron | `--text-secondary`, `--fs-meta` |
| Count badge | zero, non-zero | `--text-muted`, `--bg-sunken`, `--radius-pill` |
| Label chip | hue-derived, overridden, "No label" | `--chip-hue` |
| Status text | six status colors | `--st-*` |
| Progress bar | six status colors, indeterminate (queued) | `--progress-track`, `--row-status` |
| Table header cell | default, hover, sorted asc, sorted desc, resizing | `--text-secondary`, `--accent`, `--resize-handle-w` |
| Table row | default, hover, selected (table focused), selected (focus elsewhere), keyboard-focused | `--bg-hover`, `--bg-selected`, `--bg-selected-idle`, `--focus-ring` |
| Details panel | open, resizing, tab active, first-load spinner, inline error | `--bg-panel`, `--details-min-h` |
| Tabs | default, hover, active, focus | `--accent` underline |
| Modal | default, destructive confirm, focus trapped | `--bg-surface`, `--shadow-modal`, `--danger` |
| Toast | error, success, hover-to-hold, stack of 3+ | `--toast-bg`, `--toast-error`, `--toast-success` |
| Banner | connection lost, slow sync (status-bar note only) | `--banner-bg`, `--banner-text` |
| Form controls | text, password, select, checkbox, toggle, number, invalid, disabled, read-only | `--bg-sunken`, `--border`, `--accent`, `--text-disabled` |
| Empty state | zero torrents, no details selection, no search results | `--text-muted` |
| Loading state | spinner + "Loading…" for details tabs | `--text-muted`, animated `--icon-size` spinner |
| Inline error | RPC message in a details tab | `--st-error` |
| Status footer | default, with free space, without free space | `--footer-h`, `--text-muted` |

The native menu bar and the tray menu are OS-drawn and are not styled here.

## 8. Icon inventory

One source SVG sprite, referenced with `<use href="#icon-name">`. Adding an icon means adding a
symbol to that file, never inlining a path in a component.

| Icon | Used by |
| --- | --- |
| `play` | Start button, Start menu item |
| `pause` | Pause button, Pause menu item |
| `stop-circle` | Stopped status pip |
| `circle-down` | Downloading status pip, Down column |
| `circle-up` | Seeding status pip, Up column |
| `clock` | Queued status pip |
| `check-circle` | Completed status pip, success toast |
| `alert-circle` | Failed status pip, error toast, inline error |
| `spinner` | loading states, slow-sync note |
| `ellipsis` | More menu |
| `tag` | Labels menu, Set Label |
| `gear` | Settings button, Preferences |
| `search` | search field |
| `panel-left` | sidebar collapse |
| `globe` | Trackers section, Tracker column |
| `file` | Files tab, file tree |
| `users` | Peers tab |
| `x` | close details, dismiss toast, remove tracker |
| `plus` | Add tracker |
| `pencil` | edit tracker, rename server |
| `trash` | remove tracker, Remove Torrent and Local Data |
| `rotate-ccw` | reset path to default, Verify |
| `chevron-down` / `chevron-up` | menus, sort direction |
| `chevron-right` | collapsed sidebar flyout affordance |
| `folder` | saved locations, Set Location |
| `magnet` | magnet source in the add dialog |
| `grip` | details panel resize handle, column resize affordance |
| `arrows-up-down` | Move Up Queue, Move Queue Down |

The application icon is separate: one source asset, packaged per platform (FR-131).

## 9. Empty, loading, and failure states

| State | Appearance |
| --- | --- |
| Connected, zero torrents | Empty table body, sidebar counts at `0`, footer totals at zero. No illustration, per `docs/ui.md`. |
| No search results | One centered `--text-muted` line: "No torrents match." Table header stays. |
| Details, nothing selected | `--text-muted` line: "Select a torrent to view its details." |
| Details tab, first load | Spinner + "Loading…", centered, `--text-muted`. |
| Details tab, RPC failure | `--st-error` icon and the RPC message, inline. |
| Connection lost | Banner pinned above the table, last rows retained, `--banner-bg`. |
| Slow sync | Footer note only, never a modal: spinner + "Slow sync…" in `--text-muted`. |
| Disconnected Actions menu | Menu opens with a single disabled item, "No actions available". |

## 10. Focus and keyboard

- Focus is always visible: `--focus-ring`, 2 px, offset 1 px. Never `outline: none` without a
  replacement.
- The table is one focus target. The focused row carries the ring; arrow keys move it and scroll it
  into view. A focused row and a selected row are visually distinct and can coexist.
- Modals trap focus and restore it to the invoking control on close.
- The search field, the header buttons, the sidebar items, and the footer are reachable in that
  order from the table.

## 11. Intentionally unspecified here

These stay open for the implementer, and are the only visual decisions not fixed by this document:
the exact column widths per server (they come from settings), the label-hue hash function, the
welcome-screen form width, and the tray icon's pixel design. Anything else that needs a value should
be added to §3–§6 rather than written as a literal in a component.

## 12. Extraction path into `assets/app.css`

1. Copy the mockup's `<style>` block into `assets/app.css`, stopping at the `/* mockup chrome only */`
   marker. Everything above it is app CSS and contains no literal colour; the few rules below it are
   review chrome and are not extracted.
2. Move the sprite out of `docs/mockup.html` into the single source SVG under `assets/`.
3. Delete the mockup's review toolbar, its stage captions, and its `<script>`. The toolbar is
   review chrome, not app UI. The attribute toggling the script performs is the same contract as
   §2; the real app sets those attributes from settings.
4. Keep `docs/mockup.html` in the repository as the visual reference and re-check it when tokens
   change.

## 13. Acceptance hooks to add to `docs/acceptance.md`

`docs/acceptance.md` currently contains no visual check, so none of the above is enforced. Add:

- M0: `assets/app.css` contains every token in §3–§6; no component rule uses a literal color.
- M0: the window renders in both themes and all three `display_size` values with no clipped rows.
- M2: 2,000-row fixture at `large` + non-compact still meets the frame budget (§6 row heights).
- Every milestone: no `style=` attribute in `src/ui/` except the per-server column widths and the
  details panel height, which are settings-derived.
