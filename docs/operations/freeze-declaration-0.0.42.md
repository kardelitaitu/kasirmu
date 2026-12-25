# v0.0.42 Code Freeze Declaration & Bug Triage Policy

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED (2 findings, 1 tightening) · version lock: 0.0.42
  FINDING 1 — a stale count in the evidence table. The declaration recorded the local matrix as
  "218 steps"; the live census reports 230, `steps` (`scripts/verify-gate-completeness.py:33`)
  prints "checked 230 check.sh step(s)" on a run made this pass. The row now names the checker that
  produces the number instead of a hand count, which is what let it drift.
  FINDING 2 — an unrunnable invariant command. Invariant 4 required `python` for the IPC parity
  gate, but this host has no `python` binary and its system `python3` is 3.9.6, which cannot parse
  that script (AGENTS.md §5). It now names `python3.12`, and the gate was re-run green this pass
  ("IPC parity: OK", exit 0).
  TIGHTENED — §3 now also names the template's `Ledger` section
  (`.github/ISSUE_TEMPLATE/bug_report.md:35`), which the sentence had omitted.
  NOT RE-RUN this pass, left as recorded: the E2E figure, the website unit suite and the coverage
  floors. Each is a date-stamped measurement of a run this audit did not repeat, so they stand as
  claims of the declaring pass, not of this one.
  VERIFIED: both plan references resolve; `docs/operations/freeze-declaration-0.0.41.md` exists and
  says HISTORICAL; the triage matrix's P0–P3 definitions match the template's Severity section. -->

This document formally declares the code and scope freeze for **kasir.mu v0.0.42**
as required by `docs/plans/_done/done-plan-next-30-days.md` §4.4, covering the strict
freeze window of **2026-12-15 → 2026-12-31** set by
`docs/plans/_active/todo-beta-testing-january-2027.md` §3.3, in preparation for the
January 2027 pilot beta rollout. It supersedes the 0.0.41 record
(`docs/operations/freeze-declaration-0.0.41.md`, now HISTORICAL).

---

## 1. Scope Lock & Freeze Declaration

- **Declared:** `2026-12-08` (a week ahead of the window, so the freeze has a timestamp
  rather than a memory — the 0.0.41 record was declared the day it took effect)
- **Freeze window:** `2026-12-15T00:00:00Z` → `2026-12-31T23:59:59Z`
- **Target Release:** `v0.0.42`
- **Branch:** `0.0.42` (version locked)
- **Status:** **DECLARED** — feature development and scope additions are closed from
  the window's start; work inside it is open strictly for critical bug fixes, test
  hardening, and release automation.

### Evidence at declaration (all measured 2026-12-08)

| Check | Result |
|---|---|
| Full local matrix (`bash scripts/check.sh`, 230 steps — the count `scripts/verify-gate-completeness.py` prints) | **all checks passed, exit 0** |
| E2E suite (`cd ui && npm run e2e`) | **612 passed / 0 failed / 48 skipped** |
| Deployment verification (live stack) | **COMPLETE** — every ADR #54 route answers, sync reachable |
| IPC parity | **OK** |
| Checker contract census | **nothing owed** — every checker in scope is contracted |
| Release version parity (0.0.42) | **PASSED** |
| UI coverage floors | every metric at or above its floor |
| Website unit suite | 1568 passed |

### Invariants Under Freeze
1. **Schema Invariant:** Zero new SQLite migrations (`crates/kasirmu-core/migrations/`)
   or schema changes without explicit written owner authorization.
2. **Money Invariant:** All monetary operations strictly use `Money` (`i64` minor units).
   Floating point currency arithmetic is strictly prohibited.
3. **Database Write Invariant:** All SQLite database writes must execute inside an explicit
   `rusqlite` transaction.
4. **IPC Parity Invariant:** No unregistered or unverified commands allowed;
   `python3.12 scripts/verify-ipc-parity.py` must stay green. Two reasons: this host has no
   `python` binary at all, and `/usr/bin/python3` is 3.9.6, which cannot parse the script
   (AGENTS.md §5).
5. **Contract Ladder Invariant:** Every checker in the census's scope maintains its full
   contract (`self_test`, `shell_ladder`, `root_param`, `wired`); the census must report
   nothing owed.

---

## 2. Bug Triage & Severity Matrix

Every defect reported against v0.0.42 must be triaged according to this severity matrix:

| Severity | Definition | Examples | Triage Action / SLA |
|---|---|---|---|
| **P0 — Blocker** | Financial inaccuracy, ledger divergence, corruption, or unrecoverable crash | Money minor unit truncation, audit chain hash break (`is_valid: false`), silent database write failure, data loss on restart | **Stop-the-line**: hotfix required before any binary artifact distribution. |
| **P1 — Critical** | Offline sync lockup, security privilege bypass, or terminal payment failure | Offline queue permanent retry loop, unauthorized access past RBAC gate, payment gateway deadlock | Resolve within 24 hours. |
| **P2 — Major** | Degraded feature with a manual workaround, or localized UI crash | Receipt printer driver fallback failing, non-critical screen error toast, layout overflow on a specific tablet profile | Resolve before beta cohort rollout. |
| **P3 — Minor** | Visual polish, cosmetic drift, minor documentation inaccuracy | 1px spacing mismatch, unlocalized non-critical label, cosmetic transition timing | Log in backlog; fix in next iteration. |

---

## 3. Bug-Triage Report Template

Use `.github/ISSUE_TEMPLATE/bug_report.md`; the required fields are Summary, Severity
(P0–P3), Environment (platform / app version / online-offline / store & terminal ID),
Steps to Reproduce, Expected Behavior and Actual Behavior as separate sections, Ledger &
Audit State where applicable, Logs & Evidence — which is where a diagnostics export goes
when the terminal can produce one (`Ledger` at `.github/ISSUE_TEMPLATE/bug_report.md:35`).

---

## 4. Known exceptions permitted under this freeze

Each names its owner; none is silently waived.

- **E2E tablet hand-step** — `terminal.issued=true` confirmation requires a physical
  tablet sign-in (owner: device lane).
- **Dev-host toolchain prerequisites** — PyYAML (gates), pwsh (PS syntax gate), cargo-deny
  and llvm-cov (advisory supply-chain / coverage lanes) are installed per host, not in
  the repo; a fresh host must re-provision them (owner: whoever provisions the host).
- **Windows release artifacts** — the NSIS/MSI digests quoted by
  `plan-next-30-days.md` §4.3 are rebuilt in the Windows lane / `release.yml`; this dev
  host carries only the macOS target and no NSIS, so §4.3's re-verification belongs to
  that lane (owner: release engineering).
- **Post-freeze schema work** — O-M68 and O-M69 (the two measured index migrations) and
  the §11CR read-repair decision are parked past 2026-12-31 (local/SQLite scope only: the pilot **cloud** schema remains frozen under ADR-79 G6.1 regardless of this date) by design, with their
  measurements recorded in the ledger journal (owner: crate-campaign lane).
- **Owner decisions** — the pricing-model document
  (`docs/plans/_active/todo-pricing-model.md`) and the ARCH-01 offline-queue drain call
  await the commercial/architecture owners; neither is implemented under this freeze.
- **Census-convention call** — the five non-conventionally-named self-tested scripts are
  accounted in `sabotage-selftests.py` under the partner gate's convention; renaming
  them is the alternative an owner may prefer (owner: gates lane).

> last audited 08-12-26 by docs-auditor
