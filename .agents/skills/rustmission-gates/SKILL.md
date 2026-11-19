---
name: "rustmission-gates"
description: "Run and interpret the rustmission gate suite (scripts/gate.sh) — which gate failed, what the failure means, and the sanctioned fix."
compatibility: "Requires the rustmission repository with scripts/gate.sh and Cargo offline"
metadata:
  author: "rustmission"
  source: "docs/gates.md"
---

# Run and read the gates

The repository's definition of done is `scripts/gate.sh`. Everything below is
about running it honestly and reading the first failure correctly.

## Run it

```bash
scripts/gate.sh --fast    # G1 fmt, G2/G3 clippy, every test binary (G4-G14 ride along)
scripts/gate.sh           # the above plus a release build and the release-only budget gate
```

The script stops at the first failing step, writes `target/gate-report.md` (a
pass/fail table, the failing log tail, a test summary and the budget-baseline
age), and prints `gate <id> FAILED; see target/gate-report.md` to stderr with
exit 1. The full log for a step is `target/gate-<id>.log`.

While iterating, run the narrow command instead of the whole script:

```bash
cargo test --offline --test <binary>            # one suite
cargo test --offline --test <binary> <filter>   # one test
cargo clippy --all-targets --offline -- -D warnings
cargo fmt --all
```

Always pass `--offline`: this checkout has no network. Never add a dependency,
run `cargo update`, or weaken a gate to make something pass. A failing test is a
finding, not an obstacle.

## Read a failure

1. `target/gate-report.md` names the first failing gate; its `## FAIL:` section
   holds the last 60 log lines, and the full log is `target/gate-<id>.log`.
2. A guard failure names a rule id and an exact `file:line`, then `-> fix:`.
   The fix suffix is the sanctioned alternative — follow it rather than
   suppressing the rule.
3. A test failure in a guard suite is usually about source text, not runtime
   behaviour: check what the guard measures (comments, layers, feature map,
   claims, gate index) before touching the code under test.

## Failure → fix, by gate

| symptom | gate | sanctioned fix |
| --- | --- | --- |
| `cargo fmt` prints a diff | G1 | `cargo fmt --all`; re-read the diff; do not format unrelated files. |
| `error: <lint>` from clippy | G2 | Fix the lint. Suppress only with `#[expect(lint, reason = "...")]`. |
| `error: used \`unwrap()\` ...` | G3 | Return or handle the error; `tracing` instead of printing. The deny is `not(test)`. |
| `[R-ALLOW]` / `[R-EXPECT-REASON]` | G4 | Remove the `#[allow]`; give the `#[expect]` a reason. |
| `[R-COMMENT-SLIP]` / `[R-COMMENT-BUDGET]` / `[R-COMMENT-BLOCK]` / `[R-IGNORE-REASON]` | G5 | Rewrite the comment to state what the code does; delete instead of adding; lower the ratchet freely, raise it only with a `docs/DECISIONS.md` entry. |
| `[R-VIEW-NET]`, `[R-PURE-LEAK]`, `[R-EDGE-UNLISTED]`, `[R-DISK-UP]`, … | G6 | Route the call through the sanctioned seam (`crate::transmission::types`, `CommandSender`, `crate::platform`) or invert the dependency. A new edge needs an `AllowedEdge` + a decision record. |
| `G7: the feature map and src/ui disagree:` | G7 | Add or repair the row in `docs/feature-map.md`; replace `none` when a gap closes. |
| `G8: a VALIDATED claim ... does not resolve:` | G8 | Restore the test, or downgrade the row to `MANUAL`/`MISS` with a `Findings` line. Never delete a claim, never invent a test. |
| `G9: docs/gates.md does not index ...` | G9 | Register the new or renamed guard test in the guard test index, or delete the stale row. Gate ids are `G1`–`G14`. |
| a `tests/worker_poll.rs` cadence assertion | G10 | Fix the worker loop, not the test. |
| a `tests/property.rs` counterexample | G11 | Make the function total; fix the invariant and its generator together. |
| a `tests/ui_behavior.rs` assertion | G12 | Fix the component or the event handling. |
| `budget:apply_ms=... budget:limit_ms=16` | G13 | Remove work before adding threads; a deliberate budget change updates `docs/budget-baseline.json` and `docs/DECISIONS.md`. |
| `found {n} forbidden occurrence(s):` | G14 | Delete the feature; change `SPEC.md` first if the requirement changed. |

## Report honestly

State the exact command and its exit code. A gate you could not run is
"unverified", never "passing". When a peer's in-flight file breaks a shared step,
name the step and the file instead of editing it or relaxing the gate.
