# Feature Specification: rustmission — Lightweight Desktop Transmission Client

**Feature Branch**: `001-rustmission-desktop-client`

**Created**: 2026-10-14

**Status**: Draft

**Input**: User description: "according to the @SPEC.md" — deliver the rustmission product contract defined in `SPEC.md` and the documents it lists in `docs/`.

## Product Context

rustmission is a desktop remote control for a Transmission daemon. A user points it at one or more Transmission RPC endpoints (a NAS, a seedbox, a VPS, or localhost), then adds, monitors, and manages torrents from a single dense window.

In this specification a *server* and a *connection profile* are the same entity: "server" is used where the interface labels it (the Servers settings section, the Servers menu), and "profile" is used where the stored record is meant. Requirements that name one and requirements that name the other describe the same object.

The product exists because the reference implementation ships a full browser engine and pulls heavy per-torrent data on every refresh. rustmission must match that product's user-visible Transmission behavior while staying measurably lighter, and it must improve credential safety by keeping passwords out of the settings document.

Scope boundaries are strict: Transmission is the only supported daemon, there is no client picker, and there is no built-in torrent engine. Everything in this specification is behavioral; the authoritative detail for protocol mapping and screen content lives in `docs/transmission.md`, `docs/ui.md`, `docs/settings.md`, `docs/desktop.md`, `docs/architecture.md`, `docs/milestones.md`, and `docs/acceptance.md`.

## User Scenarios & Testing *(mandatory)*

### User Story 1 - Connect to a Transmission daemon (Priority: P1)

A user who runs Transmission on a NAS, seedbox, VPS, or their own machine opens rustmission for the first time, enters the connection details (or pastes a full URL), and connects. The app remembers the server, keeps the password out of the settings document, and shows which Transmission version it reached. On later launches it reconnects according to the user's startup preference, and it remembers the window size and theme from the last session.

**Why this priority**: Nothing else in the product works without a connection, and the connection is also where the safety improvement over the reference implementation lives. This is the minimum viable product.

**Independent Test**: With a reachable Transmission daemon (or a stand-in RPC endpoint), complete the welcome form, connect, and confirm the connected daemon version appears in the status footer; then quit, relaunch, and confirm the app returns to the same server with the same theme and window bounds. Inspect the settings document and confirm no password is present.

**Acceptance Scenarios**:

1. **Given** no saved servers, **When** the app launches, **Then** it shows the welcome screen with host, protocol, username, password, port (default 9091), and path (default `/transmission/rpc`) fields, and no server-type picker.
2. **Given** a reachable daemon and correct credentials, **When** the user connects, **Then** the app opens the torrents screen and the footer shows `Transmission <version>`.
3. **Given** incorrect credentials, **When** the user connects, **Then** the welcome screen remains and shows "Incorrect username or password."
4. **Given** an unreachable host, **When** the user connects, **Then** the app shows the matching failure message (unreachable, address, timeout, TLS, unavailable, or invalid response) without leaving the form.
5. **Given** the user pastes a full URL into the host field, **Then** protocol, host, and port are filled from it and remain locked until the host field is edited again.
6. **Given** a saved server marked as default and startup set to "default", **When** the app launches, **Then** it connects to that server without showing the welcome screen.
7. **Given** startup set to "ask", **When** the app launches with saved servers, **Then** the welcome screen appears and lists the saved servers above the form.
8. **Given** a successful connection, **Then** the password is absent from the settings document and present only in the operating system credential store, and the server appears in the Servers list.

---

### User Story 2 - Monitor, filter, and navigate the torrent list (Priority: P2)

A connected user watches the torrent list update on the interval they chose, narrows it with status, label, and tracker filters, finds a torrent by typing part of its name or info hash, sorts by any column, and moves through the list with mouse and keyboard. The footer summarizes the filtered set.

**Why this priority**: Monitoring and finding torrents is the everyday use of the product; it is also where the performance character of the app is most visible.

**Independent Test**: Connect with a fixture of torrents or a live daemon and confirm rows appear and update on the chosen interval, sidebar counts match the filters, search and info-hash matching narrow the list, header clicks sort, and mouse and keyboard selection behave as documented.

**Acceptance Scenarios**:

1. **Given** a connected daemon, **When** the refresh interval elapses, **Then** the list reflects changes without the user doing anything, and the footer totals cover the filtered rows only.
2. **Given** torrents in several states, **When** the user picks a sidebar status filter, **Then** the list and counts match the documented predicates and a torrent reported as failed can also appear in its state bucket.
3. **Given** the daemon reports at least one label, **When** the user opens the sidebar, **Then** a Labels section lists "No label" plus every label; **Given** the daemon reports no labels, **Then** the Labels section is absent.
4. **Given** the search field, **When** the user types a partial name, **Then** fuzzy name matches and case-insensitive info-hash substring matches are shown together, after a 150 ms debounce.
5. **Given** a sorted list, **When** the user clicks a column header, **Then** the list sorts by that column and a second click reverses the direction, with the active column and direction marked.
6. **Given** several rows, **When** the user clicks, modifier-clicks, and shift-clicks, **Then** selection follows the documented single/toggle/range model, and arrow keys move or extend the selection while keeping the target row visible.
7. **Given** a selection and an active filter, **When** the filter hides some selected rows, **Then** those torrents stay selected and actions still apply to the whole selection.
8. **Given** a refresh that fails, **When** the failure is not a stale connection, **Then** a "Connection lost" banner appears over the last known rows and clears on the next success.

---

### User Story 3 - Control torrents (Priority: P3)

A user acts on the torrents they selected: start, pause, verify, move in the queue, change location, label, speed limits, and ratio limit, remove the torrent, or remove it together with its data.

**Why this priority**: After watching, control is the reason the app exists. It depends on P2 for selection but is otherwise self-contained.

**Independent Test**: With a fixture or live daemon and a known selection, trigger each action and confirm the daemon receives the documented instruction, the confirmation rules hold, and the affected rows refresh immediately.

**Acceptance Scenarios**:

1. **Given** a selection, **When** the user starts, pauses, verifies, or moves the selection in the queue, **Then** the daemon receives the matching instruction for those torrents and the affected rows refresh immediately.
2. **Given** nothing is selected, **Then** selection-dependent actions are disabled.
3. **Given** the user chooses Pause All or Resume All, **Then** the action ignores the selection and applies to every torrent.
4. **Given** the user sets a download and upload limit, **Then** the daemon stores those limits, a zero value clears that direction's limit, and a direction left blank is unchanged.
5. **Given** the user applies a ratio limit, **Then** the torrent is given a torrent-specific limit.
6. **Given** the user removes a torrent alone, **Then** no confirmation is required; **Given** the user removes a torrent together with its data, **Then** a confirmation naming the affected torrents is required only when that preference is enabled.
7. **Given** several torrents selected, **When** the user opens the location, label, speed-limit, or ratio dialog, **Then** the shared current value is shown when all selected torrents agree.
8. **Given** a daemon refuses an action, **Then** the user sees the documented failure notice and no raw daemon result string is surfaced.

---

### User Story 4 - Add torrents (Priority: P4)

A user adds torrents by dropping `.torrent` files on the window, choosing them from the file picker, pasting a magnet or torrent URL, opening a magnet link from the operating system, or dropping a file into a watched folder. They can review and adjust the upload before it starts.

**Why this priority**: Adding is essential but independent of monitoring and control; a user with existing torrents still gets value from P1–P3.

**Independent Test**: Add one torrent by each supported entry point and confirm the daemon receives the correct upload (magnet vs. file), that the advanced-options rules decide when the dialog appears, that file selection and per-upload options reach the daemon, and that the source file is removed only when the preference is on and the upload succeeded.

**Acceptance Scenarios**:

1. **Given** a magnet or HTTP/HTTPS torrent URL, **When** the user adds it, **Then** the daemon receives it as a link; **Given** a `.torrent` file, **Then** the daemon receives its contents; **Given** a URL the daemon cannot fetch, **Then** the application downloads the URL and sends its contents, or, when the URL is a web page rather than a `.torrent`, shows a specific message and sends nothing further.
2. **Given** the always-prompt preference is on, or the user invoked the advanced command, or held the platform's advanced modifier during a drop, **Then** the add dialog opens; **Otherwise** the upload starts immediately using the server's default upload options when enabled.
3. **Given** the add dialog, **Then** it shows the display name, info hash, total size, announce URLs, and file tree parsed locally, plus save location (with saved locations), label, start toggle, sequential download, speed limits, peer limit, and per-file checkboxes.
4. **Given** the user unchecks files, **Then** those files are sent as unwanted.
5. **Given** the user sets a peer limit or speed limits, **Then** those options are applied after the torrent is created, and the user sees a clear error if the daemon does not report the new torrent.
6. **Given** a torrent the daemon already has, **Then** the user sees a notice naming it that says it is already in Transmission, the notice is not an error, and no follow-up modification is sent.
7. **Given** the auto-remove preference is on, **When** a file upload succeeds, **Then** the local `.torrent` file is deleted; **When** the upload fails or the source is a magnet, **Then** it is not deleted.
8. **Given** the clipboard holds something that is not a magnet or HTTP/HTTPS URL, **When** the user pastes a torrent URL, **Then** a warning notice appears and no request reaches the daemon.
9. **Given** a watched folder and a new `.torrent` file that stops growing, **Then** it is uploaded once using the same rules as a manual add, and never twice in the same session.

---

### User Story 5 - Inspect and edit torrent details (Priority: P5)

A user opens the details panel for a torrent and reads its information, inspects and reprioritizes files, watches the swarm, and manages trackers.

**Why this priority**: Details are a deep-inspection workflow that depends on the list existing but adds no risk to the core loop.

**Independent Test**: Open details on a torrent and confirm each view requests only the data it shows, the Info view omits file and peer data, file priority and selection changes reach the daemon, tracker add/edit/remove work, and the panel height survives a restart.

**Acceptance Scenarios**:

1. **Given** a selected torrent, **When** the user opens details, **Then** the panel shows Info, Files, Peers, and Trackers views and remembers the last view for the session.
2. **Given** the Info view, **Then** it shows the documented sections and rows, hides rows whose values are absent, and does not request file, peer, priority, or wanted data.
3. **Given** the Files view, **Then** files are shown as a tree with size, progress, and priority, folders roll up their contents, and the user can set Skip, Low, Normal, or High per file; choosing Skip sends only the unwanted-file instruction.
4. **Given** the Peers view, **Then** address, port, client, progress, speeds, connection direction, and flags are shown, and the country column stays blank.
5. **Given** the Trackers view, **Then** the documented columns are shown and the user can add, edit, and remove trackers, with removal confirmed.
6. **Given** the user edits a tracker, **Then** it is matched by its announce URL and a missing match reports a clear error.
7. **Given** the Files, Peers, or Trackers view is loading for the first time, **Then** a loading indicator is shown; **Given** the request fails, **Then** an inline error with the daemon's message is shown.
8. **Given** the torrent whose details are open disappears, **Then** the panel shows "Select a torrent to view its details."
9. **Given** the user drags the panel edge, **Then** the height changes within the documented bounds and survives a restart.

---

### User Story 6 - Configure the app (Priority: P6)

A user adjusts every preference: startup behavior, system startup, refresh speed, theme, display size, speed units, table resize style, compact rows, notifications, close-to-tray, clean names, fixed header, debug mode, automatic updates, source-file removal, upload prompts, deletion confirmation, column layout, label colors, saved locations, and the watch folder.

**Why this priority**: The defaults are usable, so this can follow the core workflows, but full parity requires every control.

**Independent Test**: Change each setting, quit, relaunch, and confirm the setting and its visible effect are unchanged, including window bounds and the column layout.

**Acceptance Scenarios**:

1. **Given** the settings overlay, **Then** it opens over the current screen with General, Connection, Layout, Servers, Advanced, and About sections and a control that returns to the previous screen.
2. **Given** any control, **When** the user changes it, **Then** the change applies and persists immediately with no separate save action.
3. **Given** the settings document is corrupt, **When** the app starts, **Then** the old file is preserved as a backup, defaults are in effect, and the user is told once.
4. **Given** the Layout section, **Then** columns can be reordered and enabled or disabled and the table header follows; **Given** no server is connected, **Then** the app says a server is required.
5. **Given** the Servers section, **Then** the user can toggle the default, reorder, rename, remove a server, and disable insecure TLS for a server that has it enabled.
6. **Given** the Advanced section, **Then** the user can set and clear a watch folder, enable per-server default upload options, override label colors, and manage saved locations.
7. **Given** the About section, **Then** it shows the application version, the build target, the interface framework version, and the connected daemon version or a not-connected state.
8. **Given** the user changes the theme, **Then** the interface follows it, and "system" follows the operating system live.
9. **Given** the user changes display size, compact rows, or fixed header, **Then** the torrent table reflects it.

---

### User Story 7 - Desktop integration (Priority: P7)

A user lives with rustmission as a desktop application: it starts at login, hides to a tray instead of quitting, handles magnet links from the browser, keeps a single instance, opens certificate trust for a self-signed server, checks for updates, and installs from a native package.

**Why this priority**: These features make the app pleasant to live with but none of them is required to manage torrents.

**Independent Test**: On macOS and Windows, verify tray behavior, login item, magnet registration and handoff, single-instance forwarding, certificate trust, and the update check; verify the documented Linux exceptions and that packages build.

**Acceptance Scenarios**:

1. **Given** close-to-tray is on, **When** the user closes the window, **Then** it hides and the tray remains with Show and Quit; **Given** close-to-tray is off, **Then** closing quits.
2. **Given** the app is hidden in the tray, **When** the user picks Quit, **Then** the app exits even though close-to-tray is on.
3. **Given** login launch is set to background, **When** the user signs in, **Then** the app starts hidden with the tray present and connects if the startup preference says to.
4. **Given** magnet handling is registered, **When** the operating system opens a magnet link, **Then** a connected app adds it like a pasted torrent URL, and a disconnected app holds it until the next successful connection.
5. **Given** the app is already running, **When** a second instance is launched with a magnet, **Then** the second instance forwards it and exits.
6. **Given** a server with a certificate the system does not trust, **When** the user connects, **Then** a modal shows the certificate's subject, issuer, SHA-256 fingerprint, validity window, and self-signed status, and Trust retries the connection once while keeping verification on.
7. **Given** automatic updates are on, **When** the app launches at most once a day and a newer release exists, **Then** the user is told the newer version and can open its release page; nothing is downloaded or replaced.
8. **Given** a supported desktop, **Then** the app can be packaged as a native installer in the documented formats with one application icon and a repository license file.
9. **Given** Linux, **Then** system startup and magnet registration controls are hidden, the app still accepts a magnet argument, and updates only notify.

---

### User Story 8 - Stay light with a large collection (Priority: P8)

A user with around two thousand torrents keeps rustmission open all day and never notices it: memory stays low, the list stays smooth, and refreshes stay small.

**Why this priority**: Lightness is the product's reason to exist, but it is verified last because it constrains how the earlier stories are built rather than adding surface area.

**Independent Test**: Load a fixture of two thousand torrents through the normal path, confirm memory, first-paint, and refresh-application budgets, confirm the list payload stays small and carries no piece or peer data, and confirm only the visible rows exist in the rendered document.

**Acceptance Scenarios**:

1. **Given** two thousand torrents and the details panel closed, **Then** memory stays under the documented ceiling and applying a refresh does not drop a frame.
2. **Given** an idle connected app with no torrents, **Then** memory stays under the documented idle ceiling.
3. **Given** a warm start, **Then** the first frame is painted within the documented time.
4. **Given** a routine list refresh for two thousand torrents, **Then** the response stays under the documented size and contains no piece or peer arrays.
5. **Given** any list size, **Then** the rendered document holds only the visible rows plus an overscan of 8 rows.
6. **Given** a budget is missed, **Then** the fix removes work rather than adding threads or retaining whole payloads.

---

### Edge Cases

- **Session handshake**: the daemon rejects the first request with a session-identifier challenge; the app must record the identifier and retry the identical request once, and must never show that rejection as a user error.
- **Mid-session disconnection**: refreshes fail while torrents are on screen; the app keeps the last rows and shows a banner until a refresh succeeds.
- **Slow refresh**: a single refresh takes far longer than the interval; the app skips missed ticks rather than queueing overlapping refreshes, and shows synchronization in progress until the snapshot arrives.
- **Stale connection**: responses belonging to a previous connection arrive after a server switch; they must be dropped and nothing from the old daemon may appear.
- **Corrupt settings**: the settings document cannot be parsed; it is preserved as a backup, defaults apply, and the user is told once.
- **Off-screen window**: saved window bounds fall outside any visible display; the window is centered instead of restored off-screen.
- **Self-signed or expired certificate**: the connection fails on trust; the app offers an explicit trust decision and never trusts automatically.
- **Insecure TLS**: the user explicitly accepts an unverified connection for one server; this is separate from trusting a certificate and must not be implied by it.
- **Removing the active server**: the app disconnects and removes the stored password and trusted-certificate reference.
- **Duplicate torrent**: the daemon reports it already has the torrent; the app explains and stops.
- **Torrent disappears while its details are open**: the panel shows the empty-selection message and stops refreshing that torrent.
- **Selection under a filter**: a filter hides selected torrents; the selection survives and actions still apply to it.
- **Deletion with and without data**: removing the torrent alone needs no confirmation; removing with data requires one only when the preference is on.
- **Missing tracker match**: the tracker to edit or remove cannot be resolved by announce URL; the app reports a clear error and changes nothing.
- **Unparsable clipboard**: the clipboard holds text that is not a magnet or HTTP/HTTPS URL; the app warns and makes no request.
- **Partially written torrent file**: a file appears in the watched folder while still being written; it must not be uploaded until its size is stable, and never twice in one session.
- **Magnet while disconnected**: the app holds it and adds it after the next successful connection in the same process.
- **Second instance**: a second launch must forward its magnet or torrent argument to the running instance and exit.
- **Zero torrents**: connected with an empty daemon, the table is empty and counts are zero, with no error.
- **Missing daemon version**: the daemon answers without a version; the app reports that clearly instead of showing an empty version.
- **Blank display values**: missing ETA, non-positive completion time, negative ratio, and unlimited speed limits render blank rather than as misleading numbers.
- **Non-conforming results**: any daemon result other than success is an error and must be surfaced.
- **Unsupported upload options**: rename-on-add, skip-hash-check, and first/last-piece priority must never appear in the upload form.

## Requirements *(mandatory)*

### Functional Requirements

**Connection and servers**

- **FR-001**: The system MUST support exactly one daemon type — Transmission — and MUST NOT present a server-type or client-type picker anywhere in the interface.
- **FR-002**: The system MUST connect to a Transmission daemon over HTTP or HTTPS, defaulting to port 9091 and path `/transmission/rpc`.
- **FR-003**: The system MUST authenticate with HTTP Basic credentials, and MUST accept empty credentials for daemons without authentication.
- **FR-004**: The system MUST handle the daemon's session-identifier challenge (an HTTP 409 response) by recording the returned identifier and retrying the identical request exactly once.
- **FR-005**: The system MUST treat only a success result as success and MUST surface any other daemon result string.
- **FR-006**: On connect, the system MUST read and display the daemon's version and MUST report a clear failure when the daemon does not provide one.
- **FR-007**: The system MUST persist each daemon as a named connection profile containing host, protocol, port, path, username, optional display name, TLS trust state, and per-server preferences, and MUST support multiple profiles.
- **FR-008**: The system MUST store each server's password only in the operating system credential store and MUST NOT write it to the settings document, logs, or diagnostics.
- **FR-009**: The system MUST allow exactly one profile to be marked as default, and marking a new default MUST clear the previous one.
- **FR-010**: The system MUST record when each profile was last used so the "most recently used" startup preference can select it.
- **FR-011**: The system MUST allow profiles to be reordered, renamed, and removed; removing the active profile MUST disconnect and MUST delete its stored password and trusted-certificate reference.
- **FR-012**: The system MUST honor the startup preference: connect to the default profile, always show the welcome screen, or connect to the most recently used profile.
- **FR-013**: The system MUST allow switching the active profile from the application menu, including accelerator shortcuts for the first ten profiles.
- **FR-014**: The system MUST discard data from a previous connection when the active profile changes, so no torrent from one daemon is shown for another.
- **FR-015**: The system MUST apply a shorter timeout to the initial connection attempt than to regular requests.
- **FR-016**: The system MUST verify TLS by default, and insecure TLS MUST require an explicit per-server user action.
- **FR-017**: On a trust failure, the system MUST present the peer certificate's subject, issuer, SHA-256 fingerprint, validity window, and self-signed status, and MUST offer Cancel and Trust-and-connect.
- **FR-018**: Trusting a certificate MUST record its fingerprint, keep certificate verification enabled for that server, and retry the connection once; it MUST NOT switch the server to insecure TLS.
- **FR-019**: The system MUST map connection failures to distinct user-facing messages for authentication failure, timeout, unreachable host, bad address or path, TLS failure, unavailable daemon, invalid response, cancellation, and unknown causes.

**Torrent list and refresh**

- **FR-020**: The system MUST refresh the torrent list on a user-selected interval of 1, 2, or 4 seconds, defaulting to 2 seconds.
- **FR-021**: The system MUST perform a full list refresh on connect and thereafter refresh only recently changed torrents, with periodic full reconciliations.
- **FR-022**: The system MUST perform a full reconciliation at least every 30 seconds so torrents removed by another client disappear.
- **FR-023**: The system MUST keep at most one list refresh in flight and MUST skip a scheduled refresh rather than queueing overlapping ones.
- **FR-024**: The system MUST use the fixed 41-field compact set enumerated in `contracts/transmission-rpc.md` for routine list refreshes and MUST NOT request file lists, file statistics, peer lists, piece maps, priorities, or wanted flags in them.
- **FR-025**: The system MUST request heavyweight data (file lists, peers, pieces, availability) only when a details view or an enabled column needs it.
- **FR-026**: The system MUST request availability data only for the currently visible rows and only when the availability column is enabled.
- **FR-027**: The system MUST remove a torrent from the list immediately after the user's own removal succeeds, without waiting for a reconciliation.
- **FR-028**: The system MUST show a "Connection lost" banner when a refresh fails for a reason other than a stale connection, MUST retain the last known rows, MUST retry on the same interval, and MUST clear the banner on the next success.
- **FR-029**: The system MUST indicate synchronization in progress in the status area while the first snapshot after connecting or after a lost connection has not yet arrived, without blocking the interface.
- **FR-030**: The system MUST map daemon torrent states to user-facing statuses — Verifying, Queued to Verify, Queued, Seeding, Downloading, Error, Stopped, Completed, Unknown — using the documented precedence, where Queued to Verify takes precedence over Queued.
- **FR-031**: The system MUST use verification progress rather than overall progress as the displayed percentage while a torrent is verifying.
- **FR-032**: The system MUST derive the sidebar buckets All, Downloading, Finished, Seeding, Stopped, and Failed from the documented predicates, and MUST allow a torrent to appear in Failed and another bucket at the same time.
- **FR-033**: The system MUST display per-torrent size, speeds, totals, progress, label, dates, peers, seeds, queue position, ETA, ratio, ratio limit, limits, remaining bytes, file count, active and seeding times, bandwidth group, tracker, wasted bytes, bandwidth priority, privacy, and stalled state, using the documented units and blank rules.
- **FR-034**: The system MUST convert per-torrent speed limits between the daemon's stored unit and the displayed unit correctly in both directions.
- **FR-035**: The system MUST display speeds in either binary byte units or decimal bit units according to the user's preference, rendering zero as a zero value and negative or non-finite values as blank.
- **FR-036**: The system MUST display an ETA as blank when it is missing, below one second, or beyond 30 days, and MUST display a ratio as blank when it is negative.
- **FR-037**: The system MUST apply the "clean names" preference to the displayed torrent name and MUST NOT otherwise rewrite the name.
- **FR-038**: The system MUST compute footer totals for download speed, upload speed, downloaded bytes, and uploaded bytes over the currently filtered rows, and MUST show free disk space when the daemon reports it.
- **FR-039**: The system MUST notify torrent completion through an operating-system notification only when notifications are enabled and only when a refresh observes a torrent crossing from incomplete to complete; torrents already complete at connect MUST NOT notify.

**Torrent table and navigation**

- **FR-040**: The system MUST render only the rows intersecting the viewport plus a fixed overscan of 8 rows, regardless of how many torrents exist.
- **FR-041**: The system MUST offer the documented column set with the documented default visibility and sort behavior, and MUST let the user enable, disable, and reorder columns per server.
- **FR-042**: The system MUST allow column widths to be resized and MUST offer the documented width behaviors (static, overflow, relative) that determine how widths respond to window size.
- **FR-043**: The system MUST persist per-server column order, visibility, widths, and sort key and direction.
- **FR-044**: The system MUST sort on a column-header click, toggle the direction on repeat clicks, and mark the active sort column and direction.
- **FR-045**: The system MUST support the documented selection model: single click selects one row, modifier-click toggles a row, shift-click selects an inclusive range, select-all selects the filtered set, and arrow keys move or extend the selection while scrolling the target row into view.
- **FR-046**: The system MUST keep selected torrents selected across refreshes while they still exist and MUST drop selection for torrents that disappear.
- **FR-047**: The system MUST apply search, status, label, and tracker filtering in the application layer rather than in the rendered document.
- **FR-048**: The system MUST provide fuzzy name search plus case-insensitive info-hash substring matching, combined as a union, debounced 150 ms after typing stops.
- **FR-049**: The system MUST apply actions to the whole selection even when a filter hides some selected torrents.
- **FR-050**: The system MUST provide status, label, and tracker filters in a sidebar with live counts, offering labels only when the daemon reports at least one, and matching a tracker filter when any announce URL on a torrent contains the selected host.
- **FR-051**: The system MUST provide a "No label" filter that matches torrents with an empty label.
- **FR-052**: The system MUST clear the current torrent selection when the user changes the status, label, or tracker filter.
- **FR-053**: The system MUST allow the sidebar to be collapsed and MUST remember that state; in collapsed mode the label and tracker lists MUST remain reachable.
- **FR-054**: The system MUST open a torrent's details on double-click and MUST provide the documented context menu with its shortcuts.
- **FR-055**: The system MUST provide an application menu covering the documented application, File, Edit, Actions, View, Servers, Window, and Help menus through the operating system's native menu bar; platform-specific item placement and accelerators are documented in `docs/ui.md` (for example, the macOS application menu carries Quit and Preferences, while the File menu carries Settings and Exit on Windows and Linux).
- **FR-056**: The system MUST provide the documented keyboard shortcuts for details, start, pause, verify, label, delete, delete-with-data, add, add-advanced, paste, paste-advanced, search, settings, select-all, server switching, and full screen.
- **FR-057**: The system MUST disable action menus and show "No actions available" while disconnected.
- **FR-058**: The system MUST show in-app notices for errors and successes, stacked, dismissible by click and dismissed automatically after 6 seconds.
- **FR-059**: The system MUST present the documented torrent-page layout — sidebar, action header, table, docked details panel, status footer — and MUST show an empty table with zeroed counts when connected to a daemon with no torrents.

**Actions and mutations**

- **FR-060**: The system MUST let the user start, pause, verify, move up in queue, move down in queue, set location, set label, set speed limits, set ratio limit, remove, and remove-with-data for the current selection.
- **FR-061**: The system MUST provide pause-all and resume-all actions that ignore the current selection.
- **FR-062**: The system MUST disable selection-dependent actions when nothing is selected.
- **FR-063**: The system MUST send the documented instruction and arguments for each action, identifying torrents by their info hashes.
- **FR-064**: The system MUST treat pause-all and resume-all as applying to every torrent and MUST NOT send torrent identifiers for them.
- **FR-065**: The system MUST apply speed limits in the daemon's stored unit, MUST clear a direction's limit when the user supplies zero, and MUST leave a direction unchanged when the user leaves it blank.
- **FR-066**: The system MUST set a torrent-specific ratio limit when the user applies a ratio.
- **FR-067**: The system MUST confirm before removing a torrent together with its data, only when the confirmation preference is enabled, and MUST NOT confirm when removing the torrent alone.
- **FR-068**: The system MUST name the affected torrents in the deletion confirmation, using the torrent's display name for one and a count for many.
- **FR-069**: The system MUST show the shared current value in the location, label, speed-limit, and ratio dialogs when all selected torrents agree.
- **FR-070**: The system MUST offer the server's saved locations when choosing a location and MUST request that the daemon move existing data when the location changes.
- **FR-071**: The system MUST refresh the affected torrents immediately after a successful action instead of waiting for the next scheduled refresh.
- **FR-072**: The system MUST report action failures with the documented user-facing message and MUST NOT expose raw daemon result strings in notices, except the duplicate-torrent message.
- **FR-073**: The system MUST write a torrent's label as a single label value and MUST clear labels when the user submits an empty value.

**Adding torrents**

- **FR-074**: The system MUST add torrents from `.torrent` files, magnet links, HTTP/HTTPS torrent URLs, drag-and-drop onto the window, the file picker, the clipboard, the operating system's magnet protocol, and a watched folder.
- **FR-075**: The system MUST parse torrent and magnet metadata locally so it can show the display name, info hash, total size, announce URLs, and file tree before uploading.
- **FR-076**: The system MUST present an add dialog with save location (including saved locations and saving the current path as a location), label, start toggle, sequential download, download and upload limits, peer limit, and a file tree with per-file selection.
- **FR-077**: The system MUST send unchecked files as the daemon's unwanted-file index list.
- **FR-078**: The system MUST apply the documented rules deciding when the add dialog appears: the always-prompt preference, the advanced command, and the platform's advanced modifier held during a drop.
- **FR-079**: The system MUST use the per-server default upload options for silent adds when enabled, and otherwise start the torrent with no other overrides. When the daemon reports that it could not fetch an HTTP/HTTPS URL, the system MUST download the URL itself and retry the add with the `.torrent` contents, and MUST show a specific message and send nothing further when the URL turns out to be a web page rather than a `.torrent`. It MUST also tell the user when an add is parked because no server is connected.
- **FR-080**: The system MUST recognise a duplicate torrent from the daemon's reply and MUST tell the user, naming the torrent, that it is already in Transmission; the notice MUST NOT read as an error, and no follow-up modification is sent.
- **FR-081**: The system MUST apply upload options the daemon's add call does not accept as a follow-up modification to the newly added torrent and MUST report a clear error when the daemon does not return the new torrent's identifier.
- **FR-082**: The system MUST delete the local `.torrent` source file after a successful upload only when the auto-remove preference is on, and MUST never delete a magnet or delete the file after a failure.
- **FR-083**: The system MUST reject clipboard content that is not a magnet or HTTP/HTTPS URL with a warning notice and MUST NOT contact the daemon.
- **FR-084**: The system MUST accept `.torrent` files opened by the operating system through the same path as the Add Torrent command, including the advanced-options rules.
- **FR-085**: The system MUST watch the configured folder non-recursively for new `.torrent` files, wait until each file's size is stable, and upload it once using the same rules as a manual add.
- **FR-086**: The system MUST ignore files that are still being written and MUST NOT upload the same path twice in one session unless the file was deleted and recreated.

**Details**

- **FR-087**: The system MUST provide a docked details panel for the selected torrent with Info, Files, Peers, and Trackers views.
- **FR-088**: The system MUST allow the details panel to be resized within the documented bounds and MUST persist its height.
- **FR-089**: The system MUST refresh the open torrent's details on a faster dedicated interval and MUST stop that refresh when the panel closes.
- **FR-090**: The system MUST request only the data each details view shows, and the Info view MUST NOT request file, peer, priority, or wanted data.
- **FR-091**: The system MUST present the documented Info sections and rows and MUST hide rows whose values are absent.
- **FR-092**: The system MUST present the Files view as a tree with per-file and per-folder selection state, size, progress, and priority, and MUST let the user set each file's priority to Skip, Low, Normal, or High.
- **FR-093**: The system MUST send the documented file-priority instructions, and choosing Skip MUST NOT send a priority value.
- **FR-094**: The system MUST present the Peers view with address, port, client, progress, speeds, connection direction, and flags, and MUST leave the country column blank rather than contacting a network geo service.
- **FR-095**: The system MUST present the Trackers view with the documented columns and MUST let the user add, edit, and remove trackers, confirming removal.
- **FR-096**: The system MUST resolve a tracker's identity by its announce URL before editing or removing it and MUST report a clear error when the tracker is not found.
- **FR-097**: The system MUST show a loading indicator on the first load of the Files, Peers, and Trackers views and an inline error message when the request fails.
- **FR-098**: The system MUST show "Select a torrent to view its details." when the torrent whose details are open disappears.
- **FR-099**: The system MUST offer a per-row copy control on the copyable Info rows that writes that row's full value to the clipboard.

**Settings and persistence**

- **FR-100**: The system MUST store settings in a single document in the platform's per-user configuration location.
- **FR-101**: The system MUST merge stored settings with defaults on load, taking the default for missing keys, ignoring unknown keys, and keeping window bounds in the same document.
- **FR-102**: When the settings document is corrupt, the system MUST preserve it as a backup, start from defaults, and notify the user once.
- **FR-103**: The system MUST persist every documented setting: startup behavior, system startup, refresh interval, close-to-tray, debug mode, source-file auto-removal, always-prompt upload options, deletion confirmation, watch folder, magnet-protocol registration, automatic updates, and interface preferences for resize mode, notifications, display size, compact rows, clean names, fixed header, theme, collapsed sidebar, speed unit, details height, and details view.
- **FR-104**: The system MUST apply settings changes immediately, with a 200 ms debounce for text entry, and MUST NOT require a separate save action.
- **FR-105**: The system MUST present settings as an overlay over the current screen with General, Connection, Layout, Servers, Advanced, and About sections and a control that returns to the previous screen.
- **FR-106**: The system MUST present the Connection section for the active profile or a new unsaved profile, with the same fields as the welcome form and no client-type picker.
- **FR-107**: The system MUST present the Layout section as a reorderable list of columns with enable toggles and MUST explain that a server is required when none is connected.
- **FR-108**: The system MUST present the Servers section with a default toggle, host, protocol, TLS state, port, username, and the documented per-row actions, including disabling insecure TLS only for servers that have it enabled.
- **FR-109**: The system MUST present the Advanced section with watch folder, per-server default upload options, label colors, and saved locations.
- **FR-110**: The system MUST let the user override a label's color with a hue value per server, MUST be able to reset the override, and MUST otherwise derive a stable color from the label text.
- **FR-111**: The system MUST present the About section with the application version, the build target, the interface framework version, and the connected daemon version or a not-connected state.
- **FR-112**: The system MUST persist window position, size, maximized, and fullscreen state, restore them on launch, and clamp restored bounds to a visible display by centering the window when the saved position is off-screen.
- **FR-113**: The system MUST use a documented default window size and enforce a documented minimum size.
- **FR-114**: The system MUST title the window with the application name and, when connected, the active profile's name or host.
- **FR-115**: The system MUST apply the theme preference (system, light, or dark), following the operating system live when set to system.
- **FR-116**: The system MUST render the interface from a single stylesheet using theme properties, with no runtime style injection.
- **FR-117**: The system MUST apply the display size, compact-row, and fixed-header preferences to the torrent table.
- **FR-118**: The system MUST remember the last details view within a session and MUST NOT persist torrent selection as a setting.
- **FR-119**: The system MUST provide a control that restores the connection path field to its default.
- **FR-120**: The system MUST log to the console in development builds and to a size-rotated file in the configuration directory in release builds, and MUST enable developer tools only when debug mode is on.

**Desktop integration**

- **FR-121**: The system MUST run as a single process with a single window and an optional tray icon.
- **FR-122**: When close-to-tray is enabled, closing the window MUST hide it and leave the tray available, the tray MUST offer Show and Quit, and clicking the icon MUST show the window; when disabled, closing MUST quit.
- **FR-123**: Quit from the tray or the application menu MUST always exit, even when close-to-tray is enabled.
- **FR-124**: The system MUST support launching at login in either an "open" or a "background" mode on macOS and Windows, and MUST hide that control on Linux.
- **FR-125**: The system MUST register and unregister itself as the handler for magnet links on macOS and Windows, and MUST hide that control on Linux while still accepting a magnet argument if the user registers it.
- **FR-126**: The system MUST hold a magnet link received while disconnected and add it after the next successful connection in the same process.
- **FR-127**: The system MUST ensure only one instance runs: a second launch MUST forward any magnet or torrent argument to the running instance and exit.
- **FR-128**: The system MUST use the operating system's file and folder pickers for torrent files and for the watch folder.
- **FR-129**: The system MUST open the project's web page and update links in the system browser.
- **FR-130**: The system MUST check for a newer release at most once a day when automatic updates are enabled, and on demand from the Help menu, and MUST notify the user of the newer version with a link to its release page; it MUST NOT download or replace the application binary.
- **FR-131**: The system MUST be distributable as a native application package for macOS, Windows, and Linux in the documented formats, with one application icon derived from a single source asset and a license file covering this repository only.

**Lightweight operation**

- **FR-132**: Release builds MUST keep the application binary under 25 MB before the operating-system webview is counted.
- **FR-133**: The application MUST use under 80 MB of memory when idle and connected with no torrents, and under 150 MB with 2,000 torrents and the details panel closed.
- **FR-134**: The application MUST paint its first frame in under 1 second on a warm start.
- **FR-135**: Applying a refreshed list of 2,000 torrents MUST take under 16 ms of main-thread work and MUST NOT drop a frame.
- **FR-136**: A routine list response for 2,000 torrents MUST stay under 2 MB and MUST never contain piece or peer arrays.
- **FR-137**: When a performance budget is missed, the remedy MUST be to do less work, not to add threads or retain whole response payloads in a cache.
- **FR-138**: The application MUST NOT ship a bundled browser engine, a Node runtime, or a separate renderer process.

**Scope, safety, and licensing**

- **FR-139**: The application MUST communicate only with Transmission and MUST NOT include any other daemon client, a mock client, or a dormant client-plugin abstraction.
- **FR-140**: The application MUST NOT include a built-in torrent engine and MUST only issue remote procedure calls.
- **FR-141**: The application MUST NOT expose rename-on-add, skip-hash-check, first-and-last-piece priority, or an alternative speed toggle.
- **FR-142**: The application MUST NOT support plugins, themes beyond light, dark, and system, or a web-hosted mode.
- **FR-143**: The application MUST NOT contain copied source, markup, or styles from the reference implementation and MUST NOT vendor its UI toolkit or artwork.
- **FR-144**: The application MUST keep the deliberate divergences from the reference implementation: compact list requests, incremental updates with periodic reconciliation, credential-store passwords, and a fixed Transmission endpoint.
- **FR-145**: The application MUST record any API substitution, added platform dependency, or measured performance result in the project's decisions document.
- **FR-146**: Capabilities not present in the product contract MUST be recorded as decisions and MUST NOT be implemented without amending the contract.

### Key Entities

- **Connection Profile**: a saved Transmission endpoint. Holds host, protocol, port, path, username, optional display name, default flag, last-used time, TLS trust state, trusted-certificate reference, and per-server preferences (columns, widths, sort, saved locations, default upload options, label colors). Its password lives in the operating system credential store, never in the profile.
- **Trusted Certificate**: an explicit trust decision for one server, identified by a SHA-256 fingerprint with a stored certificate file, used as an additional root for that server only.
- **Application Settings**: the single persisted document holding global preferences, window bounds, the list of connection profiles, and the list of trusted certificates.
- **Torrent Snapshot**: the compact per-torrent record the interface renders, containing identity, name and display name, state and error, progress, sizes, speeds and limits, ratio, dates, times, queue position, label, group, tracker summary, peer and seed counts, privacy and stalled flags, and file count.
- **Torrent File Entry**: one file inside a torrent, with path, name, size, progress, priority, and wanted state; grouped into a folder tree for display.
- **Peer**: one swarm participant, with address, port, client, progress, transfer rates, connection direction, and flags.
- **Tracker**: one announce endpoint for a torrent, with URL, status, tier, peer/seed/leech counts, download count, and announce times; also used for sidebar host filters.
- **Label**: a user-facing tag on torrents, optionally color-overridden per server, used for filtering, bulk assignment, and sidebar counts.
- **Saved Location**: a reusable download path with a small built-in icon, offered in the add and set-location flows.
- **Notice**: a transient in-app message for an error or success, stacked and auto-dismissed.
- **Details View State**: which torrent's details are open, the active view, and the panel height.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A first-time user with a reachable daemon completes the connection and reaches the torrent list in under 60 seconds from launch.
- **SC-002**: Torrent list changes made on the daemon appear in the app within one refresh interval, for all three interval choices.
- **SC-003**: Every documented torrent action (start, pause, verify, queue up, queue down, set location, set label, set speed limits, set ratio, remove, remove with data) succeeds on the first attempt against a conforming daemon.
- **SC-004**: With 2,000 torrents and the details panel closed, the app stays under 150 MB of memory and applying a list update never drops a frame.
- **SC-005**: Idle and connected with no torrents, the app stays under 80 MB of memory; a warm start paints its first frame in under 1 second; the release application binary is under 25 MB before the operating-system webview.
- **SC-006**: A routine 2,000-torrent list refresh stays under 2 MB and contains no piece or peer arrays.
- **SC-007**: Every setting, including window bounds and per-server column layout, survives quitting and relaunching unchanged.
- **SC-008**: No password appears in the settings document, logs, or diagnostics for any configured server.
- **SC-009**: The repository contains no copied source, markup, styles, or artwork from the reference implementation.
- **SC-010**: A magnet link opened from the operating system adds a torrent in the running app, and a second launch forwards its argument and exits.
- **SC-011**: A user can narrow a large list to a specific torrent by typing part of its name or its info hash, with results appearing within a quarter second of typing stopping.
- **SC-012**: The same functional checks pass on macOS, Windows, and Linux, except for the documented Linux exceptions (system startup and magnet registration) and update behavior, which only notifies.

## Assumptions

- The user has access to a Transmission daemon speaking the standard Transmission RPC surface, and the daemon's RPC specification is the authority for any protocol detail this specification or `docs/transmission.md` does not state.
- The detailed field mappings, screen contents, setting names, and desktop behaviors are those already recorded in `docs/transmission.md`, `docs/ui.md`, `docs/settings.md`, `docs/desktop.md`, and `docs/architecture.md`; this specification summarizes them and does not replace them.
- The daemon's advanced capabilities used by the product (magnets, labels, upload-time file selection, file priorities, set location, details, peers, trackers, tracker editing, tracker filtering, per-torrent speed limits, per-torrent ratio limits, free disk space) are available on every successful connection.
- The app manages one active connection at a time; several profiles may be saved, but only one daemon is monitored at once.
- The app is single-user, local-only, with no accounts, cloud sync, telemetry, or remote access.
- The interface copy is English-only for this version.
- The reference implementation is used only as a behavioral reference; its code, markup, styles, and artwork are not reused, and the project is licensed separately.
- The project's public home is a GitHub repository used for the "Learn More" link and the release-based update check.
- Out of scope for this version: any daemon other than Transmission, a built-in torrent engine, an in-app auto-updater that downloads or replaces the binary, pixel-matching the reference implementation's screenshots, plugins, themes beyond light/dark/system, a web-hosted mode, rename-on-add, skip-hash-check, first-and-last-piece priority, and the alternative speed toggle.
- Verification of the performance budgets happens on a laptop-class machine with a release build, a visible window, and a 2,000-torrent fixture.
