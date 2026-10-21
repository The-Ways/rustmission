# Torznab fixture provenance

Every file in this directory was written by hand from the published protocol
documents:

- Torznab 1.0 ("Torznab API" specification, the `caps` and `search` endpoints)
- Newznab API 1.0 (the `<newznab:attr>` attribute feed Torznab inherits, and
  the numbered error codes)

None of them is a recording. No Torznab host resolved or answered from the
build machine, so there was nothing to record: `feed.animetosho.org` failed
with "Could not resolve host" and `tntracker.org` closed the connection
(docs/validation.md). The endpoints named in `src/indexer/catalog.rs` are
therefore unverified, and the live checks stay manual.

Nothing here is copied from Prowlarr. Prowlarr ships under GPL-3.0 and
rustmission is MIT; only the public wire format was implemented, never its
source or its fixtures. The title, host, hashes, and sizes below are invented.

The fixtures are consumed by `tests/torznab_map.rs` (parsing) and
`tests/torznab_client.rs` (served over a local HTTP stub).
