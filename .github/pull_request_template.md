<!--
Shared pull request template for the SCANNOW workspace. The same body ships in
every repo so a diff stays comparable across them: add repo-specific items
after "Validation and proof" rather than rewording the shared sections.

The `pr-body` workflow (`.github/workflows/pr-body.yml`) reads this body and
refuses one that is missing the three sections or the four proof items, so a PR
opened with `gh pr create --body ...` or by an agent is held to the same shape.
-->

## Why

What problem does this solve?

## What changed

- Describe the smallest useful change.
- Call out anything intentionally left unchanged.

## Validation and proof

- [ ] Focused tests pass
- [ ] Existing control behavior is covered
- [ ] UI proof is attached when relevant
- [ ] A fresh reviewer or agent reviewed the diff

<!--
Repo-specific items start here. Everything above is shared and must keep its
wording; everything below is rustmission's own definition of done.
-->

## Gate evidence

`scripts/gate.sh` is the definition of done. Paste the summary line(s) — the
report itself (`target/gate-report.md`) is gitignored, so a link to it does not
survive review.

- [ ] CI green (`.github/workflows/ci.yml`, both jobs) or local run pasted here:

```text
$ scripts/gate.sh
# <paste the ## Result section and the pass/fail table>
```

Anything you could not run, say so and why:

```text
unverified: <gate or suite, reason>
```

## Documentation

- [ ] `docs/feature-map.md` rows touched: <!-- file paths, or "none — no src/ui change" -->
- [ ] `docs/gates.md` updated for any new, renamed or removed guard test (`G9` fails otherwise)
- [ ] `docs/validation.md` claims are still `VALIDATED` against a test that exists (`G8`), or downgraded to `MANUAL`/`MISS` with a `Findings` line

## Architecture

- [ ] No new cross-layer edge, or the new `AllowedEdge` and its one-line reason are listed here:

```text
<from> -> <to>: <why this edge is legitimate>
```

- [ ] No new `#[allow(...)]`; any new `#[expect(...)]` carries a `reason` (`G4`)

## Notes for the reviewer

<!-- Decisions worth re-reading: what you chose over what, and why. Anything
deliberately left out of scope belongs here too. -->
