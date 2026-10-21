# Contract: UI (routes, screens, columns, shortcuts)

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Date**: 2026-10-14

This is the interface contract owned by `src/ui/` and `src/route.rs`. It fixes routes, screen composition, the column table, the selection model, menus, shortcuts, and the notice/empty-state copy. `docs/ui.md` is the source of this contract.

## 1. Routes

| Route | Component | When |
| --- | --- | --- |
| `/` | `Welcome` | No connected server |
| `/torrents` | `Torrents` | Connected |
| `/indexers` | `Indexers` | The user opened the indexer manager |

Settings is a **layer over any route**, not a route of its own. Closing settings returns to the screen underneath. The tracker search overlay is a layer too: it opens over whichever route is underneath. There is no client dropdown anywhere (`docs/DECISIONS.md`, 2026-10-20).

## 2. Welcome screen

Title: "Welcome to rustmission". One form: Host, Protocol (`http`/`https`), Username, Password, Port (default `9091`), Path (default `/transmission/rpc`, with a reset button restoring that default), and Connect.

- Pasting a full URL into Host fills Protocol, Host, and Port and **locks** those controls until Host is edited again.
- Connect saves the server (new id; not default unless it is the first server), stores the password in the keychain, then connects.
- Failure stays on the form and shows the connection message. Success routes to `/torrents`.
- With `startup: "ask"`, saved servers are listed above the form.

## 3. Torrents page composition

Left to right, top to bottom:

1. **Sidebar** — status filters with counts (All, Downloading, Finished, Seeding, Stopped, Failed); a Labels section only when the server reports at least one label ("No label" plus each label; "No label" matches an empty label string; chips use a stable hue from the label string unless overridden); a Trackers section. Selecting a new status, label, or tracker **clears the current selection**. The collapse control stores `ui.sidebar_collapsed`; collapsed mode shows icons and hovering or clicking Labels or Trackers opens a flyout with the same lists.
2. **Action header** — left: Start (green, disabled with no selection), Pause (red, disabled with no selection), More menu (Pause All, Resume All — these ignore selection), Labels menu (existing labels, a text field for a new label, Clear; disabled with no selection). Right: Settings button and the search field (placeholder "Search torrents…", focused by Find).
3. **Torrent table** — §4.
4. **Details panel**, docked under the table when open — §6.
5. **Status footer** — `Transmission <version>`; down arrow with the total download speed of the filtered rows and total downloaded bytes in parentheses when non-zero; up arrow with the total upload speed and total uploaded bytes; `Free: <bytes>` when the session returned free space.

### Tracker host reduction

Each announce URL is reduced to a registrable-looking host with the regex `^[a-z]+://(?:[a-z0-9-]+\.)*((?:[a-z0-9-]+\.)[a-z]+)`, keeping capture group 1. Example: `http://tracker.example.com:6969/announce` contributes `example.com`. URLs that do not match are dropped. A tracker filter matches when any announce URL on a torrent contains the selected host string.

### Search

Fuzzy over the display name, plus a case-insensitive substring match on the info hash; the two result sets are **unioned**. Implemented in Rust (no JavaScript fuzzy library), debounced 150 ms. Filtering never changes the selection except to drop rows that are no longer visible from the shift-click anchor; selected ids are kept even when hidden, and actions operate on the selection, not the visible page.

## 4. Column table

Exactly 30 columns. "Default on" is the default enabled flag; "Sort" is the sort behaviour for that column.

| Name | Default on | Sort | Value |
| --- | --- | --- | --- |
| Name | yes | alphabetical on display name | display name |
| Size | yes | numeric desc by default on click | size |
| Down | yes | numeric | download speed, blank when not downloading |
| Up | yes | numeric | upload speed |
| Upload total | no | numeric | uploaded bytes |
| Progress | yes | numeric | bar plus `12.3%` from percent |
| Label | yes | alphabetical | chip |
| Date Added | yes | numeric | local time |
| Date Completed | yes | numeric | local time or blank |
| Peers | no | numeric | "N of M" |
| Seeds | no | numeric | "N of M" |
| Queue | no | numeric ascending, blanks last | queue position |
| ETA | no | numeric ascending, blanks last | eta |
| Ratio | no | numeric | two decimals |
| Ratio Limit | no | numeric | two decimals or blank |
| Down Limit | no | numeric | speed or blank |
| Up Limit | no | numeric | speed or blank |
| Availability | no | numeric | one decimal percent, fetched lazily |
| Remaining | no | numeric | bytes |
| Files | no | numeric | file count |
| Active Time | no | numeric | duration |
| Seeding Time | no | numeric | duration |
| Last Activity | no | numeric | local time |
| Started On | no | numeric | local time |
| Group | no | alphabetical | bandwidth group |
| Tracker | no | alphabetical | sitename or first announce |
| Wasted | no | numeric | bytes |
| Bandwidth Priority | no | numeric | Low / Normal / High |
| Private | no | alphabetical | Yes / No |
| Stalled | no | alphabetical | Yes / No |

- Clicking a header sorts; a second click flips direction; the active column shows a direction marker.
- Per-server column order and enabled flags live in settings. Drag borders to resize.
- Resize modes: `overflow` (default — pixel widths, horizontal scroll when the sum exceeds the viewport), `fixed` (pixel widths that do not change with the window; overflow scrolls), `relative` (fractions of the viewport that reflow).

### Row interactions

| Gesture | Behaviour |
| --- | --- |
| Click | select only that row |
| Cmd/Ctrl-click | toggle that row |
| Shift-click | select the inclusive range from the anchor to that row |
| Double-click | open the details panel on that torrent |
| Right-click | if the row is not selected, select only it, then open the context menu |
| Arrow Up / Arrow Down | move the single selection; with Shift, extend it; scroll the target row into view |
| Cmd/Ctrl+A | select every torrent in the current filtered list |

## 5. Menus and shortcuts

Build the menu in Rust and attach it with the Dioxus 0.7 desktop menu API. If that API cannot express a native menu bar on a platform, draw the same items in a custom bar and keep the shortcuts global.

### Context menu and Actions menu

Enabled only with a selection except where noted.

| Item | Shortcut | Behaviour |
| --- | --- | --- |
| Details | `Cmd/Ctrl+D` | open details for the last selected torrent |
| Start | `Cmd/Ctrl+Alt+S` | start |
| Pause | `Cmd/Ctrl+Alt+P` | stop |
| Verify | `Cmd/Ctrl+Shift+R` | verify |
| Move Up Queue | — | queue up |
| Move Queue Down | — | queue down |
| Set Location | — | modal |
| Set Label | `Cmd/Ctrl+L` | modal or the labels menu |
| Set Speed Limits | — | modal, KB/s |
| Set Ratio | — | modal |
| Remove → Torrent | `Delete` | remove, no data delete |
| Remove → Torrent and Local Data | `Cmd/Ctrl+Delete` | confirm when `confirm_torrent_deletion` is on, then delete data |

### Menu bar

- **macOS app menu**: About rustmission, Preferences (`Cmd+,`), Hide, Hide Others, Show All, Quit (`Cmd+Q`).
- **File**: Add Torrent (`Cmd/Ctrl+O`), Add Torrent (Advanced) (`Cmd/Ctrl+Alt+O` on macOS, `Ctrl+Shift+O` elsewhere), Paste Torrent URL (`Cmd/Ctrl+I`), Paste Torrent URL (Advanced) (`Cmd/Ctrl+Alt+I` or `Ctrl+Shift+I`). On Windows and Linux, Settings (`Ctrl+,`) and Exit also live here.
- **Edit**: Undo, Redo, Find (`Cmd/Ctrl+F`), Cut, Copy, Paste, Select All (`Cmd/Ctrl+A`). Undo/redo/cut/copy/paste are the native text commands when a field is focused; Select All selects torrents when the table is focused and text when a field is focused.
- **Actions**: the context-menu items. When disconnected, disabled and labelled "No actions available".
- **Trackers**: "Search Trackers…" (`Cmd/Ctrl+K`) opens the tracker search overlay. "Indexer Manager…" (`Cmd/Ctrl+Shift+K`) opens `/indexers`.
- **View**: Toggle Full Screen (`Ctrl+Cmd+F` on macOS, `F11` elsewhere). Reload and devtools only when `debug_mode` is on (`Cmd/Ctrl+R`, and `Alt+Cmd+I` or `Ctrl+Shift+I`).
- **Servers**: "Server selection…" opens settings on the Servers tab. "Add new server…" (`Cmd/Ctrl+N`) opens settings on Connection with a blank server. "Set current as default" is enabled when a server is active. Then a radio list of saved servers with accelerators `Cmd/Ctrl+1` through `Cmd/Ctrl+0` for the first ten. The label is the custom name, or `Transmission @ <host>`.
- **Window**: Minimize, Close. On macOS also Zoom and Bring All to Front. Close respects `close_to_tray`: hide to the tray instead of quitting when that setting is on.
- **Help**: Learn More opens `https://github.com/The-Ways/rustmission` in the browser. Check For Updates runs the updater described in `docs/desktop.md`.

## 6. Details panel

- Resizable height by dragging the top edge; minimum 160 px, maximum 70% of the window; persisted in settings (`ui.details_height_px`).
- Tabs: Info, Files, Peers, Trackers. The last tab is remembered for the session (`ui.details_tab`). There is a Close button.
- If the selected torrent disappears, show "Select a torrent to view its details."
- The Trackers tab has Add tracker; each row has edit and remove, and remove asks for confirmation.
- Files, Peers, and Trackers show a spinner on first load and an inline error with the RPC message on failure.

## 7. Add flow UI

- Dropping `.torrent` files on the window, or choosing Add Torrent, queues an upload.
- The add dialog opens when `always_prompt_upload_options` is on, or the user invoked the Advanced command, or they held Alt (macOS) / Shift (Windows/Linux) during the drop. Otherwise the upload starts immediately with the server's default upload options when those are enabled, else with start-torrent on and no other overrides.
- **Add dialog contents**: the files or magnet about to be added (parsed locally: display name, info hash, total size, announce URLs, file tree); a save-location dropdown ("Default location" plus saved locations, plus a button to save the current path as a location with a path and an icon name); a label dropdown of known labels with Clear; a Start torrent toggle defaulting on; a Sequential download toggle; download and upload limit in KB/s; a peer limit; and a file tree with checkboxes where unchecked files become `files-unwanted`.
- **Paste Torrent URL** reads the clipboard and accepts only `magnet:`, `http:`, or `https:` strings. Anything else shows a connection-style warning toast and makes no RPC call.
- The dialog must not offer rename-on-add, skip-hash-check, or first/last-piece priority.

## 8. Modals

| Modal | Contents |
| --- | --- |
| Set Location | path text field plus the server's saved locations; submit sends `torrent-set-location` with `move: true` |
| Set Label | existing labels plus a free-text field; an empty string clears labels |
| Set Speed Limits | download KB/s and upload KB/s; shows the current value when every selected torrent shares it |
| Set Ratio | a number field (`min=0`, `step=0.01`); shows the shared current limit when all selected torrents agree; applying sets `seedRatioMode` to 1 |
| Delete confirmation | names the count: one torrent uses its display name in quotes, many use "these N torrents". Buttons: Cancel and Delete |
| Indexer form | name, tracker URL, API path, API key (a password field that is never read back), Remove the stored key, Enabled, Allow insecure TLS, priority 1–50, comma-separated categories, and a preset select. Footer: Test connection, Cancel, Save. Only the URL is required: "Enter the tracker URL, for example https://tracker.example.org." |
| Indexer removal | names the indexer and says its key is deleted from the keychain. Buttons: Cancel and Remove |
| Tracker search | a wide overlay, not a small box: query field (autofocused), search type, category (from tested indexers' caps), Search; one row per release with Add and Copy; one status line per indexer; Escape closes |

## 8b. Indexer manager page

`/indexers` fills the window: a title row ("Indexers", Add indexer, Back), then the list.

- One row per configured indexer: display name, `base_url` + `api_path`, "Priority N · N categories" or "Every category", "API key stored" or "No API key", and the last test's caps summary or failure sentence ("Not tested yet" before the first). Actions: an Enabled checkbox that saves at once, Edit, Test, Delete.
- Empty state: "No indexers are configured yet. Add one to search trackers." Above a non-empty list, one hint: "A Torznab tracker is a search source. Every torrent is downloaded by Transmission."
- Back returns to the previous page, or `/torrents` when there is none.

## 9. Settings shell

Sidebar tabs: General Settings, Connection, Layout, Servers, Advanced, About. A footer button returns to the previous screen. Changing a control saves immediately — there is no Save button — debounced 200 ms for text fields.

- **General**: Startup Connection, Theme, System Startup (hidden on Linux), Display Size, Speed Units, Table Resize Style, Synchronization Speed, Magnet Links (hidden on Linux), Compact Listings, Notifications, Run in Background, Clean Names, Fixed Header, Debug Mode, Automatic Updates (default on), Delete Torrent Files, Always prompt for upload options, Confirm torrent data deletion.
- **Connection**: edits the active server, or a new unsaved server when the user chose Add new server. The welcome fields without a client picker. Connect connects and sets `last_used_unix_ms`.
- **Layout**: a table of columns (drag handle, enabled checkbox, name); the order here is the table column order; requires a server, and says so when there is none.
- **Servers**: columns Default toggle, Host, Protocol, TLS, Port, Username, Actions. Actions: Move up (disabled for the first row; order is the menu radio order), Rename, Disable insecure TLS (shown only when `tls_security` is `insecure`), Remove (confirms, disconnects if it was active, deletes the keychain item and the trusted certificate reference). The Protocol cell shows a lock icon for `https` and an open lock for `http`; the TLS cell shows "Insecure TLS" only when the flag is set.
- **Advanced**: Watch folder (path field, Browse, Clear; empty disables; watched non-recursively for `*.torrent`; on create or move-in, wait until the file size is stable for 400 ms, then upload with the same rules as a manual add; ignore files still being written; never upload the same path twice in one process unless the file was deleted and recreated). Default upload options (per-server toggle; when on, the same fields as the add dialog minus the file tree; these prefill the dialog and are used for silent adds). Label colors (one row per known label: chip, Change opening a hue slider 0–359, Reset deleting the override; empty state "No labels found for this server yet."; no server: "Connect to a server to manage label colors."). Saved locations (list with remove; Add asks for a path and an icon).
- **About**: application version from `CARGO_PKG_VERSION`, target triple, the Dioxus version compiled in, and the connected Transmission version or "Not connected".

## 10. Notices and empty states

- In-app toasts for errors and successes, stacked top-right, dismissed on click or after 6 seconds.
- Torrent completion is an **OS notification**, title "Torrent Completed!", body the display name, only when `ui.notifications` is on and a poll observes percent crossing from incomplete to complete. Torrents already complete at connect do not notify.
- Connected with zero torrents: empty table, sidebar counts at zero, no illustration required.
- Connection lost: banner "Connection lost!" over the page; the last rows stay.
- Slow sync: a subtle status-bar note, not a modal.
