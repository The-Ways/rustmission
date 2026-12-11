# Screens and interactions

Four routes.

- `/` launch screen: the torrent page when the startup preference resolves to a server, otherwise the welcome form
- `/welcome` the welcome form
- `/torrents` the main window
- `/indexers` the indexer manager

Settings is a layer on top of any route, not a route of its own. Closing settings returns to the screen underneath. The tracker search overlay is a layer too: it opens over whichever route is underneath and closes back onto it (`docs/DECISIONS.md`, 2026-10-20).

Startup connection (`docs/settings.md`) decides whether launch opens welcome, connects to the default server, or connects to the most recently used server. A resolved server opens the torrent page immediately; a failed first attempt is a connection-problem banner on that page, with Retry, never a return to the welcome form. Only a preference that resolves to nothing opens welcome.

## Window chrome

The window has no visible title bar of its own on macOS: the system title bar is transparent, its
text is hidden, and the web view fills the frame, so the interface's first row is the window's
title row. It is a full-width strip one header row tall (`--header-height`, 32 px) that carries
one child:

- `/torrents`: the action header.
- `/indexers`: the indexer manager header.
- `/`: the application name - the string the window title holds while nothing is connected (FR-114).
- the settings layer: the settings header, drawn over whichever route is underneath.

The traffic lights float over that strip, and the strip and the settings header reserve their
corner with `--titlebar-inset`. The reservation follows the window, not a setting: while the lights
are on the row the root carries `data-titlebar="overlay"` and the reservation is 78 px - the three
buttons end at about 66 px, so the row's own leading padding starts clear of them; full screen
takes the lights away with the rest of the chrome, so the root carries `data-titlebar="plain"` and
the reservation is 0 (`docs/design.md` §2). Nothing of the sort happens on Windows and Linux, where
the system title bar stays and the strip is the page's first row inside the frame.

A press on the strip that does not land on a control moves the window, the gesture a system title
bar performs, and a double click on it zooms the window, what the Window menu's Zoom item does.
Buttons, menus, and the search field keep their own presses, so the row stays usable.

## Welcome

Title: “Welcome to rustmission”.

One form:

- Host
- Protocol: `http` or `https`
- Username
- Password
- Port, default `9091`
- Path, default `/transmission/rpc`, with a reset button that restores that default
- Connect

Pasting a full URL into Host fills protocol, host, and port and locks those controls until the user edits Host again.

Connect saves the server (new id, not default unless it is the first server), stores the password in the keychain, then connects. A failure from this form stays on this form and shows the connection message. A startup connection is different: it already chose the torrent page, so its failure is that page's connection-problem banner. Success goes to `/torrents`.

There is no client dropdown.

## Torrents page

Layout, left to right, top to bottom:

1. Sidebar
2. Action header
3. Torrent table
4. Details panel, docked under the table when open
5. Status footer

### Sidebar

Status filters, with counts of matching torrents: All, Downloading, Finished, Seeding, Stopped, Failed.

Labels section, only when the connected server reports at least one label. Entries: “No label” plus each label. “No label” matches torrents whose label string is empty. Label chips use a stable hue from the label string unless the server has a color override.

Trackers section. Electorrent reduces each announce URL to a registrable-looking host with the regex `^[a-z]+://(?:[a-z0-9-]+\.)*((?:[a-z0-9-]+\.)[a-z]+)` and keeps capture group 1. Example: `http://tracker.example.com:6969/announce` contributes `example.com`. Drop URLs that do not match. A tracker filter matches when any announce URL on the torrent contains the selected host string.

Selecting a new status, label, or tracker clears the current selection.

Collapse control stores `ui.sidebar_collapsed`. Collapsed mode shows icons; hovering or clicking Labels or Trackers opens a flyout with the same lists.

### Action header

Left side:

- Start (green). Calls start on the selection. Disabled when nothing is selected.
- Pause (red). Calls stop on the selection. Disabled when nothing is selected.
- More menu: Pause All, Resume All. These ignore selection.
- Labels menu: existing labels, a text field to type a new label, and Clear. Applies `labels` to the selection. Disabled when nothing is selected.

Right side:

- Settings button
- Indexers button. Opens the indexer manager (`/indexers`).
- Search trackers button. Opens the tracker search overlay. It is a different search from the one below: this one asks the configured trackers, that one filters the torrents already in the list.
- Search field, placeholder “Search torrents…”. Keyboard focus via the Find command. This field never reaches the network.

Search is fuzzy over the display name, plus a case-insensitive substring match on the info hash. Union the two result sets. Electorrent uses Fuse.js on the torrent objects and then unions hash substring hits. Implement a small fuzzy match (subsequence, case-insensitive) over the display name. Do not import a JavaScript fuzzy library. Debounce 150 ms. Filtering does not change selection except to drop rows that are no longer visible from the anchor used by shift-click; keep selected ids even if the filter hides them, and operate actions on the selection, not on the visible page.

### Table

Columns, default enabled flag, and sort:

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
| Peers | no | numeric | “N of M” |
| Seeds | no | numeric | “N of M” |
| Queue | no | numeric ascending, blanks last | queue position |
| ETA | no | numeric ascending, blanks last | eta |
| Ratio | no | numeric | two decimals |
| Ratio Limit | no | numeric | two decimals or blank |
| Down Limit | no | numeric | speed or blank |
| Up Limit | no | numeric | speed or blank |
| Availability | no | numeric | one decimal percent, fetched lazily |
| Remaining | no | numeric | bytes |
| Files | no | numeric ascending, blanks last | file count, fetched lazily; blank until known |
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

Clicking a header toggles ascending/descending. A second click flips direction. The active column shows a direction marker.

Per-server column order and enabled flags live in settings. Drag the borders to resize. Resize modes:

- `overflow` (default): widths are pixels; the table scrolls horizontally when the sum exceeds the viewport
- `fixed`: widths are pixels and do not change when the window changes; overflow scrolls
- `relative`: widths are fractions of the viewport and reflow

Row interactions:

- Click: select only that row
- Cmd/Ctrl-click: toggle that row
- Shift-click: select the inclusive range from the anchor to that row
- Double-click: open the details panel on that torrent
- Right-click: if the row is not selected, select only it, then open the context menu at the pointer. The menu opens below-right of the pointer, flips above it when it would pass the bottom edge, and is clamped to an 8px margin on every edge; a window shorter than the menu scrolls it. The menu paints visible on its first frame, placed with its stylesheet size, and the DOM measurement that follows only refines that position, so a right-click never opens an invisible menu
- Arrow Up / Arrow Down: move the single selection. With Shift, extend the selection. Scroll the target row into view
- Cmd/Ctrl+A: select every torrent in the current filtered list

Context menu and the Actions menu, enabled only with a selection except where noted:

| Item | Shortcut | Behavior |
| --- | --- | --- |
| Details | Cmd/Ctrl+D | open details for the last selected torrent |
| Start | Cmd/Ctrl+Alt+S | start |
| Pause | Cmd/Ctrl+Alt+P | stop |
| Verify | Cmd/Ctrl+Shift+R | verify |
| Move Up Queue | | queue up |
| Move Queue Down | | queue down |
| Set Location | | modal |
| Set Label | Cmd/Ctrl+L | modal or the labels menu |
| Set Speed Limits | | modal, KB/s |
| Set Ratio | | modal |
| Remove → Torrent | Delete | remove, no data delete |
| Remove → Torrent and Local Data | Cmd/Ctrl+Delete | confirm when `confirm_torrent_deletion` is on, then delete data |

Delete confirmation copy: name the count. One torrent uses its display name in quotes. Many torrents use “these N torrents”. Buttons: Cancel, and Delete.

Set Location modal: path text field, plus the server’s saved locations. Submit calls `torrent-set-location` with `move: true`.

Set Label modal: existing labels plus a free-text field. Empty string clears labels.

Set Speed Limits modal: download KB/s, upload KB/s. Show the current value when every selected torrent shares it.

Set Ratio modal: number `min=0` `step=0.01`. Show the shared current limit when all selected torrents agree. Apply sets `seedRatioMode` to 1 (torrent-specific limit).

### Drag and drop and add

Dropping `.torrent` files on the window, or choosing Add Torrent, queues an upload.

- If `always_prompt_upload_options` is on, or the user invoked the Advanced command, or they held Alt (macOS) or Shift (Windows/Linux) during the drop, open the add dialog.
- Otherwise upload immediately with the server’s default upload options when those are enabled, else with start-torrent on and no other overrides.

A magnet is sent to the daemon as `filename`. An HTTP/HTTPS URL is resolved in the application first: a `3xx` redirect to `magnet:?` (or a plain magnet body) is sent as `filename`, a bencoded `.torrent` body is sent as base64 `metainfo`, and a web page raises a warning without calling RPC; only when this machine cannot reach the host or receives HTTP `401` / `403` does the app fall back to offering `filename: "<url>"` to the daemon. A torrent the daemon already has is a warning naming it (“«name» is already in Transmission”), never an error, with no follow-up. Any other refusal shows the daemon’s own `result` string. With no server connected, an add is parked and a warning says the torrent is queued until the server is back.

Add dialog:

- Lists the files or the magnet about to be added. Parse the torrent or magnet locally so the file tree can be shown before upload. Use a small pure-Rust bencode parser. Display name, info hash, total size, announce URLs, and the file tree.
- Save location dropdown: “Default location” plus saved locations, and a button to save the current path as a location (path + icon name).
- Label dropdown of known labels, with Clear.
- Start torrent toggle, default on.
- Sequential download toggle.
- Download and upload limit KB/s.
- Peer limit.
- File tree with checkboxes. Unchecked files become `files-unwanted`.

Paste Torrent URL reads the clipboard. Accept strings that look like `magnet:` or `http:` / `https:` URLs. Anything else toasts a connection-style warning and does not call RPC.

### Details panel

Resizable height, drag the top edge, minimum 160 px, maximum 70% of the window. Persist the height in settings.

Tabs: Info, Files, Peers, Trackers. Remember the last tab for the session. Close button. If the selected torrent disappears, show “Select a torrent to view its details.”

Trackers tab has Add tracker. Each row has edit and remove. Remove asks for confirmation.

Files and peers and trackers show a spinner on first load and an inline error with the RPC message on failure.

### Footer

- `Transmission <version>`
- Down arrow, total download speed of the filtered rows, and total downloaded bytes in parentheses when non-zero
- Up arrow, total upload speed, and total uploaded bytes
- Free disk space when the session returned it: `Free: <bytes>`

### Empty and error states

- Connected, zero torrents: empty table, sidebar counts at zero. No illustration required.
- Connection lost: banner “Connection lost!” over the page. Keep the last rows.
- Disconnected: banner “Connection problem: the server could not be reached.” over the page, with Retry when the last server is known. The empty-list message is not shown.
- Synchronizing: a subtle status-bar note shown while a snapshot is pending, not a modal.

## Indexer manager

A page, not a settings tab (`docs/DECISIONS.md`, 2026-10-20). `/indexers` fills the window: a title
row carrying “Add indexer” and “Back”, then the list.

Rows are listed in the order they are asked — ascending priority, then display name — and each names
one configured indexer: its display name, its address (`base_url` + `api_path` in monospace), its
priority and category scope (“Priority 3 · 2 categories”, or “Every category”), whether a key is stored
(“API key stored” / “No API key”), and what the worker last heard from it — the caps summary followed by
the first few advertised category names (“Example Tracker - up to 100 results, 2 search modes, 5
categories · Movies, TV/HD, +3 more”), or the failure sentence, and “Not tested yet” before the first
answer. While a test is running the cell reads “Testing…” and the row's Test button is disabled, so a
second press cannot queue a second wait for the same tracker.

The row's actions are ↑ and ↓, Enabled (a checkbox that saves at once), Edit, Test, and Delete. A move
swaps the two rows' priorities and saves at once; the first row's ↑ and the last row's ↓ are disabled,
so nothing can be moved out of the list.

Delete asks first, naming the indexer, and says the key goes with it: the profile leaves the settings
document, the keychain account `indexer:<id>` is deleted, and the page refreshes.

Empty state: “No indexers are configured yet. Add one to search trackers.” with an Add button. Above a
non-empty list, one hint: “A Torznab tracker is a search source. Every torrent is downloaded by
Transmission.”

Back returns to the page you came from when there is one, and to `/torrents` otherwise.

### Indexer form

The add and edit dialog is wide, not the small confirm box. Fields, top to bottom:

- Preset: “Custom Torznab”, Anime Tosho, Torrent Network. Choosing one fills the URL and the API path
  and leaves the name blank, so the name falls back to the host. Editing a saved indexer shows its
  preset when the URL matches one, and “Custom Torznab” otherwise.
- Name. Optional; the host is used when it is blank.
- Tracker URL. Required. A bare host is accepted and becomes `https://`. Anything that is not an http
  or https URL is refused with “Enter the tracker URL, for example https://tracker.example.org.”
- API path. Defaults to `/api`; always stored with a leading slash.
- API key. A password field. Trackers behind one Prowlarr host with `/<id>/api` paths share one
  stored key, so entering it once covers all of them, and clearing it on one clears it for all of them. The placeholder reads “Stored in the keychain” when a key is stored and
  “The stored key will be deleted” while “Remove the stored key” is ticked; the hint explains that
  leaving it blank keeps the stored key. The key is never read back into the field.
- Remove the stored key, Enabled, Allow insecure TLS.
- Priority: 1 to 50, 1 asked first. A value that is not a whole number in that range is refused with
  “Enter a priority from 1 to 50.” Categories: comma-separated Torznab ids, blank for every category.

The footer has Test connection, Cancel and Save. Test connection sends the draft as typed — including
an unsaved key — and prints the returned caps summary or the failure sentence under the fields; Save
writes the profile and the key, then closes. While that test is in flight the button is disabled and
reads “Testing…”, so a draft cannot be asked for its caps twice at once.

## Tracker search overlay

Opened by the Search trackers button or `Cmd/Ctrl+K`, over any route. A wide box: a title row “Search
trackers”, then a bar with the query field (autofocused, “Search trackers…”), a type select, a category
select filled from every indexer's caps (“Every category” plus `id — name`, disabled with “Test an
indexer to load its categories.” when nothing is known), and a Search button. Enter searches; Escape
closes.

The type select offers the kinds the configured indexers advertise — All when any of them supports a
plain search, Movies for `movie-search`, and so on — and all five (All, Movies, TV, Music, Books)
before any caps are known, since there is nothing to narrow by yet. The Search button is disabled
while a search runs, while no indexer is enabled, and while the query is blank: a Torznab search with
no `q` answers “Missing parameter: q”, which is not a search result.

Each result row shows the title (a button that opens the release's page in the browser), then
“indexer · size · seeds/leechers · date”, and two actions: Add and Copy. Add hands the release to the
same add path a magnet or a `.torrent` URL uses — the tracker's own download link first, then the
release's magnet — and is disabled, with “This tracker returned nothing to add”, when the release
carries neither. Copy puts the magnet on the clipboard.

Below the results, a status footer summarises the answer in one compact bar: the total result count,
how many trackers returned at least one result out of the total (“2 of 3 trackers matched”), and the
failed count when any tracker failed (“· 1 failed”). Above those, when the merged answer held more rows than the overlay
shows, one note says so: “Showing the first 500 of 1300 releases.” A “Tracker details ▾” toggle
expands the per-tracker lines — “Example Tracker: 12 results”, or its failure sentence in the danger
colour — into a bounded, scrollable list that is collapsed by default, so the results list keeps its
room however many trackers answer. The count is what that tracker returned. A search where every
indexer failed shows the first sentence in place of the list. With no indexers configured the overlay
says so and offers “Open indexer manager”; with all of them disabled it says every indexer is
disabled. Before the first search it explains what the box does instead of showing an empty table.

## Menus

Build the menu in Rust and attach it as the native menu bar with the Dioxus 0.7 desktop menu API, keeping the shortcuts global.

Menu contents follow Electorrent’s `deriveTitleMenu`, minus client switching semantics.

**macOS app menu:** About rustmission, Preferences (`Cmd+,`), Hide, Hide Others, Show All, Quit (`Cmd+Q`).

**File:** Add Torrent (`Cmd/Ctrl+O`), Add Torrent (Advanced) (`Cmd/Ctrl+Alt+O` on macOS, `Ctrl+Shift+O` elsewhere), Paste Torrent URL (`Cmd/Ctrl+I`), Paste Torrent URL (Advanced) (`Cmd/Ctrl+Alt+I` or `Ctrl+Shift+I`). On Windows and Linux, Settings (`Ctrl+,`) and Exit live here too.

**Edit:** Undo, Redo, Find (`Cmd/Ctrl+F`), Cut, Copy, Paste, Select All (`Cmd/Ctrl+A`). Undo/redo/cut/copy/paste are the native text commands when a field is focused; Select All selects torrents when the table is focused and text when a field is focused.

**Actions:** the context-menu items. Disabled with the label “No actions available” when disconnected.

**Trackers:** “Search Trackers…” (`Cmd/Ctrl+K`) opens the tracker search overlay. “Indexer Manager…” (`Cmd/Ctrl+Shift+K`) opens `/indexers`.

**View:** Toggle Full Screen (`Ctrl+Cmd+F` on macOS, `F11` elsewhere). Reload and devtools only when `debug_mode` is on (`Cmd/Ctrl+R`, and `Alt+Cmd+I` or `Ctrl+Shift+I`).

**Servers:** “Server selection…” opens settings on the Servers tab. “Add new server…” (`Cmd/Ctrl+N`) opens settings on Connection with a blank server. “Set current as default” is enabled when a server is active. Then a radio list of saved servers. Accelerator `Cmd/Ctrl+1` through `Cmd/Ctrl+0` for the first 10. The label is the custom name, or `Transmission @ <host>`.

**Window:** Minimize, Close. On macOS also Zoom and Bring All to Front. Close respects `close_to_tray`: hide to tray instead of quitting when that setting is on.

**Help:** Learn More opens https://github.com/The-Ways/rustmission in the browser. Check For Updates runs the updater in `docs/desktop.md`.

## Notices

In-app toasts for errors and successes, stacked top-right, dismissed on click or after 6 seconds. Torrent-complete is an OS notification, title “Torrent Completed!”, body the display name, only when `ui.notifications` is on and a poll observes percent crossing from incomplete to complete. Do not notify for torrents that were already complete on connect.

## Settings shell

Sidebar tabs: General Settings, Connection, Layout, Servers, Advanced, About. Footer button returns to the previous screen. Changing a control saves immediately. There is no separate Save button. Electorrent persisted on change; do the same, debounced 200 ms for text fields.
