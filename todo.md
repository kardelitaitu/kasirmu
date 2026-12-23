# Weekly Development Plan - kasir.mu `0.0.43` (Quality-debt week)

> Generated: 2026-12-23.
> This replaces the 2026-11-14 generated plan. That file's own correction note said its DONE
> stamps were not records of runs; none of those claims are carried forward here.
> Branch: `0.0.43`. Never create or switch branches. Never push without an explicit order.

## Week of 2026-12-23 -> 2026-12-29

### Day 1 - Baseline and truth pass - 2026-12-23

- [x] Measured the `kasirmu-core` library/unit-test Clippy baseline with an isolated target and
  `--force-warn clippy::pedantic`, filtering primary spans to `crates/kasirmu-core/src/` and
  deduplicating by lint, file, line and column.
- [x] Recorded 1,904 lint-location diagnostics across 1,871 unique source locations. Current
  counts include `missing_errors_doc` 850, `doc_markdown` 539 and `must_use_candidate` 194;
  the 2026-09-29 comments in `crates/kasirmu-core/src/lib.rs` are stale.
- [x] Ran `python3.12 scripts/checks/check-debt-ledger.py`: self-test passed; 167 entries defined
  and 124 resolution sections, with every closing commit matched to a section.
- [x] Spot-checked five randomly selected closed entries: O-M21, O-M89, O-M99 and O-T11 passed
  their named acceptance commands. O-M92 passed its raw-parameter, i18n and gate-completeness
  checks, but its skill-drift-guard suite was 39/40: `clean-baseline.bats:29` failed. The direct
  detector reported an `onboarding-guide` missing `codebase-memory` reference and a
  `project-scaffold` dev-ci job-count mismatch. Record these as findings, not as a clean ledger.

### Day 2 - Ratchet instrument - 2026-12-24

- [x] Add `scripts/verify/check-clippy-allow-budget.py`.
- [x] Commit a baseline JSON at `scripts/verify/clippy-allow-budget-baseline.json` using the Day 1
  measurement method and per-lint counts.
- [x] Make the checker exit nonzero when any measured count exceeds its baseline; prove it with a
  synthetic increase and a clean control.
- The live Cargo verification initially failed by one `missing_errors_doc` finding after concurrent
  commit `c429ec74b` changed `crates/kasirmu-core/src/db/assignments.rs`. The Day 1 ceiling was
  intentionally unchanged; Day 4 removed the increase rather than rebaselining it.

### Day 3 - Audit-theater prune, part 1 - 2026-12-25

- [x] Removed unsupported date/status claims from 30 clean Rust files, preserving dated findings
  and module documentation; committed as `6484be831` with the pre-commit Rust compile gates passing.
- [x] Filed the O-M92 detector findings into `docs/plans/_active/plan-docs-system-and-budget.md`
  as a dated append rather than creating a parallel cleanup plan.
- [x] Ran `git diff --check` on the edited files and re-ran the root-policy check.
- Exception: `apps/desktop-tauri/src/state.rs` still contains its pre-existing uncommitted header.
  It was not edited because another session owns that work; acceptance criterion 3 remains open
  until that session commits or clears the file.

### Day 4 - Mechanical lint reduction - 2026-12-28

- [x] Reduced `clippy::missing_errors_doc` from 850 to 604: 246 fewer findings (28.9%).
- [x] Reduced `clippy::doc_markdown` from 539 to 385: 154 fewer findings (28.6%).
- [x] Used scoped, documentation-only edits across 20 files; no unrelated concurrent work was touched.
- [x] Re-measured with the same isolated, deduplicated method: 1,504 diagnostics across 1,473
  locations, and the ratchet passed. Committed as `04d8604b6`.

### Day 5 - Verify and close - 2026-12-29

- [x] Ran the ratchet (1,504 diagnostics across 1,473 locations, exit 0), `cargo check -p
  kasirmu-core`, the debt-ledger checker, root policy, audit-format check, and core library tests
  (3,845 passed, 0 failed, 1 ignored).
- [x] Recorded actual versus target results in this file and the docs-plan spot-check appendix.
- [x] Audited all four weekly acceptance criteria with command output or file evidence. Criteria
  1, 2 and 4 pass; criterion 3 remains open only because another session's uncommitted
  `apps/desktop-tauri/src/state.rs` still carries its header.

## Weekly acceptance criteria

1. [x] The ratchet script exists and passes.
2. [x] Measured allow counts are at or below the Day 1 baseline.
3. [ ] No file header claims a status with `date unknown` -- blocked by the other session's dirty
   `apps/desktop-tauri/src/state.rs`; it was deliberately left untouched.
4. [x] The five-entry debt-ledger spot-check result is recorded, including the O-M92 failure.
