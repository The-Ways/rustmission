# Settings and persistence

Store settings at `<config dir>/settings.json`. Store tracker API keys only in the OS keychain, never in the document: account `indexer:<indexer-id>` for a tracker API key, and `indexer-group:<base-url>` for the one key shared by Prowlarr indexers under `/<numeric-id>/api`.

On load, merge with defaults the way Electorrent’s `normalizeSettings` does: missing keys take the default, unknown keys are ignored. Corrupt JSON: move the file to `settings.json.bak` and start from defaults, then toast once that settings were reset.

Window bounds live in the same file under `window`.

## Files on disk

Everything sits under the platform config directory for the application id
`info.theways.rustmission` (see
[`contracts/settings-schema.md`](../specs/001-rustmission-desktop-client/contracts/settings-schema.md)):

| OS | Directory |
| --- | --- |
| macOS | `~/Library/Application Support/info.theways.rustmission/` |
| Windows | `%APPDATA%\theways\rustmission\config\` |
| Linux | `$XDG_CONFIG_HOME/rustmission/` (default `~/.config/rustmission/`) |

Inside it: `settings.json` (the document), `settings.json.bak` after a corrupt
load, `certs/<fingerprint>.pem` for trusted certificates, `logs/rustmission.log`
in release builds, and `instance.port` for the single-instance handoff.
Passwords are not in the document; they are in the OS keychain, service
`rustmission`, account `server:<server-id>`. Tracker API keys use the indexer
accounts listed at the top of this page.

## Schema

```json
{
  "startup": "default",
  "system_startup": "disabled",
  "refresh_rate_ms": 2000,
  "close_to_tray": true,
  "debug_mode": false,
  "auto_remove_torrents": false,
  "always_prompt_upload_options": false,
  "confirm_torrent_deletion": true,
  "watch_directory": "",
  "magnet_protocol": false,
  "ui": {
    "resize_mode": "overflow",
    "notifications": true,
    "display_size": "normal",
    "display_compact": false,
    "clean_names": true,
    "fixed_header": false,
    "theme": "system",
    "sidebar_collapsed": false,
    "speed_unit": "bytes",
    "details_height_px": 280,
    "details_tab": "info"
  },
  "servers": [],
  "indexers": [],
  "certificates": [],
  "window": { "x": 0, "y": 0, "width": 1100, "height": 720, "maximized": false, "fullscreen": false }
}
```

`startup`: `default` | `ask` | `latest`.

- `default`: connect to the server flagged `default`. If none, open welcome. If the server is unreachable, the torrent page stays up with its connection-problem banner.
- `ask`: open welcome even when servers exist. Welcome lists saved servers above the form. A connection that succeeds from this form goes to the torrent page.
- `latest`: connect to the server with the greatest `last_used_unix_ms`. If it is unreachable, the torrent page stays up with its connection-problem banner.

`system_startup`: `disabled` | `open` | `background`. Hidden on Linux. See `docs/desktop.md`.

`refresh_rate_ms`: 1000, 2000, or 4000 only. Labels in the UI: Fast (1 second), Default (2 seconds), Slow (4 seconds).

`theme`: `system` | `light` | `dark`.

`resize_mode`: `fixed` | `overflow` | `relative`. UI labels: Static, Overflow, Relative.

`speed_unit`: `bytes` | `bits`. Labels: Bytes (MB/s), Bits (Mb/s).

## Server object

```json
{
  "id": "uuid",
  "name": "",
  "host": "127.0.0.1",
  "protocol": "http",
  "port": 9091,
  "path": "/transmission/rpc",
  "username": "",
  "default": false,
  "last_used_unix_ms": 0,
  "tls_security": "default",
  "certificate_fingerprint": null,
  "columns": [],
  "column_widths": {},
  "sort_key": null,
  "sort_desc": true,
  "saved_locations": [],
  "default_upload_options_enabled": false,
  "default_upload_options": { "start_torrent": true },
  "label_colors": {}
}
```

`columns` is the ordered list of `{ "name": "Name", "enabled": true }`. Empty means the defaults in `docs/ui.md`. Unknown column names are dropped. New columns the app adds later append as disabled.

`saved_locations`: `{ "path": "/data/torrents", "icon": "folder" }`. Icon is a small built-in name: `folder`, `download`, `film`, `music`, `server`. Default icon `folder`.

`label_colors`: map of label string to hue degrees 0–359.

`tls_security`: `default` | `insecure`.

At most one server has `default: true`. Toggling one on clears the others.

## Indexer object

```json
{
  "id": "uuid",
  "name": "",
  "base_url": "https://tracker.example.org",
  "api_path": "/api",
  "enabled": true,
  "priority": 25,
  "categories": [],
  "tls_security": "default"
}
```

An indexer is a Torznab tracker consulted for search results; it is not a download client, and indexers
are global rather than per server (`docs/DECISIONS.md`, 2026-10-20).

There is no key field, by design: the API key lives in the keychain under `indexer:<indexer-id>`
(or the shared `indexer-group:<base-url>`) and never reaches this document. Removing an indexer
deletes its own account; a shared group stays while another peer still uses it.

Normalize on load:

- `base_url` is trimmed; a value with no `://` is given `https://`; the trailing `/` is removed. A
  blank URL, a scheme other than http/https, or a host-less URL drops the whole indexer. Only the
  origin survives: a `?query` or `#fragment` is cleared, because the request URL is built as
  `{base_url}{api_path}` and `https://host/?x=1` would otherwise become
  `https://host/?x=1/api?t=caps`. A URL carrying a username or password drops the indexer as well —
  the settings document is plain JSON, and a credential in it would be a plaintext secret
  (`SPEC.md`, non-negotiable 4). Keys belong in the keychain.
- `api_path` gets a leading `/` and loses its trailing one; blank becomes `/api`.
- `name` is trimmed, and a blank name falls back to the URL host.
- `priority` is clamped to 1–50 (default 25). Lower is asked first.
- `categories` are Torznab category ids, sorted and de-duplicated; empty means every category.
- A blank `id` drops the indexer, and the first of two indexers sharing an id wins.

Searching asks only the indexers with `enabled: true`, in priority order.

## General settings controls

Match Electorrent’s cards:

- Startup Connection
- Theme
- System Startup (hidden on Linux)
- Display Size
- Speed Units
- Table Resize Style
- Synchronization Speed
- Magnet Links (hidden on Linux; stored in `magnet_protocol`)
- Compact Listings
- Notifications
- Run in Background (`close_to_tray`)
- Clean Names
- Fixed Header
- Debug Mode
- Automatic Updates (see desktop doc; default on)
- Delete Torrent Files (`auto_remove_torrents`)
- Always prompt for upload options
- Confirm torrent data deletion

## Connection tab

Edits the active server, or a new unsaved server when the user chose Add new server. Fields are the welcome fields without a client picker. Connect button connects and sets `last_used_unix_ms`.

## Layout tab

A table of columns: drag handle, enabled checkbox, name. Order in this table is the table column order. Requires a server. With no server, say so.

## Servers tab

Columns: Default toggle, Host, Protocol, TLS, Port, Username, Actions.

Actions:

- Move up (disabled for the first row). Order is the menu radio order.
- Rename (optional display name).
- Disable insecure TLS, shown only when `tls_security` is `insecure`.
- Remove. Confirms, disconnects if it was the active server, deletes the keychain item and the trusted certificate reference.

Protocol cell shows a lock icon for `https` and an open lock for `http`. TLS cell shows “Insecure TLS” only when that flag is set.

## Advanced tab

**Watch folder.** Path field, Browse, Clear. Empty disables. When set, watch the directory non-recursively for new files whose name ends in `.torrent`. On create or move-into, wait until the file size is stable for 400 ms, then upload it with the same rules as a manual add (prompt or default options). Ignore files still being written. Do not upload the same path twice in one process unless the file was deleted and recreated.

**Default upload options.** Toggle per server. When on, show the same fields as the add dialog, minus the file tree. These values prefill the add dialog and are used for silent adds.

**Label colors.** One row per known label on the active server: chip, Change, Reset. Change opens a hue slider 0–359. Reset deletes the override. Empty state: “No labels found for this server yet.” No server: “Connect to a server to manage label colors.”

**Saved locations.** List with remove. Add button asks for a path and an icon. Empty and disconnected copy matches Electorrent’s sentences in the advanced settings template.

## About tab

Show:

- Application version from `CARGO_PKG_VERSION`
- Target triple
- Dioxus version compiled in
- Connected Transmission version, or “Not connected”

## Certificates

`certificates` is a list of `{ "fingerprint_sha256": "...", "pem_path": "certs/<fingerprint>.pem" }`. PEM files live under the config dir. The connection layer loads the PEM whose fingerprint matches the server’s `certificate_fingerprint`.

## Indexer search is not a setting

The tracker search overlay's query, type, category and results are memory-only, like the torrent list.
The indexers themselves, their keys and their categories are settings or keychain entries.

## Sort and selection are not settings

Selection is memory-only. Sort key and column widths are per server and are settings.
