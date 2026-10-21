# Contract: Settings Schema (persisted state)

**Feature**: rustmission — Lightweight Desktop Transmission Client | **Date**: 2026-10-14

This is the persisted contract owned by `src/persist/`. It is the shape on disk at `<config dir>/settings.json`, plus the keychain and certificate files that live beside it. Field names and default values are exact and are not to be renamed.

## 1. File locations

| Path | Contents |
| --- | --- |
| `<config dir>/settings.json` | The document below |
| `<config dir>/settings.json.tmp` | Transient write target; renamed over the real file |
| `<config dir>/settings.json.bak` | The previous document after a corrupt load |
| `<config dir>/certs/<fingerprint_sha256>.pem` | One trusted certificate per file |
| `<config dir>/logs/rustmission.log` | Release log, rotated at 1 MB, two files |
| OS keychain, service `rustmission`, account `server:<server-id>` | The password |
| OS keychain, service `rustmission`, account `indexer:<indexer-id>` | The tracker API key |

`<config dir>` is `ProjectDirs::from("info", "theways", "rustmission")`.

## 2. Document schema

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
  "automatic_updates": true,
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

## 3. Top-level fields

| Field | Type | Default | Values / rules |
| --- | --- | --- | --- |
| `startup` | string | `"default"` | `default` (connect to the server flagged default; open welcome if none) \| `ask` (always open welcome, listing saved servers above the form) \| `latest` (connect to the greatest `last_used_unix_ms`) |
| `system_startup` | string | `"disabled"` | `disabled` \| `open` \| `background`; the control is hidden on Linux |
| `refresh_rate_ms` | number | `2000` | `1000` \| `2000` \| `4000` only; UI labels Fast / Default / Slow |
| `close_to_tray` | bool | `true` | Close hides to the tray instead of quitting |
| `debug_mode` | bool | `false` | Devtools shortcut and info-level logs; never changes RPC behaviour |
| `auto_remove_torrents` | bool | `false` | Delete the local `.torrent` after a successful file upload |
| `always_prompt_upload_options` | bool | `false` | Always open the add dialog |
| `confirm_torrent_deletion` | bool | `true` | Confirm remove-with-data |
| `watch_directory` | string | `""` | Empty disables; watched non-recursively for `*.torrent` |
| `magnet_protocol` | bool | `false` | Registered as the OS magnet handler; control hidden on Linux |
| `automatic_updates` | bool | `true` | When true, check the release feed at most once a day on launch; the Help menu checks on demand regardless. Never downloads or replaces the binary |
| `ui` | object | see below | Interface preferences |
| `servers` | array | `[]` | Server objects (§4) |
| `certificates` | array | `[]` | `{ "fingerprint_sha256": "...", "pem_path": "certs/<fingerprint>.pem" }` |
| `window` | object | see §5 | Window bounds |

**Not present, by design**: any password field. Passwords exist only in the keychain.

## 4. Server object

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

| Field | Type | Rules |
| --- | --- | --- |
| `id` | string (UUID v4) | Keys the keychain account `server:<id>` and the certificate reference |
| `name` | string | Optional display name; empty means `Transmission @ <host>` in menus |
| `host` | string | Host or IP; IPv6 stored unbracketed |
| `protocol` | string | `http` \| `https` |
| `port` | number | Default `9091` |
| `path` | string | Default `/transmission/rpc` |
| `username` | string | Empty allowed |
| `default` | bool | At most one server is `true`; toggling one on clears the others |
| `last_used_unix_ms` | number | Updated on connect; drives `startup: "latest"` |
| `tls_security` | string | `default` \| `insecure` |
| `certificate_fingerprint` | string \| null | Selects the PEM to load as an additional root |
| `columns` | array | Ordered `{ "name": "Name", "enabled": true }`; empty means the `docs/ui.md` defaults; unknown names are dropped; new columns append as disabled |
| `column_widths` | object | Column name → pixels |
| `sort_key` | string \| null | `null` means queue position ascending |
| `sort_desc` | bool | Default `true` |
| `saved_locations` | array | `{ "path": "/data/torrents", "icon": "folder" }`; icon is one of `folder`, `download`, `film`, `music`, `server`; default `folder` |
| `default_upload_options_enabled` | bool | Per-server toggle for silent-add options |
| `default_upload_options` | object | Same fields as the add dialog minus the file tree; prefills the dialog and is used for silent adds |
| `label_colors` | object | Label string → hue degrees 0–359 |

## 4b. Indexer object

| Field | Type | Default | Rules |
| --- | --- | --- | --- |
| `id` | string (UUID v4) | — | Keys the keychain account `indexer:<id>` |
| `name` | string | `""` | Trimmed; empty falls back to the `base_url` host |
| `base_url` | string | `""` | Trimmed; `https://` prefixed when the value has no scheme; trailing `/` removed; only the origin survives, so any `?query` or `#fragment` is cleared; only http and https with a host survive, and a URL carrying a username or password drops the whole indexer (no plaintext credentials in the settings document) |
| `api_path` | string | `/api` | Leading `/` added, trailing `/` removed; blank becomes `/api` |
| `enabled` | bool | `true` | Only enabled indexers are searched |
| `priority` | number | `25` | Clamped to 1–50; lower is asked first, and orders both the search fan-out and the dedupe winner |
| `categories` | array | `[]` | Torznab category ids, sorted and de-duplicated; empty means every category |
| `tls_security` | string | `default` | `default` \| `insecure`; there is no pinned certificate for a tracker |

Indexers are global, not per server. There is no key field: the API key lives in the keychain under
`indexer:<id>` and never reaches this document. A blank `id` drops the indexer, and the first of two
indexers sharing an id wins (`docs/DECISIONS.md`, 2026-10-20).

## 5. Window object

| Field | Type | Default | Rules |
| --- | --- | --- | --- |
| `x`, `y` | number | `0`, `0` | Clamped to a visible display; centred when outside every monitor |
| `width`, `height` | number | `1100`, `720` | Minimum 800×500 |
| `maximized` | bool | `false` | — |
| `fullscreen` | bool | `false` | — |

## 6. Load and save rules

1. **Merge with defaults**: a missing key takes its default; an unknown key is ignored (it is not preserved, except under the documented `extra` convention).
2. **Corrupt document**: move the file to `settings.json.bak`, start from defaults, and show exactly one toast saying settings were reset.
3. **Atomic save**: write to `settings.json.tmp`, then rename over `settings.json`. Never truncate the live file.
4. **Immediate save**: every control change saves on change, debounced 200 ms for text fields. There is no Save button.
5. **No credentials**: the serializer has no password field, so a password cannot reach the file.
6. **Certificate files**: a trusted certificate is written to `certs/<fingerprint_sha256>.pem` and referenced by `certificate_fingerprint` on the server. Removing the server removes both.
7. **Keychain**: only `src/persist/secrets.rs` touches `keyring`; account formats are exactly `server:<server-id>` for a password and `indexer:<id>` for a tracker API key. Deleting a server or an indexer deletes its account.
8. **Selection is not a setting**: selection lives in memory only. Sort key, column order, enabled flags, and widths are per server and are persisted.
9. **Tracker search state is not a setting**: the overlay's query, type, category and results live in memory only. The indexers, their keys and their categories do not.
