---
name: "rustmission-add-protocol-method"
description: "Add one Transmission RPC method to rustmission end to end — types, mapper, worker, event, UI, fixture and test — with the gate that must pass at each step."
compatibility: "Requires the rustmission repository, Cargo offline, and a recorded fixture or a documented reason to fake one"
metadata:
  author: "rustmission"
  source: "src/transmission/, tests/rpc_client.rs, docs/architecture.md"
---

# Add one RPC method

A method is added in six steps, in this order. Each step names the gate that
will fail if it is done carelessly. Do not start with the UI.

## 1. Types — `src/transmission/types.rs`

- A view→worker request is a variant on `Command`; a worker→view result is a
  variant on `Event`. Payloads are plain structs with the fields the daemon
  returns, not the raw `serde_json::Value`.
- Derive exactly what the neighbours derive (`Debug`, `Clone`, `PartialEq` for
  protocol types). Do not introduce a new trait bound without a reason.
- Gate: `G3` (no `unwrap`/`expect`/`panic` in production) and `G2` (clippy at
  `-D warnings`). A `Command` variant that grows past the clippy size threshold
  needs `#[expect(clippy::large_enum_variant, reason = "...")]`, never `#[allow]`
  (`G4`).

## 2. Mapper — `src/transmission/map.rs`

- Write a pure `fn <method>_request(...) -> (String, Value)`: the exact
  Transmission method name first, the arguments object second. Follow
  `action_request` (line ~889) and `add_request` for shape: build a
  `serde_json::Map`, insert `ids` as a string array, and add only the fields the
  method documents.
- Response mapping belongs in a `fn <thing>_row`/`fn <thing>_details` next to
  its siblings; missing fields map to `Option`, never to a default that hides a
  protocol change.
- Gate: `G11` (`tests/property.rs`) — the mapper should be total over generated
  documents; `G6` — `map.rs` is transport and may not name the view layer.

## 3. Worker — `src/transmission/session.rs`

- Add the `Command` arm to `handle_command` (line ~298) and a `fn` that mirrors
  `torrent_action` (line ~557):

```rust
fn <name>(&mut self, ...) {
    let Some(session) = self.session.clone() else { return; };
    let events = self.events.clone();
    let current = Arc::clone(&self.generation);
    self.handle.spawn(async move {
        let (method, arguments) = map::<name>_request(...);
        // session.client.call(&method, arguments).await
        // map the error with error.kind.sentence(), never with unwrap
        let _ = events.send(Event::<Name> { .. });
    });
}
```

- Before emitting an event, check the generation the request was issued under:
  `if current.load(Ordering::SeqCst) != session.generation { return; }`.
  A stale reply must not repaint a newer connection.
- Request a refresh after a successful mutation (`Fresh`/`RecentlyActive`),
  matching the neighbouring arms; do not poll here.
- Gate: `G10` (`tests/worker_poll.rs`) for anything touching cadence, `G6` for
  the layer edge, `G3` for error handling.

## 4. Event handling — `src/app.rs`

- Handle the `Event` variant where the neighbours are handled
  (`Event::ActionFinished` at line ~405, `Event::AddFinished` at line ~419):
  update state, then a `Notice` if the user needs to see the outcome.
- The event must be exhaustive: a new `Event` variant makes every `match` fail
  to compile, which is the point — do not add a catch-all.
- Gate: `G12` (`tests/ui_behavior.rs`) once the visible outcome is asserted.

## 5. UI — `src/ui/**`

- Dispatch through the existing command seam
  (`crate::transmission::session::CommandSender`), never through a new channel.
- A new file is a new feature-map row (`G7`): add it to
  `docs/feature-map.md` in the same change, and use the
  `rustmission-feature-map` skill for the row shape.
- Gate: `G7` (feature map), `G12` (rendered behaviour), `G6` (the view may not
  import `reqwest`, `crate::platform`'s OS crates, or name the transport
  internals).

## 6. Fixture and test

- Prefer a recorded body: `tests/fixtures/<method>.json` captured with
  `scripts/capture_fixtures.sh`, listed in `tests/fixtures/PROVENANCE.md`. If no
  daemon is available, take the closest recorded body and say so in the test
  comment-free style the neighbours use (the fixture's provenance is the
  record).
- Add the assertion to `tests/rpc_client.rs` next to the method's siblings
  (e.g. `simple_actions_use_the_documented_method_and_carry_the_ids`): assert
  the URL path, the method name **and** the exact arguments body the daemon
  would receive. A test that only checks the status code proves nothing.
- Load fixtures through `tests/common::fixture(name)`; never read the real user
  profile and never open a socket to a live daemon (the mock server is
  `wiremock`).

## Finish

```bash
cargo test --offline --test rpc_client            # the new assertion
cargo test --offline --test property              # mapper totality, if touched
cargo clippy --all-targets --offline -- -D warnings
scripts/gate.sh --fast
```

A new method that changes behaviour in the details panel or the add dialog also
needs its `G12` behaviour test and its feature-map row before the gates are
green. Report the exact commands and exit codes when you hand the change over.
