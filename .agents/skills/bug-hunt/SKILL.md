---
name: bug-hunt
description: Bug-hunting rounds for kasir.mu — the 10-phase round model (preflight, charter, harvest, triage, Red, Green, verify, prove the detector, record, close), the evidence bar (a failing test, log line, or audit entry — never a hunch), the hunter inventory under scripts/, the three ledgers (audit-open-findings.md, JOURNAL-part-N.md, agentmemory on localhost:3111), and the shared-tree commit protocol. Use when hunting for bugs, triaging suspects, reproducing a defect, or starting a numbered bug-hunt round (the PG/KDS/admin/bridge lineage). Normative text lives in docs/plans/_active/todo-bug-hunting-procedure.md.
---

<!-- Authored 2026-12-09 by lead. The procedure codifies hunt rounds that already exist
     as journal entries; it has not yet been independently audited by docs-auditor, and
     no round has run under it. Run the drift guard after any change to a path, script,
     or convention named here. -->

# Bug Hunt — the standing round procedure

A bug-hunt round is a numbered, timeboxed sweep of one surface that ends with evidence,
not opinions: every finding either reproduces or is killed with a recorded reason, every
fix ships behind a failing test, and every confirmed finding lands in three ledgers.
The normative document is `docs/plans/_active/todo-bug-hunting-procedure.md`; this skill
is the working form an agent loads mid-round.

## When to use

- A numbered sweep of one surface (continue the area's own round numbering: PG / KDS /
  admin / bridge / …).
- Triage of a suspect list — anything with a report, a log line, or a scan hit.
- Reproducing a defect before fixing it.

Not for: a single already-reproduced defect (use `tdd`), docs work, dependency bumps, or
mechanical renames.

## Golden rules

| # | Rule | Why |
|---|------|-----|
| 1 | **Red before Green, always.** | A Green without a Red is a guess that happened to be green. |
| 2 | **Evidence or it is not a finding.** | A failing test, a log line, or an audit entry — never "this looks wrong". A delegation's REPORT is not evidence either: the file at the named line is. A report that cites files which do not exist reads exactly like a scan that ran. |
| 3 | **Dedupe against the register first.** | Re-finding an open finding is a process failure; re-adding a closed one is a false close. |
| 4 | **Non-repro is killed, with a reason.** | A dead suspect in the queue consumes the round. |
| 5 | **Smallest valuable slice.** | One behavior per Red/Green cycle; big surfaces are many cycles. |
| 6 | **Verify scoped during the loop.** | Area tests only; full `scripts/check.sh` is pre-push or explicit request. |
| 7 | **Prove the detector.** | A checker whose self-test nobody runs is a lint declared but inert. |
| 8 | **Record while context is fresh.** | Register, journal, and `agentmemory` — three ledgers, every confirmed finding. |
| 9 | **Never kill a running process.** | Other agents work in this tree. |
| 10 | **This skill ends at commit.** | Never push without an explicit, direct user order. |

## The round model

| # | Phase | Exit artifact |
|---|-------|---------------|
| 0 | Preflight | `codebase-memory` `list_projects` + `index_status` answered (quote the index generation beside every number you report); `agentmemory` reachable on localhost:3111; register tail + latest journal part read |
| 1 | Charter | one sentence — "When X, the system must Y" — plus target surface, severity bar, timebox |
| 2 | Harvest | suspect list, cheapest sources first — every row carries a `file:line` the hunter has READ themselves, never one a report merely named |
| 3 | Triage + dedupe | queue rows: ID · suspect · layer · evidence · P-level |
| 4 | Red | failing test in the layer's convention, failing for the RIGHT reason |
| 5 | Green | smallest fix that passes, layer conventions kept |
| 6 | Verify, scoped | scoped gates green + `own` → `verify` → `check` reporting a non-empty claim and exit 0 |
| 7 | Prove the detector | self-test green and a sabotage run noticing the blanked predicate |
| 8 | Record | all three ledgers written |
| 9 | Close | suspect → confirmed → fixed table in the plan's round log |

Severity: **P0** money / data loss / security · **P1** user-visible wrong behavior ·
**P2** polish.

## Harvest order (cheapest first)

1. `agentmemory` recall — patterns this repo already learned.
2. `docs/records/findings/audit-open-findings.md` — known-open findings; an ID already
   struck through is closed and never re-enters the queue.
3. The `**Remaining risks / follow-ups:**` blocks of the journal parts — last rounds'
   deliberate debts.
4. The `codebase-memory` graph — fan-in hot paths, unexercised branches.
5. The hunter scripts below.
6. Per-crate `cargo clippy` — slowest, so last.

> **A delegated harvest is read before it is queued.** A subagent's candidate enters the
> queue only after the hunter opens the cited `file:line` and finds the described code.
> Measured 2026-12-11: an area-2 harvest reported twelve candidates with confident
> `file:line` cites and API-surface names that do not exist anywhere in this checkout
> (`routes/sales.rs:686-701` in a 486-line file; `unsupported_month`, `FeatureGate`,
> `download_sift_stream` with zero repo-wide hits). One candidate of the twelve was real.
> The report read as a census; it was a reconstruction. Its cost was a round of chasing
> fiction, and had it been trusted the cost would have been a "fix" to code that has no
> lines.

## Layer conventions for the Red test

| Layer | Test lives in |
|---|---|
| Rust crate | sibling `*_tests.rs`, wired `#[cfg(test)] #[path = …] mod tests;` at the bottom of the production file |
| UI | `ui/src/__tests__/` — assert what the user sees, never a translation key |
| HAL | the mock driver, `crates/kasirmu-hal/src/drivers/mock.rs` |
| IPC | an `api-*-contract.test.ts` pinning the wire shape the UI actually calls |

## Commands

Run from the repo root with `python3.12` (the system `python3` cannot parse the gate
scripts, AGENTS.md §5).

```bash
# Harvest — static hunters
python3.12 scripts/dev/scan-unwrap-panic.py                 # panic surface in production code
python3.12 scripts/checks/check-state-closure-after-await.py   # stale-closure state setters
python3.12 scripts/checks/check-reentry-guards.py              # busy-guard is state only
python3.12 scripts/checks/check-dead-controls.py               # buttons with no handler
python3.12 scripts/checks/check-query-plans.py                 # 0 clean / 1 finding / 2 probe could not run
python3.12 scripts/verify/verify-scoped-reads.py               # ambient read the shell never registers

# Prove the detector after adding or editing a checker
python3.12 scripts/verify/verify-selftest-sweep.py             # every checker's --self-test, one roster
python3.12 scripts/sabotage-selftests.py                # blank the predicate; the self-test must notice
python3.12 scripts/prove-ladder-kills.py               # the ladder's first rung actually kills

# Loop — scoped verification only
bash scripts/tests/test-tdd.sh -p <crate-dir>                 # a DIRECTORY, not a package name
bash scripts/tests/test-tdd.sh -p <crate-dir> --test <filter>
bash scripts/tests/test-changed.sh --check                    # lists affected crates only
bash scripts/tests/test-ui-changed.sh
cd ui && npm run test -- <file>
```

## Record — three ledgers, every confirmed finding

1. **Register** `docs/records/findings/audit-open-findings.md`: open entry on discovery;
   on close, strike it through and name the resolving commit beside it (never delete —
   the original text survives). A fix inside a foreign commit is labelled as such.
2. **Journal** — append to the latest part; the split map is the "The parts" table in
   `docs/records/journal/JOURNAL.md` (part-8 is the current, last part). Shape:
   `## YYYY-MM-DD — Title` with bold
   **Problem:** / **Solution:** / **Commits:** / **Test counts:** / **Remaining risks /
   follow-ups:**.
3. **`agentmemory`** — one `memory_save` per confirmed pattern: the invariant, its hunt
   class, and the file:line that proves it.

## Commit — shared tree, every time

- One line, explicit pathspec, and nothing else: see the single permitted form below.
  Never a bare commit, never `-a`, never amend, never stash (AGENTS.md §7.3).
- New files go through one chained line whose `add` lists only the untracked paths.
- `bash scripts/dev/wtree-guard.sh own <your paths>` → `verify <same paths>` → `check`
  immediately before committing — after the last edit, not before the first. It detects
  foreign hunks; it does not prevent them. All three steps, in that order: a `check`
  reporting "nothing claimed" is a guard that compared zero files, and before round 32's
  repair it answered that with exit 0.
- Confirm with `git show --stat` that the file list is exactly yours.

```bash
git commit -m "<type>(<area>): <subject>" -- path/one path/two
```

## See also

- `tdd` — the 7-phase loop this skill inherits Red-before-Green from.
- `codebase-memory` — phase-0 preflight and structural discovery.
- `docs-auditor` — when the finding is a document lying about the code.
- `rust-backend`, `ui-components`, `tauri-ipc`, `hal-drivers` — the layer conventions the
  Red test must follow.
- `database` — money columns, migrations, and the SQLite/PG roles.
- `skill-drift-guard` — run after changing any path or convention this skill names.

> last audited 16-12-26 by skill-drift-guard