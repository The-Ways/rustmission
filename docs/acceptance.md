# Acceptance checks

Run these at the end of each milestone. “Pass” means the check is true in a release or debug run as noted.

## M0

- `cargo test` passes.
- `dx serve` opens a window titled rustmission.
- Quit and relaunch: theme and window size match the previous session.
- Delete `settings.json` and relaunch: defaults from `docs/settings.md` are in effect (`refresh_rate_ms` 2000, clean names on, close to tray on).
- Activity Monitor / Task Manager: idle RSS under 80 MB. Record the number.

## M1

- Mock server test: a 409 with `X-Transmission-Session-Id` is followed by one retry that sends that header, and `session-get` version is returned.
- Mock server test: HTTP 401 maps to “Incorrect username or password.”
- Mock server test: a `result` other than `success` is an error.
- Against a real Transmission, or the mock: welcome form with host `127.0.0.1`, port `9091`, path `/transmission/rpc` connects and the footer shows `Transmission <version>`.
- Password is absent from `settings.json` and present in the keychain (or the test double).

## M2

Unit tests, no daemon:

- Status 4 → text Downloading, sidebar downloading.
- Status 6 → Seeding.
- Status 0 and `percentDone` 1 and error 0 → Completed, sidebar finished, not stopped.
- Status 0 and `percentDone` 0.5 → Stopped.
- Status 2 → Verifying, displayed percent is `recheckProgress`, sidebar downloading.
- Status 1 → Queued to Verify.
- `error` 2 and status 4 → status text Downloading, Failed filter includes it.
- `uploadLimit` 100 and `uploadLimited` true → 102400 bytes/s.
- `rateDownload` 1048576 and speed unit bytes → `1 MB/s`. Same value in bits → `8.4 Mb/s` or the exact `formatBits` result (`8 * 1048576` with decimal prefixes and one fraction digit).
- Name `Foo.Bar_[GRP]` with clean names on → `Foo Bar [GRP]`.
- ETA 0 and ETA greater than 30 days render blank.
- Ratio 1.5 → `1.50`. Negative ratio renders blank.

UI, with a fixture of 50 rows:

- Search `abc` hides non-matching names and still matches an info hash substring.
- Shift-click and Cmd-click match `docs/ui.md`.
- Arrow keys move the selection.
- Only visible rows exist in the DOM for a 2,000-row fixture (assert the row node count is well under 100).

## M3

Mock tests for the JSON body of each action in the actions table of `docs/transmission.md`, including pause-all sending no ids, and delete-local-data true vs omitted.

UI: Delete asks for confirmation only for the data-deleting command, and only when the setting is on. Removing the torrent alone does not ask.

## M4

- Magnet add sends `filename`.
- File add sends base64 `metainfo`.
- Duplicate reply surfaces the duplicate sentence and does not send `torrent-set`.
- Unchecked file indexes appear in `files-unwanted`.
- Peer limit and speed limits go out in the follow-up `torrent-set`, not in `torrent-add`.
- `auto_remove_torrents` deletes the source `.torrent` after success and leaves it after failure.
- Holding the advanced modifier opens the dialog even when the always-prompt setting is off.

## M5

- Info tab does not request `files` or `peers`.
- Files tab maps `fileStats` progress and wanted fallbacks.
- Priority High sends `files-wanted` and `priority-high`.
- Skip sends `files-unwanted` only.
- Tracker edit resolves `trackers[].id` by announce URL, then sends `trackerReplace`.
- Missing tracker errors with “Transmission tracker was not found”.

## M6

- Each general-setting control round-trips through `settings.json`.
- Watch folder uploads a newly created stable `.torrent` once.
- Label hue override survives restart.
- Column reorder changes the header order.

## M7

- Second process with a magnet argument exits and the first process receives the magnet.
- Close with close-to-tray hides the window; Quit exits.
- Certificate modal Trust retries once and persists the fingerprint.
- Check For Updates against a stub HTTP server shows the higher tag.

## M8

Release build, 2,000-row fixture, details closed:

- RSS under 150 MB.
- Applying a snapshot does not stall the UI long enough to drop a frame on the machine you used. Record RSS, binary size, and machine in `docs/DECISIONS.md`.

## Full pass

Walk `SPEC.md` “Definition of done” on macOS. File any miss as a bug against the spec section, not as a new feature.
