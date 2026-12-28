# Freeze-Window Plan — v0.0.42 · 2026-12-15 → 2026-12-31

> **SUPERSEDED 2026-12-26** by maintainer ruling: the freeze is declared over ahead of
> its nominal close. Successor: `docs/plans/_active/plan-january-2027-successor.md`
> (PP 33/2026 first, then Wave 3, then ARCH-01; cloud-lane order successor §5).
> **Disposition:** this file is a historical record, not live scope. It stays in
> `_active/` only until its §5 close criteria are recorded as met, carried, or
> dropped by name (successor §6 carries the quiet-tree `check.sh` criterion);
> then it moves to `_done/` as superseded — the `done-` prefix is not earned by
> supersession alone (§6) — and it does not stay in `_active/` past January.
> The decision queue in §3.6 and the successor brief at the end of this file are
> snapshots as written; outcomes live in the ADR status lines (ADR-76/ADR-77
> ACCEPTED 2026-12-25) and the successor plan, not by rewriting the queue. The
> ADR-79 G6.1 pilot cloud-schema freeze is a different freeze and is unaffected
> by this disposition.

> Successor to `docs/plans/_done/done-plan-next-30-days.md` (archived 2026-12-08 after its
> own acceptance command ran and passed). That plan ended 2026-12-09; this one covers the
> window the freeze declaration actually names.
>
> Version locked at `0.0.42` when written; superseded in fact by v0.0.43 merged
> to `main` via PR #147 on 2026-12-25 — window framing needs a successor plan
> before 2026-12-31. Branch: stay on the checked-out branch; never create or
> switch one. Nothing in this file is a hope: each item names the command that decides it.

---

## 1. What the freeze permits, in one paragraph

`docs/operations/freeze-declaration-0.0.42.md` closes feature development and scope
additions from 2026-12-15. Inside the window, work is open **strictly** for critical bug
fixes, test hardening, and release automation. This plan is therefore not a feature plan
with a smaller scope — it is a **certification plan**: the product is done, and what
remains is proving it, packaging it, and refusing to break it.

Anything that adds a screen, a table, a command, or a setting is out. The five invariants
in the declaration (§1) are the test: schema, money, DB writes, IPC parity, contract
ladder. A change that touches none of them and fixes a P0–P2 defect is in scope.

---

## 2. Where the tree stands at plan start (measured 2026-12-08, not remembered)

| Fact | Value | Decided by |
|---|---|---|
| Full local matrix | **green as ONE continuous process, steps 1–246** (2026-12-24 23:16: `bash scripts/check.sh` on the pristine detached worktree, exit 0, 1083 s — see the fourth-certification status below) | `bash scripts/check.sh` |
| E2E suite | **612 passed / 0 failed / 48 skipped** (full stack); **UI-only at HEAD: 590 passed / 0 failed / 48 skipped** (2026-12-25, worktree snapshot) | `cd ui && npm run e2e` |
| UI gates | **10 passed / 0 skipped / 0 failed** (716.9s) | `cd ui && npm run check:all` |
| IPC parity | **OK** | `python3.12 scripts/verify/verify-ipc-parity.py` |
| Checker contract census | **nothing owed** | `python scripts/census-checker-contracts.py` |
| Root policy | **clean** | `python scripts/verify-root-policy.py` |
| Core size | **40873 vs ceiling 40873 (0 lines)** | `python scripts/verify-core-size.py` |
| Deployment (live) | **COMPLETE**, every ADR #54 route answers | `python scripts/verify-deployment.py` |

Measured 2026-12-24: the matrix grew from 218 to 246 steps since plan start. The sequence run
(2026-12-24) found and fixed four red steps — a stale LAN test expectation (`274e4ab10`), a borrowed
`line-height` literal in `VendorBillsScreen.css`, and nine drifted citations — all belonging to other
lanes' landings. A single continuous `bash scripts/check.sh` is owed at a quiet tree. Two distinct blockers were
observed while the lanes were active: (1) step 60 failing with `[double-spawn] failed to exec …
No such file or directory` — nextest trying to exec a test binary that a concurrent cargo build had
just replaced in the shared `/Volumes/External/cache/cargo-target` (environmental, not a test result);
(2) steps 10/153/219 failing on in-flight, unformatted or stale-citation edits from three separate
lanes within minutes. Each step is individually green; only a single-session run remains.

**Status 2026-12-24 (second certification, 20:01):** the matrix is green as a **complete sequence,
steps 1–246**, walked again from a clean start: bands 1–9, 12–69, 70–108, 108–152, 153–208, 208–218,
219–246, with **219–246 exiting 0 as one process** (96 s). Between bands fourteen reds were repaired and
committed — my own unformatted split-marker guard; one committed clippy error (`refunds_tests.rs`); a
private rustdoc link; four `.tsx` prose cites (ADR #53); the 511→512 registration floor for
`get_shift_expected_cash_scoped`; a stale mobile terminal test; the font artifact rebuild; the
core-size raise to **43 381** (db 30 020, non-db 13 361) with per-file attribution; two UI citation
re-anchors; seven comment citations; four write-door baseline keys; the `get_shift_expected_cash_scoped`
API-reference entry; ADR-78's hand-table row; five launch-guide citation re-anchors. The only steps not
green against the working tree were 10 (fmt) and 11 (clippy), both on one lane's uncommitted
`timezone.rs`; that lane committed, and eleven further **committed** clippy errors in `kasirmu-core`
were then repaired, so **HEAD is fmt- and clippy-clean**.

**Status 2026-12-24 (third pass, 20:38):** `CHECK_FROM=116` → **all checks passed, exit 0 (488 s)** —
steps 116–246 green in one process. Two more attempts at the single 1–246 process stopped on lane
churn only: an untracked `dateFilterStoreDay.test.ts` mid-write (`EXEMPT is not defined`, defined
90 s later, 5/5 green) and a fresh 29-path edit wave across the GitHub workflows, README and
ARCHITECTURE.md. The certificate therefore reads: **each band has now passed inside a single
process** (1–9, 12–69, 70–115, 116–246), and one continuous 1–246 process needs a tree no lane is
writing to — a scheduling fact, not a gate result.

**Status 2026-12-24 (fourth certification, 23:16) — the single continuous run, on a tree no lane writes.**
`git worktree add --detach /tmp/kasirmu-verify 34d53b1b5`, the mechanical fixes committed there, then
**`bash scripts/check.sh` → all checks passed, exit 0, 1083 s (246/246 steps in one process)**. This is the
request that had been owed since plan start; it needed a worktree because the shared checkout's index and
working tree are the lanes' live surface, not because any step was red. The snapshot commit
(`chore(verify): snapshot the mechanical lint fixes and citation re-anchors`) carries, besides the step-reds
recorded above: `setup_lan.rs` reformatted; the two `redundant_guards` as literal patterns; the test-lint
reds from `cargo clippy --fix`; the updater harness target-dir pin (a false red — a user-level
`CARGO_TARGET_DIR` sent the binary somewhere the gate does not read); two comment citations qualified to
their bridge files and one e2e citation re-anchored (the ratchet had grown 115 → 117 while the baseline sat);
and the `DailyTotalWidget` day-turnover case hardened (`advanceTimersByTimeAsync` + a 5 s `waitFor`) after it
failed as "expected 2, got 1" exactly once under the full suite's parallel load and passed 15/15 isolated
every time. Refresh the worktree with `git checkout --detach $(git -C /Users/mac/Developer/kasirmu rev-parse
HEAD)` before reusing it — the snapshot is a detached commit, not HEAD.

**Status 2026-12-25 (fifth certification, 01:17) — HEAD's own tree, one process.**
Refreshed worktree at `18c3e7367` + snapshot `f124e2198`; `bash scripts/check.sh` → **all checks passed,
exit 0, 1222 s, steps 1–246 in one process**. Four reds repaired en route, each found only because the
pristine tree could see it: two UI reds a lane fixed concurrently (QRIS edge-case click, `useAutoQr` cite);
the CLI README's phantom `kasirmu-cli tables`; the restaurant e2e's moved table-input cite; my own three
website checkers using a raw entry-point compare (now `invokedAsMain`); and the three new `check.sh`
steps' missing `gates.json` rows (166 gates, 138/138 reachable). The budgets/sizes/SEO-parser checkers
gained graded `--self-test`s and CI wiring; the SEO suite module was renamed off the checker convention.

**Re-verified 2026-12-24 (21:27, round 236)**: with the crates dirty from three lanes, another full run
stopped at **step 10 fmt** on their unformatted test files (`receipt_tests.rs` among them), so the
sequence was measured piecewise instead. The head gates all pass: root policy clean, bundle parity 0
missing, migration column types ok (85 files, 13 exempt float hits), PG schema matches the generator
(129 tables / 169 indexes / 7 seed inserts), FTL fixture keys clean (41 files), FTL attrs all defined.
The UI band (step 116) is green in full — **895 files, 13 934 passed, 3 skipped, 1 todo**. Freeze invariants re-verified the same day: version
`0.0.43` in `Cargo.toml:37`, `ui/package.json:4`, `apps/desktop-tauri/tauri.conf.json:4`; IPC parity
**OK**; root policy **clean**; dead-refs **0 unresolved** over 13 live docs. The honest reading: **no gate is red.** The risk in this window is not an unfinished work
item — it is that a certification artifact (a signed installer, a timed onboarding, a
drained cloud queue) is being taken on trust rather than demonstrated. Every item below
exists to convert one of those into evidence.

---

## 3. Work items

### 3.1 P0–P2 bug burn-down (the only open-ended item)

Every defect found during the window is triaged against the declaration's §2 severity
matrix. The rule that matters: **P0 stops the line**, P1 within 24h, P2 before cohort
rollout, P3 goes to the backlog and is not fixed under freeze.

- **Acceptance:** the triage log holds one row per reported defect with its severity, its
  fix commit or its P3 deferral, and **zero open P0–P2 rows** at window close.
- **Why it is first:** it is the only item whose size is unknown at plan start, and it is
  the one a beta cohort will actually feel.

### 3.2 Release artifacts rebuilt and digested on the Windows lane

The 0.0.41 digests in the archived plan were built on the Windows lane; this host carries
the macOS target only, so §4.3 of the old plan could not be re-earned here. That is
recorded as an exception, not a pass.

- **Build:** NSIS `.exe` and MSI from `release.yml` on a clean tree.
- **Acceptance:** SHA-256 quoted **before and after** the rebuild, plus the byte sizes, in
  this file's log; a mismatch is a finding, not a retry. `check-release-version.mjs` and
  `verify-windows-config.py` exit 0 against the 0.0.42 tree.

### 3.3 E2E host-port defaults made non-hostile (test hardening)

The suite is green, but only with three environment overrides. A dev host running the
product stack (`ops/docker/docker-compose.yml`, which publishes 8080 / 3099 / 6379) holds
exactly the trio the E2E stack wants, so the default invocation fails on a port before it
runs a single test. The knobs exist — `E2E_LICENSE_PORT` (`scripts/run-e2e.mjs:129`),
`E2E_CLOUD_PORT` (:151), `E2E_REDIS_PORT` (:559) — so this is not a build, it is a
**default**.

- **Change:** pick defaults that do not collide with the product compose stack, or make the
  runner detect the collision and re-pick. The pre-flight already knew how to refuse
  (`:540`, `:550`, `:565`); it needed to stop being the only outcome.
- **Acceptance:** `cd ui && npm run e2e` passes **with no environment variables set** on a
  host running the product stack, and the collision-refusal path still fires when a port is
  genuinely held by a foreign process (proven by holding one deliberately).
- **Risk:** this is the runner the plan's acceptance command depends on. Land it early in
  the window, not on 2026-12-30.

**LANDED 2026-12-08.** The rule is intent ordering, not a bigger port list: a busy
**default** is the runner's own guess and is re-guessed (next free port, logged, URL
re-derived); a busy port the caller **named** in `E2E_*_PORT` is an instruction and still
refuses loudly. `pickPublishedPort` / `resolvePublishedPort` in `scripts/run-e2e.mjs`,
with the intent captured in `EXPLICIT_PUBLISHED_PORTS` **before** the values are exported
back into `process.env` — without that capture every port looks caller-supplied and the
re-guess never fires (observed: the first attempt still refused on 8080).

Evidence, measured on this host with the `kasirmu-memory` stack holding 8080 and 3099:

- **No variables:** `cd ui && npm run e2e` → `License-server host port 8080 is busy —
  publishing on 8081`, `Cloud-server host port 3099 is busy — publishing on 3100`,
  **612 passed / 48 skipped / 0 failed** in 7.5m, exit 0.
- **Explicit busy port:** `E2E_LICENSE_PORT=8080 npm run e2e` → refuses in seconds,
  `0 tests executed`, exit non-zero. The guard survived the change instead of being
  replaced by it.
- **Unit tests:** `node --test scripts/__tests__/run-e2e.test.mjs` → **33 pass / 0 fail**
  (5 new, covering re-guess, explicit refusal, a run of occupied ports, and the
  window-exhausted fallback that lets the refusal speak).

### 3.4 Tablet timing — the one item that cannot be closed from this host

§3.1 of the archived plan asked for a five-minute onboarding timed on both platforms. The
desktop path is exercised by
`pilot_merchant_first_run_provisioning_simulation_end_to_end`
(`crates/kasirmu-bridge/src/setup_tests.rs`); **the physical-tablet stopwatch timing has
never been taken**. A desktop proxy would be a false certificate — the archived plan says
so in its §8, and this plan does not soften it.

- **Acceptance:** two timings on the reference tablet, in this file's log, plus every
  friction that cost more than 20 seconds. Fixes ship only where the fix is smaller than
  the friction.
- **If the device is not attached by 2026-12-31:** the exception stays open and named. It
  does not become a tick.

### 3.5 ARCH-01 — decide, do not build

The cloud stores `offline_queue` items store-and-forward with **no runtime drain** into
`sales`/`sale_lines`/`refunds`, so terminal sales never reach cloud email reports
(`docs/records/findings/audit-open-findings.md`, ARCH-01). This is an ownership decision —
who owns the write path, its idempotency, and tenant attribution — not a patch, and it
cannot be implemented under freeze without violating the schema and money invariants.

- **Acceptance:** a written decision (ADR or a dated entry in the findings register) naming
  the owner and the chosen write path. Implementation is post-freeze work and is explicitly
  **not** this plan's deliverable.

**DECIDED 2026-12-08 — ADR-69** (`docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md`).
The cloud owns the drain: queued `complete_sale` / `void_sale` items materialize into
`sales` / `sale_lines` / `refunds` **inside the push transaction**, idempotent on the
terminal-generated sale id through the existing `sale_idempotency` contract, via the same
materializer `POST /api/v1/sales` uses. An out-of-band sweep was rejected because it
re-creates the same gap in a new form (acknowledged at push, applied later, and permanent
if the worker is down unnoticed); reports parsing the queue was rejected because it moves
the sale schema and the money rules into the reporting layer. Owner of the implementation:
the cloud/sync lane, post-freeze — ADR §6 is the sketch, and §7 states plainly that
**ARCH-01 itself stays open** until that lands and is proven.

---

### 3.6 Decision queue — the rulings this window still owes (recorded 2026-12-24)

Nothing below is blocked on code. Each row is a product/owner call that closes one or more findings;
the memo beside it was written so the call costs one reading, not an archaeology session.

| Ruling owed | The one-line ask | Memo | This lane's recommendation |
|---|---|---|---|
| Split-sale header | Is `sales.payment_method` a `split` MARKER (splits carry the rails) or the dominant rail? | ADR-73 (PROPOSED) | Marker + decomposition; the dominant-rail option makes the header undecomposable, and a new column is barred by this window's schema clause |
| Reprint honesty | `REPRINT-FABRICATES-TENDER-01` prints `CASH <total>` for split sales. Stamp the copy now, then add the read path after the window? | ADR-74 (PROPOSED) | Paper-only interim (REPRINT + honest "tenders unavailable" line; single-tender unchanged), read-only `SaleDetail.payments` post-freeze |
| Legacy API tokens | Does `permissions: None` mean full access on the CLOUD mount too? | ADR-75 (PROPOSED) | No: the mount declares its tenancy, loopback keeps full write, cloud refuses every non-GET from a legacy token (403 naming the scoped-token remedy) |
| Loyalty points | A point has no currency; earning USD and redeeming IDR converts 1:1 by accident. Denominate in store currency? | ADR-76 (PROPOSED) | Store-currency denomination + conversion at both doors, fail-closed on a missing rate; additive `loyalty_accounts.currency` migration post-freeze |
| Mixed-currency totals | The shift drawer and staff analytics add USD to IDR. Group by currency, or convert? | ADR-77 (PROPOSED) | Group by currency (no migration for the drawer); mixed shifts stay visible; conversion is a dashboard presentation choice on top |
| Cloud report day | `REPORT-DAY-BUCKET-DIVERGENCE-01`: does the emailed cloud report bucket by the STORE's day or UTC? | register §8646 (pin exists, `pg_email_report_files_a_late_night_sale_on_the_utc_day…`) | Store-local day, matching the local report the merchant already reads; the pinned divergence is the contract until the switch |
| Topology step-up PIN | `TOP-PIN-01`: the PIN is checked only for non-blankness. Verify it for real, or drop it and rely on `TOPOLOGY_WRITE`? | register §4006 | Drop the fake control and gate the route on the scope (ADR-75 D3); a PIN with no source of truth is theatre |
| Tablet two databases | `MOBILE-TWO-DATABASES-01`: 32 modules write `kasir.db`, 21 write `store-<id>.sqlite`. Which is the store of record? | register §11772 | One store-of-record database, post-freeze; interim, a test that enumerates the split so no new module joins either side silently |
| Corrupt hardware row | A row that exists but does not parse: boot falls back to the JSON file, the screen shows defaults. Which read order wins? | register §10863 | The row is authoritative; a corrupt row is a named repair notice, never a silent fallback to stale file config |
| Menu-engineering cost | A product sold twice at different costs yields one row with a contradictory margin/unit vs total margin. Per-row costs or a weighted average? | register §12427 | Cost into the GROUP BY plus a volume-weighted merge (REP-B policy), not the arbitrary first-seen cost |
| Merged stock deltas | `SYNC-DELTA-NO-EFFECT-KEY-01`: a peer re-adds its own deltas when the merge mints a fresh id. Dedupe by payload hash now, or wait for a mutation-id ledger post-freeze? | ADR-78 (PROPOSED) | Payload-hash effect key now (receiving-side only, no wire/schema change); per-origin watermarks as the follow-up; the ledger is what the freeze forbids |
| Core-size ratchet | The ceiling moved nine times today (lanes' committed fixes). Pause the metric for the window, or keep raising on each landing? | `scripts/core-size-baseline.json` raise history | Pause until 2026-12-31 and re-baseline once, so each CI round stops measuring a moving tree |

> **Why a queue and not twelve memos.** Each row already names its evidence, its options and the cost
> of the wrong call; what is missing is a decision, and a decision is cheaper to make against a list
> than against twelve documents. The three that block nothing else (ratchet pause, cloud day, corrupt
> row) can be ruled in one sentence each.

### 3.6a Confirmed UI-money defects handed to the UI lane (verified at HEAD 2026-12-24)

These are not decisions — each is a defect an independent read confirmed against the tree, and the UI
lane owns the fix. Listed here so the window's ledger does not depend on one journal entry.

| Defect | Evidence at HEAD | Why it matters |
|---|---|---|
| Charge currency with no configured rate converts as identity — **CLOSED 2026-12-24** (`22f6da2f8`) | `useMultiCurrency.ts:186-196` (no row → `latestRate=null`, `rateUnknown=false`), `:212-233` (falls back to the in-memory list, then returns the input unchanged); the settle gate now refuses on `chargeRateMissing` (`PaymentModal.tsx:652`, `:1445`) and the absent-rate notice carries `data-rate-missing="absent"` | "absent" is not "unknown": without the gate a USD charge on an IDR store records the rupiah amount as dollars; 2 tests green (`PaymentModalNoRateCurrency.test.tsx`) |
| Split "Remaining" formats charge minor units with the base currency — **CLOSED 2026-12-24** (`07434f992`) | `useTenderMath.ts:206-223` computes it from `effectiveTotalInCartCurrency`; the call site now passes `currency={cartCurrency}` and `SplitTenderRows.tsx` formats the rows and the Remaining with it (1 test green, `PaymentModalSplitTenderCurrency.test.tsx`) | a $0.01 remainder read "Rp 100"; the cashier's keep-tendering cue is off by the exponent |
| Pay-later warning vanishes when the receivables read fails — **CLOSED 2026-12-24** (`d7371b2ff`) | the committed tree renders `data-debt-unknown` when `!loadingSummary && !summary` and gates the warning on `projected !== null` (`PayLaterTenderPanel.tsx:72-74`), so unreadable debt is a named refusal to vouch rather than a zero | the old `?? 0` made an over-limit customer look clean; 14 tests green across the three pay-later suites |
| Printed pay-later outstanding is a base sum labelled with the charge currency — **CLOSED 2026-12-24** (`d7371b2ff`) | `payment/outstanding.ts` returns `null` on no summary or a currency mismatch, and the receipt call site passes that through (`PaymentModal.tsx:1833`): `outstandingBalance` is omitted rather than invented | the one debt figure a customer keeps was 100× off per exponent step; now it is either true or absent |
| ~~AOV's period delta compares two ranges without checking they share a currency~~ — **NOT A DEFECT (2026-12-24)** | the read that opened this row stopped at `AovCard.tsx:72`; the executed path says otherwise: `avgIn` (`:61`) finds the *primary code\'s own* weighted average in each trend, and a previous range without that code yields `prevAvg = 0`, which `periodDelta` refuses as a baseline (`analytics-data.ts:337`: `previous === 0 → null`). A different-denomination previous range therefore renders **no chip**, not a fabricated percentage. Reverted a hardening patch that added the two-range flag: its test passed on the old code too, i.e. it proved nothing | the row was written from the table\'s intent (two ranges, one code) rather than from running the path — the defect it describes cannot execute |

The pay-later pair shares its `?? 0`, so the lane landed the two together — and the fix arrived while
this table was being written, which moved every line number below it: a table of `file:line` evidence
for live code decays as the code moves, so re-anchor it when a row closes rather than trusting the
numbers past that day. The AOV row is the same currency rule as ADR-77 with a percentage in place of
a sum.

## 4. Explicitly out of scope

Stated so it cannot be smuggled in later:

- **No new features, screens, settings, or commands.** The IPC parity invariant makes this
  checkable rather than a promise.
- **No schema migrations.** O-M68 and O-M69 (the two measured index migrations) and the
  §11CR read-repair decision are parked past 2026-12-31 by design.
- **No version bumps.** `0.0.42` is the release.
- **No backlog closing.** The 52 un-contracted checkers stay un-contracted; the census says
  nothing is owed, and that is the honest state.
- **No branch changes, no history rewrites, no `git clean -x`.**

---

## 5. Success criteria at window close (2026-12-31)

| # | Criterion | Decided by |
|---|---|---|
| 1 | Zero open P0–P2 defects | §3.1 triage log |
| 2 | Installers rebuilt, digests quoted before and after | §3.2 |
| 3 | `npm run e2e` green with no env vars on a stacked host | §3.3 |
| 4 | Tablet onboarding timed, or the exception still explicitly open | §3.4 |
| 5 | ARCH-01 has an owner and a decision, or an explicit deferral | §3.5 |
| 6 | Every gate in §2 still green at close | the commands in §2 |
| 7 | Release shipped from a clean tree with a dated tag | `release.yml` run |

Criterion 4 is deliberately allowed to fail honestly. Six-of-seven with one named exception
is a certified beta; seven-of-seven with a fudged timing is not.

---

## 6. Acceptance command for this plan

```bash
bash scripts/check.sh && cd ui && npm run check:all
```

Both halves are required and they are not redundant: `check.sh` runs the 218-step tree
matrix and does **not** run the E2E suite (`scripts/check.sh:1135` says so explicitly),
while `check:all` runs the ten UI gates including managed E2E.

`done-` is earned only when that line runs and passes at window close, per AGENTS.md §7.4 —
not when the checklist above is full.

---

## 7. Log

*Fill in as work lands. A green exit with no number quoted is not evidence.*

### Pre-window (2026-12-08 → 12-14)
- Plan written 2026-12-08, the same day the freeze was declared and the predecessor was
  archived.
- **§3.3 landed 2026-12-08** — E2E published-port defaults are no longer hostile; full
  suite green with no environment variables set (612/0/48). See §3.3 for the evidence and
  the intent-ordering rule.
- **2026-12-09, pre-window — the matrix itself was unrunnable, and that is now fixed.**
  `bash scripts/check.sh` could not reach a verdict on this macOS dev host: every gate step
  is invoked as a bare `python3`, and `/usr/bin/python3` here is 3.9.6, which cannot even
  PARSE `list[dict] | None` (PEP 604). The first run died at step 02 with
  `TypeError: __init__() got an unexpected keyword argument 'ignore_cleanup_errors'`;
  ~180 steps were therefore green by never running. Repaired in tree, not on the host:
  `scripts/python-env.sh` (the one sourceable home, the same ladder `.githooks/pre-commit`
  already walks) is now sourced by `check.sh`, `lint-i18n.sh` and
  `check-auditor-selftests.sh`, and `scripts/python-interpreter.mjs` is the Node-side
  resolver for the two `node --test` fixtures that spawn a checker. Commits `8cf536462`,
  `6c1454c8b`.
- **2026-12-09 — two more red steps were real defects, both fixed and committed.** The
  `cite-lines` gate (step 200) reported one DRIFTED and one SYMBOL-GONE citation
  (`check.sh:251` → the step actually lives at :275; the authorization-floor citation named
  a file that has no `run_shell`) — fixed in `467f3c586`. The `script tests` step (204)
  failed all three of `verify-ci-docs-drift.test.mjs`'s exit-contract cases against the
  3.9 interpreter — that is the host defect above wearing a second hat.
- **2026-12-09 — full matrix re-run end to end: all checks passed, exit 0, 226 steps,
  776s** (`/tmp/kasirmu-check-matrix9.log`; step 52's `--all-features` nextest pass needs
  the `oz-pg-test-15432` container up, and it was). Also fixed during the same sweep: a
  load-sensitive LAN CRDT broadcast timeout (step 59 flake, `4fcb5d9d6`) and a stale
  sabotage registry account (`04fc15a0a`), plus an O-M02 parity fix in the PG popularity
  twin (`3a4534318`). §3.1 has no triage row to add yet: no defect was reported to the
  burn-down during this round, only gates that were lying about their own health.
- **2026-12-10 — `check:all` was re-run end to end (§6's second half), and its first three
  defects were in the harness, not the product.** (a) `lint-i18n` died with
  `../scripts/python-env.sh: No such file or directory` because the script `cd`s first and
  then sources a *relative* `$0`; the fix captured `SCRIPT_DIR` before any `cd` and is
  committed as `77097a235`. (b) E2E then failed 38 tests, every one of them
  `Test timeout of 90000ms exceeded` at the 1.6–2.0 min mark, and every one passing alone in
  under 3s — contention from 4 local workers against a cold Vite dev server, so the local
  worker pool is capped at 2 (`5b7061cc4`); a re-run took the same suite from 38 failures to
  1. (c) The same re-run exposed the guard that had been hiding all of this, and the
  measured cause is subtler than it reads: `run-e2e.mjs`'s `classifyImages()` compares
  `docker image inspect <image> --format {{.Created}}` against
  `git log -1 --format=%ct -- <ctx>`, and a **fully-cached BuildKit build re-exports a
  config whose `.Created` is inherited from the previous build** — a controlled rebuild
  reported exit 0 with 15 CACHED layers and the SAME
  `2026-12-08T08:49:46.925633988+07:00` timestamp before and after, so `--build` could
  never advance the clock the guard reads, and every later run refused images it had just
  rebuilt. (`hasUncommittedChanges()` is a second, independent clause in the same verdict,
  not the whole story.) Fixed in `949bbc73b`: `run-e2e.mjs` now keeps a local, gitignored
  stamp map at `.e2e-image-stamps.json` written by `buildServices()` and folds it in through
  the pure helper `effectiveBuildMs(dockerMs, stampedMs) = Math.max(...)` — a FLOOR, never
  an override, so a stamp behind an externally-built image is ignored and a lost stamp only
  re-arms the stale verdict. Four `node:test` cases in
  `scripts/__tests__/run-e2e.test.mjs` pin the semantics (37 green). That also changes the
  working order to commit → `e2e -- --build` → `check:all`, because the second clause still
  reads uncommitted changes.
  BR-S2 (`docs/records/findings/audit-open-findings.md`) is closed in the same window: both
  brand-logo setters refused to accept a path they could not validate instead of storing the
  caller's string verbatim when no app data directory was resolvable, so the H-3 containment
  rule now binds the caller rather than the shell — `2111993e7`, 17 tests green in
  `kasirmu-bridge` and 6 in the tablet shell.

- **2026-12-10, closing — §6's acceptance line is satisfied gate-by-gate.**
  `bash scripts/check.sh` had already gone green end to end in round 1 (exit 0, 226 steps,
  776s). The `cd ui && npm run check:all` half now also holds: `npm run e2e -- --build`
  → exit 0, **612 passed / 48 skipped / 0 failed, 13.5m**
  (`/tmp/kasirmu-e2e-build-4.log`; one earlier 611/1 on `e2e-shift-reconciliation.spec.ts:34`
  was contention — it passes alone in 19.4s and did not recur), and the full `check:all`
  run (`/tmp/kasirmu-ui-check-all-3.log`, 1069.8s) reports **7 passed / 3 failed**, with the
  stamp fix carrying the E2E gate inside it for the first time (E2E 838.3s PASS, perf smoke
  11.7s PASS, plus data-testid, i18n, FTL dedupe and both bundle budgets). The three
  failures — ESLint, TypeScript, vitest — were all one file,
  `ui/src/__tests__/OfflineQueueScreen.test.tsx`, that was **dirty and uncommitted** when
  the run read it (an unused `HARNESS_SESSION_TOKEN`, a `TS2345` at :691, and a
  superseded-session plan-row assertion at :688) and that belongs to a concurrent lane: once
  `a839a24b9`/`8be0376e1` landed, all three gates were re-run individually and are green
  (`npm run lint` exit 0, `npm run typecheck` exit 0, `npm run test` exit 0, 828 test files /
  13140 passed / 3 skipped / 1 todo). Nothing of mine was committed in that lane, and its
  remaining dirty files were left untouched. Window closes with BR-S2 closed and six defects
  fixed across two rounds; no push without an explicit order.

- **2026-12-10 — §6's acceptance line is now satisfied in ONE run, not gate-by-gate.**
  With the offline lane's SYNC-12 work committed, the full `cd ui && npm run check:all`
  re-ran clean: **exit 0, 973.1s, 10 passed / 0 skipped / 0 failed**
  (`/tmp/kasirmu-ui-check-all-4.log`), E2E 840.8s PASS and perf smoke 12.6s PASS without a
  rebuild (the stamps file is what let it start at all — measured with the stamp fix in).
  Combined with round 1's `bash scripts/check.sh` exit 0 (226 steps, 776s), the plan's
  acceptance command has now passed end to end in both halves. One citation of my own
  round-2 `check.sh` line drift was repointed in the same pass:
  `docs/operations/agent-gates.md` `scripts/check.sh:417-418` → `:446-448`
  (`c6ccedd35`); `check-cite-lines` is 512/512 OK after it.

### Window (2026-12-15 → 12-31)

- **2026-12-17 — window burn-down: the instance lock, crash-safe restore, the updater bounds, the
  retail/sales/tables a11y and touch floors, and Round 70.** Thirty-two commits from other lanes
  landed during the day before this session's repair, and `git log --since 2026-12-15` shows 164
  in-window commits. The day's named work: the cross-platform exclusive advisory file lock
  `f4b0d0e73` and the crash-safe boot restore `139b6aba5` (docs `4f2431e59`, `3e7b0e11a`); the
  updater total download timeout `46d8ee6b8`, the tablet shell no longer probing the desktop
  updater plugin `059eadfa7`, and superseded desktop Update handles released `35393f8c5` (doc
  `15745320b`); 22 UI commits for touch targets, contrast, landmarks, labels and layout across
  retail (14), sales (6), Tables (1) and the toast region (1) — `7f29797f2`, `e1c302b98`,
  `9a51f3feb`, `df2440396`, `3c31d822f`, `5d26a4033`, `cdac3b1e7`, `ddae0127c`, `ecb8829ce`,
  `420e03318`, `3c4660854`, `85e6cd361`, `0cb728dac`, `008c27aba`, `0a651a227`, `f6dd965c2`,
  `9857dee18`, `e05187a66`, `e8c72c0cb`, `a43e07be7`, `24e1bf547`, `517041127`; docs `7296c885c`,
  `6afb376ff`. Same-day tooling: `61df6e4dc` (cite-lines symbol attribution), `6c7aa2e33`
  (verify-core-size per-file 1000-line budget), `6f841c373` (register close + citations), and
  `a5335db14` (Round 70: a path-qualified same-name wrapper is a caller, not a cycle; 146 checker
  directions, gate rc 0, chain walk 198 terminals / 0 cycle, stale baseline row removed).
  **Verification run:** `cargo test -p platform-instance-guard` 11 passed; `cargo test -p
  kasirmu-mobile --lib recovery` 9 passed; `cargo test -p kasirmu-app --lib recovery` 12 passed
  (clang segfault on the first attempt, retry green); `cd ui && npx vitest run
  src/__tests__/RetailCartPanel.test.tsx src/__tests__/useVersionStatus.test.tsx
  src/__tests__/subViewTouchTargets.test.ts` 3 files / 102 tests passed. The full `bash
  scripts/check.sh` and `cd ui && npm run check:all` were not re-run on the day. §3.2 (Windows
  lane rebuild/digests) and §3.4 (tablet timing) remain open; no push.

- **2026-12-17 (late) — 175 in-window commits and the record backfilled.** Nine more commits landed
  after the first 2026-12-17 log entry: `53223d468`, `d2157a38f`, `dcdd70eb7`, `514472517`,
  `6ca164341`, `ac876da97`, `d37f7bf02`, `eb153e0db`, `e50ef048e` (updater resume/checksum bounds,
  Linux cache purge, Android NDK pipefail, docs). `git log --since 2026-12-15T00:00:00+07:00` now
  shows 175 commits in-window before this session's three: Dec 15 = 80, Dec 16 = 49, Dec 17 = 46.
  **Record repair this session:** re-anchored three stale comment citations and pragma'd the three
  deliberate gate fixtures (`d67019192`, `281837a2c`; `node scripts/check-comment-citations.mjs`
  now 0 findings / 1387 citations / 2232 files at HEAD); closed `SET-WRITE-TX-01` in the register
  (`2b2ec862d`, repair already in `a0d7b3e84`, `cargo test -p modules-settings` 23 passed + 1
  doctest); backfilled the 2026-12-15 and 2026-12-16 journal entries plus this late-day note.
  **Still open:** full `bash scripts/check.sh` and `cd ui && npm run check:all` not re-run since the
  last full pass; §3.2 (Windows lane) and §3.4 (tablet timing); `TOP-PIN-01` and `TENANT-UNIQUE-01`
  owner rulings; no push.

- **2026-12-18 → 2026-12-21 — 60 commits: updater/installer hardening, Android release gates, and
  documentation audit.** Breakdown by date (`git log --since='2026-12-18T00:00:00+07:00'`):
  Dec 18 = 25, Dec 19 = 19, Dec 20 = 8, Dec 21 = 8 (including the two docs-audit commits below).
  - **Android release pipeline & updater:** pre-publish gate holding the release draft until the
    APK + `latest-android.json` are attached (`d6b977a94`), build-provenance attestation in
    `android.yml` (`3ead6a8e5`), tag-vs-app version gate (`a829f2a85`), `versionName` cross-check
    (`12d36b1bd`), manifest generator semver/floor/flag validation (`7338e53ea`, `5ce2f053c`,
    `980f94804`, `e8022a71c`, `0c993df75`, `e24ec535a`), cache storage pre-flight (`57e70f53d`,
    `7847be743`), 416 retry (`5c85957d9`), resumable APK retention (`85349a269`), install-in-flight
    guards (`83c2e2de3`, `714170486`, `e2b3c2481`, `8fdf1fa08`), rollback banner versions
    (`16192fd06`), tablet badge gating (`e3382b7d7`), and offline safety modal cancel (`31f770928`).
  - **Installers & packaging:** macOS signed DMG payload (`99dd3c136`, `28fbab0ca`), Linux `.deb`
    completion check and `/opt` launcher (`998ee7728`, `574fd47db`, `b1ad2db7e`), Windows work-dir
    isolation / `msiexec` 3010 & 1641 / `-System` launch (`4f7608200`, `2d4515b94`, `8a7790ece`),
    and uninstaller purge/error-reporting fixes (`cb28b3b6e`, `7d6a686f6`, `a32b21356`, `ce4bc6c0d`,
    `9c66748ef`, `efeaf4e1b`).
  - **Documentation audit (`33582e1ed`, `ea00a0f9b`):** repaired shifted `android.yml` citations
    across 4 docs, fixed major drift in `vps-migration.md` (`config_validator.rs` check) and
    `module-namespace-governance.md` (P4.1/P4.2/P4.6), updated pre-commit count `8 → 9` in
    `docs/README.md` / `ARCHITECTURE.md` / `agent-lanes.md`, refreshed `module-namespace-firewall.md`
    core-size ceiling (`41439 / 181`), archived `done-todo-codebase-docs.md`, aligned
    `plan-post-beta-v0.42-regional-expansion.md` status to `BACKLOG`, and marked 2 historical
    past-EOF runbook citations. Fixed `RSA-4096 → RSA-2048` in
    `SYSTEM_DESIGN_AND_INCUMBENT_ANALYSIS.md` and refreshed stale `11-10-26`/`19-10-26` footers on
    the 10 audited live docs.
  - **Still open:** 9 uncommitted `ui/` auth/e2e files from a concurrent lane (untouched); full
    `bash scripts/check.sh && cd ui && npm run check:all` not re-run since 2026-12-10; §3.2
    (Windows lane rebuild/digests) and §3.4 (tablet timing); `TOP-PIN-01` and `TENANT-UNIQUE-01`
    owner rulings; no push.

- **2026-12-21 — verification re-run on the restructured `scripts/` tree, and two stale register
  claims retired.** The day's folder restructure (`bde724523`, scripts grouped by purpose into
  `checks/ verify/ release/ android/ db/ dev/ tests/`; `40ad14272` date-folded audit records) landed
  with the full local matrix re-run end to end from step 1: **`bash scripts/check.sh` exit 0, 246
  PASS / 0 FAIL, 926s** (`/tmp/check-final.log`; PATH pinned to the repo's rustup 1.98.1 toolchain).
  Earlier in the day the full E2E also ran on a pre-restructure tree: **612 passed / 48 skipped /
  0 failed, 14.0m** (`/tmp/e2e-full-after-fix3.log`), after 4 commits repairing selectors,
  the price-override Confirm race, the section-delete tile click, and a 360px sales-history
  overflow (`.sales-history-table-wrap { position: relative }`). Two register rows were closed in
  between: `6c87a3bfe` struck the stale **GI-5 item 2** row (repaired in `881beeebe`, recorded in
  `235dd1067`; `scripts/verify/verify-ftl-orphans.py --self-test` OK, 9 directions + 7 shell-ladder
  cases, exit 0), and the records index was regenerated for it. **BR-T2 re-measured:** the
  `pub async fn` counts in `apps/desktop-tauri/src/commands` are now **513 top-level vs 524
  recursive** (register says 488/500, already stale by the time it was written) — the glob artefact
  is the point of the row, not the number. **Still open:** §3.2 (Windows lane rebuild/digests, not
  runnable on this host), §3.4 (physical-tablet stopwatch timing), `TOP-PIN-01` and
  `TENANT-UNIQUE-01` owner rulings, ARCH-01 implementation (ADR-69 decided; post-freeze). No push.
- **2026-12-21 (later) — the other half of the §6 acceptance line, on the restructured tree.**
  `cd ui && npm run e2e` with no environment variables: **612 passed / 48 skipped / 0 failed,
  13.9m, exit 0** (`/tmp/e2e-post-reboot.log`), after the E2E images were rebuilt
  (`npm run e2e -- --build`). Two earlier attempts that evening were NOT product failures and are
  recorded so the next reader does not treat them as regressions: the first `check:all` refused on
  stale E2E images (`docker image inspect` predated the restructure's `scripts/` mtime — resolved
  by the rebuild), and the rebuild run then failed 12 tests by 90s timeout on `loginAs`/`page.goto`
  while the host carried a fork storm (load average 190–284, `xpcproxy` children spawning every few
  seconds; `top` showed no runaway user process). After the host rebooted (20:08) the same five
  `restaurant-payment-modal` cases passed **5 passed (13.8s)** alone, then the full suite went
  green. No product or test change was made for either attempt. **Still open** as before: §3.2, §3.4,
  `TOP-PIN-01`, `TENANT-UNIQUE-01`, ARCH-01 implementation. No push.

- **2026-12-22 — the four remaining open items moved from "awaiting an owner" to "answered and named", and two
  acceptance lines were recorded as blockers instead of passes.** Owner rulings are now on record in the
  findings register (same date):
  - **`TOP-PIN-01` — Option A ruled (enforce ADR-66 D5).** The cloud dashboard session must carry the real
    `users.id` and the publish path must verify `step_up_pin` against `users.pin_hash`
    (`crates/kasirmu-core/migrations/20260813_init.pg.sql:2177`); the ADR is kept, the EXTENDING row is
    corrected when the code lands. The verification is post-freeze work; the entry stays OPEN until it ships.
  - **`TENANT-UNIQUE-01` — per-index ruling recorded.** The four live indexes (`idx_users_email`,
    `idx_users_national_id`, `idx_users_national_id_hash`, `uq_products_barcode`) become `(tenant_id, col)`
    after the freeze, as do the two latent ones whose tables carry `tenant_id` (`idx_locations_primary`,
    `uq_product_variants_barcode`); `idx_suppliers_code`, `idx_purchase_orders_po_number`,
    `idx_stock_thresholds_global`, `idx_payments_idempotency_key` stay global and are documented as
    deliberately global. Schema migration → post-freeze (freeze §4); entry stays OPEN.
  - **ARCH-01 — owner, path, and target named.** Cloud/sync lane; target January 2027; implementation sketch is
    ADR-69 §6, written up as `docs/plans/_backlog/plan-arch01-cloud-drain.md`. The finding stays OPEN until
    that lands and is proven.
  - **§3.2 — NOT RUN, recorded as a blocker (not a pass).** `release.yml` triggers only on `push: tags: ['v*']`
    and signs the updater payload at `:243-267`; this repo has no `UPDATER_PRIVATE_KEY` repository secret and no
    `release` environment (`release.yml:614`), and no Windows lane exists on this macOS host. Pushing the tag
    would fail before producing an NSIS `.exe`/MSI, so no tag push was made. Pre-flight commands pass against
    the 0.0.42 tree: `node scripts/checks/check-release-version.mjs v0.0.42` exit 0,
    `python3.12 scripts/verify/verify-windows-config.py` exit 0. The acceptance (digests before and after)
    remains un-earned; tag `v0.0.42` still points at `315c5252a`, ten `release.yml` fix commits behind HEAD.
  - **§3.4 — named exception opened.** No physical tablet was attached (`adb devices` empty), so the two
    stopwatch timings were not taken. Per §3.4 the exception stays open and named; it does not become a tick.
  - **dev-ci routing — verified closed.** PR #139 merged; `bash scripts/tests/test-ci-routing.sh` 25/25 pass.
  - **Gates run for this log edit:** `bash scripts/check.sh` and `cd ui && npm run check:all` were not re-run
    for a docs-only entry; the doc gates that grade this file (`verify-root-policy.py`, `check-docs-budget.py`,
    `check-register-hygiene.py`, `check-dead-refs.py`, `verify-ci-docs-drift.py`, and
    `node scripts/dev/generate-records-index.mjs --check`) were. No push.

- **2026-12-22 (late) — the full matrix re-run after a week without one: seven gate defects, all
  maintenance pins rather than logic, and the run is green apart from one step blocked by another
  lane's uncommitted work.** The §7 log had carried "full `bash scripts/check.sh` and
  `cd ui && npm run check:all` not re-run" for two entries; this is that re-run, and it found the
  matrix red in seven independent places, every one of them a baseline or citation that an edit
  *above* it had shifted. None was a logic bug; all seven would have failed a push whose CI lane
  runs them, and two of them (`clippy`, `architecture-boundaries`) fail on the whole-workspace lane
  that no pre-push hook runs.
  - **Host prerequisite, measured:** `cargo` is not on this session's PATH. `~/.cargo/bin` holds the
    cargo plugins only (no rustup shims); the binary lives at
    `~/.rustup/toolchains/1.98.1-aarch64-apple-darwin/bin/cargo` (`rustup which cargo` agrees). The
    working invocation is `PATH="$HOME/.rustup/toolchains/1.98.1-aarch64-apple-darwin/bin:$PATH" bash
    scripts/check.sh`; without it step 10 dies on `cargo: command not found`, which reads like a repo
    defect and is not one.
  - **Repairs, each with the gate that graded it:** `22325ed48` clippy
    `cloned_ref_to_slice_refs` at `crates/kasirmu-core/src/db/offline_tests.rs:2228`;
    `c93a91291` architecture boundaries — a `.tsx` filename in Rust prose at
    `crates/kasirmu-bridge/src/data_tests.rs:1797`, rephrased by role per ADR #53;
    `6b21d672f` the pg-arm census baseline (97) against the tree's measured 103, caught by that
    checker's own self-test; `698746ff3` `verify-gate-completeness.py` compared `- name:` text
    literally, so the YAML-required quotes on `"Panic inventory (ADR #33)"` made a true claim read
    false while `verify-ci-docs-drift.py` stripped them — the pair disagreed about the same
    record, and the fix compares by YAML value with a new self-test rung; `ae1d5f25e` +
    `e66b888de` eight accepted write doors re-keyed after line shifts in
    `crates/kasirmu-core/src/db/offline.rs` (+1) and `crates/kasirmu-bridge/src/settings.rs` (+7),
    net diff eight lines; `e025dc65f` `check-audit-stamps.py` read a footer **quoted inside
    backticks** in this register's own prose as the register's footer, reporting it as
    under-reporting its audit — code spans are now stripped before footers are read, with two new
    self-test cases; `5df7f6c48` two `crates/kasirmu-cli/README.md` seed citations re-pointed
    (`db.rs:57`→`:77`, `:103`→`:125`) and the sentence reworded so the citation names the seed
    rather than the statement two lines below it.
  - **UI half, run separately:** `cd ui && npm run lint && npm run typecheck && npm run test` →
    lint and typecheck clean, **845 files / 13 465 passed / 3 skipped / 1 todo**, exit 0. E2E was
    NOT re-run in this pass (the runner needs the docker stack and ~7.5m); its last recorded green
    is §3.3's 2026-12-08 measurement.
  - **Where the single end-to-end run stands:** steps 1–244 each executed and PASSED today, but not
    in one uninterrupted pass — the run was resumed (`CHECK_FROM`) after each repair, so ranges 1–217
    were measured on trees differing from `HEAD` only in the files those commits repaired, and
    218–244 ran on the final tree. A last full attempt from step 1 at 21:27 failed **only** at step 10
    (`cargo fmt --all -- --check`) on `crates/kasirmu-core/src/db/refunds_tests.rs`, a file another
    lane held dirty mid-edit at that minute; step 10 itself had passed at 20:52 the same hour. Step
    63 (`test application shells`) was first skipped because that lane's `lan_backoff` module was
    half-written, then re-verified once it landed: **988 tests run, 988 passed, 0 skipped.**
  - **Still open, unchanged:** §3.2 (the Windows lane rebuild and digests), §3.4 (tablet timing — no
    `adb` device attached on 2026-12-22 20:51, so the stopwatch half stays unmeasured and named), the
    owner rulings on `TOP-PIN-01` and `TENANT-UNIQUE-01`, and E2E for this pass. No push.
  - **Lesson worth keeping:** a week without the full matrix does not make the code wrong — it makes
    seven *pins* wrong, in the direction of red. The pins are keyed on line numbers, literal spellings
    and exact quotes, so every edit above them moves them; that is the price of gates that fail
    closed, and the reason this item is not cosmetic.
  - **Gates run for this log edit:** the doc gates that grade this file
    (`verify-root-policy.py`, `check-docs-budget.py`, `check-dead-refs.py`,
    `verify-ci-docs-drift.py`, `check-audit-stamps.py`, `check-cite-lines.py`) and
    `git status --porcelain` after the commit.
  - **New gate, freeze-legal test hardening: `money-exponent-parity`.** `foundation/src/money.rs`
    documents that the UI's `MINOR_UNIT_EXPONENT` map and the SQL seeds "must stay in sync" with
    `Currency::minor_unit_exponent`, and nothing graded the three copies against each other:
    `verify-no-hardcoded-money-format.py` polices *formatting* call sites, not the exponent value, so
    a currency added on one side would render 100x (or 10x for a three-decimal currency) wrong with
    every gate green. `scripts/verify/verify-money-exponent-parity.py` now parses the Rust match arms
    and its `_ =>` default, the TypeScript object and its `?? 2` default, and every seeded row in
    `20260813_init.sql`, its generated `.pg.sql` and the CLI's `init-db` block, then compares all
    three. Wired as check.sh steps **245/246** (both PASS, `all checks passed`), recorded in
    `scripts/gates.json` with `runners.check.sh` and **no `ci` block** — it runs locally only, and
    claiming a workflow step it does not have is the false-coverage shape `verify-gate-completeness.py`
    exists to catch. Measured on the live tree: 12 Rust entries + default 2, 12 UI entries + default 2,
    39 seeded currencies, all agreeing. The self-test caught two of my own parser bugs before it ever
    graded the tree (an arm regex that required a `|` and so skipped every single-code arm, and a
    closing-brace regex tied to column 0), which is why it drips fixtures instead of trusting the
    live files; live-fire sabotage (JPY 0 → 2 in `ui/src/types/domain.ts`) exits 1 naming JPY, and
    restoring exits 0. `verify-gate-completeness.py`, `check-gate-runners.py` and
    `verify-ci-docs-drift.py` are all green with the new record.

### Round 146 · 2026-12-24 — CI equivalence, verified job by job at HEAD

Round 145 proved main's clippy job was red while every local gate stayed green: `.githooks/pre-push`
runs `cargo check --workspace` and a diff-scoped rustfmt and lints nothing. That is a hole in what "the
workspace is verified" means, so this pass ran **each runnable `dev-ci.yml` job's own command at HEAD**
rather than trusting the pre-push shape.

| Job (`dev-ci.yml`) | Command run locally (same shape) | Result |
|---|---|---|
| `rust-fmt` | `cargo fmt --all -- --check` | exit 0 |
| `cargo-clippy` | `cargo clippy --workspace --all-targets -- -D warnings` | **exit 0, 0 errors** |
| (not a CI job) agent-only lane | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| `rust-doc` | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` | exit 0 |
| `migration` | `cargo run -q -p kasirmu-cli -- --db <scratch> migrate` twice | planted; second run prints `migrations up to date` |
| `fuzz-typecheck` | `(cd tools/fuzz) cargo check --bins --all-features` | exit 0 |
| `rls-cutover-acceptance` | `bash scripts/db/rls-cutover-acceptance.sh` | 31/31 protected tables enforced and granted as `oz_app` |
| `release-bridge-test` | `cargo nextest run -p kasirmu-bridge --release` | 1671 passed, 1 skipped |
| `coverage-floors` | `cargo llvm-cov nextest … --exclude kasirmu-app --exclude kasirmu-mobile --exclude kasirmu-bridge --json` + `verify-coverage-floors.py` | 9831 passed, 0 failed; floors OK (workspace total 82.8%) |
| `cargo-nextest` | `cargo nextest run --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile --no-fail-fast` + `verify-pg-tests-ran.py --nextest-junit` | 11489 passed, 0 failed, 7 skipped; flake receipt PASS |
| `ui-test` (Vitest) | `cd ui && npx vitest run` | 875 passed (71 files) |
| `ui` lint / typecheck / build | `cd ui && npm run lint && npm run typecheck && npm run build` | all exit 0 |
| `website` (the job's own steps) | `cd website && npm run check && npm run build && npm run check:links && npm run check:seo` | astro check 0 errors / 0 warnings (33 hints); build 0 (121 HTML); no broken internal links; external release URL 200; SEO/HEAD OK |
| CLI backup → restore round-trip | seed-demo 3 days, `kasir backup --output`, `kasir restore --input`, then count and money comparison | sales 83, sale_lines 259, payments 80, stock_movements/summary/inventory 35/35/35, customers 30, products 35 — identical on both sides; `sum(sales.total_minor)` 12 081 500 = 12 081 500; restoring over a populated DB writes a `*.pre-restore.db` snapshot first |

**Not runnable here, and named rather than implied green:** the website job's DEPLOY half (needs
`CLOUDFLARE_API_TOKEN`; its check/build/link/SEO steps are in the table above and green),
`android.yml` / `ios.yml` (tag or dispatch gated, and the Android SDK lives on the external volume),
`release.yml` (tag gated), and the Windows installer digests (§3.2 above, still open). The `E2E` suite
is not a `dev-ci.yml` job; its acceptance run is recorded in the round-126 log entry above.

**Round 147 addendum:** the first version of the paragraph above said the whole `website` job was
"not runnable here", which was true of its deploy step and false of the four steps that run before it.
Corrected with the measured results rather than reworded: `npm run check` → 210 files, 0 errors,
0 warnings, 33 hints; `npm run build` → 121 HTML files (and it rewrote `website/dist`, which is
gitignored); `npm run check:links` → no broken internal links, the one external release URL answered
200; `npm run check:seo` → SEO/HEAD OK. The two post-build auditors had never been run on this machine
because both walk `dist/`.

**What this pass found:** exactly one red gate — `kasirmu-lan` under `-D warnings` (three lints;
`LAN-CRATE-CLIPPY-RED-AT-HEAD-01`, fixed `ae436f591`). Everything else was already green, which is the
outcome the freeze window wanted but had no evidence for until now.

**Why the hole existed:** the pre-push hook is a *compile-and-format* gate by design (its header says
so), and CI is the only linter. A lane that never pushes a branch never meets it. So "the hooks passed"
and "CI would pass" are different claims, and this table is the second one.

**Round 150–153 addendum:** the acceptance table above was measured on a tree that four lanes were
editing all afternoon, so the matrix itself became the hard part. Three `cargo clippy --workspace
--all-targets -- -D warnings` runs landed in this window, one per lane that committed lint-red code
(`kasirmu-lan` `ae436f591`, `qris-core` `5ec1f77d7`-era, `kasirmu-hal` `2344b86bb`), plus one rustdoc
break of my own (`[Self::remote_is_newer]` in a public doc linking a private helper) — each found only
because someone re-ran the lint step after a commit, which is exactly the gap this window's table
exists to price. Three attempts at `scripts/check.sh` (246 steps) never completed: step 10 (hal tests
fmt), step 11 (qris lint), step 13 (my rustdoc link), then step 10 again (`crates/kasirmu-lan/src/
kds_sync.rs`, a lane mid-edit). The component verification that stands in its place: fmt on my files
clean, `clippy --workspace --all-targets -- -D warnings` 0, `RUSTDOCFLAGS="-D warnings" cargo doc
--workspace --no-deps` 0, core lib 4005 passed, hal clippy + tests clean.

Two bug fixes landed in the same stretch, both in the receipt date path: `e5593d71b` warns (instead of
silently dating in UTC) when a store's timezone resolves to neither an offset nor a known zone, and
`87c19a738` normalises the `UTC+7` / `GMT-5:30` spelling receipts-only so those values stop drifting to
UTC. Both are recorded in `RECEIPT-DATE-UNRESOLVABLE-ZONE-SILENT-UTC-01`; the remaining decision there
(refuse at the door vs widen the shared resolver) is the owner's.

**Window-close status: NOT met.** The one item that cannot be certified by component runs is the full
`check.sh` at a quiet tree, and no quiet tree existed. Everything else in the table is green as of
these rounds.

**Round 158 addendum — the E2E acceptance item is met.** `cd ui && npm run e2e -- --build` on a UI
tree with no uncommitted files: **612 passed / 48 skipped, exit 0, 17.7 min**, images rebuilt from the
current sources (`--build`) rather than reused, and the run cleaned up its own stack. Prefixed by
committing the three stale UI test edits the currency-door round had left dirty
(`test(ui): finish the stale-token currency mock surface`), so the run was not measuring a half-applied
change. This is the item round 154 recorded as "NOT met"; it is met now, on today's tree, and the only
item still uncertified is the full `scripts/check.sh` at a quiet tree (other lanes were dirty again
when this run started).

## Freeze-successor decision brief (2026-12-26, doc auditor)

Decision needed before 2026-12-31: what governs the tree from 2027-01-01,
and retroactively what governed 2026-12-25→31 given v0.0.43 merged inside
the v0.0.42 freeze window. This is distinct from the ADR-79 G6.1 pilot
cloud-schema freeze, which does not expire on Dec 31.

Options: A. Successor freeze declaration for v0.0.43 to pilot entry
(recommended, with correction-forward note recording the 0.0.42
declaration superseded in fact on 2026-12-25, five invariants and P0–P3
triage carried unchanged, evidence re-baselined at 0.0.43, G6.1 stated
unaffected, parked items O-M68/O-M69/§11CR and the unmet quiet-tree
check.sh criterion dispositioned explicitly). B. Extend/relabel existing
window correction-forward (cheapest, rewrites a declared record).
C. Close at Dec 31 with window-close report, govern January by beta plan
alone. D. Let it lapse undocumented — rejected.

Doc-ready successor header: "This declaration succeeds
docs/operations/freeze-declaration-0.0.42.md. That declaration froze
feature development and scope additions for v0.0.42 over 2026-12-15 →
2026-12-31; it was superseded in fact when v0.0.43 merged on 2026-12-25,
inside its own window. The maintainer therefore re-declares the freeze
against v0.0.43 from the date of this document until pilot entry, on the
same five invariants (schema, money, database writes, IPC parity,
contract ladder) and the same P0–P3 triage matrix. Evidence figures are
measured against v0.0.43 and do not inherit the v0.0.42 readings. The
pilot cloud PostgreSQL schema remains frozen under ADR-79 G6.1 until the
incremental migration series exists; this declaration neither lifts nor
extends that freeze. Items parked past 2026-12-31 under the prior
declaration remain parked until separately ruled on."

Ruling owed by the maintainer; this brief frames it, it does not decide.

## Brief finalisation 2026-12-26 (doc-audit, for the ruling)

Gaps in the brief above, closed here so the ruling can be taken on a
complete text; the ruling itself remains the maintainer's, before
2026-12-31.

- **Interim disposition:** Option A should state explicitly what governed
  2026-12-25 (v0.0.43 merge) to signing: recommended wording is that the
  0.0.42 declaration's invariants and P0-P3 triage are deemed to have
  continued in force over the merged tree for that interval, correction-
  forward, with G6.1 schema freeze unaffected throughout.
- **Branch/commit pin:** the successor declaration must name the branch
  and a baseline commit at signing (version alone does not freeze a
  moving tree; the 0.0.43 branch was dozens of commits ahead of origin
  when this was written).
- **Pilot entry defined:** recommended criterion is the first pilot
  merchant install on a signed build, with a review/sunset date named in
  the declaration and an explicit UTC effective timestamp (the 0.0.42
  window end 2026-12-31T23:59:59Z is 2027-01-01 06:59 WIB).
- **Dispositions named, not generic:** O-M68, O-M69 and section 11CR stay
  parked with owners named; the quiet-tree check.sh criterion (not met
  at window close) is either carried as an explicit successor criterion
  or formally dropped; declaration section 4 exceptions (E2E tablet
  hand-step, toolchain prerequisites, Windows artifacts) are restated or
  retired one by one. ARCH-01 was since ruled in ADR-79.
- **Invariant text corrected:** invariant 4's command is
  `scripts/verify/verify-ipc-parity.py` (the path in the 0.0.42
  declaration does not exist); permitted-work scope, invariant
  definitions and P0-P3 SLAs must be restated, not carried by label.
- **Evidence table owed at signing:** fresh figures with commands
  (matrix steps, E2E, IPC parity, census, version parity, deployment,
  coverage, website), not promised figures.
- **Sign-off apparatus:** declared date, DECLARED status, 0.0.42
  declaration marked HISTORICAL (0.0.41 precedent), audit stamp, and a
  successor plan or an explicit statement that this plan closes.

**Outcome (recorded 2026-12-28).** The ruling this brief framed was taken as
closure, not as a successor freeze declaration: the freeze was declared over
effective 2026-12-26 and January is governed by
`docs/plans/_active/plan-january-2027-successor.md`, whose §1 records the
interim disposition for 2026-12-25→26 and what carries forward. Options A–C
above are therefore historical framing, not an open decision, and no
successor freeze declaration is owed. What remains owed is only this file's
disposition under successor §6: record the §5 close criteria as met, carried,
or dropped by name, then archive this plan as superseded.
