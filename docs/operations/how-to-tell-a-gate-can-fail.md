# How to tell whether a gate can actually fail

**The only method that works here: construct the failure mode and run it.** Grepping for a
`--self-test` string, or asking an agent to audit, has produced wrong answers every time it
was tried (rounds 50-51: three of three audit findings were false; round 54: three of four
string-derived candidates were already guarded).

## The four shapes a guard can take

A checker without `--self-test` is not therefore unproven. This tree uses at least four
mechanisms, and only the first is detectable by grepping for a flag:

| Shape | Example | How to recognise it |
|---|---|---|
| `--self-test` flag | `verify-shell-syntax.py --self-test` | the literal string, wired as a `step` |
| A companion test | `check-replay-fork.py` + `scripts/tests/test-replay-fork.py` (`step "replay fork"` at `scripts/check.sh:878`, self-test `step "replay fork self-test"` at `scripts/check.sh:883`) | a `test-<name>.py|sh` beside it |
| A proof the checker RUNS first | `check-query-plans.py --check` runs the Rust test `forcing_a_scan_fails_the_probe` before grading | grep the checker for a subprocess call |
| An inline liveness guard | `check-scratch-leaks.py::detector_still_sees_a_call()` | grep for `exit 2` / `refus` / `drifted` |

## The method

1. **Run the checker.** Note its exit code on the real tree. A green tells you nothing yet.
2. **Break one thing it claims to detect, and re-run.** If it still exits 0, you have found a
   real gap. If it exits non-zero, the detector is alive -- note that and move on.
3. **Check the ZERO case separately.** Step 2 tests the detector; a census floor is a
   different property. Point it at an empty path, an empty file, or an empty corpus and see
   whether it says "clean" over nothing.

Steps 2 and 3 find different defects. Every real gap found in rounds 52-54 was a step-3
defect: `doc parity` and `check-audit-stamps.py` and `check-orphans.py` all reported clean
over an empty corpus while their detectors were perfectly alive.

## What each measurement cost, and what it found

| Round | Candidates | Real gaps | Ratio |
|---|---|---|---|
| 51 | 3 audit findings | 0 | 0/3 |
| 52 | 2 gates + 17 citations | 3 | 3/19 |
| 54 | 4 string-derived | 1 | 1/4 |
| 55 | 4 string-derived | 0 | 0/4 |

**A candidate list derived from an absent string has roughly a one-in-four hit rate.** Said
plainly because it sets the expectation: most of that list is not worth repairing, and the
cost of checking each one is three commands.

## The specific ones checked and cleared

Recorded so the next reader does not re-derive them:

| Checker | Why it needs no self-test |
|---|---|
| `check-debt-ledger.py` | cross-checks the ledger against `git log`; emptying either side is caught by the other |
| `verify-fluent-dynamic-families.py` | an empty locale corpus makes every family a gap -> rc 1 |
| `check-unified-routes.mjs` | three census guards, each exiting 2; two of them say "the parser drifted" (unresolved route registrations, no `/api` prefixes) and the third catches an empty `handle` block list in the Caddyfile |
| `check-replay-fork.py` | has a companion test, wired as `step "replay fork"` at `scripts/check.sh:878` (self-test `step "replay fork self-test"` at `scripts/check.sh:883`) |
| `check-ui.mjs` | an AGGREGATOR (runs lint/tsc/vitest); it has no detector of its own |
| `check-font-claims.mjs` | 15 `check()` rows; 7 of them are liveness guards (`if (!probe.ran) exit 2`) and the rest assert an exact count, so an empty corpus lands on a false predicate rather than a pass |
| `verify-scoped-coverage.sh` / `verify-scoped-authorization.sh` | corpus floors: coverage passes two per shell — a twin floor of 1 and a registered-command floor of 50 on desktop, 100 and 40 on tablet, passed to `run_shell` (`scripts/verify/verify-scoped-coverage.sh:519-520`; the floors are enforced at `:121` and `:128`) — and authorization fails when its awk floor sees fewer than 150 scanned `_scoped` fns (`scripts/verify/verify-scoped-authorization.sh:135`) |
| `check-query-plans.py` / `check-scratch-leaks.py` | run a proof before grading (see above) |

## The one rule

**Do not repair a gate because it lacks a flag. Repair it because you watched it pass
something it should have failed.**

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED (3 findings).
     The method this file teaches was applied to its own cleared-checker table, and three rows
     did not survive it.
     FINDING 1 — `check-font-claims.mjs` was described as "16 rows, each `if (!probe.ran) exit 2`
     then an exact-value assertion". Measured now: 15 `check()` rows, and 7 of them are liveness
     guards. The other eight assert an exact count, which is why an empty corpus still fails --
     the conclusion held, the mechanism described did not. Row now says 15 and separates the two
     kinds.
     FINDING 2 — `check-unified-routes.mjs` was "three census guards, each printing 'the parser
     drifted'". The count is right and the shared string is not: the guards at
     `process.exit` at `scripts/checks/check-unified-routes.mjs:851` and `:855` say "the parser drifted", while the third
     at `:868` reports an empty `handle` block list in the Caddyfile with its own wording. Row
     now names which guard says what.
     FINDING 3 — the scoped-floor row gave one floor per script ("< 50 / < 150"). Coverage
     passes TWO floors per shell, a twin floor of 1 and a registered-command floor of 50
     (`run_shell`, `scripts/verify/verify-scoped-coverage.sh:519-520`); the "< 50" reading silently
     dropped the twin floor, which is the one that catches a dead twin scan. Authorization's
     150 is correct (`scanned < 150` at `scripts/verify/verify-scoped-authorization.sh:135`).
     RE-VERIFIED AND KEPT: `verify-shell-syntax.py --self-test` is wired as its own step
     (`step "shell syntax self-test"` at `scripts/check.sh:1298`); `check-replay-fork.py` has the companion test this table claims,
     wired as `step "replay fork"` at `scripts/check.sh:878` with the self-test `step "replay fork self-test"` at `:883`; `check-query-plans.py` really
     does run the Rust proof before grading, via `FALSIFICATION_TEST` and a `cargo test`
     subprocess; `check-scratch-leaks.py` really carries `detector_still_sees_a_call()` and
     refuses on it; and `check-debt-ledger.py` really does cross-check against history -- its
     helper shells out to `git log --format=%h\x01%s -n 4000`, so emptying either side is caught
     by the other. `check-ui.mjs` is an aggregator over lint, tsc, vitest and i18n, as written.
     NOT RE-MEASURED: the per-round counts in the cost table (rounds 51-55). They are a historical
     record of measurements already taken, not claims about today's tree.
     · Convention note: this page is a method document, so the stamp records what the method found
     rather than what a reader should trust blind. -->

> last audited 08-12-26 by docs-auditor
