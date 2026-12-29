# Bug hunting — the standing procedure

**Status:** OPEN — the procedure has now run one complete §3 cycle end-to-end (preflight →
charter → harvest → triage → Red → Green → verify → prove the detector → record → close) and
produced SYNC-12 in area 1 plus the full round-1 sweep (§10) across all ten areas, which found
KIOSK-IDLE-01 (Red-proved, repair queued as round 2), WEB-COOKIEAUTH-01, TG-1 and SC-2/SC-3, and
re-confirmed BR-S1, HAL-MOJIBAKE-01 and the GI-3/GI-5 tooling gaps. §11 is NOT earned: a sweep
round produces no `fix(<area>):` commit of its own.
**Date:** 2026-12-09 · **Branch:** `0.0.42` · **Owner lane:** whoever runs a round.
**Companion:** `.agents/skills/bug-hunt/SKILL.md` is the agent-facing short form. This
file is the normative one.
**Round 1 scope:** full-repo sweep by area (§10) — repointed 2026-12-10 at the
operator's choice, from sync + offline queue (itself repointed from money /
settlement the same day). Both earlier charters are kept below: the sync charter is
the sweep's area-1 input, the money charter is the queued round 2.

## 1. Why this file exists

Bug hunting here is continuous but undocumented. PG rounds 2–11, KDS rounds 1–5, admin
rounds 2–10 and the oz-core rounds A–S exist only as journal entries in
`docs/records/journal/JOURNAL-part-5.md` and
`docs/records/journal/JOURNAL-part-6.md` — no document states how a round runs and no
session skill covers it. Every previous round re-derived the method from the `tdd` skill
and the registers. This file writes it down once. It codifies practice that already
exists; it invents nothing.

## 2. When to run a round

- A numbered round when one surface needs a systematic sweep. Keep the repo's lineage:
  pick the area's prefix (PG / KDS / admin / oz-core / …) and continue its own numbering.
- **Not** for a single reproduced defect — that is a `tdd` cycle, not a round. Nor for
  docs work, dependency bumps, or mechanical renames.
- A **full-repo sweep by area** (§10) is the shape for a first executed round, or for
  when no single surface is known to be broken: breadth first, one harvest pass per
  area, depth only where a Red is earned. A finding it produces still takes its own
  area's lineage prefix and that lineage's next number — the sweep is a way to *find*
  rounds, not a way to escape the register's numbering.

## 3. The round model

| # | Phase | Exit artifact |
|---|-------|---------------|
| 0 | **Preflight** | `codebase-memory` `list_projects` + `index_status` answered (quote the index generation beside every number you report); `agentmemory` reachable on localhost:3111; the register's tail and the latest `JOURNAL-part-N.md` read |
| 1 | **Charter** | one sentence — "When X, the system must Y" — plus target surface, severity bar and timebox, written into the round's journal entry |
| 2 | **Harvest** | a suspect list, cheapest sources first (§4) |
| 3 | **Triage + dedupe** | the work queue: ID · suspect · layer · evidence · P-level (§5) |
| 4 | **Red** | a failing test in the layer's convention (§6), failing for the RIGHT reason |
| 5 | **Green** | the smallest fix that passes, layer conventions kept |
| 6 | **Verify, scoped** | scoped gates green + `bash scripts/wtree-guard.sh own <paths>` → `verify <paths>` → `check` **reporting a non-empty claim and exit 0** (`check` names every file it compared; "nothing claimed" is exit 1 from round 32's repair) |
| 7 | **Prove the detector** | for any checker added this round: `--self-test` green, and a sabotage run notices the blanked predicate |
| 8 | **Record** | all three ledgers written (§7) |
| 9 | **Close** | the round's suspect → confirmed → fixed table in §10 |

Never invert 4 and 5. A Green without a Red is not a fix; it is a guess that happened to
be green.

## 4. Harvest — cheapest source first

| Order | Source | Why it is cheap |
|---|---|---|
| 1 | `agentmemory` recall (localhost:3111) | patterns this repo already learned |
| 2 | `docs/records/findings/audit-open-findings.md` | the register of known-open findings — re-finding one of these is a process failure |
| 3 | `**Remaining risks / follow-ups:**` blocks in the journal parts | last rounds' deliberate debts |
| 4 | `codebase-memory` graph | structure-level suspects (fan-in hot paths, unexercised branches) |
| 5 | the hunter scripts (§8) | static evidence, no test authoring |
| 6 | per-crate `cargo clippy` | last, because it is the slowest |

A suspect that survives triage without evidence from one of these is a hypothesis, and
hypotheses are not queued.

## 5. Triage — the evidence bar and the severity ladder

**Evidence bar.** A suspect enters the queue only with a failing test, a log line, or an
audit entry. "This looks wrong" is not evidence. The `tdd` skill's rule 4 is the bar:
*"I think this is slow/broken" is not a finding.*

**Severity ladder** (write the level into the queue row):

| Level | Meaning | Example from the register |
|---|---|---|
| **P0** | money, data loss, or security | a money write that is not idempotent (`audit-open-findings.md:24`, LOY-02); a quota door reachable through a second transition (the staff reactivation bypass, `JOURNAL-part-8.md:14`) |
| **P1** | user-visible wrong behavior | a load failure rendered as empty data (`audit-open-findings.md:29`, LOY-05); a guard that must refuse but fails open (`JOURNAL-part-8.md:449`) |
| **P2** | polish, consistency, docs-shaped | locale/theme gaps (`audit-open-findings.md:57`, CUR-09/CUR-11) |

**Dedupe rules.** An ID already struck through in the register is closed — never re-add
it; a closed ID re-entering the queue means the close was false, which is itself a
finding about the register. A suspect that will not reproduce is killed immediately with
a recorded reason; a non-repro left in the queue is worse than an unfound bug because it
consumes the round.

## 6. Red — the failing test comes first, in the layer's convention

| Layer | Test lives in | Assertion style |
|---|---|---|
| Rust crate | sibling `*_tests.rs`, wired `#[cfg(test)] #[path = …] mod tests;` at the bottom of the production file | behavior at the boundary, not implementation |
| UI | `ui/src/__tests__/` | what the user sees, never a translation key (`scripts/check-raw-key-assertions.py` exists for this) |
| HAL | the mock driver (`crates/kasirmu-hal/src/drivers/mock.rs`) | the device trait's contract |
| IPC | an `api-*-contract.test.ts` | the wire shape the UI actually calls |

Assert behavior, not implementation; confirm the failure is for the right reason before
touching production code. The register shows why this matters: BR-C4's pin is structural
(a lock scope is not observable from a test), so its anti-regression device is the scope
block itself, named in the entry (`audit-open-findings.md:349-356`).

## 7. Record — three ledgers, every confirmed finding

1. **The register** — `docs/records/findings/audit-open-findings.md`. Open entry on
   discovery; on close, strike the entry through and name the resolving commit beside it
   (never delete — the original text survives, `audit-open-findings.md:1`). A fix that
   landed inside a foreign commit is labelled as such.
2. **The journal** — append to the latest part; the split map is the "The parts" table in
   `docs/records/journal/JOURNAL.md`, which lists the current part (opened
   2026-12-10, when part 8 passed the 2,000-line cap).
   Shape: `## YYYY-MM-DD — Title` with bold
   **Problem:** / **Solution:** / **Commits:** / **Test counts:** / **Remaining risks /
   follow-ups:** blocks (live example, `JOURNAL-part-8.md:9`).
3. **`agentmemory`** — one `memory_save` per confirmed pattern (not per test run): the
   invariant, the hunt class it belongs to, and the file:line that proves it. This is the
   ledger that makes round 2 cheaper than round 1.

## 8. The hunter inventory (measured 2026-12-09)

Run from the repo root with `python3.12` (AGENTS.md §5; the system `python3` cannot parse
the gate scripts).

| Script | What it hunts |
|---|---|
| `scripts/dev/scan-unwrap-panic.py` | workspace-wide panic surface in production code |
| `scripts/check-state-closure-after-await.py` | state setters fed by a stale closure |
| `scripts/check-reentry-guards.py` | write handlers whose only busy-guard is state |
| `scripts/check-dead-controls.py` | buttons with no handler of their own |
| `scripts/check-query-plans.py` | a production query scanning a large table (exit 0 clean / 1 finding / 2 probe could not run) |
| `scripts/verify-scoped-reads.py` + `scripts/classify-finding-reachability.py` | an ambient IPC read the shell does not register — and whether the offending code can run at all |
| `scripts/verify-migration-column-types.py` | float-typed columns holding exact-decimal values |

**Proving the hunter (phase 7).** A checker nobody can kill is a checker nobody needs:
`scripts/verify-selftest-sweep.py` runs every checker's `--self-test` in one roster,
`scripts/sabotage-selftests.py` blanks each core predicate and asks whether its self-test
notices, and `scripts/prove-ladder-kills.py` proves a ladder's first rung actually kills.
`scripts/verify-selftests-wired.py` catches checkers whose self-test nobody invokes.
Run all four after adding or editing a checker in a round.

Loop tooling: `bash scripts/test-tdd.sh -p <crate-dir>` (a directory, not a package
name), `scripts/test-changed.sh --check`, `scripts/test-ui-changed.sh`, and from `ui/`
`npm run test -- <file>`. Full `scripts/check.sh` is pre-push or explicit-request only.

## 9. Commit protocol — shared tree, every time

- One line, explicit pathspec, never `git add`/`-a`/`--amend`/`stash` (AGENTS.md §7.3):
  `git commit -m "<type>(<area>): <subject>" -- path/one path/two`.
- New files: one chained line, `git add -- <new paths> && git commit -m "…" -- <same paths>`.
- `bash scripts/wtree-guard.sh own <your paths>` → `verify <same paths>` → `check`
  immediately before committing — the guard detects foreign hunks and does not prevent
  them, so it must run after the last edit, not before the first. **All three steps, in
  that order.** A `check` that says "nothing claimed" is a guard that compared zero
  files, and it answered that with exit 0 until round 32 (`WGUARD-NOCLAIM-01`) made it
  exit 1 — so on an older tree the only way to tell an empty verdict from a green one is
  to have run `own` and `verify` yourself. Read the output, not just the exit code.
- Never push. This procedure ends at commit, exactly like `tdd`.
- Verify the commit landed as intended with `git show --stat`; if the commit reports
  nothing to commit, check `git show --stat HEAD` before concluding anything was lost.

## 10. Round log

| Round | Charter | Outcome |
|---|---|---|
| 1 | Full-repo sweep by area — repointed 2026-12-10 from sync + offline queue | IN PROGRESS — area 1 (sync + offline queue) harvested and triaged: **1 finding, SYNC-12** (a superseded session's sync plan row, P1), Red-proved, fixed in `a839a24b9`, closed in the register. Area 2 (cloud & backend write path) harvested 2026-12-10: **1 finding, RLS-01** (six RLS-protected tables with no `oz_app` grant — `sale_idempotency` on the POST /api/v1/sales idempotency path), Red-proved, fixed in `083814bc5`, closed in the register. Areas 3-10 not started. |
| 2 (executed 2026-12-10) | Repair round 1's queue head — BR-S1 (P0, bridge command surface) | BR-S1 **RE-GRADED, not a missing gate** (documented ADR-backed affordance: scoped twins at `data.rs:855,:870`, UI fallback at `useBackupStatus.ts:52-67`) and stays OPEN pending an owner decision; the blind spot behind the misread yielded **BR-S11 (P2, renumbered — the register's BR-S2 was already taken)**, FOUND & FIXED — `98ae1cf0f`, Red-proved. Queue below it untouched. |
| 3 (executed 2026-12-10) | Repair round 1's queue head — TG-1 (P2, tooling & gates) | **TG-1 CLOSED** in `d9612aecd` — the gate self-test that had learned to pass over its own subject now anchors on all three of the gate's locations and treats a relocation as a FAILURE that names the owner; **TG-4 found & CLOSED in the same round** — the detector the repair delegated to (`run-pre-push.py --self-test`) was itself red on macOS, judged by host path semantics plus a relative candidate from an unset `LOCALAPPDATA`. Detector proved by mutation. |
| 4 (executed 2026-12-10) | Repair round 1's queue head — HAL-MOJIBAKE-01 (P2, platform & HAL) | **HAL-MOJIBAKE-01 CLOSED** in `67400333c` — three corruption shapes, not the two the row named (a 421-run box-drawing class in `platform/core/src/settings/tests.rs`), repaired byte-exact, and a per-crate source-hygiene detector that derives its signature from a rule instead of a table |
| Money / settlement (still queued) | The charter below, unchanged | not yet run |
| 14 (executed 2026-12-10) | Repair round 1's queue head — SALES-TENANT-01 (P1, area 2 SQLite arm of the settled tenant seed) | **SALES-TENANT-01 CLOSED** in `43c81ba43` — `create_sale`/`get_sale`/`update_sale_status` each gained a `_for_tenant` twin, the tenant is hoisted above the SQLite/PG branch and bound on the header and every line, and the two read arms now scope on both engines; 6 pins Red-proved, and the fix's own first attempt failed them before it could be called green |
| 31 (executed 2026-12-10) | Area 7 — platform & HAL census (the operator's sweep) | **HAL-MOCKDOC-01 CLOSED** in `4ddb9e7ce` — `MockReceiptPrinter::set_next_error` is documented sticky and is one-shot; two doc contracts and a pin (`printer_mock_error_slot_is_shared_by_both_write_paths_and_one_shot`) repaired under the tdd skill's pure-docs carve-out. Four other area-7 candidates rejected: the strongest is a real defect with NO signal — `RateSyncDaemon::last_error` is written by production and read by nobody, both `init_rate_sync_at` callers discarding the return. |
| 32 (executed 2026-12-11) | Area 8 — tooling & gates census | **WGUARD-NOCLAIM-01 + WGUARD-RESTAMP-01 CLOSED** in `23647d769` — `cmd_check` answered exit 0 while grading an empty population and `cmd_own`'s merge branch re-stamped files it was not given, laundering the drift it had caught. New `scripts/test-wtree-guard.sh` (20 assertions, RED 5). **The guard this procedure has named in every round line was the defect** — six journal entries recorded its green verdict with `own` never run. |
| 33 (executed 2026-12-11) | Round 32's named follow-up — give the guard a backstop | **WIRED** — the new self-test now has a `wtree-guard` row in `scripts/gates.json` (the only door), a `step` in `scripts/check.sh` and an off-machine step in `dev-ci.yml#static-gates`; four checkers grade it green and two mutations (the CI step name, the check.sh step label) each fail with a named assertion. §3 row 6 and §9 corrected in this file and both SKILL mirrors: the guard line is only green with `own` → `verify` → `check` run in that order. |
| 34 (executed 2026-12-11) | Area 9 — crypto census (the operator's sweep) | **Two copies of the ciphertext-shape gate narrowed** — `looks_like_ciphertext` decoded through all four base64 engines, so a value carrying `+`, `/` or `=` was called "our ciphertext" by a gate whose own encoder emits only `URL_SAFE_NO_PAD`; the legacy passthrough then refused it and `rewrap` marked it `Unreadable`, leaving a typed password cleartext and unreadable forever. Repaired at the two LIVE sites (`crates/kasirmu-crypto/src/lib.rs`, `platform/core/src/settings/typed.rs`), Red-proved at both by mutation, with a counter-pin at each that a tampered ciphertext of ours still fails closed. **The third copy was deliberately left**: the CLI census pins the same misfire and discloses it in its own `EXCLUDED_ROWS_NOTE`, so it is a documented under-claim rather than a defect — same predicate, different consequence. |
| 35 (executed 2026-12-11) | Round 34's follow-up — close the ledger, and the fourth copy the journal had only *recorded* | **CRYPTO-SHAPE-01's register entry written** (the ledger gap round 34 left: the register was shared-dirty, so the entry went into the working tree and stays uncommitted until that lane lands). **The credential census's own copy narrowed** in `c19b14f0a` — `credential_storage_form.rs` reimplemented the predicate privately and still chained all four engines, so the file that classifies every credential in `settings.value` disagreed with the two readers round 34 had just repaired; its module doc also claimed the predicate was "the only shape predicate in the codebase" when FOUR private copies exist, and cited `lib.rs:311` where it now lives at `:939`. Red-proved by mutation with a pin that also asserts real ciphertext of ours is still detected. |

### Round 1 progress (2026-12-10)

**Status: the full-repo sweep is complete — all ten areas have a harvest + triage row** (areas
2–10 harvested and triaged this day; area 1 earlier). Per-area table and every confirmed
finding's register entry are in `JOURNAL-part-9.md`'s 2026-12-10 sweep section (appended there
when part 8 passed the 2,000-line cap while a concurrent lane was splitting part 9) and in the
register's "Bug-hunt round 1" section. The sweep's stop rule fired at 8 ledger rows. §11 is
**not** earned: this round produced **no** `fix(<area>):` commit — the charter forbids the
sweep from repairing what it finds, so KIOSK-IDLE-01's Red-proved repair is the next round's
work; its failing test is committed (`ui/src/__tests__/KioskScreen.idleRace.test.tsx`), so the
`ui` vitest lane is deliberately red until that repair lands. §11 items 1, 2 and 4 hold; item
3 does not.

**Queued next — round 2 (the first sweep finding's repair):** KIOSK-IDLE-01, P1, area 4 — REPLACED 2026-12-10: a concurrent lane landed that repair, and round 2 ran as the
queue-item repair round instead (see the table below and the round-2 section at the end of
§10). The queue it inherited is unchanged apart from BR-S1/BR-S2.

KIOSK-IDLE-01, P1, area 4 —
`KioskScreen.processOrder()` survives the idle timeout mid-await. The fix shape is recorded in
the register (one mode-level generation token set on the Pay tap, checked before each remaining
await, cleared in the `finally`). **Update 2026-12-10 06:16 — a concurrent lane has that repair
in flight, uncommitted:** `ui/src/features/kiosk/KioskScreen.tsx` is ` M` at +40/−9 with
`sessionIsCurrent()` checked at `:226`, `:247`, `:251` and `:300`/`:320` — the recorded shape —
and the registered Red (`0bb02d48f`) is green against it. Round 2 therefore becomes: confirm
that repair (the `ui` gates plus the full suite) and commit it as the `fix(ui):` §11 item 3
asks for; the detector is already in the tree. After it, the open queue is BR-S1 (P0 — the
ungated backup pair), WEB-COOKIEAUTH-01's live probe, TG-1's tautological gate self-test, then
SC-2/SC-3 and HAL-MOJIBAKE-01.

| Area | Harvest | Triage | Result |
|---|---|---|---|
| 1 — sync + offline queue | done (register SYNC rows, journal SYNC-11 entry, area-1 charter's hunt invariants) | done | SYNC-12 confirmed + fixed + closed (`a839a24b9`); ARCH-01 re-tested and re-confirmed OPEN (ADR-69 §6 is post-freeze work, not a round's fix); the area-1 charter's other invariants probed clean |
| 2 — cloud & backend write path | done | done | register seed at `audit-open-findings.md:190` **settled** — `crates/kasirmu-api/src/pg/sales.rs:111,191` populate `tenant_id` on both the header and per-line inserts; ARCH-01 is this area's live finding too |
| 3 — bridge command surface | done (BR-* section, both shells' registries) | done | **BR-S1 re-confirmed OPEN (P0)** — the ungated backup pair (`crates/kasirmu-bridge/src/data.rs:76` `get_backup_status`, `:119` `create_backup`) serves with no session, logging `backup_ungated_no_session`; the scoped twins (`:860`, `:875`) gate, which is what makes it live. Area 3 then produced **UPD-01, found + fixed + closed (`8a5f5c822`)** — the tablet updater installed with no recovery point when its pre-update `VACUUM INTO` failed — and **UPDR-01 documented (OPEN, owner-design)** — the updater's pre-update safety backup is never reachable and wiring it naively would restore the pre-update backup over post-update data; the false "wired by the updater lane" comment was corrected in `67348e96a` |
| 4 — UI front-end | done (LOY-05 class as seed, kiosk/idle surface grepped) | done | **KIOSK-IDLE-01 confirmed (P1), Red-proved, repair queued** — `KioskScreen.processOrder()` survives the idle timeout mid-await; two unverified module-side candidates killed at harvest |
| 5 — money & reporting SQL | done (`scripts/check-query-plans.py` exit 0 clean; money canon re-read) | done | near-miss — no new money defect; COR-25R residue stands, one display-only site remains (`crates/kasirmu-core/src/db/sales_crud.rs`) |
| 6 — the remaining modules | done (register + journal follow-ups only — a later round should give it a code-graph pass) | done | near-miss with recorded reasons — the harvested module rows were verified against the code and found to be about different functions; none queued |
| 7 — platform & HAL | done (register HAL section + the `kasirmu-hal` tree) | done | **HAL-MOJIBAKE-01 re-confirmed OPEN (P2)** at `crates/kasirmu-hal/src/transport/bt_android.rs:1,:6`; the suspected sync-transport panic **re-graded** — the real failure mode there is silent no-auth, not a panic |
| 8 — tooling & gates | done (GI-1…GI-6 census + hook/CI surfaces) | done | **TG-1 confirmed (P2)** — the UI-typecheck gate self-test is a tautology (`scripts/test-typecheck-gate.sh:26-31`) — **CLOSED in round 3, `d9612aecd`**, whose repair also closed TG-4; **TG-2/TG-3 re-confirmed OPEN** (GI-5 item 2 and GI-3) |
| 9 — crypto, licence, website | done (register + `website/worker.ts` + its suite) | done | **WEB-COOKIEAUTH-01, P1, confirmed-so-far** — seven `/__oz` guards gate on cookie presence only; the vulnerability half needs a live probe round before it is asserted |
| 10 — supporting crates | done (one code-graph pass per crate) | done | **SC-1 confirmed (P1)** — `seed_retail`'s 9 SQLite writes carry no transaction (**closed the same day by a concurrent lane**, `7332cd220`, whose repair also uncovered SC-4 in the same file: `debit`/`split` written into a CHECK-constrained `payments.method`); **SC-2 / SC-3 confirmed (P2), still open** — `#![allow(missing_docs)]` in `kasirmu-cli/src/cli.rs:7`, and `kasirmu-lan`/`kasirmu-local-api` over §6.2's line ceiling |

| Area | Harvest | Triage | Result |
|---|---|---|---|
| 1 — sync + offline queue | done (register SYNc rows, journal SYNC-11 entry, area-1 charter's hunt invariants) | done | SYNC-12 confirmed + fixed + closed (`a839a24b9`); ARCH-01 re-tested and re-confirmed OPEN (the ADR-69 §6 work is post-freeze, not a round's fix); the area-1 charter's other invariants probed as clean |
| 2 — Cloud & backend write path | done (`audit-open-findings.md:190` flagged follow-up read first, then the cutover's GRANT set compared against the generator's curated `RLS_TABLES`; the money path traced from the router merge to the insert) | done | RLS-01 confirmed + fixed + closed (`083814bc5`): the cutover granted `oz_app` DML on 23 of the 29 protected tables; six had none — `sale_idempotency`, `locations`, `edc_terminals`, `receipt_number_counters`, `entity_index_cursors`, `entity_index_tombstones`. New step 2f grants them; a new non-PG `include_str!` test pins the coverage against the generator so the drift cannot recur silently. Near-misses: the deferred FORCE decision for the same tables is a *documented* owner-bypass state in `rls-cutover-force-remaining.sql` and was deliberately left alone; the cutover's own prose-count test (`db_tests.rs:34`) only grades the rollback array, not grant coverage. (Superseded for area 2's outcome by the sweep table above, which also settles the `sale_lines.tenant_id` seed.) |
| 3-10 | harvested and triaged this day — see the superseding table above | — | see above |

**Near-misses recorded from area 1 (each with its reason), so they are not re-hunted:**
- The tablet shell's own copy of the sync-plan read was not swept — it lives outside
  `ui/src/features/offline/` and was not in this pass's paths. Recorded in the journal as a
  follow-up, not as clean.
- ARCH-01 is OPEN and was NOT closed by this pass: the cloud drain is decided (ADR-69) but
  §6 of the ADR is post-freeze work, which a bug-hunt round must not pre-empt.
- Within a single session, the two plan reads can still land out of order; harmless while the
  server changes a plan only through billing, and deliberately out of scope for the smallest
  fix. Recorded in the journal's **Remaining risks / follow-ups:** block.

**Near-misses recorded from area 2 (each with its reason), so they are not re-hunted:**
- The seven tables `scripts/rls-cutover-force-remaining.sql` FORCEs are the same population the
  grant gap came from, but FORCE is an owner-bypass decision and is *documented as deferred* there.
  A deferred FORCE is a known state; a missing GRANT was the accident. Not "fixed" by making them
  non-owner-bypassable — that is a separate change with its own rationale.
- `rls_cutover_prose_counts_match_its_own_arrays` (`apps/cloud-server/src/db_tests.rs:34`)
  grades only the rollback prose count against step 3's FORCE array, and
  `db_rls_tests` pins `RLS_TABLES = 29` against the generator. Neither compares grants to tables,
  which is exactly why RLS-01 could sit silently behind two healthy checkers. The new test closes
  that seam rather than either existing one changing.
- The cloud-server pg suite's shared-container deadlock flake under parallel test threads (noted
  `audit-open-findings.md:191`) was not reproduced this pass — no cluster was available, so every
  `pg_*` suite was ignored. It stays filed, unexamined.

**Near-misses recorded from area 3 (each with its reason), so they are not re-hunted:**
- The recovery/restore subsystem was read whole (the bridge writer
  `crates/kasirmu-bridge/src/data/restore.rs`, the desktop boot consumer
  `apps/desktop-tauri/src/recovery.rs` and its ten tests) and is sound: the reader re-validates
  under its `create_new` boot lock instead of trusting the writer's stored verdict, a refusal
  leaves the request on disk, and the lock is released on every normal path.
- `validate_contained_path` (`crates/kasirmu-bridge/src/data/helpers.rs:40`) rejects only `..`
  segments and does NOT confine to the app-data dir — but the desktop reader matches the same
  rule, so writer and reader agree and the containment claim is anti-traversal on both halves.
  Not a defect, and not the H-3 containment rule the BR-S2 repair closed.
- UPDR-01's wiring was NOT attempted: completing it needs a success discriminator (record that
  the new build booted, then drop the request) because the boot consumer runs before any store
  opens and cannot know whether the update it preceded succeeded — an owner decision, recorded
  in `JOURNAL-part-8.md` and the register rather than hacked in.
- The tablet's `create_backup_to` and the desktop-only unscoped pair stay in place: the first is
  tablet-allowlisted at `scripts/verify-scoped-coverage.sh`, and the second is BR-S1, which
  ADR #49 forbids repairing inside an extraction.

### Round 1 charter — full-repo sweep by area (repointed 2026-12-10, not yet run)

**Charter.** Every area of the repository earns one honest harvest pass against the
cheapest evidence first, and every suspect that survives dedupe either fails a test or
is written down as a near-miss with its reason — no area closes on its own testimony,
and no area is skipped because it looks quiet.

**Why this shape.** The operator chose breadth over depth for the first executed round.
The single-surface charters written earlier the same day are kept, not discarded: the
sync charter becomes this sweep's area-1 input and the money charter stays the queued
round 2, so the sweep inherits their verified seeds and invariants instead of
re-deriving them.

**Area order — evidence-weighted, roster verified 2026-12-10 against the tree:**

| # | Area | Paths | First evidence source |
|---|---|---|---|
| 1 | Sync + offline queue | `platform/sync/`, `apps/cloud-server/src/sync_store/`, `apps/mobile-tauri/src/commands/offline.rs`, `crates/kasirmu-bridge/src/offline.rs` | the area-1 charter below — ARCH-01 (`audit-open-findings.md:43`) |
| 2 | Cloud & backend write path | `apps/cloud-server/`, `apps/unified/`, `crates/kasirmu-api/`, `crates/kasirmu-local-api/` | `audit-open-findings.md:190` — `sale_lines.tenant_id` unpopulated by the REST insert; `scripts/db/rls-cutover.sql` grants |
| 3 | Bridge command surface | `crates/kasirmu-bridge/`, `apps/desktop-tauri/src/commands/`, `apps/mobile-tauri/src/commands/` | the BR-* entries (`audit-open-findings.md:212`); the unregistered-command defect (`JOURNAL-part-8.md:1342`) |
| 4 | UI front-end | `ui/src/` | the LOY-05 silent-empty class (`audit-open-findings.md:29`); the i18n census (`audit-open-findings.md:200`) |
| 5 | Money & reporting SQL | `crates/kasirmu-core/`, `crates/kasirmu-reporting/`, `crates/kasirmu-payment/`, `modules/sales/`, `modules/terminal/`, `modules/currency/` | the round-2 money invariants (below) |
| 6 | The remaining modules | `modules/*/` (everything area 5 does not take) | per-module journal follow-ups |
| 7 | Platform & HAL | `platform/core/`, `platform/kernel/`, `platform/startup/`, `platform/instance-guard/`, `crates/kasirmu-hal/` | the mock-parity requirement (AGENTS.md §6.4) |
| 8 | Tooling & gates | `scripts/` | the hunter inventory (§8) — the detectors are huntable too |
| 9 | Crypto, licence, website | `crates/kasirmu-crypto/`, `apps/license-server/`, `website/` | the fail-closed PEM path (AGENTS.md §4) |
| 10 | Supporting crates | `crates/kasirmu-cli/`, `crates/kasirmu-lan/`, `crates/kasirmu-logging/`, `crates/kasirmu-lua/`, `crates/kasirmu-media/`, `crates/kasirmu-notification/`, `crates/kasirmu-plugin/`, `crates/kasirmu-security/`, `crates/kasirmu-test-support/`, `qris-core/` | the register carries no open entry for these — one graph pass each |

**Per-area budget and stopping rule.** One area = one harvest pass (agentmemory →
that area's register section → its journal follow-ups → the code graph) plus one
triage. A suspect continues only if it earns a Red; everything else is a recorded
near-miss. The sweep ends when all ten areas complete harvest + triage, or when the
ledger holds 8 confirmed-or-near-miss rows, whichever comes first — past that the round
stops and re-plans (AGENTS.md §1) instead of grinding. **A clean sweep does not earn
§11 item 3 on its own:** record the clean areas in the journal and say so, the way an
archive says ARCHIVED, NOT EARNED.

**Recording.** One journal entry for the whole sweep carrying a per-area table, register
entries per confirmed finding exactly as §7 requires, and one `memory_save` per
confirmed pattern (not per test run).

### Sweep input — area 1 charter: sync + offline queue (written for round 1, kept for the sweep)

**Charter.** When a terminal pushes offline-queue items, every item reaches the cloud
exactly once, in an order the cloud can replay, and the terminal's own status never
claims otherwise; when the cloud drains those items into `sales` / `sale_lines` /
`refunds`, it does so inside the push transaction, idempotently on the terminal's sale
id — the ADR-69 contract (`docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md`).

**Why this surface.** It holds the one live architectural finding whose decision is
already taken (ARCH-01), its last defect class — sync outcomes written to the database
they were not read from — was found and fixed in this tree (`78276320f`), and its
operator-facing screen is a live route (`offline-queue`, `audit-open-findings.md:1989`).

**Seed queue (verified 2026-12-10):**

- `audit-open-findings.md:43` — **ARCH-01, OPEN**: terminals push offline_queue items to
  `/api/sync/push`, but the cloud stores them store-and-forward with **no runtime
  drain** into `sales` / `sale_lines` / `refunds`, so terminal sales never reach cloud
  email reports. ADR-69 decides the shape — the cloud owns the drain, inside the push
  transaction, idempotent on the terminal's sale id via `sale_idempotency`, one
  materializer shared with `POST /api/v1/sales` — and §6 of the ADR is the
  (post-freeze) work. The finding stays open.
- `audit-open-findings.md:190` — flagged follow-ups: `sale_lines` carries `tenant_id`
  but the REST insert does not populate it (RLS stays off there — write-path work), and
  `scripts/db/rls-cutover.sql` role grants may lag the curated RLS list.
- `audit-open-findings.md:135` — the queue-ordering invariant: `offline_queue` orders
  `created_at ASC, id ASC` and is safe **only because both ids are UUID v7**. Probe the
  invariant (a non-v7 queue id re-opens recency risk), not a defect.

**Hunt invariants — each is a past finding class, not a hypothesis:**

| Class | Proven by | What to probe |
|---|---|---|
| Sync outcomes hit the database they were read from | the tablet manual-sync retry read the store queue and wrote outcomes to `state.db` — CLOSED `78276320f` (`audit-open-findings.md:2025`) | every outcome write re-resolves the store scope (`apps/mobile-tauri/src/commands/offline.rs`, `crates/kasirmu-bridge/src/offline.rs`) |
| A failed push records `Failed`, never `Synced` | `retry_offline_sync_scoped_records_a_push_failure_without_marking_synced` (`audit-open-findings.md:2038`) | any status write not sourced from a real server outcome |
| Critical items drain before an earlier low-priority one | `retry_offline_sync_scoped_pushes_critical_before_an_earlier_low_item` (`audit-open-findings.md:2034`) | queue ordering across priorities |
| Every IPC command the screen calls is registered in both shells | the offline-queue screen logged *"Command offline_queue_status_summary_scoped not found"* twice per visit (`JOURNAL-part-8.md:1342`) | an ambient read the shell does not register (§8's `verify-scoped-reads.py`) |
| A queue status read never renders silent-empty | LOY-05's class (`audit-open-findings.md:29`) | a failed load presented as "0 pending" |

**Sync vocabulary (cite these, do not re-derive):** the queue model is
`platform/sync/src/queue.rs` (`OfflineQueueItem` gained `origin_terminal_id`,
`JOURNAL-part-8.md:62`); the cloud side is `apps/cloud-server/src/sync_store/*`
(`JOURNAL-part-8.md:899`); the shells are `crates/kasirmu-bridge/src/offline.rs` and
`apps/mobile-tauri/src/commands/offline.rs`, with the tablet's RED-proven suite
`apps/mobile-tauri/src/commands/offline_tests.rs` (pinned by the two tests above,
`audit-open-findings.md:2034`); the drain decision is ADR-69
(`docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md`).

### Round 2 (queued) — money / settlement (written 2026-12-09, repointed 2026-12-10)

**Charter.** When a sale settles in any currency, the amount that moves — the tender
snapshot, the base-currency settlement, and the rate that converted them — must be
exact, and the rate must be the one effective at payment time.

**Seed queue (open register items, verified 2026-12-09):**

- `audit-open-findings.md:57` — **CUR-09 / CUR-11** remain open (locale/theme gaps;
  bounded-rate API + e2e coverage).
- `audit-open-findings.md:58` — currency **exponent-aware settlement rounding**, and a
  **lossless string/decimal IPC representation** for values beyond JavaScript's safe
  integer range.
- `audit-open-findings.md:50` — the sector status itself still requires settlement
  follow-up.

**Hunt invariants — each is a past finding class, not a hypothesis:**

| Class | Proven by | What to probe |
|---|---|---|
| Money writes are idempotent | LOY-02 (`audit-open-findings.md:24`, unique earn/redeem index at `crates/kasirmu-core/src/db/loyalty_tests.rs:556`) | every money-moving projection has a replay guard |
| Money writes join the caller's transaction | LOY-06 (`audit-open-findings.md:25`) | a money write outside its state transition can strand |
| Reversals cap at the not-yet-reversed remainder, in-tx | LOY-03 (`audit-open-findings.md:27`) | cumulative refunds clawing back past the award |
| The rate is the one effective at payment time | CUR-02/CUR-04 (`audit-open-findings.md:53-54`) | `list_exchange_rates` ordering; no-session fallback |
| A money-configuration guard refuses | `JOURNAL-part-8.md:449` | a guard that must refuse, proven by a Red test |
| Rate ladders are money-shaped | `JOURNAL-part-8.md:403` | a wrong tier rate misprices every line |
| Load failure never renders as empty | LOY-05 (`audit-open-findings.md:29`) | a failed money read presented as "0" or stale |
| Quota gates fail closed on a DB fault | BR-C7 (`audit-open-findings.md:387-392`) | a faulted counter read as zero usage |

**Money vocabulary (cite these, do not re-derive):** `Money` is `i64` minor units and
lives canonically at `foundation/src/money.rs`; `crates/kasirmu-core/src/money.rs` is a
six-line re-export shim (see `.agents/skills/skill-drift-guard/SKILL.md:166-170`). Never
float; SQLite writes only inside a rusqlite transaction (AGENTS.md §3).

### Round 2 (executed 2026-12-10) — BR-S1 repair round, turned into a re-grade plus a class repair

**Charter.** Repair the highest-priority finding round 1 left open — BR-S1, the ungated
backup pair — or prove it does not need repairing. Both halves of the round-1 row ("needs a
session-required twin", "needs a shell migration") are already in the tree; the row was
written from the backup pair's line ranges and never saw the third ungated entry point
(`export_data_without_session`, `data.rs:303`), which is where the round's real defect lived.

**Suspect → confirmed → fixed (§11 item 4):**

| Suspect | Evidence | Verdict | Fix |
|---|---|---|---|
| BR-S1 — the backup pair serves with no session (P0 as queued) | the pair serves ungated and warns (`data.rs:65-84`, `:115-127`); the scoped twins gate at `:855`, `:870`; `useBackupStatus.ts:52-67` deliberately prefers the scoped call and falls back for offline installs; the fallback is reasoned in comments | **re-graded, stays OPEN** — a documented ADR-backed affordance, not a missing gate; the repair as written would break the offline path the comment protects | none this round — the owner decides whether an offline install may back up without a token |
| the export twin's event names the permission it skipped | RED at `data_tests.rs:160`: `left: Some("data:export") / right: Some("settings:edit")`, because `export_data` checks `SETTINGS_EDIT` (`data.rs:277-279`) while the twin's event recorded `DATA_EXPORT` | **confirmed (BR-S11, P2 — renumbered: the register's BR-S2 was already taken by a CLOSED row)** | `data.rs:310` renamed to `permissions::SETTINGS_EDIT`, reason recorded in the doc comment so it is not "restored" by symmetry |
| loudness of the rest of the ungated surface is untested | the `Capture` subscriber covered `get_backup_status` only — nothing failed if `create_backup` or the export twin went silent or carried payload | **confirmed (BR-S11, same row)** | three tests: the write arm's exactly-one-event, the export twin's shape+permission, and zero export events on the gated path after a one-event warm-up through the same capture (the twins share a body; the warning must never move into it) — `assert_event_shape` generalised rather than duplicated |

**Test counts.** `cargo test -p kasirmu-bridge --lib data_tests::` RED: 57 passed / 1 failed
(export twin's permission assertion). Green after the one-field fix: 58 passed / 0 failed /
0 ignored, 1533 filtered out (50.34 s). `rustfmt --check --edition 2024` clean on both
changed files; `bash scripts/wtree-guard.sh check` → nothing claimed. Ledgers: register
(`BR-S2` struck through with `98ae1cf0f`), journal (round-2 entry), agentmemory (one
pattern: the ungated twin's event must name the permission its gated twin checks, plus the
per-ungated-entry-point detector rule).

**Remaining risks / follow-ups:** `UpdateBanner.tsx:184` is the one unconditional ungated
`create_backup` caller and fires before any session exists — a UX/order question, not a gate
one. The inherited queue below BR-S1 is untouched: WEB-COOKIEAUTH-01's live probe, TG-1's
tautological gate self-test, SC-2/SC-3, HAL-MOJIBAKE-01.

### Round 3 (executed 2026-12-10) — TG-1: the gate self-test that learned to pass over its own subject

**Charter.** Repair TG-1, the tautology at the head of round 1's queue: a gate's own
self-test that cannot find its subject and reports green over the gap. A detector repair has
two halves, and the second is the one round 3 was written for — the repaired detector must
itself be provable on the machine that runs it. So the charter also covered whatever the
repair has to delegate to.

**Suspect → confirmed → fixed (§11 item 4):**

| Suspect | Evidence | Verdict | Fix |
|---|---|---|---|
| TG-1 — the typecheck gate self-test asserts nothing | harvest: `bash scripts/test-typecheck-gate.sh` → `TYPECHECK GATE: PASS (relocated to pre-push)`, exit 0, zero assertions; the step it greps (`^STAGED_TS=` in `.githooks/pre-commit`) no longer exists; the live gate is `.githooks/pre-push:115` route → `scripts/run-pre-push.py:476` `ui typecheck` entry → `dev-ci.yml:716` backstop | **confirmed, GI-4 pointed at a detector** | rewritten to anchor on all three locations, with relocation as a FATAL that names the owner; the verdict half runs the planner's `--self-test` instead of restating it; the scope half drives the hook's live route block verbatim |
| two of the retained assertions were a second tautology | repo-wide grep: `KASIRMU_SKIP_TYPECHECK` has no reader anywhere (script itself, `scripts/gates.json`, a rebrand plan doc) | **confirmed** | dropped, with the reason recorded in the file so it is not re-added by symmetry with the old cases |
| the label anchor could pass over production | `"ui typecheck"` occurs five times in the orchestrator: production (`:476`), `self_test()`'s own fixture (`:278`), and two summary fixtures | **confirmed (caught by its own mutation)** | the anchor pins the production tuple's `npm`-variable form, which only the real builder uses |
| TG-4 — the delegated detector was red on the dev host | `python3.12 scripts/run-pre-push.py --self-test` → 1 FAILURE (exit 1): the Windows-path assertion judged by POSIX semantics (`PurePosixPath("C:/…").is_absolute()` is `False` on macOS/Linux), and an unset `LOCALAPPDATA` contributed a RELATIVE candidate (`Programs/Git/bin/bash.exe`). Nothing in CI ran it, so it read as green it had never been | **confirmed (new finding, TG-4)** | the candidate is built only when the variable is set and non-empty; the assertion is judged with `PureWindowsPath`, plus two added cases |

**Test counts.** RED at harvest: the gate self-test exits 0 asserting nothing. TG-4 RED:
the planner self-test exits 1 with 1 failure. GREEN: the gate self-test → 35 planner checks
+ 7 route cases, all ok, exit 0, `TYPECHECK GATE: PASS`; the planner standalone →
`self-test: OK — a check this script could not run can no longer pass unseen` (35 ok / 0
fail). **Detector proved:** with the production task label renamed and the hook's route
predicate broken together, the gate exits 1 with both FATAL lines; both files were then
restored (hash-verified) and the gate exits 0 again — a green that fails on mutation is
the only green this procedure counts. One detour recorded rather than dropped: the first
mutation silently no-op'd because its target string appeared five times, found only because
the mutation asserted it had landed. `scripts/gates.json` re-parsed after its note rewrite
(152 gates).

**Remaining risks / follow-ups:** (1) `self_test()` keeps a fixture copy of the task list
beside the production one — the decision logic is shared through `plan_area_tasks`, but the
labels are duplicated strings, so a task added to production and not to the fixture would
leave the self-test green while covering a list that no longer exists. (2) The route cases
are driven with `grep` over a fixture file list, so they cannot see the hook's own `CONFIG
SIGPIPE` class of failure; that class lives in the planner, which is now run directly.
(3) The inherited queue is otherwise untouched: SC-2/SC-3, HAL-MOJIBAKE-01, and BR-S1's
owner decision; WEB-COOKIEAUTH-01's live probe ran in its own round and closed.

### Round 4 (executed 2026-12-10) — HAL-MOJIBAKE-01: the row that named two lines and hid three shapes

**Harvest.** The round-1 row read "still open, current path `crates/kasirmu-hal/src/transport/bt_android.rs:1` and `:6`: UTF-8 em dash / arrow decoded as Latin-1 then re-encoded". Measuring the tree instead of trusting the row found three corruption shapes: the em dash (`U+2014`), the arrow (`U+2192`, through byte `86`) and the box-drawing section rule (`U+2500`, through bytes `94` and `80`) — 6 em dashes + 2 arrows in the HAL file, 34 em dashes + 2 arrows + 421 box-drawing runs in `platform/core/src/settings/tests.rs`, plus two doc literals that had quoted the mangled glyphs. **The second instance of BR-S11's lesson: a census written from a row's line numbers under-reported by an order of magnitude.** <!-- dead-ref: ok: the round-1 row is quoted verbatim; bt_android.rs was repaired in that same round -->

**Triage.** Repair the class, not the instance: a source-hygiene detector per affected crate plus byte-exact repairs, so the next mangled file is a red test rather than a comment someone notices.

**Red.** `cargo test -p kasirmu-hal --lib mojibake_tests` named the HAL file (6 em dash / 2 arrow); `cargo test -p platform-core --lib mojibake_tests` named `settings/tests.rs` (34 / 2). The first detector draft had a two-row signature table; the file had three shapes, so the table was replaced by a rule — a run of two or more CP1252-renderable characters whose bytes spell valid UTF-8 is double-encoded text by construction — and the third shape surfaced as 28 more runs. A single mangled character is deliberately not flagged, which is why the first mutation attempt (one injected em dash) passed: **the proof that works is a two-character run.**

**Green.** Both detectors `1 passed`; mutation proof in both crates (inject a mangled pair → RED naming the recovery → restore → GREEN); `cargo test -p kasirmu-hal --lib` 436 passed / 0 failed; `cargo test -p platform-core --lib` 482 passed / 0 failed; repo-wide scan for remaining runs now returns 0. Pre-commit step 8 rejected the first commit (a missing semicolon and a trailing blank line in the new files) and did not reformat — run `rustfmt --edition 2024` yourself before re-committing.

**Remaining risks / follow-ups:** (1) the detector is per-crate, so `scripts/`, `ui/`, `docs/` and `website/` have no equivalent guard — a repo-wide `--self-test` script is the right shape but needs `scripts/check.sh` + `dev-ci.yml` wiring, a separate lane (the GI-5 local-only trap). (2) Nothing diagnoses the tool that wrote these files through a non-UTF-8 pipe. (3) One assertion per crate carries the check; the register holds the counts so a later reader can re-measure.

### Round 5 (executed 2026-12-10) — BR-C12: the tablet backup twin re-introduced the guard scope BR-C4 removed

**Harvest.** Area 3 continued (bridge command surface). The export/import path in
`crates/kasirmu-bridge/src/data.rs` was read whole and cleared: `import_preview` (`:507`) and
`import_data` (`:536`) both gate SETTINGS_EDIT and validate the input path; the quota gates
(`gate_import_product_batch`, `gate_import_user_batch`) run before the ONE `unchecked_transaction`;
categories are written (`:611`) before the products that reference them (`:636`) for the real FK;
sales go through `store.create_sale_in_tx`. A scripted gate sweep over all 377
`pub (async )?fn *_scoped` bodies in the crate left 8 candidates after the full vocabulary
(`permissions::`, `require_session_permission`, `require_inventory_permission`,
`require_inventory_count_permission`, `require_loyalty_permission`, `require_tax_permission`,
`require_customer_permission`, `require_category_permission`, `require_avatar_write`,
`require_permission_for_session`, `enforce_pos_writable`) — every one a documented design decision
by doc comment (`crates/kasirmu-bridge/src/shifts.rs:343`, `currency.rs:72`, `settings.rs:429`/`:725`,
`avatars.rs:84`/`:128`/`:161`) or a false positive (`insert_topology_revision_scoped`,
`crates/kasirmu-bridge/src/topology/revisions.rs:837`, is a `pub fn` taking a caller's
`&Transaction`). BR-S1 (`create_backup` ungated) is by design and emits the
`backup_ungated_no_session` warning naming DATA_EXPORT.

**Triage.** `create_backup_to` — the tablet's ONLY backup door — held the global connection guard
across its whole disk-space preflight. The desktop twin `create_backup_direct` (`:135`) carries the
BR-C4 comment (`:152`) recording why that shape was removed there: a `statfs` can block on a slow
or network volume, and the guard is one mutex every other command waits on. The tablet twin
re-introduced the removed shape into the shell whose recovery window is unbounded.

**Red.** `create_backup_to_scopes_the_global_guard_to_the_snapshot_alone`
(`crates/kasirmu-bridge/src/data_tests.rs:2194`) — a brace-depth, whitespace-stripped source scan
with FLOOR assertions on the guard acquisition and `store.backup(`, asserting the snapshot's guard
scope contains no `get_disk_space(`, `std::fs::metadata(`, `std::fs::remove_file(` or
`std::fs::rename(`. Red, verbatim: *"BR-C4: get_disk_space( runs inside the global connection
guard's scan scope in create_backup_to, so a slow or network filesystem stalls every other command
while this one is only asking for disk space; move it outside the guard"*.

**Green.** The PRAGMA size reads run in a dropped block, the preflight runs guard-free, and a small
block scopes the guard to `store.backup` alone with the size stat last.
`cargo test -p kasirmu-bridge --lib` → **1593 passed / 0 failed / 1 ignored** (860.40s);
`create_backup_to_scopes` → 1 passed / 0 failed. `rustfmt --edition 2024 --check` clean on both
paths. Committed `f19cf8637` `fix(bridge): release the global guard before the tablet backup's disk-space probe (BR-C12)`
(2 files). Register entry BR-C12 in `audit-open-findings.md`; journal entry in `JOURNAL-part-9.md`.

**Remaining risks / follow-ups:** the pin scans this command's body, so a future refactor that moves
the probe behind a helper called inside the guard is not caught; the same shape has no equivalent
detector in the desktop twin or the `platform/instance-guard` producers. The sweep's area-3 harvest
is otherwise a recorded clean pass (the 8 gate candidates are documented, not defects) — per the
charter's stopping rule, a clean pass does not earn `done-` on its own.

### Round 6 (executed 2026-12-10) — money/settlement charter, depth pass: NO DEFECT EARNED

**Harvest.** The round-2 charter *Money / settlement* (still queued at this file's §10) was run as a depth pass, because
area 5 had already been harvested as a near-miss: the value here is the charter's hunt-invariant table, not a re-run.
Sources in §4 order: agentmemory (`memory_recall`, 12 hits — the money charter `mem_mxgd3ael_434b02e0ebe4` plus closed rows
LIC-03, RLS-01, TAX-01, KDS-01, REP-03R), then whole-file reads of the money path.

**Cleared, well-built (reasons recorded, not just verdicts):**

- `crates/kasirmu-core/src/db/loyalty.rs` — `earn_points_with_conn` (`:624`) carries the replay guard (`fetch_earn_txn`
  BEFORE the award), migration 128's unique projection index as the concurrency guard, a constraint-violation fallback
  that returns the winning row, and a tier fallback that refuses a default rate on a DB fault. `redeem_points` (`:385`)
  checks idempotency before the balance check, uses an atomic conditional UPDATE with a `>=` guard, mirrors
  `customers.loyalty_points` inside the same tx. `reverse_loyalty_on_refund` (`:789`) caps at the not-yet-reversed
  remainder, uses a deterministic key, and does i128 round-half-up arithmetic — no float on money.
- `crates/kasirmu-core/src/db/gift_cards.rs` — `redeem_gift_card` has the idempotency lookup with the correct
  `QueryReturnedNoRows`-only absence rule and an atomic conditional UPDATE with `>=`; `top_up_gift_card` the same plus
  an overflow guard.
- `crates/kasirmu-core/src/db/quota_gate.rs` — `resolve_tier_fail_closed` fails CLOSED to Free; `quota_count` REFUSES
  `KdsScreens`/`TopologyNodes` rather than reading a 0 that would silently allow; `ensure_quota_allows` propagates count
  errors and calls `persist_over_quota_markers()?` before arming; `take_armed_quota` treats a poisoned lock as disarmed.
- `crates/kasirmu-core/src/db/refunds.rs` read whole (781 lines) — BOTH cumulative bounds (money per COR-25, quantity per
  the per-line qty guard) run INSIDE one `TransactionBehavior::Immediate` tx and fail CLOSED on a failed read; the
  per-line money ceiling is i128-exact with a one-minor-unit tolerance for the UI's own rounding; the claimed-sku
  identity check closes the mint at the default-location credit arm; the outbox seat is written inside the refund tx.
  This file is the strongest-built surface in the harvest and is recorded as the round's clean-pass anchor.

**Two suspects, BOTH triaged as BY DESIGN — recorded so the next round does not re-derive them:**

1. *The cloud REST branch `POST /api/v1/products` enforces no product quota.* True as stated:
   `crates/kasirmu-api/src/routes/products.rs:306-322` returns into the PG branch before the cap check at `:346`, and the
   api crate has no quota identifier in production code outside that one check. It is NOT a gap. ADR-57 §2.4
   (`docs/decisions/2026-09-21-adr57-client-tamper-resistance.md:277-282`) states *"Quota enforcement is local — 6 bridge
   call sites invoke the core quota gates"* and §2.4's response policy (`:315-318`) is deliberately *detect, never
   auto-terminate*. The cloud's only quota role is `apps/cloud-server/src/quota_detector.rs`, whose C36 pin
   (`:400-434`) measures that PG product writes arrive via `crates/kasirmu-api/src/pg/products.rs:664` deliberately.
   The device-side cap is enforced by `enforce_product_quota` (`crates/kasirmu-core/src/db/products_crud.rs:241-252`, `:409`)
   and the published table at `docs/guides/user/subscription-tiers.md:215` names exactly that site. Removing the local
   gate to match the cloud would invert the design.
2. *`products_stock_query.rs:381` (`create_product_if_absent_in_tx`) inserts products with no quota check.* Also by
   design: it is the replay-tolerant sync/import path (`ON CONFLICT (tenant_id, sku) DO NOTHING`, `:385`), whose
   idempotency IS its guard — the interactive create path (`create_product_with_attributes`) arms and consumes the
   tier in-tx. The other production `INSERT INTO products` sites (`sync_pull.rs:312`, `provisioning.rs:697`,
   `kasirpkg.rs:448`, the two `starter_catalog.rs` seeds, `platform/sync/src/lib.rs:562`) are the same class.

**Round result: clean pass, no Red/Green, no commit.** Per §3's stopping rule a clean pass earns nothing on its own, and
inventing a defect to justify a round is precisely the failure mode §9 forbids. The one residual observation worth a line:
the published OpenAPI for `POST /api/v1/products` (`crates/kasirmu-api/src/spec/paths.rs:82-93`) documents 400/401/403/409/500
but not the 402 the local branch can return — and it CANNOT document 402 globally, because the same served document backs
both branches and only one of them emits it. That is a consequence of design decision 1 above, not a separate defect.

### Round 7 (executed 2026-12-10) — WEB-COOKIEAUTH-01 follow-up (d): the marketing session cookie was scoped to the whole zone

**Harvest.** The register's follow-up (d) on WEB-COOKIEAUTH-01 asks for what the round that closed it did not audit: "the same presence-only pattern was NOT audited in other Workers or the license server's own admin routes". The charter this round ran to: *every privileged route in a Worker or in the license server must VERIFY a credential, never merely observe one.* Harvested in §4 order — agentmemory recall, the register's follow-up list, then whole-file reads of the two surfaces.

**Census (measured, not remembered):**

- **Workers: exactly one in the repository** — `website/wrangler.toml` (a glob over `**/wrangler.{json,jsonc,toml,md}` returns only it), entry `website/worker.ts`. So "other Workers" does not exist, and the follow-up reduces to this one file plus the license server.
- **Worker route space: nine path constants, no hidden routes** — `RUNTIME_CONFIG_PATH`, `SESSION_PATH`, `LOGOUT_PATH`, `NF_LOGS_PATH`, `CF_DEPLOYS_PATH`, `NF_STATUS_PATH`, `UPTIME_PATH`, `WORKER_LOGS_PATH`, `TRAFFIC_PATH`. The six that spend a Worker secret sit inside `PRIVILEGED_OZ_PATHS` and reach `sessionIsAccepted`, fail-closed.
- **License-server admin surface: all ~30 `/api/v1/admin/*` routes gated**, each through one of three validating spellings — `adminKeyOK` (apps/license-server/admin_dashboard.go:46-57, `subtle.ConstantTimeCompare` against `OZ_ADMIN_KEY`), `adminAuth` (:64-98) or `authenticateAdmin` (apps/license-server/addon_admin.go:262-283). No presence-only gate remains in apps/license-server.
- **Census near-miss, recorded as the method lesson:** a first pass reported six "UN GATED" routes (enterprise-codes GET+POST, license-addons GET+POST+DELETE, feature-grants POST) purely because the needle list omitted the `authenticateAdmin` spelling. Enumerate the gate *spellings*, not just one name.

**The defect earned (RED first, then GREEN):** WEB-COOKIESCOPE-01. The marketing host's one-time-code exchange minted its session cookie **parent-domain scoped** — `website/worker.ts:970` passed `hostname` (which is `kasir.mu` there) into `setCookieHeader`, and that helper (:273-275) unconditionally stamped `Domain=<arg>`. An apex `Domain=kasir.mu` cookie is sent to admin.kasir.mu too, so a customer's account-portal token arrived in the admin host's jar, where the admin gate (`if (!sessionCookie)`, :864) tests presence. RED verbatim: `expected 'kasirmu_session=exchanged.cookie.toke…' not to contain 'Domain='`, received `kasirmu_session=exchanged.cookie.token; Domain=kasir.mu; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=2592000`. GREEN: `setCookieHeader`'s `domain` parameter is optional and a missing one emits a host-only cookie; the marketing logout emits two clears (the host-only scope now written, plus the legacy apex scope every pre-fix deployment wrote) so a 30-day legacy cookie cannot keep reaching admin.kasir.mu after a sign-out; the admin mint keeps `Domain=admin.kasir.mu`.

**Verified:** `cd website && npx vitest run src/__tests__/worker.test.ts` → 63 passed / 0 failed; the full website suite → 1575 passed / 0 failed (72 files; +3 is exactly this round's tests); `npm run check` (astro check) → 0 errors / 0 warnings / 33 pre-existing hints, none in `worker.ts`. Both gate exit codes captured from an unpiped run, not from a `tail` pipe.

**Follow-ups:** the signed-in **hint** cookie `oz_signed_in` remains apex-scoped on the marketing host (`signedInHintHeader`, website/worker.ts:137) — deliberate, it carries no authority and nothing on admin.kasir.mu reads it, but it is named here so the next cookie-scope audit does not re-derive it. The fix narrows future mints only; a cookie already in a browser keeps its scope until it expires, which is what the double logout clear exists for.

### Round 8 (executed 2026-12-10) — area 10 (supporting crates): PLG-DLABEL-01, the plugin discount that
labelled every receipt with the word "cart"

**Harvest.** Area 10 of the sweep — `crates/kasirmu-cli`, `crates/kasirmu-lan`, `crates/kasirmu-lua`,
`crates/kasirmu-plugin`, `crates/kasirmu-security`, `crates/kasirmu-test-support`, `crates/qris-core`,
`crates/kasirmu-logging`, `crates/kasirmu-media`, `crates/kasirmu-notification` — which carries no register entry
of its own. Harvested in §4 order: the register (0 open rows for any of these crates), then whole-file reads of the
two crates that touch money and privilege — `qris-core` and `kasirmu-lua`/`kasirmu-plugin`.

**Cleared, well-built (reasons, not verdicts):**

- `crates/qris-core/src/amount.rs` — `parse_amount` truncates the `".00"` form the QRIS spec allows, and
  `calculate_percentage_fee` is INTEGER-ONLY: `parse_percent` returns an exact (numerator, power-of-ten) pair and
  the fee is `ceil(base * num / (100 * scale))` in `u128`. The doc examples re-derived by hand: 0.01% of
  350_000 = 35 and of 350_000_000 = 35_000 — no float anywhere on the percentage path.
- `crates/qris-core/src/crc.rs` — `verify` slices with `split_at_checked` (QRIS-C), so a payload whose last four
  bytes land mid-codepoint returns `CrcMismatch` instead of panicking; `crc16_ccitt` is the table form.
- `crates/qris-core/src/tlv.rs` — byte-length TLV with UTF-8 validation, and `encode_field` returns
  `FieldTooLong` rather than asserting (QRIS-B), so an over-long merchant name cannot abort the process from a
  safe public API.
- `crates/kasirmu-lua/src/lib.rs` — `#![deny(unsafe_code)]` at the crate root; the sandbox removes
  `io`/`loadfile`/`dofile`/`require`/`package`/`debug`/`rawget`/`rawset`/`rawequal`/`rawlen`/`collectgarbage`/
  `module`/`load` and `coroutine` (LUA-C: a coroutine runs on a new thread the instruction hook never sees),
  reduces `os` to date/time/clock, and caps the VM at 100K instructions and 10 MiB.
  `parse_tax_override` tests `contains_key("is_inclusive")` explicitly, because `nil -> bool` SUCCEEDS as `false`
  in mlua while `nil -> i64` fails — the asymmetry that made a first attempt at that fix a silent no-op.
- `crates/kasirmu-plugin/src/manager.rs` — plugin signatures are RSA-2048 PKCS1v15/SHA-256 over a
  length-prefixed SHA-256 of id + version + canonicalised permissions + each script's relative path and exact
  bytes (PLG-DIGEST-01), the permission whitelist, the at-least-one-permission rule, the operator grant gate
  (fail closed, naming the file and the exact JSON to write), the capability-gated `oz` table built ONLY from
  granted permissions, and per-plugin isolated `_ENV`s with `__index` chaining and `_G` repointed (PLG-04).
- `crates/kasirmu-plugin/src/bridge.rs` — callback ownership is scoped (`register_for`, `remove_owner`,
  `off_for`), so a plugin can only ever unsubscribe its own callbacks.

**The defect earned (RED first, then GREEN): PLG-DLABEL-01.** The checkout drained a plugin-queued discount and
carried `pd.target` into `cart.set_discount` as the LABEL — the sale's user-visible discount description, which
`Sale::from_cart` copies into `discount_label` and the receipt prints. A plugin calling
`oz.apply_discount("cart", 20)` — the exact line the plugin guide's own example uses — labelled every discounted
receipt with the machine token `"cart"`; a `"line:<SKU>"` target printed the internal spelling instead. RED
verbatim: `left: Some("cart")`, `right: Some("Lua Rule")`. GREEN: the drained discount takes the same human
default the legacy hook path already uses, so both plugin doors describe a plugin discount identically; the
percent, the C13 `SALES_DISCOUNT` gate and the payable total are unchanged.

**Verified:** `cargo test -p kasirmu-bridge --lib plugin_discount` → 3 passed / 0 failed (the two existing C13 gate
tests plus the new one); `rustfmt --edition 2024 --check` on both paths → 0 diffs;
`cargo clippy -p kasirmu-bridge --all-targets` → exit 0. Baselines for the two harvested crates before the change:
`cargo test -p qris-core` exit 0 and `cargo test -p kasirmu-lua` exit 0 (71 + 1 doctest, 0 failed).

**Follow-ups:** the queue's `target` is otherwise IGNORED — the checkout applies whatever it drains as a
cart-level percentage, so `oz.apply_discount("line:<SKU>", 20)` discounts the whole basket and not the line,
even though `docs/guides/developer/plugin-guide.md:175` advertises that spelling. Either per-line discounts get
implemented or the guide must stop advertising a contract the runtime does not keep; recorded OPEN as an
owner-design decision rather than changed mid-hunt, the same treatment UPDR-01 gets.
### Round 9 (executed 2026-12-10) — area 3 follow-up: BR-C13, the diagnostics export serialized two zip entries inside the database guard

**Harvest.** The crate-wide census that closed BR-C12 left one row written into its own register entry as the remaining risk: *"BR-C4's own pin was recorded as structural ('a lock scope is not observable from a test')"*, and the round-3 pin named exactly two subjects — `create_backup_direct` and `create_backup_to`. The charter this round ran to: **the same pin must cover every command in the crate that takes the global connection guard, and its scope slice must be bounded by brace depth rather than by the first closing brace.**

**Census (measured, not remembered):** every function under `crates/kasirmu-bridge/src` that takes `ctx.lock_global()`, located by brace-depth body extraction — three subjects: `create_backup_direct` (`data.rs:135`, guard block `:159`-`:163` after a `get_disk_space` pre-flight), `create_backup_to` (`data.rs:899`), and `export_diagnostics` (`diagnostics.rs`, guard acquired at `:229`). Two near-misses recorded so the next census does not re-derive them: `data.rs:142`'s guard block is already outside its filesystem work, and `data/restore.rs::restore_prepare` (`:184`-`:270`) takes no guard at all — unpinnable by this detector by construction, which is a clean shape and not a missed defect. A helper-name census over every name a guard scope can contain found exactly one in-module helper reachable from any of them — `human_size` (`data/helpers.rs:52`, called once at `data.rs:100`, outside a scope) — so the pin's one-hop helper recursion is real but currently inert.

**The defect earned (RED first, then GREEN): BR-C13.** `export_diagnostics` held the global connection guard (`:229`) across the serialization and the two zip entries of the support bundle: `serde_json::to_vec_pretty(&sync_rep)` (`:271`), `zip.start_file` (`:273`), `zip.write_all` (`:275`), then the audit pair at `:294`/`:296`/`:298`. The disk-space preflight at `:199` sits BEFORE the acquisition, so the writes were the only in-scope filesystem work, and a slow volume made every other bridge command — every sale, every shift read — queue behind a `zip.write_all`. RED verbatim: *"BR-C4: zip.write_all( runs inside the global connection guard's scope in export_diagnostics, so a slow or network filesystem stalls every other command while this one is only asking the filesystem a question; move it outside the guard"*.

**The pin's own three failures, kept as the method record, because each one is a way a source-scan detector passes while the defect is live.** (1) The round-5 scope slice cut at the first `}`, and this command's guard block runs its queries inside `if let Ok(mut stmt)` blocks — so the slice covered only the first nested block and the pin read GREEN with the defect live on the first attempt. Fixed with the relative-depth cut. (2) The helper pass used `helper_src.contains(&needle)` as a proxy for "is defined here", which every call line satisfies; the first sweep therefore reported `lock_global` itself as a probe and failed with *"BR-C4: lock_global in data.rs must exist - its pin cannot pass vacuously"*. Fixed with a definition test (the needle preceded by `fn `), and names defined outside the four scanned sources are now skipped as skips, not graded. (3) The subject lookup read only the first source and panicked `export_diagnostics must exist` on the third subject.

**Green.** `crates/kasirmu-bridge/src/diagnostics.rs` (`:227`-`:301` rewritten): the two reports are built inside the guard and returned as a tuple, so the guard ends with the queries; the serialization, both `start_file`/`write_all` pairs and both `files_included.push` calls follow the drop at 4-space indent, with a comment recording the BR-C4 reason and citing `create_backup_direct`. The pin (`crates/kasirmu-bridge/src/data_tests.rs::no_backup_command_holds_the_global_guard_across_a_filesystem_call`) now scans nine filesystem-access needles across four `include_str!`d sources, floor-asserts what each scope must still own, and recurses one level into any helper the scope actually calls.

**Verified:** the pin → 1 passed / 0 failed; full `cargo test -p kasirmu-bridge` → **1599 passed / 0 failed / 1 ignored**, 930.24s, `EXIT=0` read from an unpiped log (a run piped into `tail` reports tail's status); `rustfmt --edition 2024 --check` clean on both paths; `bash scripts/wtree-guard.sh check` → exit 0. Two mutations, both red for the right reason and both restored from a hash-verified copy: a bare `zip.write_all(b"mutation")` inside the scope, and a one-hop helper calling `platform_instance_guard::get_disk_space` — the second is what makes the pin a detector rather than a spelling check.

**Follow-ups:** the remaining gap in the detector is narrow and named — a two-hop helper chain, or a helper defined outside the four scanned sources, still passes; a helper living in the crate root `lib.rs` would be exactly that. The census of all three subjects leaves zero filesystem probes inside any guard scope, so the shape is gone from the crate, not merely from this command.

### Round 10 (executed 2026-12-10) — area 7, Platform & HAL: the breaker that locked itself out after the terminal answered

- **Scope:** `platform/*` + `crates/kasirmu-hal` (sweep area 7 — the one area whose harvest starts from AGENTS.md §6.4's mandatory-mock rule). **The rule HOLDS**: `crates/kasirmu-hal/src/drivers/mock.rs` implements all six traits (`MockBarcodeScanner` :91, `MockReceiptPrinter` :189, `MockCustomerDisplay` :283, `MockCashDrawer` :374, `MockWeightScale` :435, `MockEdcTerminal` :561), and `drivers/mod.rs:4` records 15 driver modules with none orphaned. Cleared as well-built with reasons recorded, not just verdicts: the EDC trait models a card-present terminal whose documented convention is fail-closed (`HalError::Unsupported`, never success); `HalError` is `#[non_exhaustive]` with a serialized `HalErrorKind`; every `drivers/edc/mod.rs` driver is a planned stub failing closed with `stub_error()` (`crates/kasirmu-hal/src/drivers/edc/mod.rs:44`); `loopback.rs` is the scriptable simulator where each sale consumes exactly ONE `EdcBehaviour` (native one-step override, because the default authorize+capture chain turned a scripted decline into a success).
- **The finding (HAL-PROBEWEDGE-01, P2, latent):** `record_failure` in `crates/kasirmu-hal/src/drivers/edc/resilient.rs:144` opened with an early return for non-transient errors, so a HalfOpen probe answered with the terminal's OWN error — `Protocol` from a truncated frame (`loopback.rs:290`), or the same class a real Ingenico/Verifone driver returns for a garbled reply — left `probe_in_flight` (resilient.rs:120) stuck true and the state stuck HalfOpen. Every later call then failed fast with `Err(HalError::Timeout(0))` for the life of the process: the register locked out of a terminal that had just proved it was alive, clearable only by a restart.
- **Red→Green:** new test `a_probe_answered_with_the_terminals_own_error_does_not_wedge_the_breaker_half_open` (`crates/kasirmu-hal/src/drivers/edc/resilient_tests.rs:145`) scripts `[TimeoutAfterCharge, TimeoutAfterCharge, TruncatedResponse]` then a default approve, trips Open on threshold 2, sleeps out the 60 ms cooldown, lets the probe surface the device's protocol error, then asserts `state() == Closed` AND that the next call still reaches the device. RED verbatim: a probe answered with the terminal's own error proves it is reachable, so the breaker must not sit HalfOpen — `left: HalfOpen`, `right: Closed`. GREEN: the non-transient branch now calls `record_success()`, which is the same move a business decline already makes — the device answered, so the caller must see the device's real error, not a synthetic timeout, and a probe that got an answer has done its job. Only that branch changed; the transient path is untouched.
- **Why it survived:** the six existing breaker tests script only timeouts, declines and approvals; no test ever answered a probe with a non-transient `Err`, which is the one shape the early return did not handle. NOT a deferral in any comment anywhere.
- **Severity honesty:** P1-class on the money path (card payments fail fast with no recovery), but latent — no EDC terminal consumer exists outside `crates/kasirmu-hal` (the POS sale flow does not yet route card operations through the registry), so the ladder places it at P2 until that wiring lands.
- **Doc drift found and fixed in the same round:** `crates/kasirmu-hal/src/traits/edc.rs:4` claimed "no settle() was invented here; add it when a real driver needs it" although `settle()` and `inquiry()` both exist and are part of the mandatory-mock surface
- **OPEN observation (design, no code change):** the decorator synthesizes `HalError::Timeout(0)` for both fail-fast cases and `HalErrorKind` has no circuit-open variant, so a caller cannot distinguish "device never answered, so run `inquiry()` to reconcile a charge that may have landed" from "breaker refused before the device was called, so no money moved". `HalError` (`crates/kasirmu-hal/src/error.rs`) is `#[non_exhaustive]` so the fix is semver-safe; it belongs with the first production EDC caller.
- **Verification:** `cargo test -p kasirmu-hal --lib` → 439 passed / 0 failed (438 before, +1 this test); `cargo clippy -p kasirmu-hal --all-targets -- -D warnings` → exit 0; `rustfmt --edition 2024 --check` on both paths → 0 diffs; `cargo check -p kasirmu-hal` → exit 0 after the docs edit. Dead-refs on the findings register → exit 0; `check-cite-lines.py` → 227 graded with ZERO drift rows inside the new entry's range (all remaining rows are other lanes' historical drift).
- **Commits (branch 0.0.42, one-line pathspec form, `bash scripts/wtree-guard.sh check` → "nothing claimed" before each):** `ae45e8b87` fix(hal): clear the HalfOpen probe flag when the terminal answers with its own error (resilient.rs +16, resilient_tests.rs +45, 2 files +61); `9c6ddac8f` docs(hal): correct the EDC trait header's stale no-settle claim (1 line); `b1a23017e` docs(findings): register HAL-PROBEWEDGE-01 (+21).
- **Coverage ledger after this round:** areas 1, 2, 3, 4, 5, 7, 9, 10 harvested; areas 6 and 8 remain genuinely unhunted (0 mentions in the round rows).

### Round 11 (executed 2026-12-10) — area 2 follow-up: WEBHOOK-DEDUPSWALLOW-01, the webhook that lost its dedup row and answered accepted

**Charter (one sentence, as §3 requires):** *when a webhook's dedup row fails to write after the side effect has landed, the handler must not answer a status the provider reads as "consumed"* — the event must come back as a failure so the row can be retried, and the write error must reach an operator.

**Harvest.** The area-2 census (subagent `harvest-area2`, 12 ranked candidates CC2-1…CC2-11 over `apps/cloud-server/`) was triaged against the severity ladder and this round took the top row: the record step at the end of both payment webhooks. The census's own 30 rejections were re-checked rather than trusted — none of them collides with this defect, and the two deliberate non-defects it flagged (the Midtrans TOCTOU at `apps/cloud-server/src/webhooks/midtrans.rs:237-241` and the uniform 404 in `payment_api.rs`) are the *precedent* this finding is graded against, not exceptions to it.

**The defect earned (RED first, then GREEN): WEBHOOK-DEDUPSWALLOW-01.** `record_event_processed` (`apps/cloud-server/src/webhooks.rs:743` on the tested tree) ran last in every webhook handler and threw away its own error — the PG arm (`:749-760`) as `if let Ok(client) = pool.get().await { let _ = client.execute(…) }` (pool error too), the SQLite arm (`:761-765`) as `let _ = conn.execute("INSERT OR IGNORE INTO processed_webhooks …")`. All five callers (`handle_subscription_event` `:376` `:394` `:426`, `stripe_webhook_handler` `:596`, `square_webhook_handler` `:687`) then returned `200 accepted`.

**Why the row's loss is the defect.** The 2xx is what the provider schedules against: it stops retrying, and nothing anywhere else records that the event ran — the dedup row is the only record. The lost row does not itself duplicate anything; it *removes the gate* that makes every later delivery of the same event a no-op, and a database fault is exactly when the sibling reader `event_already_processed` (`:708-731`) also fails open (`unwrap_or(false)`), so the gate and its guard degrade together with no second line of defence. Ladder: **P2**, bounded by `enqueue_finalize_sale` minting a fresh queue id per call and by every side effect being a status write rather than a money movement.

**RED, verbatim:**

    assertion `left == right` failed: the side effect landed but its dedup row did not, so the handler must not answer accepted: a 200 tells Stripe to stop retrying, and the next delivery then re-applies the side effect with no record that it already ran
      left: 200
     right: 500

The test drives the real handler over one `test_state` with a `CREATE TRIGGER` that `RAISE(ABORT…)`s on insert into `processed_webhooks`, so the write fails while every read still succeeds — the one shape a `let _ =` hides.

**Green.** `record_event_processed` returns `Result<(), (StatusCode, String)>` and reports the error it is given in both arms; all five callers propagate with `?`, so the answer is now `500 failed to record the webhook event as processed: …` — the event stays open at the sender and the failure lands in front of an operator. The `# Errors` doc states what this round deliberately does not do: the side effect and its row are two statements in two tables, and an atomic fix would have to invert the order and then decide what a redelivery does with a row whose side effect never landed. The file already answers that for its Midtrans path ("a lost enqueue would be strictly worse than a duplicate"), so this repair makes the failure loud and leaves the pair's atomicity as the separate owner-design question the register names.

**The test model, reused rather than invented.** The file's own `a_failed_sale_lookup_is_a_500_not_a_404` (`apps/cloud-server/src/webhooks_tests.rs:274-275`) already pins "a failed READ must not answer like a missing thing"; this defect is the same class in the other direction — a failed WRITE answering like a finished thing. Naming that lineage in the entry is what let the round grade the fix against the codebase's existing posture instead of a fresh opinion.

**What the pin proves, and the two mutations that prove it is a detector.** (1) The original swallow reinstated in its home (`.map_err(…)` → `let _ = conn.execute(…)`) → the verbatim message above. (2) Only the caller's `?` removed (`let _ = record_event_processed(…).await;` at the stripe site) → the same message. Mutation 2 is the load-bearing one: an error that is computed and then discarded by its caller is the same defect, so the test cannot be satisfied by an error that merely *exists*. Both restored from a hash-verified copy (`/tmp/cc2_fixed_webhooks.rs`, sha256 `5b4d21126b6e6c5dc0ace45920adc3b5bc8a7a980625adbedde59316c5766e31`).

**Verified (full suite, not a filter):** pin → 1 passed / 0 failed; `cargo test -p kasirmu-cloud --bin kasirmu-cloud` → **422 passed / 0 failed / 40 ignored** (the 40 are PG-gated and skip with no cluster), EXIT=0 read from the unpiped log; `cargo fmt -p kasirmu-cloud -- --check` → 0 diffs; `bash scripts/wtree-guard.sh check` → exit 0; `cargo build -p kasirmu-cloud --tests` → 0 warnings.

**Re-derive, verbatim:**

    cargo test -p kasirmu-cloud --bin kasirmu-cloud a_dedup_row_that_fails_to_write_is_never_answered_as_accepted
    cargo test -p kasirmu-cloud --bin kasirmu-cloud
    grep -n 'record_event_processed' apps/cloud-server/src/webhooks.rs

**Follow-ups carried, none of them this round's:** (a) the side-effect/dedup-row atomicity above; (b) `event_already_processed` failing open; (c) the census's two higher-severity sales-arm rows — CC2-3/CC2-6 (`crates/kasirmu-api/src/routes/sales.rs:345-357` resolves `tenant_id` for the idempotency slot then calls a tenant-agnostic `create_sale` whose `insert_sale_with_lines` hard-codes `'default'`) and CC2-4 (`crates/kasirmu-api/src/routes/sales.rs:434-437` updates a sale by id with no tenant predicate) — which are the next round's first charter candidates.

### Round 12 (executed 2026-12-10) — area 8, Tooling & gates: the meta-gate that gutted a fixture builder and called the checker weak

**Charter (one sentence, as §3 requires):** *if the sabotage survey answers "would this checker's own self-test notice its detector being gutted?", it must actually gut the detector — not the first function in the file.*

**Harvest.** Area 8 is `scripts/` itself — the hunter inventory, so the detectors are huntable too. The phase-7 meta-gates were measured first, with exit codes read from UNPIPED logs (a run piped into `tail` reports tail's status): `python3.12 scripts/verify-selftest-sweep.py` → exit 0, "104 self-test(s) across 106 checker(s); 2 declare none and were skipped"; `verify-selftests-wired.py` → exit 0, "108 of 110 checker(s) in scope declare a self-test and every one is invoked by a runner. Declaring none: scripts/census-sync-ingest-admits.py, scripts/check-auditor-selftests.sh"; `prove-ladder-kills.py` → exit 2, a usage error (it requires a `checker` positional unless `--self-test`). The red one was `scripts/sabotage-selftests.py`: exit 1 with **117 checkers, 50 SURVIVED**, 64 killed, 1 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 2 PATH ALREADY RED.

**The defect earned (RED first, then GREEN): SABOTAGE-FIRSTFUNC-01.** `survey(limit, skip)` blanked only the FIRST candidate function — the code said so in a comment, then indexed `cands[0]` (both at ~:1244 pre-fix). This repo's checker convention opens EVERY checker file with `fixture_root()`, a test-fixture builder, so for 48 of the 50 SURVIVED rows the detector was never gutted at all while the row named `fixture_root` and the summary line claimed the self-test "did not notice the gutted detector".

**The RED was measured, not argued.** Staging a copy of `scripts/check-dead-controls.py` with its real detector `scan_text` gutted makes that checker's own `--self-test` exit 1 (`TypeError: object of type 'NoneType' has no len()` at self_test's `got = len(scan_text(src))`), while its survey row had read SURVIVED — because the row had blanked `fixture_root` instead. Every one of the 50 pre-fix survivors was then re-parsed from the sweep log with `ast`: 48 of 50 carry `blanked=fixture_root firstfn=fixture_root`. So the rows, the summary line and the exit-1 were false noise about nothing — the gate was permanently red, and a genuinely weak self-test HID BEHIND the noise because the detector was never probed.

**Green.** `mutate_each_candidate(cands, blank, run) -> (name|None, exit|None, tried)`, a pure helper graded by injection, blanks EVERY top-level candidate in turn until one gutting fails the self-test; `survey()` names the KILLING function on the row and counts candidates tried, and the summary line reads "their self-test did not notice any candidate being gutted" (the graded prefix `SURVIVED (their self-test did not notice` still matches). A follow-on in the same file makes the row honest in the other direction too: a genuine SURVIVED prints the exit pair it measured (`exit 0 -> 0`) instead of a `-1` that would read as "the mutated self-test could not run at all". Two facts the row must not conflate.

**Verified:** `python3.12 scripts/sabotage-selftests.py --self-test` → EXIT=0, "SELF-TEST OK (140 cases, one alliance self-test runs: verify-selftests-wired)". Post-fix full sweep (8.5 min, unpiped, quiet tree) → **118 checkers, 3 SURVIVED, 112 killed, 1 RELOCATION-SENSITIVE (`scripts/verify-migration-column-types.py`), 0 NO MUTATABLE FUNCTION, 2 PATH ALREADY RED (`classify-finding-reachability.py`, `retire-legacy-commands.py`)** — down from 50 false survivors. The same ten-checker slice that pre-fix had 6 SURVIVED is now 10 KILLED. A first sweep attempt reported a FALSE "STAGED WRITE-THROUGH" for two register paths — another lane made them dirty DURING the sweep and committed them mid-run — so the re-run on a quiet tree is the trustworthy table.

**The three genuine survivors, now visible instead of hidden:** `scripts/checks/check-testid.mjs`, `scripts/checks/check-font-bundle.mjs`, `website/scripts/verify-deploy.mjs`. Probing every candidate of `check-testid.mjs` (20 of them) exits 0 under all 20 guttings, so its fixture-based self-test genuinely notices nothing. That weakness was real before this round; it is what the 48 false rows were covering. Repairing those three self-tests is not part of this fix and stays open.

**Commits (branch 0.0.42, one-line pathspec form, `bash scripts/wtree-guard.sh check` → "nothing claimed" before each, `git show --stat` after):** `6fcd035ac` fix(tooling): gut every candidate in turn so a false SURVIVED row cannot name a fixture builder (scripts/sabotage-selftests.py +100/-17); `55f3e806f` fix(tooling): print the measured exit pair on a genuine SURVIVED row (the same file +17/-4). The harness `--self-test` had also been red before this round for an unrelated reason — another lane's `d9612aecd` added `scripts/test-typecheck-gate.sh` to the floor and the census list had not caught up — fixed by adding that one name to CENSUS_NAMED.

**Coverage ledger after this round:** areas 1, 2, 3, 4, 5, 7, 8, 9, 10 harvested (round 11 re-visited area 2); area 6 (`modules/*/` remainder) is the only genuinely unhunted area remaining.

### Round 13 (executed 2026-12-10) — area 8, Tooling & gates: the gate that answered CLEAN without running

**Charter (one sentence, as §3 requires):** *the round-12 follow-on was "repair the three self-tests that notice nothing" — this round proved those three self-tests had never run at all.*

**Harvest.** Round 12 left three genuine SURVIVED rows: `scripts/checks/check-testid.mjs`, `scripts/checks/check-font-bundle.mjs`, `website/scripts/verify-deploy.mjs`. The first probe re-gutted every candidate of `check-testid.mjs` by hand and measured the opposite of the sweep's verdict — gutting `parseSource`, `scanText`, `analyze`, `isExcluded`, `dedupeRecords` or `runCheck` each made the self-test exit 1. So the harness was mutating a file whose detector was fine while the run it graded exited 0: the sweep stages its copies in a `tempfile.TemporaryDirectory()`, which on macOS sits under `/var` → `/private/var`.

**The defect earned (RED first, then GREEN): TOOLING-SYMLINKGUARD-01.** Six scripts decided "am I the entry point?" with `resolve(process.argv[1]) === fileURLToPath(import.meta.url)` — a typed path against a realpath. `const invoked` (pre-fix line 579 of `scripts/checks/check-testid.mjs`; it now sits at :610 after the repair) read false for `/tmp/symstage/check-testid.mjs`, so the module evaluated, the guard suppressed `main()`, and the process answered exit **0 with 0 bytes of output**. Measured for all three carriers: real path 5212 / 36 rows / 32 cases of output, symlinked path 0 / 0 / 0. Three further carriers with no `--self-test` (outside the sweep) sat on the same trap: `scripts/validate-env.mjs`, `scripts/generate-ownership-map.mjs`, `scripts/run-e2e.mjs`.

**RED, verbatim** (instrumented mutant, `console.error("DBG invoked=", invoked)`): `DBG invoked= false` — and the survey row it produced, `check-testid.mjs - SURVIVED exit 0 -> 0`.

**Green.** realpath on BOTH sides of all six guards, plus a self-test case per carrier that spawns itself through a symlink and demands the output (`KASIRMU_SYMLINK_CASE_CHILD=1` breaks the recursion). One commit: `9d953008d` fix(tooling), 6 files, +105/-10.

**Verified:** full sweep → 118 checkers, **0 SURVIVED**, 115 killed, 1 RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 2 PATH ALREADY RED; per-checker slices → `check-testid.mjs` KILLED `isExcluded` (exit 0 -> 1), `check-font-bundle.mjs` KILLED `faceBlocks` (exit 0 -> 1), `verify-deploy.mjs` KILLED `routePatterns` (exit 0 -> 2); `verify-selftest-sweep.py` and `verify-selftests-wired.py` exit 0; `node --test scripts/__tests__/run-e2e.test.mjs` 37/0; `generate-ownership-map.mjs --check` ok; `validate-env.mjs` clean.

**Coverage ledger after this round:** areas 1, 2, 3, 4, 5, 7, 8, 9, 10 harvested; area 6 (`modules/*/` remainder) is the only genuinely unhunted area remaining.

### Round 14 (executed 2026-12-10) — area 2 follow-up: SALES-TENANT-01, the REST sale path resolved a tenant and threw it away

**Charter (one sentence, as §3 requires):** *round 11 re-visited area 2 and the register called the `sale_lines.tenant_id` seed settled — this round re-read the SQLite half of that seed and found the HTTP surface publishing scoped tokens into a `'default'` write and an unscoped read.*

**Harvest.** The seed's own wording was the entry: "the SQLite half never carried the column and relies on the `'default'` default … which is correct for the local schema". Correct — for the desktop store database, one tenant by construction. The question the row never asked was who else calls the SQLite arm: `routes/sales.rs` resolves `claims.tenant_id` and mints those scoped tokens at `topology.rs:290` and `users.rs:246`, so the SC (single-tenant) mode that makes `None` win is the deployment that never exercises the code under test.

**Suspect → confirmed → fixed (§11 item 4):**

| Suspect | Evidence | Verdict | Fix |
|---|---|---|---|
| `POST /api/v1/sales` writes under `'default'` while keying its idempotency slot with the resolved tenant | `insert_sale_with_lines` bound the literal `'default'` for the `sales` header AND snapshotted it onto every `sale_lines` row, while the PG twin (`crates/kasirmu-api/src/pg/sales.rs:111,191`) binds it — two engines, one request, two answers | **confirmed (SALES-TENANT-01, P1)** | `insert_sale_with_lines` / `insert_sale_line` take the tenant; `create_sale` delegates to a new `create_sale_for_tenant`; the route calls the twin with the tenant it already held |
| `GET /api/v1/sales/{id}` resolves the tenant, then passes only the id | the SQLite arm read the claim, resolved `state.db`, and called the un-suffixed `get_sale` — the PG arm at `routes/sales.rs:408` passes `tenant_id` already, so the isolation existed on one engine only | **confirmed (same row)** | `get_sale_for_tenant(tenant_id, id)`; the claim hoisted **above** the SQLite/PG branch |
| `PATCH /api/v1/sales/{id}/status` transitions any tenant's row | `update_sale_status` has no tenant predicate (`crates/kasirmu-core/src/db/sales_crud.rs` pre-fix); the PG arm at `routes/sales.rs:437` carries `tenant_id`, so again one engine scoped and its twin not | **confirmed (same row)** | `update_sale_status_for_tenant(tenant_id, id, to)`, tenant-first to match the PG parameter order |
| the un-suffixed doors could drift from the twins | three doors, two shapes, no stated rule about which lane may use which | **confirmed as the cause, not a symptom** | `create_sale` / `get_sale` / `update_sale_status` are now one delegating line each, and each new door's doc comment names the lane that may use it and the failure the other door produces |

**Red before Green, and the pins earned their place twice.** Six new pins, each failed first against a
deliberately reverted fix: the three core ones against `insert_sale_with_lines` re-bound to
`"default"` (3 failed / 68 passed — `sales_crud_tests.rs:366`, `:399`, `:426`), the three route ones
against the four call sites reverted (3 failed / 21 passed). Both sets green after the fix and red
again under the same mutations afterwards, which is the difference between a pin and a coincidence.
The fix's own first attempt failed those pins with `SqliteFailure(… "23 values for 22 columns")` — a
tenant placed one placeholder too far — and reached the HTTP surface as **500
`{"error":"internal error"}`** before it reached any green run. That is the round's rule, third
instance of the same lesson round 3 recorded: a repair on a shared path is not trustworthy until it
has failed once.

**Test counts.** `cargo test -p kasirmu-core` → 3751 passed / 0 failed (lib, 115.43 s), plus 556 and 3
in the other targets; `cargo test -p kasirmu-api` → 383 passed / 0 failed, 14 ignored (both re-run
green after `rustfmt --edition 2024`). `bash scripts/wtree-guard.sh check` → nothing claimed, exit 0.
Ledgers: register entry SALES-TENANT-01 (struck through naming `43c81ba43`), journal (round-14 entry),
agentmemory (one pattern — the ledger claim that closes a seed must name the lane, not just the
default).

**Remaining risks / follow-ups:** `list_sales`, `find_sale_by_idempotency_key` and the
`sales_checkout` group are other doors with the same `'default'` shape, reachable only from offline
lanes today — a second HTTP caller would repeat this defect, so the door inventory is the follow-up.
The claim that the PG half needed the same treatment did **not** survive checking: both PG read arms
already carried `tenant_id`, which is what makes this a drift-between-twins defect rather than a
missing one. The seeded question still open for area 2's postgres write path is untouched by this
round.

**Coverage ledger after this round:** areas 1, 2 (twice — rounds 11 and 14), 3, 4, 5, 7, 8, 9, 10
harvested; area 6 (`modules/*/` remainder) is the only genuinely unhunted area remaining.


### Round 15 (executed 2026-12-10) — area 6, `modules/*/` remainder and the tax money path: NO DEFECT EARNED

**Charter (one sentence, as §3 requires):** *area 6 was the only genuinely unhunted sweep area, and its harvest ended at the tax money path — this round read that path whole and recorded the two near-misses it produced instead of manufacturing a defect.*

**Harvest.** 14 modules, 100 `.rs` files / 10,964 lines, every `modules/*/src/lib.rs` a thin
84–136-line registration layer (RSA-Agent audit stamp 2026-07-25, status SAFE/CLEAN) with the real
logic in `crates/kasirmu-core`, `crates/kasirmu-bridge` and `ui/`. Zero `as f32`/`as f64`/`float`
hits in any non-test module source; zero `unwrap()`/`expect(` in production module code.

**Cleared as well-built (reasons, not verdicts):**

- `modules/currency/src/repository.rs` (515 lines) — `DEFAULT_MAX_EXCHANGE_RATES: u32 = 500` (O-M62), CUR-04 newest-effective-first ordering, non-positive `rate_millionths` rejected in the writer, all SQL parameterized.
- `modules/inventory/src/handlers.rs` (250 lines) — MSL-3 retained: an undecodable recipe row REFUSES the sale instead of mis-deducting; UPDATE-RETURNING no-row maps to insufficient-stock (fail-closed).
- `ui/src/api/currency.ts` + `useMultiCurrency.ts` + `useTenderMath.ts` — MONEY-01 BigInt exact-decimal conversion (the documented history is the 0.03 USD @ 149.5 → 448 float misround it replaced), `rateUnknown` keeps a FAILED read distinct from no-rate, `isUnparseable` separates a refused row from a blank one.
- `ui/src/features/sales/usePosState.ts:300-339` — tip/service/discount `Math.floor` in BASE currency, consistent with the tender snapshot's `baseCurrency`/`baseTotalMinor` (`ui/src/features/sales/PaymentModal.tsx:800-818`) and the backend `tender_rate_millionths` contract (`crates/kasirmu-core/src/db/sales_crud.rs:112`).
- `crates/kasirmu-core/src/db/sales_tax.rs` (594 lines) — TAX-04/05/06 integer-only per-rate tax with checked arithmetic, exclusive tax added to `sale.total`, C15 charges from `tip_minor`+`service_charge_minor` never the running total (the double-add is pinned by `compute_tax_reads_charges_from_the_sale_not_from_its_own_output`).
- `crates/kasirmu-core/src/db/sales.rs:711 compute_line_tax` + `foundation/src/tax.rs:52 RoundingMode::divide` — checked_mul, inclusive divisor `10_000 + bps` checked_add, half-up with the exact-division short-circuit that keeps negative ties away from zero.
- `crates/kasirmu-core/src/db/tax/scopes.rs:408 resolve_tax_rate_for_location` and `:543 tax_rate_applies_at` — three-tier walk, ambiguous rows match no tier, `effective_to` exclusive, a stored date that does not parse skips the row rather than being trusted.
- `crates/kasirmu-core/src/db/tax/rates.rs` (394 lines) — TAX-02 default-flag swap inside one transaction, TAX-03 archive-not-delete with the history check running FIRST, `MAX_TAX_RATE_BPS: i64 = 1_000_000` bound, and the strict spelling reader (`:276-290`).
- `crates/kasirmu-core/src/regional.rs` (897 lines) — the compiled market profile with entity→location precedence on every axis, `verify_regional_mutation_allowed` refusing regional edits while a shift is open.

**Suspect → confirmed → fixed table:** no row — **NO DEFECT EARNED**. The two near-misses are
recorded as `MISC-TAXSCOPE-READS-ONLY` in the findings register with severity "none":

| Suspect | Evidence | Verdict |
|---|---|---|
| `regional.rs:800-803` falls back to `HalfUp` on an unparseable `rounding_mode` while `rates.rs:280` refuses it | one column, two readers, two failure directions | **observation** — the permissive arm feeds only `ActiveMarketProfile::statutory_rounding`, the sale path re-reads the row through the strict reader, the migration's CHECK already refuses the write, and the fallback IS the recommended mode |
| archiving the only default tax rate is not blocked | `delete_tax_rate` guards scoped coverage and deliberately exempts the global tier | **by design** — `scopes.rs:587-598` records why: that is how a single-rate tenant turns its tax off |

**Registers.** Findings register `MISC-TAXSCOPE-READS-ONLY` (dated entry immediately before the
footer `> last audited 09-12-26 by docs-auditor`, severity none); journal entry "The two readers of
one statutory spelling" appended at EOF of `JOURNAL-part-9.md` (902 → 1133 lines, index row
refreshed 122 → 143 KB); agentmemory not written — no durable fact above the procedure's own
record, and a clean pass is not a lesson.

**No `fix()` commit, and that is the acceptance:** round 6 was handled the same way. §9 forbids
inventing a defect to justify a round, so a clean pass is recorded as one.

**Coverage ledger after this round:** areas 1, 2 (twice), 3, 4, 5, 6 (this round), 7, 8, 9, 10 —
**every area has now been harvested at least once.** The sweep's remaining work is re-visits and
follow-ups, not unhunted ground.

### Round 16 (executed 2026-12-10) — area 8 follow-up: six copies of one invocation guard became one module

**Charter:** *the repair that closed TOOLING-SYMLINKGUARD-01 left the same compare in six hand-maintained copies; this round consolidated them into one shared module and re-proved every guard.*

**The defect (P2, latent — duplication, not behaviour).** After `9d953008d` each of
`scripts/checks/check-testid.mjs`, `scripts/checks/check-font-bundle.mjs`, `website/scripts/verify-deploy.mjs`,
`scripts/validate-env.mjs`, `scripts/generate-ownership-map.mjs` and `scripts/run-e2e.mjs` carried
its own copy of the realpath compare — and they had already drifted into two spellings
(`realpathSync(resolve(...))` vs `pathToFileURL(realpathSync(...)).href`). Six copies of a
security-relevant idiom is the disease this repo spends whole rounds curing elsewhere: the next
one gets written from memory, and memory still holds the raw-string version that answered CLEAN
without running.

**The fix.** `scripts/lib/entry-point.mjs` (new) exports
`invokedAsMain(argv1, moduleUrl)` => `realpathSync(resolve(argv1)) === realpathSync(fileURLToPath(moduleUrl))`.
Two deliberate details: `moduleUrl` is REQUIRED because a defaulted `import.meta.url` would be
evaluated inside the helper and every call site would compare the helper against itself, firing
true in the test process that imports the script — worse than the original bug; and a path that
cannot be realpath-resolved returns `false` rather than throwing, matching the pre-repair
behaviour, so a guard nobody deletes because it can crash a module top.

**Verified (all measured, unpiped):**

| script | direct | through a symlink |
|---|---|---|
| `scripts/checks/check-testid.mjs --self-test` | exit 0, 5398 bytes | exit 0, 5398 bytes |
| `scripts/checks/check-font-bundle.mjs --self-test` | exit 0, 5711 bytes | exit 0, 5711 bytes |
| `website/scripts/verify-deploy.mjs --self-test` | exit 0, 2612 bytes | exit 0, 2612 bytes |
| `scripts/validate-env.mjs` | exit 0 | — |
| `scripts/generate-ownership-map.mjs --check` | exit 0 | — |
| `scripts/run-e2e.mjs --help` | banner, exit 3 (no docker) | banner, exit 3 |

The symlink column read 0 bytes before the repair and is the regression pin itself. Also: all
seven files `node --check` clean; `node --test scripts/__tests__/run-e2e.test.mjs` → 37 passed /
0 failed (that suite imports `run-e2e.mjs` as a library, so it breaks first if the guard fires
inside a test process); the sweep slices for the three carriers still KILL their first candidate
(`--skip 10` `faceBlocks`, `--skip 32` `isExcluded`, `--skip 106` `routePatterns`); the full sweep
reads **118 checkers, 0 SURVIVED, 114 killed, 1 RELOCATION-SENSITIVE, 3 PATH ALREADY RED**.

**Two reds that are not this round.** (a) `verify-selftest-sweep.py` exit 1 with
`verify-pg-tests-ran.py` self-test FAIL (1): its census baseline case measures 97 against 95, and
that census reads only the five trees `SRC_TREES` names (`scripts/verify-pg-tests-ran.py:75`) —
a scope a scripts/ plus website/scripts/ .mjs diff cannot reach, so the drift is another lane's
uncommitted Rust edits, which is also why the sweep now
reports a THIRD PATH ALREADY RED where round 13 recorded two. (b) `verify-selftests-wired.py`
exit 0, unchanged (108 of 110).

**Registers.** Findings register: a dated UPDATE paragraph on the TOOLING-SYMLINKGUARD-01 entry,
inserted immediately before the footer, recording the consolidation, the two deliberate helper
details, the verification table above and the not-ours red. Journal: "Six copies of one guard
became one module", including the follow-up this round deliberately did NOT take (a census case
that greps for the idiom, so a seventh raw copy cannot be written silently).

**Follow-up left open (deliberate, cheap, next round):** a grep-style census in
`scripts/sabotage-selftests.py` (or a sibling checker) that fails when a `.mjs` file compares
`process.argv[1]` with `import.meta.url` as raw strings — the consolidation removes the drift
that already happened, not the possibility of the next one.

### Round 17 (executed 2026-12-10) — tooling: a gate that refuses a seventh raw copy of the entry-point compare

**Charter:** the follow-up round 16 recorded verbatim — "a grep-style census in
`scripts/sabotage-selftests.py` (or a sibling checker) that fails when a `.mjs` file compares
`process.argv[1]` with `import.meta.url` as raw strings". It landed as a CHECKER rather than a
census case inside the mutator: a census that only reports would not fail, and the property the
follow-up names is that a seventh copy cannot be written silently.

**The defect it prevents (P2, latent — duplication of a security-relevant idiom).** `9d953008d`
fixed six raw copies of the invocation guard; `7c485f41c` folded the six into one shared module.
Nothing removed the possibility of the next one, and the next one is the dangerous one: the raw
spelling answers FALSE for a symlinked invocation, so the script exits 0 having run NOTHING — and
answers CLEAN, which is what a copy written from memory looks like. The six had already drifted
into two spellings before anyone noticed, and no gate could see a seventh being written.

**The fix.** `scripts/check-entry-point-guard.mjs` (new) masks comments, strings and
template-literal text, keeps template `${...}` holes as code, then fails when a line's equality
operator joins an argv-derived operand to a module-derived one, in either order — directly, or
through a bare identifier assigned earlier in the file from an expression holding that token. The
sanctioned spelling `invokedAsMain(process.argv[1], import.meta.url)` carries no operator on its
line and never matches; `arg === '--check'` beside an unrelated `fileURLToPath(import.meta.url)` is
pinned clean; a line carrying `entry-point-guard: allow <reason>` suppresses one match in the
`dead-ref: ok:` idiom; an empty population exits 2 rather than 0.

**Verified (all measured, unpiped):** `--self-test` exit 0, 17/17 fixture rows — the sanctioned
spelling, both historical spellings (reconstructed from git history and staged in a temp tree,
where the gate exits 1 and names both lines), the const-split spelling, `==` and `!==`, template
text versus template hole, a regex literal holding `//`, the pragma, the flag-parsing shape that
must not fire, three integration rows and the skip-dir row. The bare gate reads 60 `.mjs` file(s)
in this repository and finds 0 raw compare(s), exit 0; against an unreadable root and an empty
population it exits 2. Its own guard is the shared module, so a symlinked run behaves identically.
`node --check` clean. Wiring gates: `verify-gate-completeness.py` exit 0 (every check.sh step
still claimed exactly), `check-gate-runners.py` exit 0, `verify-selftests-wired.py` exit 0 at 109
of 111 (was 108 of 110).

**Wiring and status.** Two `scripts/check.sh` steps (the bare gate and its self-test) and one
`scripts/gates.json` row, `entry-point-guard`, declared ADVISORY under the C25 ruling
`data-testid-compliance` follows — no workflow runs it, so a required label would claim an
enforcement nothing performs. Wiring it into `dev-ci.yml` is a separate decision, not this row's
to make.

**Known limitation, recorded rather than hidden.** A compare routed through a helper call —
`sameAs(argvPath(), moduleUrl())` — is invisible to a line-local census. That is the price of a
grep, and it is why the answer to a finding is the shared module rather than a smarter regex.

**Registers.** Findings register: a dated UPDATE paragraph on the TOOLING-SYMLINKGUARD-01 entry.
Journal: "The gate that refuses a seventh copy of the entry-point compare". The sweep's own row
for the new checker is recorded with this round's verification set below.
### Round 18 (executed 2026-12-10) — tooling: run the entry-point guard in CI and promote its label

The round-17 census was declared `advisory` because nothing ran it in CI, which is the C25 ruling `data-testid-compliance` records: a `required` label with no runner claims an enforcement nothing performs. The consequence was that a PR opening a seventh raw `process.argv[1]`/`import.meta.url` compare — the regression TOOLING-SYMLINKGUARD-01 records — saw the gate do nothing, while the same lane was told `bash scripts/check.sh` was green. The gate was not weak; it was invisible where the code is reviewed.

Two edits close it, landed together as `b97630c19` (`.github/workflows/dev-ci.yml` +30, `scripts/gates.json` +6/-2). The workflow gains a section at the end of `static-gates`, directly after `Ownership map parity` and directly before the job's ORDERING RULE comment: the gate step is `- name: Entry-point guard` at `.github/workflows/dev-ci.yml:1787`

and its liveness proof is `- name: Entry-point guard self-test` at `.github/workflows/dev-ci.yml:1789`

Placement is decided by the documented ordering rule, not by preference: that rule parks the two whole-repo scans last because they cost 10s and 11s, and this gate measured 0.07s with a 0.02s self-test, so after the rule would put the job's cheapest steps behind its most expensive. The roster row keeps its two declared labels, read from the row at `scripts/gates.json:2391`

— the same ones `scripts/check.sh:1306` has declared since round 17 — and gains a `ci` block (`dev-ci.yml`/`static-gates`) while its status moves `advisory` -> `required`. The `_note` now records the promotion with its date and reason in place of the ADVISORY sentence, so the next reader learns which direction the C25 rule cuts: it forbids a `required` gate with no coverage, not a covered gate left `advisory`.

Verification, every exit code read from an unpiped run. `python3.12 scripts/verify-workflow-syntax.py` exit 0 (5 workflows parse and declare jobs); `python3.12 scripts/verify-gate-completeness.py` exit 0 (121 ci blocks, every `check.sh` step named or classified); `python3.12 scripts/check-gate-runners.py` exit 0 — the load-bearing one for a CI wiring, because since the 2026-11-08 containment fix it matches declared CI steps against the declared JOB, so green means these two sit inside `static-gates` specifically and not elsewhere in 2,135 lines; `python3.12 scripts/verify-selftests-wired.py` exit 0 (109 of 111, unchanged); `python3.12 scripts/verify/verify-ci-docs-drift.py` exit 0 with 0 drift items — the checker that fails when a `required` gate names a job carrying `continue-on-error: true`, hence the direct proof the promotion is satisfiable. The gates themselves: `node scripts/check-entry-point-guard.mjs` exit 0 (60 `.mjs` files, 0 findings) and `--self-test` exit 0 (17/17 rows).

No parity work was owed and none was invented: `docs/operations/ci-pipeline.md` enumerates jobs, not steps (grep for `Mojibake scan`, `Doc uniqueness` and `Unguarded ambient IPC call sites`, all long-standing static-gates steps, returns nothing), and `docs/operations/agent-gates.md` names no per-step label at all, the same parity position `data-testid-compliance` and `font-claims` occupy. The known limitation stands unchanged from round 17 and is recorded in the checker's header: a compare routed through a helper call is invisible to a line-local census, which is why the answer to a finding is the shared module rather than a smarter regex.

**Registers.** Findings register: a dated UPDATE paragraph on the TOOLING-SYMLINKGUARD-01 entry (+55). Journal: "A gate that only ran locally was advisory for a reason that no longer applied" (+17), with the part-9 index row refreshed to 1351 lines / 169 KB. The sweep's own row is this one; the closing verification set is the five meta gates plus the two gates above.


### Round 19 (executed 2026-12-10) — tooling: the PG skip-arm census baseline was stale at HEAD, so every lane read a green tree as red

**Charter.** Re-run the full sabotage sweep to confirm the CI-wired entry-point guard still
kills its mutant in its new CI shape, then fix the one remaining red meta-gate.

**The sweep.** `check-entry-point-guard.mjs  maskCode  KILLED  exit 0 -> 1` — the guard that
round 18 wired into `dev-ci.yml#static-gates` still measured its own coverage in the new CI
shape, so promotion did not cost it anything. The sweep's closing `STAGED WRITE-THROUGH`
warning was PROVEN A MISATTRIBUTION, not accepted as fact: the tracked dirt it named was a
concurrent lane's `TOPOLOGY-AUDIT-02` register entry for their commit `c154b3ee5` (committed
2026-12-10 20:45:20, DURING the run), and a staged mutant cannot author register prose citing
its own hash. The lesson generalises: the sweep's final guard DETECTS dirt and blames itself
for it, so its verdict on its own hygiene is only as good as the attribution check that
follows it.

**The defect (PG-BASELINE-01, CLOSED in `ad9dff051`).** `scripts/verify-pg-tests-ran.py`'s
`ARM_BASELINE = 95` was accurate at `d9d2f09e2` and stale at HEAD: the census returns **97**
arms at HEAD, identical per file to the working tree, with the +2 in one file
(`crates/kasirmu-api/src/pg_tests.rs` 19 -> 21, one arm each from `d32121f0c` and
`0df08b108`). One stale constant produced three false reds — `--self-test` exit 1,
`verify-selftest-sweep.py` exit 1 ("104 passed, 1 FAILED"), and the sweep's `PATH ALREADY
RED` — on a tree nobody had touched. Measured by importing the checker's own
`count_source_arms()` through `importlib` and pointing it at `git archive` extractions, which
is the only instrument that separates committed growth from a lane's in-flight edit.

**Fix and its one refusal.** `ARM_BASELINE` 95 -> 97 with the census history extended
(`64 -> 66 -> 68 -> 84 -> 88 -> 95 -> 97`) and the +2 attributed by hash; the floor is
deliberately left at 65, headroom 30 -> 32, because receiving arms is the direction the guard
exists to tolerate and re-raising the floor spends the headroom that absorbs a legitimate
conversion. No counting logic was touched.

**The second misattribution.** The rerun's closing `STAGED WRITE-THROUGH` warning named
`modules/inventory/src/handlers.rs` (+44/-22) — inspected, it is a concurrent lane's in-flight
INV-BOM-01 fix of reasoned doc comments and a new guarded logic change whose own comment
cites `foundation/src/inventory.rs:130` — `"Restaurant items are prepared to order in the kitchen`
`and consume stock"` — for why `Restaurant` and `Service` are not the same. A staged mutant guts
a function body, so that dirt is theirs and the accusation is the sweep's reflex: DETECT dirt,
blame itself. Never repair the tree on that accusation alone.

**Verification, all at the committed state.** `verify-pg-tests-ran.py --self-test` exit 0 (its
`tree census still equals the stated baseline` case at `:908` included);
`verify-selftest-sweep.py` exit 0 — "105 self-test(s) across 107 checker(s); 2 declare none
and were skipped"; `sabotage-selftests.py --skip 66 --limit 1` -> `verify-pg-tests-ran.py
_arm_body  KILLED  exit 0 -> 1`, which is the proof the baseline move did not weaken the
detector; full sweep rerun -> 119 checkers, 0 SURVIVED, 2 PATH ALREADY RED (both other lanes').

**Coverage ledger.** Areas 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 all harvested; this round is a
tooling re-visit, not new ground. The open owner-design items are unchanged: UPDR-01's wiring,
PLG-LINETARGET-01, and the two residual reds this round deliberately did not touch.



### Round 20 (executed 2026-12-10) — tooling: the sweep's two residual red checkers were the checkers' own defects, not another lane's

**Charter.** The two `PATH ALREADY RED` rows the round-19 table left standing, both attributed to
other lanes. Each bare run looked innocent, so the charter was: run each bare, then its
`--self-test`, and separate a real defect from another lane's red.

**Defect 1 — a 3.13-only stdlib kwarg on a 3.12 floor.**
`python3.12 scripts/retire-legacy-commands.py --self-test` exited 1 with a hard traceback, not a
case failure: `scripts/retire-legacy-commands.py:817` — `sys.exit(self_test() if
`"--self-test" in sys.argv[1:] else main())` — down to `verify_on_disk`, where
`scripts/retire-legacy-commands.py:194` read `mod.read_text(encoding="utf-8", newline=None)`
and raised `TypeError: Path.read_text() got an unexpected keyword argument 'newline'`. The
`newline` parameter of `Path.read_text()` is **Python 3.13+**; AGENTS.md §5 pins `python3.12` and
the host is 3.12.16, so the self-test crashed for everyone on the floor the repo declares. The
bare run exits 2 (usage: `--module` is required), which is how it hid for two rounds.

**Defect 2 — a self-test that graded this checkout instead of a fixture.**
`python3.12 scripts/classify-finding-reachability.py --self-test` exited 1 on `the desktop list
is non-empty expected True, got False` and `the desktop registers the email commands expected
True, got False`. The cases called the no-arg form of
`scripts/classify-finding-reachability.py:173` — `def shell_registrations(root=None):` — which
reads the real `apps/desktop-tauri/src/lib.rs` (`scripts/classify-finding-reachability.py:87`
names it in `SHELL_HANDLERS`). A concurrent lane is mid-refactor of that file (the untracked
`apps/desktop-tauri/src/{app_builder,app_setup,setup_cloud,setup_daemons,setup_lan,setup_local_api}.rs`
siblings), so the registration moved and the expectation no longer held. The root parameter has
existed since r166 so a fixture's shells answer a fixture finding —
`scripts/classify-finding-reachability.py:184` — `base = REPO if root is None else
os.path.abspath(root)` — and `report()` already passes it
(`scripts/classify-finding-reachability.py:298` — `shells = shell_registrations(root)`); only
the self-test's five cases ignored it.

**Fixes.** `scripts/retire-legacy-commands.py:198` is now `back = mod.read_text(encoding="utf-8")`
with the floor written above the call; the kwarg is the 3.12 default anyway (universal-newline
translation IS `newline=None`), the change is behaviour-preserving, and a repo-wide
`read_text(` census over `scripts .agents apps crates platform modules foundation` found no
other `newline=` occurrence. The five shell cases now write their own two `lib.rs` fixtures and
call `scripts/classify-finding-reachability.py:400` — `shells = shell_registrations(tmp)` — with
the desktop fixture registering `save_report_schedule`, the tablet fixture not registering it,
and `start_and_store` called outside the desktop list so the discriminator still binds.

**Verification, all at the committed state.** Both self-tests exit 0 (13 cases and 11 cases + a
4-case shell ladder). Neither repair weakened its detector: `--skip 38 --limit 1` reports
`classify-finding-reachability.py  graded_ui_src  KILLED  exit 0 -> 1` and `--skip 117 --limit
1` reports `retire-legacy-commands.py  load_leg  KILLED  exit 0 -> 1`, both 0 SURVIVED. Full
sweep (job `bash-d8b55333ee394509`, /tmp/kasirmu-sweep-r20.log): 119 checker(s), 0 SURVIVED, 118
killed, 1 RELOCATION-SENSITIVE (`verify-migration-column-types.py`), 0 NO MUTATABLE, **0 PATH
ALREADY RED** — the first clean table in this sweep's history. Meta gates:
`verify-selftest-sweep.py`, `verify-selftests-wired.py` and `check-gate-runners.py` all exit 0.

**Coverage ledger.** Areas 1-10 all harvested; this round is a tooling re-visit that closes the
two rows the round-19 ledger left open, so the sweep now has **no** red row and no unhunted
area. The open owner-design items are unchanged: UPDR-01's wiring, PLG-LINETARGET-01.


### Round 21 (executed 2026-12-10) — tooling: the meta sweep's name-family census left three checker self-tests unrun

**Charter.** The round-20 journal entry named this and deferred it: "Widening that census is a roster
decision, not a repair." Round 21 runs the decision.

**What was measured.** `scripts/verify-selftest-sweep.py` reported `105 self-test(s) across 107
checker(s)` beside `scripts/verify-selftests-wired.py`'s `109 of 111 checker(s) in scope`, and the
difference was exactly three files carrying a `--self-test` no meta gate runs:
`scripts/census-checker-contracts.py`, `scripts/census-orphan-modules.py` and
`scripts/classify-finding-reachability.py`. The cause is a regex shape, not a tree fact:
`scripts/verify-selftest-sweep.py:78` admits `^(?:verify|check)-` where
`scripts/verify-selftests-wired.py:150` admits `^(?:verify|check|classify|census)-`. Round 18/19's red
`scripts/classify-finding-reachability.py` lived inside this blind spot.

**Fix.** Commit `3a2cf50e3` — the families now match, the three were run by hand first (all exit 0, the
widening order the file's own 2026-10-24 note already requires), and the census note names which three
and what the gap cost.

**Verification.** `108 self-test(s) across 111 checker(s); 3 declare none and were skipped` at exit 0;
sweep self-test exit 0; wired gate unchanged at 109 of 111; sabotage slice `--skip 77` reports
`verify-selftest-sweep.py  checkers  KILLED  exit 0 -> 1`.

**Not a defect, recorded so it is not "fixed" later.** `scripts/check-replay-fork.py` declares no
`--self-test` because its self-test is the sibling `scripts/test-replay-fork.py`, which the wired gate
counts as invoked by a runner; the sweep's third skip is therefore correct. A declaration-skew probe
over all 111 in-scope files returned an empty set.

**Open owner-design items unchanged:** UPDR-01's wiring, PLG-LINETARGET-01.



### Round 20 (executed 2026-12-10) — tooling: the gate whose unreadable-index refusal crashed

The sweep's one `RELOCATION-SENSITIVE` row. A checker whose self-test cannot run from a copy cannot have its detector measured, so the row is a hole in the kill table, not a curiosity — and it had been there for two rounds.

**Harvest.** `scripts/sabotage-selftests.py` judges relocation by staging the UNMUTATED file into a temp root and running its `--self-test` from there (scripts/sabotage-selftests.py:1279-1286). A self-test that still cannot run from that path gets its own verdict instead of lending its failure to a mutant. The row named `verify-migration-column-types.py`; the previous round's summary mis-attributed it to `scripts/prove-ladder-kills.py`, and the sweep log at /tmp/kasirmu-sweep-r21.log settles it. The in-place `--self-test` is green (8 green, 6 CAUGHT + 2 CLEAN, LADDER OK 7 rungs); the staged copy is exit 2 with three red cases — which is the tell that the cases, not the gate, own the checkout.

**Red (measured, before any edit):** from a staged copy — `MISSED --roots crates crates/kasirmu-core/migrations: refused … saw exit 2, reason printed=False`; `MISSED no root argument … saw exit 2, scanned=-1`; `MISSED --staged-only outside a checkout … saw exit 1, index named=True, verdict printed=False`. That third one is a product defect, not a coupling: `--staged-only` from the same copy prints `UnboundLocalError: cannot access local variable 'proc'` and **exit 1**.

**Green.** `staged_migration_paths` (scripts/verify-migration-column-types.py:347) had two `except Exception` handlers of the same type; the unreachable second one (naming `ROOT` instead of the `base` it was handed) was the one that returned `None`. The reachable first printed the error and fell through to `proc.stdout` with `proc` unbound. Collapsed into one handler that prints and returns `None`, so `main()`'s existing branch (`staged is None` → `refuse(..., index_unreadable=True)` → return 2 at :753-756) does what it was written to do. Cases (2) and (7) then pinned both worlds: (2) takes two absolute `tempfile.TemporaryDirectory()` roots the fixture owns, so its mutation is still killed anywhere; (7) is CLEAN in a checkout and, beside a copy, exit 2 naming the absent migration root with no count line — never a vacuous `ok:` over zero files.

**Why the code mattered:** exit 1 in this family means "a migration has a float column". A missing git index is not that, and answering it with 1 is the same impersonation the file's own `refuse_roots` docstring exists to prevent. The two-handler shape is unique in the family (a repo-wide `except Exception` census over scripts/ returned no second same-type pair).

**Prove the repair is pinned:** a scratch mutant (`return None` → `return set()`, an unreadable index read as an empty one) reddens case (8) from a copy — `saw exit 0, index named=True, verdict printed=True`, 7 green / 1 red, exit 2 — and that mutation is invisible from a checkout, so the copy world is where the fix is proved.

**Verify (exit codes from unpiped runs):** self-test in place exit 0 (8 green, LADDER OK 7 rungs); the same self-test from a staged copy exit 0 (8 green = 8 CAUGHT); whole-tree exit 0 (84 migration file(s), 13 float hits all exempt) and `--staged-only` exit 0 (0 of 84) — both unchanged; `--staged-only` from a copy exit 2 with the refusal and no traceback; `scripts/sabotage-selftests.py --skip 62 --limit 1` → `verify-migration-column-types.py strip_comments KILLED exit 0 -> 2`, 0 SURVIVED; the full sweep after the repair → 119 checker(s), 0 SURVIVED, 118 killed and 0 RELOCATION-SENSITIVE (was 1), 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED.

**Coverage ledger:** areas 1, 2 (twice), 3, 4, 5, 6, 7, 8, 9, 10 all harvested; the tooling family (area 8's own detectors) is now on its fourth repair round — TOOLING-SYMLINKGUARD-01, SABOTAGE-FIRSTFUNC-01, TOOLING-REDCHECKER-01, TOOLING-SELFTESTGAP-01, TOOLING-INDEXREFUSE-01.


---

### Round 22 (executed 2026-12-11) — plugin surface: `oz.apply_discount`'s target was never validated, and the checkout dropped the second queued discount

The silent half of PLG-LINETARGET-01, which stays OPEN as owner design (a per-line discount
field in the money model and the receipts). Findings entry **PLG-QUEUEMONEY-01**; journal
entry "The queue that settled a sale by dropping the second instruction". Two commits:
`5c2a16b59` **fix(plugin)** and `1ff5c3f3f` **fix(bridge)**.

**The defect.** `docs/guides/developer/plugin-guide.md:175` publishes `oz.apply_discount(target,
percent)` — "Queue a discount: `"cart"` or `"line:<SKU>"`; `percent` must be 0–100" — and `:213`
shows the call an author writes. The percent has been validated at the binding since P0-5
(`is_supported_discount_target` at `crates/kasirmu-plugin/src/manager.rs:399`, inside the `cart:write` gate); the **target never
was**, and the money decision at `crates/kasirmu-bridge/src/pos/checkout.rs:762` was
`if let Some(pd) = plugins.drain_pending_discounts().into_iter().next()` (now `let queued = plugins.drain_pending_discounts();`, `crates/kasirmu-bridge/src/pos/checkout.rs:774`). Four silent paths: a
second queued discount deleted with no error and no log; a queued discount overwriting the
legacy hook's (`docs/guides/developer/plugin-guide.md:188` — `apply_discount` returning `(lines_json) → {percent, label}` — collected at `plugins.apply_discount(&lines)`, `crates/kasirmu-bridge/src/pos/checkout.rs:743`); a `line:<SKU>` target applied to the whole
basket; and any spelling accepted at the binding, so `"cartt"`, `"Cart"`, `"line:"` or `""`
silently became a cart discount. The model has exactly one discount (`foundation/src/cart.rs:227`
→ `foundation/src/sales.rs:226-227`), so "first wins" was never a decision this code was
entitled to make — it was a silent loss of a percent.

**Red, verbatim.** `called Result::unwrap_err() on an Ok value: PluginManager { .. }` and
`called Result::unwrap_err() on an Ok value: ()` at the binding; at the checkout,
`the checkout settled sale 01a2610e-… instead of refusing; a plugin instruction was silently
applied`.

**The two halves.** `is_supported_discount_target` refuses anything but `"cart"` or
`"line:<SKU>"` with a non-empty SKU, returning `mlua::Error::RuntimeError("oz.apply_discount:
target must be \"cart\" or \"line:<SKU>\", got {target:?}")` — the same binding-side failure the
percent check has always used. The bridge drains into `let queued =
plugins.drain_pending_discounts();` and every silent path becomes a `BridgeError::Invalid` that
names itself (`the plugin queue holds {} discounts (...)`, `oz.apply_discount was queued with
target {:?}; this checkout can only honour \"cart\" ...`, `the plugin produced a discount twice —
once from the legacy apply_discount hook and once from oz.apply_discount`). The PLG-DLABEL-01
label rule (`"Lua Rule"`) and the percent range check are unchanged, so neither the receipt
text nor the arithmetic a plugin could already reach moved.

**Fixture moves (intent-preserving).** `fire_event_with_registered_hook_executes` ("custom" →
"cart"), `create_isolation_pair` ("from-a"/"from-b" → "line:from-a"/"line:from-b") and
`hook_order_is_deterministic_by_plugin_id` ("from-zebra"/"from-alpha" → "line:from-"): their
targets are incidental to what they test (dispatch, isolation, ordering) and the per-plugin
SKU keeps each discriminator distinct. One iteration paid at the binding: the first fixture
named the plugin `format!("bad-target-{target}")`, so the whitespace target produced
`plugin name 'bad-target- ' is invalid — use lowercase letters, digits and hyphens` — a manifest
error, not the binding's refusal — and the loop now indexes the cases
(`bad-target-{index}`).

**Verify (exit codes from unpiped runs).** `cargo test -p kasirmu-plugin --lib` → 242 passed /
0 failed (239 before, +3). The FULL `cargo test -p kasirmu-bridge --lib` → 1603 passed / 0
failed / 1 ignored, 1126.7s. `rustfmt --edition 2024 --check` on all four paths → 0 diffs after
one formatting iteration (the const array and one `unwrap_err` chain wanted rustfmt's own
single-line forms; formatted ONLY my files). `cargo clippy -p kasirmu-plugin --all-targets --
-D warnings` and `cargo clippy -p kasirmu-bridge --all-targets -- -D warnings` → exit 0.
`bash scripts/wtree-guard.sh check` → "nothing claimed" before each commit, `git show --stat`
after.

**Still open, deliberately:** PLG-LINETARGET-01 (owner design). The register entry is drafted in
`docs/records/findings/audit-open-findings.md` but cannot be committed while that file holds
another lane's uncommitted area-table rewrite (§7.3).

**Tree hygiene note.** This file carried two consecutive identical
`## 11. Acceptance — what earns `done-`` headings (another lane's earlier insert); the
duplicate was removed while applying this row, with nothing deleted but the repeated line.

### Round 60 (executed 2026-12-12) — tooling: the caller-held door claim became a census

The transaction-door gate grades its four doors and accepts 89 of them in a baseline.
Four of the 89 are a different shape: they hold TWO statements, so autocommit really does
lose atomicity there, and their own doc comment says the caller must already hold a
transaction. That claim had never been graded by anything. `--callers` in
`scripts/check-write-transactions.py` resolves every production call site of every
multi-write door fn and grades the one thing the note claims — does the caller open a
transaction BEFORE the call? — with kinds own-tx / param / self / no-tx, only the last
failing, a `multi_fns: 1` population floor, and exit 1 folded into the census verdict.
Over HEAD 50f8871eb after the fix: 2 multi-write fns, 6 protected call sites,
0 unprotected; the door census itself is unchanged (core-db door 89 = 85 single +
4 multi). Two commits: `c0586020d` (the mode, +396/-2) and `50f8871eb` (the registers,
the dev-ci comment saying why it is not a CI step, the stale ADVISORY sentence in
check.sh removed). The self-test is 45 directions, up from 38.

NEXT UNIT (not owner design): the 85 single-statement doors are settled — a single
autocommit statement is its own SQLite transaction, so it is not an atomicity gap and
needs no repair. The open work is the conn-param bucket (30 sites): the census cannot see
the caller by construction, and this round proved the shape of the instrument that can
(a caller census over the whole production population). Apply it to a named sample of
the 30 — image_refs and offline first — and record each call site found, accepting a
repair only when the transaction opens BEFORE the write.

### Round 23 (executed 2026-12-11) — gate health: `check.sh` was red at step 11 from four committed lint failures

`bash scripts/check.sh` fail-fast stopped at `11. checking clippy workspace... FAIL` (`/tmp/k-r22-check.log`, `CHECKSH_EXIT=1`) after ten green steps — a log four lines long that read as a flake. Nine errors in four committed, clean test files (`git status --porcelain -- <path>` empty on each, which is what made the repair mine to make):

- `modules/sales/src/repository_tests.rs:247` — `needless_borrow` on `matches!(err, SalesError::Validation { ref field, .. } if *field == "status")` (landed by `1f8a757a6`, `595143a7f`).
- `apps/desktop-tauri/src/commands/sync_test_pins.rs:84`, `:88` — `bool_assert_comparison` on `assert_eq!(f(), true, "a recorded resolution is a success")` and the `false` twin (landed by `4039a45f4`).
- `apps/mobile-tauri/src/commands/sync_tests.rs:944`, `:949`, `:953` — the tablet's copy of the same three asserts.
- `crates/kasirmu-api/src/routes/sales_tenant_tests.rs:171`, `:182` — `needless_borrows_for_generic_args` on `&[&id]` and `&[&id, TENANT_A]`.

**Why it survived:** clippy is a pre-push gate by policy (AGENTS.md §5.2) and `.githooks/pre-push` runs only `cargo check --workspace` + rustfmt, so no landing lane ran it; the only two readers are the fail-fast local gate (`scripts/check.sh:178`) and `dev-ci.yml#cargo-clippy`, a job whose `scripts/gates.json:205` status is `required` — so the branch's CI has been red.

**Repair** — a spelling change, no behaviour: `assert!(x, "msg")` / `assert!(!x, "msg")` replace the literal-bool `assert_eq!` twins (the value moves into the failure text instead of a diff), and both `&[...]` borrows drop (`&[&str; 1]` and `[&str; 1]` both implement rusqlite's `Params`). No production code, no assertion weakened, dropped or re-scoped.

**Verified** (exit codes from unpiped runs): per-crate `cargo clippy -p <crate> --all-targets -- -D warnings` exit 0 on all four (the sales one was 101 before);
the whole-workspace spelling `cargo clippy --workspace --all-targets --all-features -- -D warnings` exit 0 in 36.57s — the lane AGENTS.md §5.2 assigns to the agent alone, which is green too, so neither clippy lane is red at this commit; `cargo test -p modules-sales` exit 0 (34 + 6 passed), `cargo test -p kasirmu-api --lib a_sale_booked_by` 3 passed, both `only_a_missing_row_reports_a_conflict_as_already_resolved` 1 passed; `cargo fmt --all -- --check` exit 0; then `/tmp/k-r22-check5.log` shows `11. checking clippy workspace... PASS (4s)` and the next red, `12. checking rustdoc (deny warnings)... FAIL` on `apps/desktop-tauri/src/lib.rs:9` (unresolved link to `AppState`) — caused by another lane's dirty in-flight extraction of `app_builder`/`app_setup`/`setup_cloud` from that file, left untouched. **Round-lead lesson:** a fail-fast gate suite says "red at step N, silent about N+1..226", so the honest health statement is a count of green steps, not "one failure"; and every re-run costs a whole-workspace clippy, so the scoped `-p <crate>` reproduction comes first and the full run only confirms. The findings-register draft is parked at `/tmp/k-r22-findings.md` because `audit-open-findings.md` still carries another lane's uncommitted edit.


### Round 24 (executed 2026-12-11) — gate health: the UI suite was red at HEAD from one stale comment citation (UI-CITEDRIFT-01)

Running the gates nobody runs (round 22's follow-up) turned up a second red, this time in `cd ui && npm run test`:
1 failed / 13143 passed across 828 files, the failure being `featureCommentPaths.test.ts:780`
(`no cross-file line citation points at a blank or past-EOF line`) with five offenders.

The rule under test is `ui/src/__tests__/featureCommentPaths.test.ts:750-753`: a cross-file citation whose target line is past EOF or holds only
punctuation (`}`) cannot be what the comment means to cite. Five comments broke it:

- `ui/src/features/sales/widgets/HourlyHeatmapWidget.tsx:45` cites `crates/kasirmu-core/src/db/reports_tests.rs:2494`, which reads `}`.
  MINE AT HEAD: both files clean at HEAD, so the citation was wrong in the commit. The test it names,
  `fn hourly_heatmap_shifts_hours_with_store_timezone()`, sits at `:2824`.
- `ui/src/api/browser.ts:80` cites `apps/mobile-tauri/src/lib.rs:1204`; `ui/src/features/reports/DebtRemindersCard.tsx:356` cites
  `apps/desktop-tauri/src/lib.rs:1832`; `ui/src/features/settings/hooks/useBackupStatus.ts:72` cites `:1411-1412`;
  `ui/src/features/settings/screens/LocalApiScreen.tsx:7` cites `:1296-1349`. NOT MINE: all four target the two `lib.rs` files another lane is
  extracting (desktop 148 lines on disk vs ~1832 at HEAD). Their current homes are `apps/desktop-tauri/src/app_builder.rs:78-81`,
  `apps/desktop-tauri/src/app_builder.rs:499`, `apps/mobile-tauri/src/app_builder.rs:242` and `apps/desktop-tauri/src/app_setup.rs:272`
  — all inside files that are not yet committed, and `resolveCitedFile` SKIPS a citation whose target path does not exist
  (`featureCommentPaths.test.ts:729`), so re-pointing them today would un-grade them rather than fix them.

Repair: the REP-03 citation re-pointed to `:2824` (`fn hourly_heatmap_shifts_hours_with_store_timezone() {`), committed as `42259b1b6`
`fix(ui)`. Scoped re-run shrank the offender list from five to exactly the four that belong to the other lane (1 failed | 4 passed
in that file). `npm run lint` and `npm run typecheck` exit 0 unchanged.

Two notes for the next round: (a) `scripts/wtree-guard.sh check` now exits 1 when nothing is claimed — the loop is `own` → edit → `verify` →
`check` → commit → `release`; (b) the findings-register entry is parked again because `audit-open-findings.md` still carries another lane's
uncommitted 74/1 edit.




### Round 26 (executed 2026-12-11) — gate health: four UI citations pointed into another lane's in-flight extraction

Round 24 repaired UI-CITEDRIFT-01, the one citation that was a real defect at HEAD. Four
more offenders remained and belonged to no one: both `apps/*-tauri/src/lib.rs` files are being
extracted into `app_builder.rs` / `app_setup.rs` / `setup_local_api.rs` by another lane
(all three still untracked), so in the working tree every one of the four numbers is past
EOF. The check grades the WORKING TREE, so a citation true of the committed tree fails
while the extraction is in flight, and the UI gate stays red for a defect nobody owns —
which masks the next real failure exactly as TOOLING-GATERED-01 records for `check.sh`.

Rejected, with reasons so they are not re-tried: re-anchoring to the files' new homes would
have been a guess with no verification (and `resolveCitedFile` cannot even resolve a path
that is not committed); skipping uncommitted paths exempts the target of every legitimate
working-tree check; escaping on an unsigned stamp asserts an exemption but cannot name the
tree it promised.

Landed instead on the escape hatch the test already carries: `HISTORICAL_STAMP`.
The regex lives at `featureCommentPaths.test.ts:57`
and the use site at `:731-735` exempts a citation whose surrounding +/-2 lines carry
`AS OF <sha>` or `fixed <sha>`, because such a citation points at a REVISION, not at the
working tree —
which is what these four became. `5da4a3aa3` (docs(ui), 4 files, +4/-4) adds
four one-word insertions naming revision `749a9fa19`, whose tree still holds all four
numbers (0 commits in `749a9fa19..HEAD` touched either `lib.rs`; both still measure 1974 and
1558 lines at HEAD).

Verified after the commit: `featureCommentPaths.test.ts` 5 passed,
`cd ui && npm run test` exit 0 (829 files / 13144 passed / 3 skipped / 1 todo), typecheck
exit 0, lint exit 0. The obligation the stamps create is recorded in the journal entry and
in the grep `grep -rn 'AS OF' ui/src`: the lane that lands the extraction re-points all
four, to the homes measured 2026-12-11.


### Round 25 (executed 2026-12-11) — gate health: a source-comment citation census, and six
past-EOF citations repaired

- Charter: the UI-CITEDRIFT-01 class (a comment citation at a blank or past-EOF line) had no
  source-side gate — `ui/src/__tests__/featureCommentPaths.test.ts` covers `ui/` only — so the
  class's size was unknown. A census came first: `git ls-files` source files, comment lines
  only, the `path.ext:N[-M]` shape, a resolver that tries the repo root, the citing file's parent
  and grandparent, then a UNIQUE path-suffix match, and grades the cited line.
  Measured: **3710 files, 24 EOF citations, 83 punctuation-only citations, 350 unresolvable by
  design** (log /tmp/k-r25-stale.log). Two discarded resolver shapes are recorded because they
  read 13/25 and 164: the suffix rule is load-bearing.
  Six real-drift citations repaired, each verified against the line that actually holds the named
  fact: `apps/mobile-tauri/src/commands/features.rs:61` → the desktop fn at
  `apps/desktop-tauri/src/commands/features.rs:95`; `apps/desktop-tauri/tests/gate_audit.rs:118` →
  `crates/kasirmu-bridge/src/data/restore.rs:191` (the SETTINGS_EDIT line; `data.rs:1044` only
  re-exports it); `scripts/db/generate-pg-migration.py:471` →
  `crates/kasirmu-api/src/pg/memos.rs:238` (the memo_recipients INSERT; `pg.rs` is a module file
  now); `scripts/verify/verify-ipc-parity.py:4285` → `crates/kasirmu-bridge/src/pos/cart.rs:426` (the
  SALES_PROCESS gate; the fn is at `:420`, `pos.rs:150` only re-exports it);
  `apps/desktop-tauri/src/commands/topology/topology_command_tests.rs:2755` →
  `crates/kasirmu-bridge/src/topology/commands.rs:586` (its `:573` anchor still holds); and
  `ui/src/api/file-bridge.ts:27` reworded, because `tauri-plugin-fs` is not vendored here and its
  `src/commands.rs` path shape resolved to an unrelated 82-line file.
- The 18 EOF rows left are dirty-tree artifacts of two other lanes (10 into
  `apps/{desktop,mobile}-tauri/src/lib.rs`, 6 into `KdsScreen.tsx`, 2 from the dirty
  `apps/mobile-tauri/src/commands/refunds.rs`). None is repairable now, and a working-tree gate
  would echo them forever — the round-26 `AS OF` stamp is the escape hatch.
- Follow-up (named, NOT done): a gate-ready census must grade the whole RANGE rather than the
  first line, and read HEAD rather than the working tree. Committing today's probe would put a
  new red gate on a healthy tree, which is the C25 trap again.
- Verification: `python3.12 scripts/verify/verify-ipc-parity.py --self-test` exit 0 (29 cases + 72 extra
  guards); `cargo check -p kasirmu-app --tests` exit 0; `cargo check -p kasirmu-mobile --lib`
  exit 0. Commit `a130e79d9` docs(citations) — 6 files, +6/-6 — through the
  wtree-guard own → verify → check → commit → release loop.


### Round 27 (executed 2026-12-11) — gate health: the citation census made gate-ready, 29 citations repaired

- Charter (round 25's named follow-up, carried through round 26): make the source-comment
  citation census gate-ready — read HEAD, grade the whole RANGE, separate
  historical-by-design from real drift. Scratch census `/tmp/k-r26-census3.py` (write tool): the
  citing file is read from the working tree, its target from `git cat-file --batch` fed over
  STDIN (`git cat-file --batch` refuses the argv form with `fatal: batch modes take no arguments`),
  the target list from `git ls-tree -r HEAD --name-only` (5660 entries). The batch stream must
  be parsed as BYTES — a text-mode parse mis-aligns. Grading: past-EOF; punct-only WHOLE range
  → EOF-class unless the citation carries a historical marker; a single punct line → OK when any
  code-ish symbol from the citing line (backticked spans + camelCase/snake_case tokens) sits
  within WINDOW 8; HIST = /(Moved verbatim|Extracted verbatim|moved out of|AS OF <7-hex>|fix(?:ed)?
  <7-hex>)/ tested on the citing line AND its predecessor. Resolution: repo root, the citing
  file's parent and grandparent, then a UNIQUE-suffix match; ambiguous or foreign stays
  unresolvable and is not graded.
- Measured at the committed state: citations 2369, resolved 1713 pairs, blobs 605, graded
  **EOF 0 / HIST 10 / PUNCT 107 / symbol-anchored 15 / text-and-range OK 2030**.
- **Round 25's attribution was wrong for six of its 18 EOF rows.** The 10 HIST rows quoting
  `KdsScreen.tsx:718-855 / :967-1081` are deliberately stale records of an extraction
  (`KdsScreen.tsx` is 717 lines at HEAD AND on disk), not dirty-tree artifacts. A census that
  cannot tell "a record of a move" from "a number that drifted" reports the second kind forever.
- Twelve drifted citations closed in `c044c69c7` + `11458097a1` (round 26): a malformed range
  (`features/gift-cards/GiftCardsScreen.tsx:336-27` → `:336-337`), the license settings lanes
  (`license.rs:590-591` → `:664-665`), the Free-tier audit guard
  (`db/audit_security.rs:344-345` → `:400`), and the two `db/tax.rs` citations the tax module
  split made wrong (`db/tax/rates.rs:162` / `:208`; `db/tax/scopes.rs`).
- Round 27's tool is a candidate generator, not a corrector. `/tmp/k-r27-propose.py` parses the
  census's PUNCT section (regex `^([^ ]+):(\d+) -> (.+?):(\d+)\s+target: ?(.*)$` over
  STRIPPED lines — the ` ?` is load-bearing because an empty target reads `...:589  target:`),
  resolves each target by unique suffix, and keeps a row as drift ONLY when a candidate has
  exactly ONE occurrence in the file and none within WINDOW 8. 121 rows parsed, 108 targets
  resolved, **8 drifted with a unique symbol**. The automation proposes; a reader decides — both
  rejections were right: `check-cite-lines.py` deliberately cites the FAILING spelling as a worked
  example, and it is another lane's dirty file.
- Seventeen re-anchors in 11 files, commit `6e7a7ce9f` docs(citations): the PosScreen cluster
  (`handlePaymentComplete` :809 → `:960`; the Escape cascade :2001 → `:2087`; `promotionIds`
  :2210 → `:2594`; `resetCart` :1819 → `:2393`; the three restaurant settings keys
  :918/:824/:884 → `:1806/:1673/:1763`; `lookupByBarcodeScoped` :290 → `:747`), `format_money`
  (`receipt.rs:251` → `:350`), `voided_sales_summary` (`sales_summary.rs:239` → `:354`), the
  `pickLogoFileScoped` caller (`AppearanceSettings.tsx:134` → `:179`), `PaymentModal.tsx:562` →
  `:748`, the `sales_checkout.rs` pair (:549 → `:794`, :86 → `:122`, the doc-comment site), and
  the `useBarcodeScanner` shape citation, which is NOT a re-anchor: `7fc74552c` retired the
  no-session arms, so :63/:83 no longer exist and the scoped calls sit at :73/:84 — applied as
  the HIST form `:63 and :83 AS OF 7fc74552c^`, verified true against
  `git show 7fc74552c^:ui/src/features/sales/useBarcodeScanner.ts`, not a decorative stamp.
- Verification: `cd ui && npx vitest run` on all six edited test files → 223 passed / 1 skipped
  (6 files); `python3.12 scripts/verify/verify-ipc-parity.py --self-test` exit 0 (29 cases + 72 extra
  guards, 199 assertions); census re-run EOF 0, PUNCT 121 → 107. Both citation commits went
  through the wtree-guard own → verify → check → commit → release loop, `git show --stat`
  verified, `git status --porcelain --` EMPTY on all 18 paths afterwards.
- Remaining population (next round): PUNCT 107, a long tail of 1-2 rows per file across ~110
  citing files. Only 8 carried a uniquely-located symbol; most are prose pointers or
  function-level citations whose definition moved further than the window. A gate-ready version
  must also read HEAD rather than the working tree — a working-tree gate echoes another lane's
  dirty tree forever, which is the C25 trap again.
### Round 28 (executed 2026-12-11) — tooling: the citation census learned the record form, sixteen drifts repaired

**Charter (round 27's named follow-up).** The `PUNCT 107` long tail could not be classified
while the census misread records of moves as drift. Fix the classifier first, then work the
tail by hand, because the automation cannot guess.

**The census defect (scratch `/tmp/k-r28-census.py`, still not a gate).** The single-line
punct branch graded by the symbol-window rule alone and never tested `HIST`, and the
`HIST` vocabulary lacked the `-> was <path>:<n>` arrow form the repo writes. Both fixed:
the branch tests `HIST` on the citing line and its predecessor first, and the pattern
gained the arrow form. **Three rows were then proved records, not drift** — `kdsDensity.ts:9`
and `KdsSettingsConversions.test.ts:26` both record the `settings.density <= 2 ? ' kds--compact' : ''`
ternary extracted into `compactClass(density)` (`git grep -n 'd <= 2' HEAD` returns one hit,
the test's own record line), and `scripts/verify/verify-ipc-parity.py:199` was already stamped
`AS OF 7fc74552c^` and was still misread.

**Repairs.** `ui/src/features/kds/kdsDensity.ts:9` gained `(extracted verbatim)`, the one
HIST wording the census already knew. Fifteen citations re-anchored in ten files, each
verified symbol-by-symbol against `git show HEAD:<path>` before the edit:

* `ui/e2e/helpers.ts` (the move destination list filter), `restaurant-cart-line-course.spec.ts`
  and `restaurant-course-firing.spec.ts` (one row each: the course-bar section gate and the
  Escape-cascade document listener).
* `restaurant-table-merge.spec.ts` (3 rows: the candidate list :572 -> :841, the
  `if (!srcBill || !destBill) return;` guard :589 -> :859, the three-step transaction
  :616-632 -> :912-930).
* `restaurant-table-move.spec.ts` (2 rows: :1373 -> :728, :1154 -> :2294),
  `restaurant-table-release.spec.ts` (:1129 -> :2119),
  `restaurant-tables-print-bill.spec.ts` and `restaurant-tables-toolbar.spec.ts`
  (the ARIA-modal pair :1972 -> :2030 and the active-bill guard).
* `ui/src/__tests__/PosScreenCoreFlow.test.tsx` (3 rows: `CartPanel.tsx:961` -> `:1054`
  twice, and `CourseSelectorBar.tsx:37` -> `:69` for the `.pos-cart-course-bar` element),
  `ui/src/features/sales/PosScreen.tsx` (1 row).

**Verification.** `npx eslint` over all ten files -> exit 0. `npx vitest run
src/__tests__/PosScreenCoreFlow.test.tsx` -> 42 passed / 1 skipped. Census at the
committed state: 2370 citations / 606 blobs / EOF 0 / HIST 13 / PUNCT 92 / symbol-anchored
15 / text-and-range OK 2043, from 107 / 2016 at the round's start.

**Deliberately not done.** Three rows refused rather than guessed: the two
`check-cite-lines.py` worked examples of the DRIFTED class, and
`CartPanel.test.tsx:196`'s sibling `:2249` whose promotions-modal anchor could not be
confirmed (`appliedPromotions` lives at PosScreen.tsx:339/449/498). The census stays a
probe, not a gate — committing it would arm a red gate against a tree with 92 open rows.


### Round 29 (executed 2026-12-11) — tooling: fifteen more census drifts, two of them claims

**Charter.** The `PUNCT 92` tail needed one human verification per row. Build the triage
that makes each verification a read rather than a search, then work the batch.

**The triage.** `/tmp/k-r29-detail.py` (probe, not a gate) resolves each row's target
against the HEAD file list, removes the target's own stem from the symbol set, and prints
the citing line beside the target lines and every distance-sorted symbol hit. Distance
histogram over the 39 rows that had a target-resident symbol: 14 within 60 lines, 25
further, and a long tail past 400 — which is how the two clusters were separated from
the noise.

**Repairs (13 files, +28/-23).** `location_resolver.rs:130` -> `:139`;
`kasirmu-crypto/src/lib.rs:989` -> `:1006` (two sites); `db/provisioning.rs:596` ->
`:394`; `api/settings.ts:296` -> `:311` and `:347` -> `:355`; `ui/src/api/settings.ts:190`
-> `:289`; `KdsMainContent.tsx:102` -> `:103`; `KdsScreen.tsx:427` -> `:493`, `:181` ->
`:187`, `:393` -> `:440`; `PaymentModal.tsx:1218/:1219` -> `:1404/:1405`;
`pg_daemon.rs:760` -> `:1052`; `WorkspaceHome.tsx:549/:552` -> `:697`.

**The two claims their targets overtook.** `RetailPosScreenInteractions.test.tsx` said
`handleHold` had no in-flight guard; `holdingRef` exists now (RetailPosScreen.tsx:1510)
and the production comment records the round-126 measurement. `useLocalPaymentRails.test.ts`
said PaymentModal rendered `open_bill`/`credit` unconditionally; F16 added a
`coreRailWithheld` read for both (PaymentModal.tsx:161/:162), so the divergence lives in
`visibleMethods` (useLocalPaymentRails.ts:202) now. Both were corrected with an `AS OF
2026-12-11` record rather than a silent rewrite, and both suites still pass, because each
test pins an OUTCOME, not the mechanism it was written against.

**Verification.** `npx eslint` (8 files) exit 0; `npx vitest run` (7 suites) 242 passed /
0 failed; `cargo check -p kasirmu-mobile --lib` exit 0. Census: `PUNCT` 92 -> 77, OK
2043 -> 2060, EOF 0 and HIST 13 unchanged.

**Deliberately not done.** The 21 ambiguous-or-unresolvable targets need a resolution
decision first; the two `check-cite-lines.py` worked examples stay untouched.



### Round 30 (executed 2026-12-11) — tooling: seventeen more census drifts, one mis-scoped and one duplicated

The `PUNCT` tail was worked one human verification at a time. The census reads the
whole repo and grades each source comment's `path:N` by what its target line actually holds
(its symbol-window rule is `WINDOW = 8`). A citation to a NON-punctuation line
always grades acceptable, so the
`text/range OK` bucket is structurally blind — which is why this pass was a hand
verification against `git show HEAD:<path>` rather than another census re-read.

**Repaired (commit `42e23028e`, 12 files, 24 insertions / 24 deletions).** Seventeen
coordinates across twelve files, every one measured at HEAD before the edit:

- `crates/kasirmu-bridge/src/auth.rs` — the two `subscription.rs` citations were
  MIS-SCOPED, not merely stale: the bridge has its own `crates/kasirmu-bridge/src/subscription.rs`
  and the resolver binds the bare name to it, but the two functions named
  (`compute_max_ledger_timestamp` at `crates/kasirmu-core/src/subscription.rs:339` with its MSL-32
  comment at `:340-347`, `is_within_grace_period_for_connection` at `:424`,
  `effective_tier_for_connection` at `:715`) live in the CORE file. Re-scoped.
- `crates/kasirmu-crypto/src/lib_tests.rs` — `base64_encode` at `crates/kasirmu-crypto/src/lib.rs:1006`
  and `base64_decode` at `:1012`, where the file had carried `:989` and `:994` (inside the
  decrypt arm). The identical defect in the sibling test file was already paid by
  `f870d22df`, which had reached only the first copy.
- `crates/kasirmu-core/src/db/payables.rs:247` holds `let new_paid`, `:250` holds `checked_add`
  and `:255` the ceiling comparison, so `crates/kasirmu-core/src/db/payables_tests.rs` lost
  three stale anchors to CR-29 (`:231`, `:232` and the SUPERSEDED line's `:231`).
- `crates/kasirmu-core/src/db/assignments.rs` — `crates/kasirmu-core/src/db/staff.rs:435` is
  `pub fn require_permission_for_resource(` and `:460` the `users.role_id` fallback doc line.
- `apps/mobile-tauri/src/lib.rs:1265` and `apps/desktop-tauri/src/lib.rs:1716` both hold
  `commands::refunds::process_refund_scoped,`, re-pointing `apps/mobile-tauri/src/commands/refunds.rs` off a
  bare `lib.rs` that resolved to whichever file was nearest.
- `platform/sync/src/queue.rs` — the production apply chain:
  `apply_remote_atomic` at `platform/sync/src/lib.rs:947`, `apply_remote_atomic_full` at
  `platform/sync/src/daemon_tick.rs:954` and `platform/sync/src/pg_daemon.rs:1153` (`apply_remote_atomic_full`).
- `ui/src/app/AppLayout.tsx:396` renders `StatusBar`, and
  `ui/src/features/sales/PosScreen.tsx:1806` reads `restaurant.auto_print_kitchen`
  (`restaurant.course_firing` at `:1673`, the order-type prompt at `:1763`), fixing four
  coordinates in `ui/src/dev-mock/handlers/settings.ts`.
- `ui/src/features/sales/components/CartPanel.tsx:602` is the deduction badge button, so
  `scripts/restaurant-coverage.py` stops naming the line three hundred above it.
- `apps/mobile-tauri/src/commands/audit.rs:81` is `async fn require_audit_tier`, not the
  `csv_row` helper `apps/mobile-tauri/src/commands/registration_gate_tests.rs` had been sent to.
- `ui/src/__tests__/screenExtraction.test.ts` and `ui/src/__tests__/PosScreen.integration.test.tsx` had
  their coordinate enumerations rewritten from grep: `AppShell.tsx` mounts `<MemoBanner />` eight
  times (not seven) and `TabletAppShell.tsx` seven (not five), while the two verified
  coordinates (`ui/src/app/AppLayout.tsx:388`, `ui/src/app/TabletAppLayout.tsx:127`) were left alone.

**Left alone by design.** `ui/src/__tests__/featureCommentPaths.test.ts:489` is that test's
own worked example of the stale class (`PosScreen.tsx:891` pointing at `),`), the same
category as the two `check-cite-lines.py` `rekey.rs` examples. Repairing it would destroy the
fixture the gate is graded by.

**Verification.** `npx eslint` exit 0 on the four UI files; `npx vitest run` exit 0,
411 tests across `screenExtraction.test.ts` and `PosScreen.integration.test.tsx`;
`cargo check` exit 0 over `kasirmu-bridge` / `kasirmu-mobile` / `kasirmu-core` /
`kasirmu-crypto` / `platform-sync`. The census at the committed state moved
`PUNCT 76 -> 62` and `text/range OK 2061 -> 2075` with `EOF 0` and `HIST 13` unchanged, and all
27 re-anchored coordinates were re-read at HEAD to confirm the symbol is on the line.

**The round's own defect.** The `refunds.rs` re-anchor spans two lines and left
`desktop` at the end of one and the start of the next. The edit tool reports success
per replacement and never reads the sentence, so a multi-line re-anchor has to be read
back as prose. It was repaired before the commit; the record is in the journal.

**Remaining.** 62 `PUNCT` rows are prose pointers with no symbol to anchor on — each
needs one human verification, and a batch rewrite would be a guess. The findings
register stays parked on another lane's 141 uncommitted lines (`TOOLING-INDEXREFUSE-01`
and the round-16 restated summary), so this row and the journal carry the record.

### Round 31 (executed 2026-12-11) — tooling: the citation census's punctuation tail, twenty rows re-anchored

The last harvest of the citation census: the residual `PUNCT` bucket, whose citing lines carry
no backticked symbol, so the census's symbol-window anchor cannot fire on them. 20 repairs landed
in `c61bc6dc4` (`docs(citations)`, 16 files, 22 insertions / 22 deletions), each anchor read from
`git show HEAD:<path>` before the edit — never from the working tree, which is another lane's
in-flight `lib.rs` extraction. Census: PUNCT 62 → 44, EOF 0, HIST 13, text/range OK 2076 → 2096.

Verification: `npx eslint` over eleven changed UI files exit 0; `npx vitest run` over the five
affected suites exit 0 (369 tests); `cargo check -p kasirmu-bridge -p kasirmu-cloud --lib --tests`
and `-p kasirmu-core --lib` exit 0. Committed through the worktree guard's own/check/commit/release
loop; the pre-commit bundle-parity warnings are informational (it does not scan `ui/e2e` or
`ui/src/__tests__`).

**Rejected as unverifiable — recorded, not edited.** `crates/kasirmu-core/src/db/products_tests.rs` line 93
(`products.rs:372`: the cited `trim` exists in none of the three files the bare name resolves to, so
the citation is mis-scoped and its prose may be stale) and
`ui/src/__tests__/PaymentModalSaleFlow.test.tsx:1020` (`PaymentModal.tsx:1178, 1194, 1202`: the
tab-label construction was not located, so no replacement was invented).

**Left alone on purpose.** `ui/src/__tests__/screenExtraction.test.ts:833` is already an
`AS OF 38d64900e^` record of an extraction and is correct; the census's historical-record
vocabulary lacks that stamp (`featureCommentPaths.test.ts:57` defines it), which is a census gap,
not a citation defect. `featureCommentPaths.test.ts:404` and `:489` are the test's own worked
examples of the `DRIFTED` class.

**Still parked.** The two findings-register entries for this round's family remain unwritten:
`docs/records/findings/audit-open-findings.md` has carried another lane's 141 uncommitted lines
since round 13, so a pathspec commit would sweep their work (AGENTS.md §7.3). They ride in
`docs/records/journal/JOURNAL-part-9.md` and here meanwhile.


### Round 32 (executed 2026-12-11) — tooling: the citation census's punctuation tail, thirty of forty-four rows re-anchored

The census's residual `PUNCT` bucket (44 rows) was worked one row at a time, each
target line read from `git show HEAD:<path>` before the edit. Thirty rows closed in
`ecb3e978e` (31 files, +36/-35); ten remain open and none is a defect.

| Citing site | Was | Now | The line that moved it |
|---|---|---|---|
| `apps/cloud-server/src/db_tests.rs:95` | `routes/sales.rs:311` | `routes/sales.rs:332` | claim_sale_idempotency call |
| `apps/cloud-server/src/quota_detector.rs:430` | `pg/products.rs:664` | `pg/products.rs:671` | INSERT INTO products |
| `apps/license-server/admin_auth_session_test.go:17` | `web_otp.go:357` | `web_otp.go:111` | func (s *otpStore) storeCodeFor |
| `apps/mobile-tauri/src/commands/hardware.rs:232` | `hardware.rs:443` | `hardware.rs:305` | print_sales_receipt_scoped (the ADR #49 twin) |
| `apps/mobile-tauri/src/commands/pos_tests.rs:142` | `commands/pos.rs:161` | `commands/pos.rs:157` | location_resolver::resolve_primary_location |
| `apps/mobile-tauri/src/commands/settings_tests.rs:2148` | `settings.rs:766` | `settings.rs:780` | require_permission_for_user |
| `apps/mobile-tauri/src/commands/staff_tests.rs:322` | `staff.rs:545` | `staff.rs:255` | enforce_role_assignment_policy (the fn, not a doc line) |
| `apps/mobile-tauri/src/commands/tables.rs:62` | `tables.rs:64` | `tables.rs:67` | create_table_scoped |
| `crates/kasirmu-api/src/lib_tests.rs:1020` | `kasirmu-local-api/src/lib.rs:434` | :488 | allow_terminal_credentials: false |
| `crates/kasirmu-bridge/src/hardware.rs:429` | `typed.rs:657` | `typed.rs:703` | get_currency_thousands_separator |
| `crates/kasirmu-bridge/src/settings/core_tests.rs:62` | `hardware.rs:431` | `hardware.rs:444` | .filter(|v| !v.is_empty()) |
| `crates/kasirmu-core/src/db/inventory_seam.rs:102` | `sales_lifecycle.rs:280` | `sales_lifecycle.rs:279` | get_default_location_id |
| `crates/kasirmu-core/src/db/inventory_seam_tests.rs:116` | `sales_lifecycle.rs:280` | `sales_lifecycle.rs:279` | get_default_location_id |
| `platform/core/src/database/starter_catalog.rs:111` | `commands/products.rs:169` | `commands/products.rs:172` | stock_qty: pwd.stock_qty |
| `platform/sync/src/daemon_tests.rs:1850` | `daemon.rs:149` | `daemon.rs:374` | request_token_client_credentials |
| `scripts/check.sh:565` | `sync_store_tests.rs:1256` | `sync_store_tests.rs:1499` | async fn pg_integration_conflict_detection_end_to_end |
| `scripts/verify/verify-ipc-parity.py:438`, :4447 | `ui/src/api/products.ts:175` | `ui/src/api/products.ts:178` | export const adjustStock |
| `scripts/verify/verify-ipc-parity.py:1463` | `verify-scoped-reads.py:266` | `verify-scoped-reads.py:218` | with io.open(path, encoding="utf-8") as fh |
| `ui/e2e/restaurant-modifier-groups-persist.spec.ts:8` | `menuEditorLogic.ts:257` | `features/restaurant/screens/menuEditorLogic.ts:260` | serializeDraftModifierGroups |
| `ui/e2e/restaurant-tables-empty-section.spec.ts:12` | `dev-mock/handlers/floorplan.ts:66` | `ui/src/dev-mock/handlers/floorplan.ts:92` | const mockSections: string[] = Array.from(...) |
| `ui/e2e/restaurant-tables-print-bill.spec.ts:121` | `api/sales.ts:985` | `ui/src/api/sales.ts:1019` | print_sales_receipt_scoped wrapper |
| `ui/src/__tests__/AppearanceSettings.test.tsx:336` | `AppearanceSettings.tsx:134` | `ui/src/features/settings/AppearanceSettings.tsx:182` | await setBrandLogoPath(sessionToken, path) |
| `ui/src/__tests__/OrderTypeDependentValueRule.test.ts:129` | `tableLabel.ts:81` | `ui/src/features/sales/utils/tableLabel.ts:82` | export function matchesTableBill |
| `ui/src/__tests__/mockFactorySurface.test.ts:336` | `hardware.rs:631` | `hardware.rs:736` | print_edc_settlement_slip_scoped |
| `ui/src/__tests__/screenExtraction.test.ts:2775` | `workspaces/tools.tsx:161` | `ui/src/features/workspaces/tools.tsx:164` | route: 'promotions' |
| `ui/src/dev-mock/handlers/floorplan.ts:178` | `api/tables.ts:81` | `api/tables.ts:67` | updateTableStatusScoped (and the 'documents' claim dropped) |
| `ui/src/features/sales/payment/useEdcTenderPhase.ts:134` | `PaymentModalSaleFlow.test.tsx:1825` | `PaymentModalSaleFlow.test.tsx:2665` | it('a list without the edc rail ... keeps manual card') |
| `ui/src/features/settings/screens/CreditFacilityCard.tsx:13` | `typed.rs:283`,293,308 | `typed.rs:285`,290,295,307,312,361 | the printer/scanner/credit Typed accessors |
| `ui/src/__tests__/noiseDitherCompliance.test.ts:599` | `verify-ftl-orphans.py:237` | `verify-ftl-orphans.py:410` | the n == p or n.startswith(p + "-") comprehension |
| `ui/src/__tests__/focusVisibleCompliance.test.ts:266` | `verify-ftl-orphans.py:237` | `verify-ftl-orphans.py:410` | same comprehension |
| `ui/src/__tests__/screenExtraction.test.ts:3718` | `verify-ftl-orphans.py:237` | `verify-ftl-orphans.py:410` | same comprehension |
| `ui/src/__tests__/cartExtraction.test.ts:139` | `verify-ftl-orphans.py:237` | `verify-ftl-orphans.py:410` | same comprehension |

Three lessons the round paid for:

1. **A target that is not where the census said** — the unique-suffix resolver bound three
   bare names (`workspaces/tools.tsx`, `AppearanceSettings.tsx`, `tableLabel.ts`) to the wrong base
   directory. Each citation now names its full path, which is the only fix that survives.
2. **A citation to a real but silent line** — `staff.rs:538` is a doc-comment line and
   `api/tables.ts:67` documents nothing about `'cleaning'`. Both comments named a plausible
   neighbour instead of the thing they meant; both were re-pointed at the symbol.
3. **A false-positive row is not a defect** — `regional_tests.rs:176` cites `db/regional.rs:114`
   and that line really is the literal `""` inside the org-layer COALESCE array. The census
   flags it because punctuation-only proves nothing, not because the number is wrong.

Verification at the committed state: `npx eslint` over the twelve changed UI files exit 0;
`cargo check` over the seven touched crates exit 0; `python3.12 scripts/verify/verify-ipc-parity.py
--self-test` exit 0; `python3.12 scripts/verify-ftl-orphans.py --self-test` exit 0; the census
reports `EOF 0 / HIST 13 / PUNCT 10 / symbol-anchored 15 / text-and-range OK 2131`.

The ten remaining `PUNCT` rows are enumerated in the journal entry for this round: two and
two are the test's and the checker's own worked examples of the stale class, one points into
another lane's untracked file, one is the `regional_tests` false positive, three were rejected
as unverifiable, and one is a correct `AS OF 38d64900e^` record the HIST vocabulary does not
yet recognise.



### Round 33 (executed 2026-12-11) — tooling: the three citation rows called unverifiable, resolved; the punctuation tail is now zero defects

The punctuation tail reached seven rows in round 32. Three of them had been rejected
the round before as `unverifiable`, and that rejection was itself the defect: every one
of the three reasons was a grep for a token that does not exist in the file that was
searched, which reads exactly like an absent target.

**The rule, stated once.** Before rejecting a census row as unverifiable, grep for the
MECHANISM the comment names, not the substring the comment quotes.
`crates/kasirmu-bridge/src/products.rs` (1030 lines) has ZERO occurrences of `trim`, so a
grep for `trim` cannot grade the claim `the bridge does not validate the barcode
on the write path (it trims only for lookup, products.rs:372)`. The mechanism is the
helper call `validate_not_empty` (`foundation/src/validation.rs:42`, whose body is
`if value.trim().is_empty()` returning `Err`), and it is called only on the lookup at
`crates/kasirmu-bridge/src/products.rs:289` (`validate_not_empty("barcode", barcode)`) and on the SKU at `:309` (`validate_not_empty("sku", sku)`). `CreateProductArgs`
(`:374`) carries `pub barcode: Option<String>` (`:392`) with no validation at all. The
claim was TRUE at HEAD — only the citation and the wording were wrong.

**The second row: pre-fix coordinates cited as if live.**
`ui/src/__tests__/PaymentModalSaleFlow.test.tsx:1021` cited `PaymentModal.tsx:1178, 1194, 1202`
for `complete writes the table number into BOTH the saved cart_data and the tab's
label without consulting orderType`. The guard that stands there now is
`const trimmedTable = orderType === 'dine_in' ? (tableNumber ?? '').trim() : '';`
at `ui/src/features/sales/PaymentModal.tsx:1482` (`const trimmedTable = orderType === 'dine_in' ? (tableNumber ?? '').trim() : '';`), with the write it gates at `:1499`
(`...(trimmedTable ? { tableNumber: trimmedTable } : {})`) and twin guards at `:1076`
and `:1785`. The old numbers were demoted to bare line numbers in prose, which was
necessary rather than cosmetic: leaving `PaymentModal.tsx:1178` on the line kept the
census flagging it, because `:1178` is now a closing brace.

**The third row: two stale numbers and a missing file.**
`ui/src/__tests__/PosScreen.integration.test.tsx:716` cited `PaymentModal.tsx:1157` and
`sales.ftl:36-37` for the payment dialog's role and aria-label. `role="dialog"` is at
`ui/src/features/sales/PaymentModal.tsx:2323` with `aria-modal="true"` at `:2324`, the
`<Localized id="payment-dialog-aria" attrs={{ 'aria-label': true }}>` wrapper at
`:2319`, its explanatory comment at `:2313-2318`, and `if (!open && !leaving) return null`
at `:2086`. The Fluent attribute `payment-dialog-aria` lives at `shared-ui/locales/sales.ftl:42` (Indonesian twin
at `shared-ui/locales/sales.id.ftl:604`) — not at `sales.ftl:36-37`.

**Delivered.** `eb6be5032` (3 files, +14/-7). Verified at the committed state:
`npx vitest run` on both suites — 2 files / 157 tests, then 72 passed on
`PaymentModalSaleFlow.test.tsx` alone after the second edit; `npx eslint` on both UI
files — exit 0; `cargo check -p kasirmu-core --lib` — exit 0. Census: 2378 citations /
1719 resolved pairs / 609 blobs, EOF 0 / HIST 13 / PUNCT 8 - 7 / symbol-anchored 15 /
text-range OK 2135.

**The seven residual rows are all deliberate non-repairs, and none is a defect.** Four
belong to a test or a checker as its own worked example of the DRIFTED class
(`ui/src/__tests__/featureCommentPaths.test.ts:404` and `:489`,
`.agents/skills/docs-auditor/scripts/check-cite-lines.py:101` and `:412`) — repairing them
destroys the fixture the gate itself is graded by. One points into another lane's
untracked file. One is HIST-shaped but the census's HIST vocabulary does not
recognise its `AS OF 38d64900e^` stamp. One is a census FALSE POSITIVE:
`crates/kasirmu-core/src/db/regional_tests.rs:176` cites `db/regional.rs:114`, and that line
really is the literal empty string inside the org-layer COALESCE array at `:110-115`.

A full `cargo test --workspace --no-fail-fast` runs in the background as the
gates-nobody-runs sweep (job bash-144cd54afde9456f, /tmp/k-r31-cargo-test.log); its
round-23 baseline was exit 0, 11,797 passed / 0 failed / 107 ignored over 123
`test result:` lines. The findings entry stays parked behind another lane's 141
uncommitted lines in `docs/records/findings/audit-open-findings.md`.

### Round 34 (executed 2026-12-11) — tooling: the citation census became a gate, and the gate carried the defect it exists to end

**Delivered.** `d93441485` fix(tooling): grade the source-comment citation drift no gate could reach — `scripts/check-citation-drift.mjs` (new, 395 lines), `scripts/check.sh` (2 steps + 24-line WHY comment), `scripts/verify-debt-markers.py` (1 line re-anchored). 3 files, +397/-2.

**The shape.** Reads HEAD (`git ls-tree -r HEAD --name-only -z` plus one `git cat-file --batch` round trip), never the working tree. Grades one class: a citation whose start line is past the end of its target, or a range that overruns it. Scope is COMPLEMENTARY — every prefix `featureCommentPaths.test.ts` roots its walk in is excluded, so two gates never grade the same line. Exemptions are that gate's own vocabulary: a HIST verb on the cite line or the line above, an `AS OF <sha>` stamp within two lines, the `citation-drift: allow` pragma. An unresolvable target is prose, not a finding (139 at HEAD).

**What it found on its first bare run.** Two real defects, both in the tools that run the gates, and both naming the PRE-REPAIR coordinate that `d93441485` re-anchored.
<!-- dead-ref: ok: the coordinate the gate FOUND; `d93441485` replaced the citation itself -->
`scripts/check.sh:405` cited `docs/records/superseded/2026-09-29-2026-08-31-glm-5.3f-crates-audit.md:2203`, a path that is a 66-line stub at HEAD.
The stub's own audit stamp records the split into part-1 and part-2, and `docs/records/audits/2026-08/2026-08-31-glm-5.3f-crates-audit-part-2.md:184` is the line that carries the stale claim; its `CORRECTED 2026-10-24` paragraph, two lines below, says the volume contract never ran in CI at all.
<!-- dead-ref: ok: the coordinate the gate FOUND; `d93441485` replaced the citation itself -->
`scripts/verify-debt-markers.py:165` cited `docs/records/journal/JOURNAL.md:1961`, the 58-line index of the record.
The entry that quotes the `(TODO 3f)` marker is `docs/records/journal/JOURNAL-part-1.md:1978`.

**The self-inflicted defect and its repair.** `scripts/sabotage-selftests.py --skip 5 --limit 1` scored the new checker `SURVIVED exit 0 -> 0` — all 12 gutted candidates, self-test still green — because the file's bottom carried a homebrew entry-point compare, a seventh copy of the idiom `scripts/lib/entry-point.mjs` exists to end, and the raw spelling answers false for the symlinked path the sabotager stages through, so the self-test never executed. Replaced with the sanctioned import and two bottom lines; the slice then reads `KILLED exit 0 -> 1`. This is the exact failure the shared module's header records ("three self-tests were measured as 'surviving' while never having executed"), caught one round after that module was consolidated.

**Wiring.** Two `check.sh` steps after the entry-point guard's (`citation drift`, `citation drift self-test`) and a `scripts/gates.json` row — `status: advisory`, `runners.check.sh` — per the C25 ruling `data-testid-compliance` follows: no workflow runs it yet, so a required label would claim an enforcement nothing performs. Promoting it needs the same step `entry-point-guard` took: two `dev-ci.yml#static-gates` steps first, then `status -> required`.

**Verified.** `node --check` exit 0; self-test exit 0 (9 fixture cases against a throwaway git repo, including the round trip that proves an UNCOMMITTED target edit is invisible — the reason it reads HEAD); bare run exit 0 (1340 citations / 0 findings / 119 historical / 139 unresolvable); sabotage slice `KILLED exit 0 -> 1`; entry-point guard 61 files / 0 raw compares; `verify-gate-completeness.py`, `check-gate-runners.py`, `verify-selftests-wired.py` (110 of 112), `verify-ci-docs-drift.py` and `verify-selftest-sweep.py` (109 of 112) all exit 0.

**Remaining risk, stated rather than hidden.** The graded class is line-REACHABILITY only. A citation whose target line exists but holds something else needs the symbol the comment MEANS, which a line number does not carry, and the false-positive rate is real and measured: `crates/kasirmu-core/src/db/regional_tests.rs:176` cites `db/regional.rs:114`, which really is the literal empty string inside the org-layer COALESCE array. Punctuation is sometimes the claim.

### Round 35 (executed 2026-12-11) — tooling: the citation drift gate runs in CI, so its label is required

The C25 objection that kept the gate advisory — "no workflow runs it, so a required
label would claim an enforcement nothing performs" — was removed rather than argued
around. Two steps in `.github/workflows/dev-ci.yml#static-gates` (`Citation drift`,
`Citation drift self-test`, at :1833 and :1835 after the blank-line repair) sit after
the entry-point guard's pair and above the job's ORDERING RULE, because their measured
cost is 0.75s and 0.42s and the rule orders by ascending cost. `scripts/gates.json`
promotes the row `advisory` -> `required` and gains the `ci` block naming
dev-ci.yml/static-gates; the promotion sentence now records the arc instead of the
intention.

**The proof is the drift checker, not the eye.** `verify-ci-docs-drift.py` fails a
`required` gate whose job carries `continue-on-error: true` (static-gates carries
none) and an `advisory` gate whose job lacks it, so exit 0 with 0 drift items is the
checker's own confirmation that the promotion is satisfiable — the same proof the
entry-point guard's round-18 promotion needed. Alongside it: `verify-gate-completeness`
(every check.sh step still named by a runner label), `check-gate-runners` (every
declared runner resolves, so CI steps match against the declared job),
`verify-workflow-syntax` (5 workflows parse), `verify-selftests-wired` (110 of 112) and
`verify-selftest-sweep` (109 of 112), the bare gate exit 0 over 1342 citations in 2218
files, and the self-test exit 0 with 9 fixture rows. `b1d1ef3d7` is the commit.

**What stays open, stated plainly.** The gate grades line reachability, not meaning: a
coordinate that lands on a line which exists but holds something else is invisible to
it, by design, because the false-positive rate on that class is real
(`crates/kasirmu-core/src/db/regional_tests.rs:176` cites the literal empty string and
is correct). The findings register remains parked behind another lane's 141
uncommitted lines, so this row and the journal entry are the whole record for now.


### Round 36 (executed 2026-12-11) — gate health: the CI-required clippy lane was red at HEAD

The sweep of "the gates nobody runs" found a red in the lane that gates a merge rather
than in a local step. `cargo clippy --workspace --all-targets -- -D warnings` — the
command `dev-ci.yml#cargo-clippy` runs, and which `scripts/gates.json` records as
`status: required` — exited 101 with `error: unused std::result::Result that must be
used` at `platform/kernel/src/kernel/tests.rs:1076` and `:1103`, both
`kernel.register(...)` calls in `load_all_tolerates_a_dependency_declared_twice`. The
test landed in `a8644b0e1`, on top of the `dc5e332ad` module split; `Kernel::register`
has returned `Result<(), KernelError>` since `platform/kernel/src/kernel/lifecycle.rs:69`.

**Why it survived.** AGENTS.md 5.2 lists clippy as pre-push, `.githooks/pre-push` runs
`cargo check --workspace` + rustfmt and no clippy, and `scripts/check.sh` has no
workspace clippy step — so the lanes that touched `platform/kernel` never ran the lane
that would have caught it. This is TOOLING-GATERED-01's cause in a second location,
and the round's rule is the one that round wrote down: **run the gates nobody runs,
because the fail-fast suite is silent about every step past the one that is red.**

**The repair** is two `.unwrap()`s, the spelling the file already uses at 18 call sites,
committed as `81f56759c`.

**Measured after:** the full workspace lane exit 0; `cargo clippy -p platform-kernel
--all-targets -- -D warnings` exit 0; `cargo test -p platform-kernel --lib` 160 passed /
0 failed; `rustfmt --edition 2024 --check` on the committed path 0 diffs; and, as the
round's wider health statement, `cargo fmt --all -- --check` exit 0 and `cd ui && npm
run lint` exit 0 at the same commit.

### Round 37 (executed 2026-12-11) — gate health: the go lane is red on the host toolchain, not in the repo

Continued the round-22 sweep of "the gates nobody runs" by extracting every CI
`run:` line from dev-ci.yml into a job→command index, then running the lanes no
local gate runs.

**Green, measured, unpiped:** `bash scripts/lint-i18n.sh`,
`python3.12 scripts/dedupe-ftl.py --dry-run`,
`python3.12 scripts/verify-exhaustive-deps.py` (+ self-test),
`python3.12 scripts/verify-ui-coverage-floors.py` (+ self-test, functions 82.66%
against an 80.7% floor / branches 78.00% against 76.0%),
`python3.12 scripts/verify-scoped-reads.py --shell desktop,tablet` (82 call sites,
desktop 19 / tablet 63), `go vet ./...`, `cargo nextest --version`.

**Red, attributed, and NOT a repo defect:** `go test -short ./...` in
`apps/license-server` stack-overflows (`runtime: goroutine stack exceeds
1000000000-byte limit`) in `TestEnsureTenantIdentitiesCollectionIsIdempotent`.
The cycle is pocketbase's `(*Collection).UnmarshalJSON` (`type alias *Collection`
+ `json.Unmarshal(b, alias(m))`) re-entered by Go 1.27.4's v2-backed
`encoding/json`, which resolves the method through the defined alias type.
`GOEXPERIMENT=none` turns the same test green, and CI installs the pinned
`go 1.25.0` via `go-version-file`, so the gate stays green in CI. Documented in
the `Build and run` section of `apps/license-server/README.md` instead of editing
the version lock. **Red, another lane's dirty tree:** rustdoc (`cargo doc
--workspace --no-deps` with `-D warnings`) fails on `error: unresolved link to
AppState` at `apps/desktop-tauri/src/lib.rs:9:17` because that file is 147 lines
on disk against 1974 at HEAD; HEAD is byte-identical there, so left untouched.

The lane index itself (dev-ci.yml run: lines 21..2155) is recorded in the
journal so the next round does not re-extract it.

### Round 38 (executed 2026-12-11) — gate health: correct round 37's go-lane verdict — the local gate pins the toolchain and is green

Round 37 reported the go lane red on the host toolchain and left the record
saying the local `go test ./...` lane "stays unusable". It is not:
`scripts/check.sh` derives `GO_PINNED` from the `go` directive of
`apps/license-server/go.mod` and exports `GOTOOLCHAIN="$GO_PINNED"` before its
Go steps (a comment in that section records the same stack overflow, measured
2026-12-08), and CI installs the same version with `go-version-file`.

Re-measured the gate command exactly:
`GOTOOLCHAIN=go1.25.0 go -C apps/license-server test -short ./...` → exit 0,
`ok github.com/kasirmu/license-server 142.243s`; the pinned toolchain is
already local (`go version go1.25.0 darwin/arm64`). The hand-run and the gate
command differ in one variable — the variable `GOEXPERIMENT=none` also
disables. So the only true statement is: a *hand-run* `go test` on Go ≥ 1.26
stack-overflows through PocketBase's `(*Collection).UnmarshalJSON` alias
idiom; the gate and CI pin 1.25.0 and are green.

The `Build and run` note in `apps/license-server/README.md` was reordered to
lead with the repo's own pin rather than the workaround, and the journal
carries the correction plus the lesson: **measure the gate, not the raw
command it wraps** — a hand-run overstates a defect, and the lane a gate
exports an environment variable for is exactly the lane a by-hand
measurement gets wrong.

### Round 39 (executed 2026-12-11) — tooling: clear the ui/src/__tests__ citation backlog the HIST-faithful census found

`ui/src/__tests__` is the one directory the UI citation gate excludes and the HEAD-reading gate
does not grade for blank targets, so its 19 residual rows (18 blank, 1 past-EOF)
were invisible to both. `f64d4e8ce` cleared them: 13 files re-anchored against
`git show HEAD:<path>`, 5 demoted to prose or stamped, 3 lib.rs citations marked AS OF
697192c46 for the extraction lane to re-point. Verified: eslint exit 0 over 18
files; vitest exit 0 over the 18 affected suites (1281 passed / 1 skipped); the
HIST-faithful census over the working tree AND over HEAD both report 0 residual
rows; node scripts/check-citation-drift.mjs exit 0 (0 findings, 1342 citations,
119 historical, 139 unresolvable).

Two recorded deferrals, neither a defect: the focusVisibleCompliance.test.ts:544
touch-target reset is gone from theme/components.css (no gate flags it — the target
line is non-blank), and the themeTokenCompliance.test.ts calibration count of 9
root-only sites stays a recorded measurement because its class
(`TAILED_TOKEN_REFS`, test:2952) cannot be re-derived by hand.

### Round 40 (executed 2026-12-11) — tooling: the blank-target comment-citation gate, and the eighteen citations it found

- The census: 3860 tracked files, 18 residual rows (15 blank, 2 past-EOF, 1
  range-overrun), reading HEAD. The class existed because the two citation gates are
  blind in opposite directions — `check-citation-drift.mjs` grades only past-EOF and
  range-overrun, and `featureCommentPaths.test.ts` grades blank and punct but walks
  only the eight UI feature prefixes, so `crates/`, `apps/`, `platform/`, `modules/`,
  `foundation/`, `scripts/`, `website/` and `ui/e2e/` had no grader at all.
- The repair (`53def216a` docs(citations), 16 files +22/-20): every anchor measured
  against `git show HEAD:<path>` before the edit — the owner-rulings citations to
  their real R3/R8/R10 line, the ADR paragraph to :482, the smtp reader family to
  `crates/kasirmu-crypto/src/lib.rs:575-582`, the sabotage wiring comment to
  `check.sh:375 + dev-ci.yml:1061`, four e2e coordinates, the restore commands to
  `apps/desktop-tauri/src/commands/data.rs:144-209`, and the dev-mock table shape to
  `api/tables.ts:40`. Two historical claims were REWORDED, not re-pointed, so they
  stay true without inventing a coordinate.
- The gate (`80713e962` fix(tooling), 3 files +492): `scripts/check-comment-citations.mjs`,
  458 lines, grading blank/punct-RANGE plus past-EOF plus range-overrun for LEADING
  comment lines over the whole repo at HEAD. Its own header records what it does NOT
  grade (a line that exists but holds the wrong thing) and why. Two check.sh steps and
  a gates.json row, status ADVISORY with the promotion path written down.
- Verified: self-test 11 rows exit 0; bare 0 findings;
  `sabotage-selftests.py --skip 7 --limit 1` KILLED exit 0 -> 1 with 0 SURVIVED;
  verify-gate-completeness / check-gate-runners / verify-ci-docs-drift exit 0;
  verify-selftests-wired 111 of 113; symlink self-test exit 0; the re-anchored Rust and
  UI paths re-check clean (`cargo check` over five crates, `npx eslint` over eight UI
  files, `py_compile` over the two scripts).



### Round 41 (executed 2026-12-11) — tooling: the comment-citation gate graduated from a
local runner to a CI-required merge gate

Round 38 shipped `scripts/check-comment-citations.mjs` ADVISORY per the C25 ruling
`data-testid-compliance` follows, because no workflow ran it: a required label would have
claimed an enforcement nothing performs. This round closed that gap, and the order is the
arc `entry-point-guard` took in round 18 and `citation-drift` in round 35 — the CI steps
first, the status second.

What landed: `.github/workflows/dev-ci.yml:1871` gained `- name: Comment citations` with
`- name: Comment citations self-test` two lines below it, inserted between the
citation-drift block and the ORDERING RULE comment, and `scripts/gates.json:2438` promoted
the row `"status"` from `"advisory"` to `"required"` with a `ci` block naming
`static-gates`.

Cost measured: 0.90s for the gate and 0.56s for the self-test, both under the 2s mark the
ordering rule is built on, so the two whole-repo scans stay last where it puts them.

Verified at the committed state (all exit 0): the gate itself (1352 citations in 2208
files, 0 findings), its self-test (11 PASS rows), `verify-ci-docs-drift.py` with 0 drift
items — the direct proof the promotion is satisfiable, since `required` demands the job
NOT carry `continue-on-error` — plus `verify-workflow-syntax.py`,
`verify-gate-completeness.py`, `check-gate-runners.py` and `verify-selftests-wired.py`
(111 of 113, unchanged).

Open after this round: the findings-register entry for TOOLING-BLANKTARGETGATE-01 is
parked behind another lane 141 uncommitted lines in
`docs/records/findings/audit-open-findings.md`, and the gate still grades coordinate
reach rather than coordinate meaning.



### Round 42 (executed 2026-12-11) — gate health: the CI lanes nobody runs locally, measured green at HEAD

The round-36 TOOLING-GATERED-01 method applied to the rest of `.github/workflows/dev-ci.yml`: run
every merge-gating lane that no local gate contains, and record the count of green lanes rather
than a verdict. Every command below exits 0 at HEAD `88c78bc9c`, unpiped:

| CI job | Local command | Result |
|---|---|---|
| cargo-nextest | `cargo nextest run --workspace --all-features` | exit 0 — 11,853 run / 11,853 passed / 6 skipped, 224.3 s |
| cargo-nextest | `python3 scripts/verify-pg-tests-ran.py --nextest-junit target/nextest/default/junit.xml` | exit 0 — 11,853 testcase elements, no flakyFailure, no failure |
| release-bridge-test | `cargo nextest run -p kasirmu-bridge --release` | exit 0 — 1,603 passed / 1 skipped, 50.2 s |
| coverage-floors | `OZ_TEST_PG_URL=... cargo llvm-cov nextest --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile --exclude kasirmu-bridge --json` | exit 0 — 9,285 run / 9,285 passed / 5 skipped, 99.3 s |
| coverage-floors | `python3 scripts/verify-coverage-floors.py --json /tmp/k-r40-coverage-probe.json` | exit 0 — foundation 98.4 (97.0), core 83.5 (81.0), inventory 87.2 (76.0), platform-sync 76.0 (66.0) |
| ui-test | `python3 scripts/check-tz-invariance.py` and its `--self-test` | exit 0 — 430 passed under 5 host zones; 13 cases + 5 rungs |
| ui-test | `node scripts/checks/check-font-claims.mjs` | exit 0 — 16 of 16 covered rows agreed |
| release-readiness | `node scripts/check-release-version.mjs --self-test` | exit 0 |
| release-readiness | `node scripts/verify-updater-signature.mjs --self-test` | exit 0 (incl. tamper rejection) |
| release-readiness | `node scripts/generate-latest-json.mjs --self-test` | exit 0 (minisign + pubkey round trip) |
| release-readiness | `RUSTC_WRAPPER=` empty, `node scripts/check-updater-compat.mjs` | exit 0 — signatures accepted by the real verifier |
| go-gate | `test -z "$(gofmt -l apps/license-server)"` | exit 0 — no files listed |

No `fix()` commit: a clean pass earns nothing. The coverage floors were deliberately NOT raised:
they gate every merge and this is one host's measurement, so a raise belongs in a commit that also
re-measures in CI (`_moving_a_floor`). The two red lanes that remain are attributed to other lanes
(rustdoc, a dirty `apps/desktop-tauri/src/lib.rs` mid-extraction) or to the host toolchain
(`go test -short` under Go 1.27.4 against the `go.mod` 1.25.0 pin, corrected by round 38's row).

### Round 43 (executed 2026-12-11) — gate health: the plan and journal registers carried three ungradeable citation shapes

Running every `scripts/check.sh` step individually (the round-36 method) found three gates red on my own register rows: `check-rbac-citations.py` RULE 2 flagged 95 bare table-cell citations in this file's rows 1533-1564, `check-ci-claims.py` read the gates.json STATUS word `required` as a CI job name at line 1179, and the placeholder tokens `@@BT@@` were still literal in this file (40 occurrences) and in `docs/records/journal/JOURNAL-part-9.md` (118).

**Repair** — a pure placeholder substitution in both files; a span-aware backtick pass over the plan's table rows that never touches a citation already inside a backtick span (95 citations across 32 rows); and the sentence in the round-23 row reworded to "a job whose `scripts/gates.json:205` status is `required`" so the checker reads a status instead of a job. One journal citation that named a line of `scripts/verify-ftl-orphans.py` was demoted to a bare line number in prose (the round-31 shape), because that target line carries no symbol to anchor on.

**The round's own defect.** The first table pass used single-character lookarounds, which backtracked an already-backticked citation and mangled 32 correct rows before being rebuilt from `git show HEAD:<path>`; the corrected script had to build its regex with `chr(96)` because the write tool drops the backslash that escapes a backtick. **Lesson: a negative lookaround is one character wide — test it against an already-correct row before running it over a table.**

**Verified** (unpiped): `check-rbac-citations.py` exit 0 (862 files read); `check-ci-claims.py` 0 findings; `verify-agents-mirrors.py` exit 0; `check-dead-refs.py` exit 0 on all three registers; `check-cite-lines.py` flags nothing inside my ranges (plan 217/497/553/671/1200/1202 and journal <=2272 are the pre-existing other-lane rows); `git diff --numstat` plan 48/48, journal 36/36.

### Round 44 (executed 2026-12-11) — gate health: the CI-required core-size ratchet was red at HEAD on four committed bug fixes

The round-36 step-by-step sweep found `scripts/verify-core-size.py` red at step 113 at HEAD: `measured 41415 vs ceiling 41298 (+117 lines)`, all of it in the `db` half of the ADR-67 partition (`db 28150 (ceiling 28033, +117)` + `non-db 13265 (ceiling 13265, +0)`). The gate runs in CI as `core-size-ratchet` (`scripts/gates.json:1983`, `required`), so the branch was red on a merge gate.

**Attribution was measured with the checker's own masker**, not read off the raw diff: a materialized tree at `1116351f0` counted through `measure()` and compared to HEAD gives db 28033 -> 28150 (+117) across four files — `db/kds_orders.rs` +69 from `b9ac19faf` (the Expo recall puts a served ticket back on the pass), `db/products_crud.rs` +23 from `0df08b108` and `685f5edab`, `db/sales_crud.rs` +20 and `db/sales.rs` +5 from `43c81ba43` — while `non_db_ceiling` did not move at all.

**Repair** (`7d189ca7f` chore(gates), `scripts/core-size-baseline.json` 3/3): `db_ceiling` 28033 -> 28150, whole-crate `ceiling` 41298 -> 41415, `non_db_ceiling` unchanged at 13265, with the attribution, the two refused alternatives and the caveat appended to the file's own RAISE HISTORY.

**Extraction was refused on the file's own recorded fact**: the measure counts production lines across the whole of `crates/kasirmu-core/src`, so splitting a file moves the number by zero lines; the only lever is moving code out of the crate, which the ADR-67 `db` budget explicitly tolerates. The per-file 1000-line budget stayed green (longest 864 masked).

**The raise was proved not to have weakened the detector**: with the ceiling one line below the measured value (`--baseline-file` on a scratch copy), the gate exits 1 with `db 28150 (ceiling 28149, +1)` — the round-19 lesson applied to a size ratchet. Green at the committed state: the gate (headroom 0), its self-test (38/38 cases, 26/26 ladder rungs), `json.load` on the baseline.

**Round-41 step-sweep residue, all attributed elsewhere and deliberately untouched**: `check-rust-doc-paths.py` and rustdoc step 12 (another lane's untracked `app_builder.rs` / `app_setup.rs` / `setup_*` extraction of `apps/desktop-tauri/src/lib.rs` and `apps/mobile-tauri/src/lib.rs`, 179/148 lines on disk against 1558/1974 at HEAD); `go test -short` (host Go 1.27.4 against the `go.mod` 1.25.0 pin — the gate command pins the toolchain and CI installs the same pin); step 216 `check-cite-lines.py`, which reads the dirty working tree and is itself another lane's in-flight edit.

### Round 45 (executed 2026-12-11) — gate health: a citation gate graded a peer lane's mid-edit tree

**Harvest.** Round 41's step sweep left `TOTAL 243 steps, GREEN 221, RED 22` and round 42 re-ran the
mis-invoked steps from their proper cwd. Nine of the ten reds were runner artifacts (wrong cwd or a
missing exported variable) and went green; the tenth was real and was mine.

**Defect.** `scripts/check-rust-doc-paths.py` read the WORKING TREE, so it graded two `lib.rs` files
another lane is extracting (178 and 147 lines on disk against 1558 and 1974 at HEAD) and reported
the `process_refund_scoped` citations of `apps/mobile-tauri/src/commands/refunds.rs:27-28` as past EOF.
True at HEAD, unverifiable on disk: the third citation gate in the tree still read the filesystem while
`check-citation-drift.mjs` and `check-comment-citations.mjs` had both moved to HEAD.

**Measurement.** `git archive HEAD` into a scratch root returns `FINDINGS 0` for the same corpus, and
the instrumented scan over the real repo measured 1455 `.rs` files, 308 target reads over 147 distinct
paths, and exactly the 2 refunds.rs findings — all four numbers before touching the gate.

**Fix.** `0977fe119` fix(tooling), 1 file +177/-20: a HEAD-blob fallback chain — `batch_blobs()` with
one persistent `git cat-file --batch` process, `read_source()` asking the blob first and the disk second,
`lines=` threaded through `line_citation_problem` and `scan()`. CI reads HEAD already, so a local HEAD read
cannot move any CI verdict; a clean tree reads identical bytes either way.

**Verification (all unpiped, all at the committed state).** Bare gate exit 0 (`clean - 1455 .rs file(s)`),
self-test exit 0 with 30 pure cases (was 25) and a 9-rung ladder (was 8) whose rung 9 checks BOTH directions: an uncommitted bad citation is not graded, a committed one still fails.
Two hand mutants killed — an always-empty reader (7 cases) and a blob-ignoring reader (exactly the 2 new
cases, so the new coverage is load-bearing). Sabotage slice `--skip 31`: `KILLED exit 0 -> 1`, 0 SURVIVED.

**Also measured green this round.** `cd ui && npm run lint|typecheck|test` (829 files, 13145 passed), UI
coverage floors + self-test and `check-tz-invariance.py` from `ui/`, `npm test` and `check:seo:self-test` from
`website/`, and `GOTOOLCHAIN=go1.25.0 go -C apps/license-server test -short ./...` exit 0 — the direct proof of
`GO-LANE-TOOLCHAIN-01`: the go lane is a host-toolchain hazard (Go 1.27.4 vs the 1.25.0 pin), not a repo defect.

**Follow-up.** The findings-register entry rides in the journal only: `audit-open-findings.md` still carries
another lane's 141 uncommitted lines.


### Round 46 (executed 2026-12-11) — gate health: the interpreter floor was enforced in three of four runners

**Symptom.** Round 43 ran the `ci-docs-drift` lane by hand and three steps went red under
bare `python3`: `verify-ci-docs-drift.py --self-test` (TypeError on a `list[dict] | None`
annotation), `test-runner-labels.py` (exit 2, unreadable baseline) and
`check-api-drift-table.py --self-test` (TypeError on `write_text(newline=)`). All three
were green under `python3.12` — the documented host-toolchain hazard, not repo defects.

**Root cause.** AGENTS.md §5 pins the gate scripts at Python >= 3.12 and the repo resolves
that floor in `scripts/python-env.sh` (check.sh), `.githooks/pre-commit` and
`scripts/python-interpreter.mjs` (Node tests). The GitHub Actions runner was the FOURTH
place and it resolved nothing: `.github/workflows/*.yml` had zero `setup-python`
steps, so 115 checker invocations across 9 jobs ran whatever the image shipped. The three
checkers that watch the runners watch their content (paths, prose, syntax), never their
interpreter — so the missing pin was invisible to the gates most likely to notice it.

**Fix.** `832b1b967` pins the nine jobs at 3.12 with
`actions/setup-python@a26af69be951a213d495a4c3e4e4022e16d87065 # v5` (SHA sourced from the
v5 release page, cross-checked against the commit and `action.yml`). New
`scripts/check-ci-python-pin.mjs` then fails when a live workflow `run:` step invokes an
interpreter without a version pin. A `$PYTHON` reference is not a pin for it. Two-pass so a
later pin covers a job's earlier steps; line-oriented so it grades a mid-edit file; exit 2 on
an unreadable root rather than a false clean. 8 self-test directions incl. the mixed job.

**Kill proofs.** Sabotage census index 5 of 122 → `KILLED exit 0 -> 1`, 0 SURVIVED. Hand
unpin → the gate names `dev-ci.yml:240 job website` and exits 1. Symlinked invocation →
runs, does not exit 0 silently. Entry-point guard: 63 `.mjs` files, 0 raw compares.

**Wiring.** Two `check.sh` steps + one ADVISORY `gates.json` row, per the C25 ruling
`data-testid-compliance` follows: no workflow runs it yet, so a required label would
claim an enforcement nothing performs. Meta gates green: `bash -n`, `json.tool`,
`verify-gate-completeness`, `check-gate-runners` (158 gates), `verify-selftests-wired`
(112 of 114), `verify-ci-docs-drift` (0 drift items), `verify-workflow-syntax` (5 workflows).

**Method note.** The second half of the round re-ran the three unpinned steps under
`python3.12` and all were green, which is the attribution: a red that follows the
interpreter is a host hazard. The same reasoning that closed GO-LANE-TOOLCHAIN-01 in round
36 with a documented warning rather than a patch — the fix belongs where the floor is
declared, which is what the pin does.

**Next unit (recorded, not owner design).** Promote this gate into `dev-ci.yml#static-gates` and
flip its `gates.json` status ADVISORY -> REQUIRED, the same arc `entry-point-guard` took in
round 18 and `citation-drift` in round 35. The UPDR-01 wiring and the PLG-LINETARGET-01
implementation remain the open owner-design items; neither is touched here.
**The self-inflicted defect, caught by the sweep rather than by me.** The full sabotage
sweep after the pin scored `verify-release-workflow.py` PATH ALREADY RED. Bare run: one
finding, `referenced path missing: scripts/x.py` -- the checker scans paths over the RAW
workflow text with no comment stripping, so my own pin comment prose reddened a
CI-required gate on the commit that pinned the interpreter. Reworded to prose in all ten
blocks. The sweep also proved the `unpinned action` mutation anchor had been split by the pin
block and was printing `SKIP anchor missing` -- an anchor that cannot be found proves nothing.
Re-pointed to the adjacent checkout+setup-node pair; all 8 mutations CAUGHT, 4-rung ladder
green, and both detectors re-proved KILLED by their own sabotage slice.

**Final sweep table (after both repairs).** 122 checkers, 0 SURVIVED, 122 killed, 0
RELOCATION-SENSITIVE, 0 NO MUTATABLE FUNCTION, 0 PATH ALREADY RED -- the first fully clean
table. Rust workspace: 11812 passed / 0 failed / 109 ignored, 123 `test result:` lines.

### Round 47 (executed 2026-12-11) — tooling: the CI python pin runs in CI, so its label is required

**Symptom.** Round 46 pinned the interpreter in nine jobs and shipped
`scripts/check-ci-python-pin.mjs` for it, but the gate ran nowhere but `scripts/check.sh`,
so `gates.json` had to keep it ADVISORY — a required label with no runner claims an enforcement
nothing performs. The interpreter floor was therefore still one dropped pin from silence.

**Fix.** `f01d5397c` adds the two steps to `dev-ci.yml#static-gates` after the
comment-citations pair and before the ORDERING RULE comment (measured 0.02s each, so the
ascending-cost rule stays true), promotes the `gates.json` row ADVISORY to REQUIRED with a
`ci` block, and rewrites both the `_note` and the `check.sh` comment from the intention to
the record. The proof is `verify-ci-docs-drift.py`: exit 0 with 0 drift items means a
required label whose job carries no `continue-on-error`, which is exactly what CI performs.

**The defect it carried.** `verify-runner-claims.py` went red on the CI steps: my own
`check.sh` comment spelled `python3 scripts/x.py` and that checker reads the RAW text with
an unanchored regex, so a script that does not exist was claimed to run in CI. Same family
as the round-46 comment `verify-release-workflow.py` read as a missing path, in a second
checker, red at HEAD since round 46 because that round ran the sibling checker only.
Reworded to drop the path shape; the stale ADVISORY rationale in the same block was
replaced by the REQUIRED one so the file stops arguing both sides.

**Test counts.** `verify-runner-claims.py` 10 claims all hold; all workflow/roster gates
exit 0 (`verify-workflow-syntax.py`, `verify-ci-docs-drift.py`, `verify-gate-completeness.py`,
`check-gate-runners.py`, `verify-runner-commands.py` 247 refs, `verify-selftests-wired.py`
112 of 114, `verify-release-workflow.py`); the gate clean over 5 workflows.

**Next unit (recorded, not owner design).** The promotion arc is now three deep
(entry-point-guard round 18, citation-drift round 35, comment-citations round 41,
ci-python-pin here). What has no gate at all is the `check.sh` comment prose itself: two
checkers now read comment examples as facts about files. A census that greps every
comment-added `scripts/*.py|mjs|sh` spelling against the live tree before a commit is the
unit that would make the class end rather than repeat. UPDR-01 wiring and
PLG-LINETARGET-01 implementation stay the open owner-design items.

### Round 48 (executed 2026-12-11) — tooling: the comment-claim class, and the gate that grades the fact under it

TOOLING-COMMENTSCRIPTNAME-01 (b6e7c03cd, plus ad903bf14 for the third shape). Round 43 and
round 44 each found the same defect through a DIFFERENT raw-text reader: a comment naming
a script path is read as a FACT by every checker that walks a file with a path-shaped
regex. verify-release-workflow.py extracts referenced paths from the raw workflow text (a pin
comment naming a gate script produced a "referenced path missing" verdict and reddened a
CI-required gate), and verify-runner-claims.py CLAIM_RES treats any script-looking name within
40 characters of the phrase "in CI" as a CI-enforcement claim (the same example read as a
claim that the named gate runs in CI — red since the commit that added it, invisible because
round 43 ran the sibling verify-runner-commands.py and not that one). Nothing graded the fact
underneath either.

scripts/check-comment-script-names.mjs (318 lines, 11 self-test directions) grades it: a
comment-named scripts/*.py|mjs|sh that exists NOWHERE in the tree. Population is THE RUNNER
FAMILY ONLY — .github/workflows/*.yml (live workflows), .githooks/* (every hook is a runner
git invokes), scripts/*.sh (the matrix and its helpers), 62 files — and that is a measured
decision rather than a guess: a whole-repo probe over 3,958 text files measured 11 rows, 7 of
them under scripts/, and the wider 150-file py/mjs population there is dominated by synthetic
fixture paths (a temp-dir fixture named bad.sh inside one checker self-test narrative, plus
placeholder names another checker names in prose). Run positions are NOT this population
because verify-runner-commands.py grades those and resolves them correctly, so two gates never
grade one shape. A variable-expanded token is skipped (it names a temp copy of the tree), and
so is an absolute path. The HIST vocabulary is inherited from verify-runner-claims.py — every
entry describes a past state by construction — and the pragma is comment-script-names: allow.
Reads the DISK, not HEAD: the question is whether a reader can resolve the name, and a lane
mid-edit does not delete files, unlike the citation gates whose line numbers slide under a
dirty tree.

First bare run: 62 files, 2 findings, both real, both repaired. One comment named the link
checker by a bare scripts/ spelling while the checker lives under website/scripts/ and the step
two lines below spells it that way. One quoted a measured past failure naming a path under ui/
that exists nowhere, because the grader lives at the repo root and the steps spell it
../scripts/; that quote carries the pragma, because it is evidence about a failure that has
since been fixed, not a name to resolve. A third of the same shape sat OUTSIDE this gate walk
(the skill-drift-guard run-tests.sh usage lines named their own script by a bare scripts/
spelling) and was repaired anyway in ad903bf14.

**The defect this gate exists to teach was incurred by its author four times before it was
fixed.** My own narrative about the class named the illustrative shapes, so the gate went red
on six of its own comment lines in check.sh, two more in the checker header, and one more in
the gates.json note it was registered with — the last found by verify-runner-claims.py itself,
on the register, which is the one place I had written with a JSON writer rather than an editor.
Every repair was the same reword: **when the prose must name the defect, name the SHAPE, not
the path.** The durable rule, now stated in the journal and in the checker header: before
adding a comment to a runner, a workflow, a checker header or a register entry, grep the
raw-text checkers against your own prose — a comment is not inert prose, it is data to every
regex that walks the file.

Status is ADVISORY for the C25 reason data-testid-compliance follows: no workflow runs it, so
a required label would claim an enforcement nothing performs. Wiring it into
dev-ci.yml#static-gates is a separate decision with its own promotion record, not this row to
make. Verified at ad903bf14 (all exit 0, unpiped): the gate clean over 62 runner files,
self-test 11 directions, verify-gate-completeness.py, check-gate-runners.py (159 gates, every
declared runner resolves), verify-selftests-wired.py (113 of 115), verify-runner-commands.py
(251 references, was 247), verify-runner-claims.py (10 claims, all hold),
verify-ci-docs-drift.py (0 drift items), verify-workflow-syntax.py, verify-release-workflow.py,
json.tool on gates.json, bash -n on check.sh, node --check on the new checker, and both
citation gates clean at HEAD.

**Next unit (recorded, not owner design).** The population is a measured slice, not a proof of
sufficiency: the widening candidate is the 150-file py/mjs population under scripts/ whose 7
rows are today dominated by synthetic fixture paths, and the numbers are in the checker header
so that decision is made with them in hand. The other open direction is the same class outside
a comment: a raw-text reader also walks strings and template literals, and no gate grades a
name spelled there. UPDR-01 wiring and PLG-LINETARGET-01 implementation stay the open
owner-design items.

### Round 49 (executed 2026-12-11) — tooling: measured the widening, decided against it, and repaired four real rows

- The round-48 row left two open directions: widen the comment-named-script-path gate past
  the 62-file runner family, and grade a name spelled in a string literal. The unit opened
  by **measuring both with one whole-repo census probe run by hand** — 5,485 tracked text
  files, 5,593 graded tokens, a stateful comment model (hash, slash-slash, block,
  quote-aware, block state carried across lines) — so the decision was made with numbers
  in hand rather than on a hunch.
- The census numbers, kept here because they are the evidence the decision rests on:
  **0** comment rows inside the runner family (the gate's own population is already clean,
  so widening it can find nothing there); **51** tokens that resolve only through an
  intermediate directory (the two-location resolver would have flagged every one); **277**
  rows that do not resolve anywhere, dominated by self-test fixture paths inside checker
  bodies, archival narrative under .agents/archived / docs/plans/_done / docs/records/*,
  plan rows proposing a tool nobody wrote, and **265** in run position, which
  scripts/verify-runner-commands.py already grades and already resolves.
- **Decision: do not widen.** The noise ratio is 277-to-a-handful; the wider population
  owns no run positions; and a widened population would grade this project's own checker
  header comments — the same prose that bit the gate's author four times in round 45 would
  become the grader. A later round that still wants the widening starts from these numbers,
  not from scratch.
- The genuine errors the census did find share one shape: a docs-auditor checker named by
  its bare root spelling when it lives under .agents/skills/docs-auditor/scripts/. Four
  were repaired and verified at their new spelling: the API-surface checker cited in a UI
  parity test that has sat unwired for seven weeks, and three plan-file command chains in
  the docs-budget acceptance row and the I2 invariant.
- The gate's resolver was strict-widened from the two-existence rule (root, or the carrying
  file's own directory) to an **ancestor rule**: candidateDirs(name, root, ownDir) returns
  the root, the name's own directory, then every prefix of the carrying file's directory,
  and scanFile resolves when any of them exists. Over the runner family it is
  **verdict-neutral** — clean before and after, 0 comment findings in the census — so it is
  a latent correctness fix for a future widening, not a behaviour change. The self-test
  grew to 12 directions; direction 12 grades a website/ file naming a root-relative path.
- Kill proofs for the new rule, both run in place and deleted: collapsing candidateDirs to
  root-only fails with "a name relative to an ancestor directory resolves: got 1 want 0",
  and so does collapsing it back to the two-location rule. A mutant copied out of scripts/
  dies on the relative import ./lib/entry-point.mjs instead of being graded, so it must be
  mutated in place.
- The verification sweep caught a CI-required gate red at HEAD, found by the round's own
  meta-family run and not by the unit under test: scripts/check-docs-budget.py (B1, cap
  2,000 lines) failed on this very plan file at 2,193 lines. It crossed the cap at
  6cfffb715 and has been red for four rounds because its only runners are check.sh and
  dev-ci.yml#static-gates and no PR has been opened on this branch, so CI never graded
  them. Repaired with the checker's own precedent — a dated waiver carrying a measured
  cut (line 163, "## 10. Round log"), so §1-§9 stays at 162 lines and the log moves to
  its own sibling — and proved load-bearing by withdrawing the entry and watching the
  gate name the file again. A required label with no local invocation is a promise.
- Method note carried forward: the first census was re-derived over git archive HEAD after
  it bled one lane's in-flight extraction into the counts. A census is not a gate — it is
  only as clean as the tree it reads, and the working tree is not that tree while other
  lanes edit.

### Round 50 (executed 2026-12-11) - gate health: running CI locally found six citation drifts at HEAD, five repaired, one parked behind another lane's file

- The round-46 lesson, now acted on: a CI-required gate is only enforced when a runner actually runs it, and this branch has no open PR, so dev-ci.yml has never graded anything. Round 47 ran the gates locally, starting with the job that holds ~110 of the 125 CI-required gates (a gate row carries no command field, so the workflow steps are the authority).
- Probe: every `run` step of dev-ci.yml#static-gates, 117 of 119, at the repo root with `bash -c`, and a bare `python3` token swapped for `python3.12` to reproduce the round-44 CI pin (host python3 is 3.9.6 and cannot parse several gate scripts). 114 green, 1 red, 1 skipped-env (bats). The probe's own two artifacts are recorded rather than repaired here: a ` && ` join corrupts a backslash-continued run block (the step is green when run verbatim), and a piped run reports the pipe's exit code.
- The single red was the CI-required cite-lines gate. The decisive method: the working tree is not the CI view while another lane has apps/mobile-tauri/src/lib.rs mid-extraction (178 lines on disk, 1,558 at HEAD), because every row citing that file reports DRIFTED forever locally. Extract `git archive HEAD` into a scratch tree and run the checker there - it resolves its root from `__file__`, so the snapshot grades itself. HEAD view before the repair: 6 DRIFTED / 0 SYMBOL-GONE. Working-tree view: 19 DRIFTED / 14 SYMBOL-GONE. CI would have failed on six rows, not nineteen.
- Repaired 5 of the 6 in f5429c650 `docs(citations): repoint five citations the CI cite-lines gate fails at HEAD` (4 files, 6 insertions/6 deletions), each truth re-derived with grep against the HEAD blob and never from the checker's own `actually :N` (which is itself derived from the drift it reports): EXTENDING.md:5 `topology.rs:870` -> the handler is at :883; how-to-tell-a-gate-can-fail.md:85 `check.sh:1202` -> the verify-shell-syntax --self-test step at :1259 (plain step :1258) and its neighbour clause `check.sh:808`/`:813` -> the replay-fork step at :861 with its self-test at :867; modules/inventory/README.md:2 `handlers.rs:220` -> the struct declaration at :39 and :81 `handlers.rs:218` -> the `impl EventHandler<SaleCompleted>` it names at :238.
- The 6th (plugin-guide.md:3 `manager.rs:168-169`) is a dated 2026-10-11 audit stamp deliberately quoting the stale coordinate of a source comment it flagged, and the doc-to-code rule leaves the source to its owner: suppressed with the checker's own `dead-ref: ok:` pragma appended after the stamp, the same shape docs/architecture/CRITICAL_PATH_INVARIANTS.md:28 uses.
- The 6th real (ARCHITECTURE.md:1 `manager.rs:146`) is PARKED, not skipped: ARCHITECTURE.md is dirty with another lane's work and AGENTS.md 7.3 makes a pathspec commit over a dirty file a sweep of their edits. The truth is recorded for whoever gets a clean file - the claim 'takes `plugins_dir`' resolves to `pub fn new(plugins_dir: &Path)` at :162 - and the row is ALSO a borrowed-anchor row: anchors_on() takes the nearest backticked token in the citation scope, which on that 2,000-char stamp line is `name`, 338 chars earlier, so the checker grades :137 against a symbol the claim never names. :162 satisfies the truth and the WINDOW=8 window.
- After the commit the HEAD snapshot is 509 OK / 1 DRIFTED / 0 SYMBOL-GONE with the single remaining row being the parked one, and the whole citation family is clean: check-citation-drift, check-comment-citations, check-comment-script-names, check-dead-refs, check-adr-status, check-api-surface, check-docs-budget, verify-root-policy.
- The whole-CI probe (every run step of all 19 jobs) is running in the background; its results are recorded in the next round row. Its inventory is already written down: the gates never yet run locally this session are cargo check --workspace --all-targets --all-features, cargo clippy --workspace --all-targets -- -D warnings, cargo doc --workspace --no-deps, cargo nextest run --workspace --all-features, cargo llvm-cov nextest, the Go license-server tests, and the website job's npm check/test/build/check:links/check:seo.
### Round 51 (executed 2026-12-11) — gate health: every CI-required gate ran locally; CI is green at HEAD except a host toolchain hazard

The unit: round 47 left the lesson durable — a CI-required gate is only enforced when a runner actually runs it, and no PR has been opened on 0.0.42, so local execution is the only enforcement this branch has. A whole-CI probe ran every `run:` step of all 19 jobs (197 steps, 900s per-step timeout, the bare `python3` token swapped for `python3.12` to reproduce the round-44 CI pin, Linux/network steps skipped): **172 green, 8 red, 17 skipped.**

Six of the eight reds were the probe’s own `join_run()` defects, not repo defects. Joining a multi-line YAML `run:` block with `" && "` chains bash **comments and control structures** into syntax errors (changes/Route rc=2, ci-docs-drift “Verify CI docs agree” rc=2, conventional-commit subjects rc=2), and keeping a line-ending backslash merges the continuation flags into the script path (i18n bundle parity rc=2; the coverage report’s rc=4 — the tokenization proof: bash hands cargo the flag `" --exclude"` with a leading space). Each step run verbatim is green: Route emits all seven buckets `true` on the non-PR arm, verify-ci-docs-drift.py reports 0 drift item(s), verify-commit-subjects.py --self-test passes 13/13 rungs, bundle parity reports 0 missing key(s) (en 5800 / id 5856 distinct keys) with CENSUS_SCAN_DIRS matching the workflow’s --scan-dirs, and `cargo llvm-cov nextest --workspace --all-features` (excludes app/mobile/bridge) runs 9285 tests: 9285 passed / 5 skipped in 161.487s.

Coverage floors graded from that report (the input is gitignored at .gitignore:124, so the downstream “Grade against the floors” rc=1 was a missing-input artifact): foundation 98.4% >= 97.0%, kasirmu-core 83.5% >= 81.0%, modules-inventory 87.2% >= 76.0%, platform-sync 76.0% >= 66.0%, workspace total 81.5% (63025/77321) informational — OK, and NOT raised (coverage-floors.json _policy requires a CI-environment measurement). The report must then be REMOVED from the root: scripts/verify-root-policy.py walks the tree and names it a stray root file (.gitignore:124 tolerates the artifact; the root contract does not), so a local floors grade leaves root-policy red until the file goes.

The one red that is real at HEAD is go-gate’s “Go test (short)” rc=1 — GO-LANE-TOOLCHAIN-01, unchanged from round 36. Go 1.27.4 at /opt/homebrew/Cellar/go/1.27.4 against go.mod’s “go 1.25.0”; pocketbase v0.39.6’s Collection.UnmarshalJSON breaks its own cycle with a type alias and Go 1.27’s encoding/json/v2 resolves the method through the alias and re-enters: “runtime: goroutine stack exceeds 1000000000-byte limit” after 125.962s. Decision stands: no code repair (the version lock forbids go.mod edits, the alias idiom is upstream, CI reads go-version-file) and the recorded proof stands (GOEXPERIMENT=none exits 0). Two other log lines are benign by design: ipRateLimiter and keyFailureTracker each log “recovered persist panic … (in-memory still authoritative)” on a nil-pointer write.

Verdict: at HEAD every CI-required gate CI would run is green locally except the Go gate, which fails only on the host toolchain, plus the citation rows that echo another lane’s uncommitted extraction (16 DRIFTED / 14 SYMBOL-GONE working tree, 1 DRIFTED at HEAD — the parked ARCHITECTURE.md:1 row). The probe itself is not promoted into scripts/ this round: a new scripts/ file enters several censuses (verify-runner-commands, check-comment-script-names, the selftest sweep) and that measurement is its own unit; the recipe is recorded in the journal entry for this round.



### Round 52 (executed 2026-12-11) — gate health: the local CI census is a tracked script, and it stopped hanging by leaving the sccache server alone

The /tmp whole-CI probe from round 47 became scripts/probe-ci-locally.py: every `run` step of every job in dev-ci.yml, run verbatim through `bash -c` whole (a joined block corrupts backslash continuations and turns a comment line into a syntax error - five probe-made reds in the first census), steps fanned out per matrix combination, step outputs answered by recording what a step wrote to its GITHUB_OUTPUT file, `python3` shimmed to `python3.12` on PATH the way the CI interpreter pin does, and SKIPPED-ENV / SKIPPED-CONTEXT instead of a guessed value. --job, --timeout, --json, --no-fail; exit 1 when a step is red, so a lane can use it as a gate.

Two repairs beyond the file itself. The Route step died at first because a step is a script plus an environment - the probe ran only the script, so the step env block (EVENT / BASE / HEAD_SHA) was missing and `set -u` turned it into an unbound variable. And the sccache daemon: SCCACHE_NO_DAEMON was added to stop a daemon keeping a poisoned environment, and it made a cargo-check step hang for eleven minutes with 0.44s of CPU. The stack sample puts cargo in exec_with_streaming -> read2::poll while lsof shows an sccache process with PPID 1 holding both ends of the pipes cargo waits on: the client run with no daemon in the way double-forks a server that inherits the caller's output pipes, so cargo waits for an EOF that cannot arrive. Without the flag the same step is green in 1.12s. So the daemon is left running, a stale one is stopped once before the census (stop_stale_server()), and the measurement sits in the WORKFLOW_OVERRIDES comment.

Census at this round: probe-ci-locally: 199 step(s) - 181 green, 4 red, 14 skipped. Red: Rustdoc workspace (deny warnings)                    rc=101; path:line citations                                  rc=1; Root allowlist policy                                rc=1; Go test (short)                                      rc=1 - the lane echo (at HEAD the cite-lines gate reports one row, the parked ARCHITECTURE.md:1 -> manager.rs:162 repair) and the Go host hazard (GO-LANE-TOOLCHAIN-01, no repair). Two gitignored census artifacts (coverage-probe.json, drift.log) kept the root-policy step red until they were deleted; 7d2646a78 removes the artifacts the census itself created (cleanup_artifacts, absent-before plus mtime-newer-than-run-start, files only), the kill proof neutralized it and watched root policy go red on drift.log.



### Round 53 (executed 2026-12-12) — bug hunt: the settings write moved inside a rusqlite transaction, pinned by a source pin

The register harvest took SET-WRITE-TX-01 (register :5212, filed 2026-12-10, round 16) out of the 14 rows still carrying an OPEN marker, as the smallest golden-rule violation: SettingsRepository::set (modules/settings/src/repository.rs:105) ran its UPSERT in AUTOCOMMIT with no transaction around it, against the AGENTS.md section 3 MUST. Nil blast radius measured (zero production callers), and dormant is not exempt.

Three measurements set the shape: rusqlite 0.31 exposes Connection::is_autocommit to no safe path a SQL callback can reach (Context hands over values, not the connection) and the crate is #![deny(unsafe_code)], so no runtime assertion can tell the two modes apart once a single-statement UPSERT is atomic in both; SELECT changes() returns 1 for every one of (insert / same value new timestamp / identical value and timestamp / different value), so a rows == 0 fail-closed branch is unreachable by construction; and no gate exists for the rule (grep over scripts/, .githooks/, the skills' scripts, gates.json, check.sh: nothing) because AGENTS.md section 3 lists it agent-enforced like Money — 1,603 SQL call sites in 201 production files sit behind that, most legitimately inside a caller's transaction, so a whole-repo static gate is not a one-round unit.

The repair is the modules/sales/src/repository.rs:328-344 idiom: unchecked_transaction on the same connection, a fresh NamespacedStore over Store::new(&tx) so the P3.2 ownership check still grades the statement, the rows-affected count read, rollback on zero, commit. The pin set_writes_inside_a_transaction (repository_tests.rs) is the gift_cards_dynamic_where_tests.rs idiom — read the production source and grade it — because the contract is a copy that must stay honest. Kill proof: the HEAD body in place, panic "set must open a transaction (SET-WRITE-TX-01)", 0 passed / 1 failed, the file restored byte-identical. Green: 23 unit tests (22 before) plus the doc test, cargo clippy -p modules-settings --all-targets -- -D warnings exit 0, rustfmt --check --edition 2024 clean (the hook's edition — 2021 invents an import-order diff that is not there).

Self-inflicted defect, caught only by re-running the citation gates after the commit: the first commit cited rusqlite lib.rs:1012, both HEAD-reading gates resolved that bare suffix to modules/settings/src/lib.rs (111 lines) and reported past EOF. A citation pointing OUTSIDE the repo resolves by unique suffix to a same-named local file and its line numbers are graded against it — repaired by naming the crate and the method, not a foreign line number, in a new commit (never an amend); both gates then reported 0 findings over 1,358 citations.

Verify (exit codes from unpiped runs): cargo test -p modules-settings → 23 passed / 0 failed (+1 doc test); cargo clippy -p modules-settings --all-targets -- -D warnings → exit 0; rustfmt --check --edition 2024 over both paths → exit 0; node scripts/check-citation-drift.mjs → 0 findings over 1,358 citations; node scripts/check-comment-citations.mjs → 0 findings; node scripts/check-comment-script-names.mjs → clean over 62 runner files; python3.12 .agents/skills/docs-auditor/scripts/check-dead-refs.py → 0 unresolved; check-api-surface.py → CLEAN. Two commits: a0d7b3e84 (the repair) and 81b5f372a (the citation reword), each through wtree-guard own → verify → commit → release.


NEXT UNIT (round 48, recorded for the round that follows): the transaction census behind SET-WRITE-TX-01 measured 1,603 SQL call sites across 201 production .rs files with NO gate anywhere grading the AGENTS.md section 3 MUST (grep over scripts/, .githooks/, .agents/skills/*/scripts, scripts/gates.json and scripts/check.sh for unchecked_transaction / outside a transaction / never write returns nothing, and section 3 lists the rule agent-enforced like Money). Most of those sites run inside a caller-owned transaction, so the unit that fits one round is a SPAN-AWARE static census of the own-transaction idiom (fn bodies that call .execute/.query without a transaction or a tx/conn parameter) shipped ADVISORY over the modules/* and crates/kasirmu-core/src/db families first, not the whole workspace - measured dormant code has no caller and repairing it changes a door no caller holds, which is a behaviour change nobody can observe, so the census must grade a DOOR (is a write outside a transaction) rather than a change. Held out of this round on purpose: TOP-PIN-01 (register :3271), TENANT-UNIQUE-01 (register :3683), MISC-TAXDIV-NEGATIVE (register :5222) and UPDR-01 / PLG-LINETARGET-01, the last two owner-design.


### Round 54 (executed 2026-12-13) - tooling: the transaction MUST has a gate

AGENTS.md section 3 marks the rusqlite-transaction MUST agent-enforced with no gate, the same
class as Money. The census behind SET-WRITE-TX-01 measured 1,603 SQL call sites in 201
production .rs files, the overwhelming majority inside a CALLER-owned transaction, so the
new scripts/check-write-transactions.py grades a DOOR (a SQL write with no transaction
evidence in scope), not a change. Measured: modules 55 files / 42 sites / 11 writes / 14
unresolved - own-tx 5, tx-handle 4, tx-param 2, conn-param 0, door 0; crates/kasirmu-core/src/db
97 files / 1261 sites / 311 writes / 510 unresolved - own-tx 149, tx-handle 52, tx-param 0,
conn-param 6, door 104, all 104 baselined in scripts/write-transactions-baseline.json with a
door outside the baseline or a stale entry exiting 1. Status ADVISORY, no ci block; the
promotion arc needs the two dev-ci.yml#static-gates steps first, then the flip.

Next unit (recorded, not owner design): the 104 baselined doors are now the detector for the
next SET-WRITE-TX-01. The queue is ranked by call traffic, so triage starts at the door with the
most write traffic in crates/kasirmu-core/src/db (the sales and products families), and the rule
for accepting a repair is the one the round-54 fixture already pins: an own-tx BEFORE the write,
not after it.

### Round 85 (executed 2026-12-22) — the failed migration that deleted its own backup

Round 54 left a detector and 12 `multi`-write doors. Triaged two by name (both false positives: the
`_in_tx` pair in `crates/kasirmu-core/src/db/staff.rs`, caller-transaction-scoped by contract, whose
public wrappers open `unchecked_transaction()` before the writes) and one by traffic
(`crates/kasirmu-bridge/src/settings.rs:386`, the pre-ADR #22 hardware-settings migration on every POS
startup). That one deleted the five legacy `settings` keys unconditionally, under a comment claiming
"after successful migration", while both writes above it are `warn!`-only. Fixed by gating the cleanup
on the canonical row landing. Red `left: None, right: Some("/only/copy")`; pins in both directions;
`cargo test -p kasirmu-bridge --lib` 1626 passed / 1 ignored; clippy and rustfmt clean. Commit `0c88df798`.

Next unit (recorded, not owner design): the nine untriaged `multi` doors, ranked by call traffic —
`crates/kasirmu-api/src/routes/tax_rates.rs:304`/`:320` first (`create_tax_rate`'s `tenant_id` and
`rounding_mode` stamps are `warn!`-only, so a crash between them leaves a row a snapshot cannot scope).


### Round 86 (executed 2026-12-22) — a created rate no till could read

Triaged the next multi-write door from round 85's register note. `create_tax_rate` (SQLite lane) created
the row, then stamped `tenant_id` and `rounding_mode` with `warn!`-only statements, and answered 201 either
way — a rate the branch snapshot (`WHERE tenant_id = ?`) never carries. Red first (`left: 201, right: 500`,
trigger-injected), then an attempted transactional fix that DIED on a nested BEGIN (`scopes.rs:68` commits
its own tx; three existing tests red with a masked 500), then the shipped fix: compensating delete + 500,
with the crash window named in the code. Commit `467f147f5`; `cargo test -p kasirmu-api --lib` 389 passed /
18 ignored; clippy and rustfmt clean.

Next unit (recorded, not owner design): `create_tax_rate_scoped_in_tx` in core + the ~10 call sites, so the
stamps join the store's transaction and the compensating delete disappears. After that, the two remaining
multi-write suspects: `crates/kasirmu-bridge/src/workspaces.rs:147`/`:160` and `tax_rates.rs`'s
`update_tax_rate`.

### Round 87 (executed 2026-12-22) — close the window round 86 documented

Added `create_tax_rate_scoped_in_tx(tx, …)` to `crates/kasirmu-core/src/db/tax/scopes.rs`; the public
`create_tax_rate_scoped` is now open → call → commit (signature unchanged, ~10 call sites untouched). The
hub route opens `db.unchecked_transaction()`, calls the `_in_tx` door, stamps `tenant_id` and
`rounding_mode` on the same transaction, commits; early returns drop `tx`. `discard_tax_rate` (round 86's
compensating delete) is gone. The trigger-injected Red passes unchanged via rollback. `kasirmu-core --lib`
and `kasirmu-api --lib` (389/18 ignored) green; clippy clean on both. Commit `9a30eb793`.

Next unit (recorded, not owner design): the two remaining multi-write suspects from the round-54 detector —
`crates/kasirmu-bridge/src/workspaces.rs:147`/`:160` (`repair_store_db_from_global_rows`) and
`crates/kasirmu-api/src/routes/tax_rates.rs`'s `update_tax_rate` — both now have the same trigger-injection
Red recipe and, where core is involved, the `_in_tx` pattern to copy.

### Round 88 (executed 2026-12-22) — the update arm catches up

`update_tax_rate_scoped_in_tx` added to core (the create arm's split); `update_tax_rate_scoped` reduced to
open → call → commit. The route holds one transaction across the tenant check, scope check, update and
`rounding_mode` stamp. Red used a COLUMN-scoped trigger (`BEFORE UPDATE OF rounding_mode`) so the store's
own UPDATE is untouched — the plain form would have failed the wrong statement. Also triaged and CLEARED
the detector's last `multi` door, `repair_store_db_from_global_rows` (idempotent `INSERT OR IGNORE`,
self-healing, per-row reporting by contract). `kasirmu-api --lib` 390 passed / 18 ignored (module 31/31);
`kasirmu-core --lib` green; clippy clean on both. Commit `ebd060e8f`.

With that, every `multi` door the round-54 detector found is either fixed or recorded as cleared. Next unit
(recorded, not owner design): move the detector's own `conn-param` population under the same triage — 29
writes in `crates/kasirmu-core/src/db` and 21 in `rest` call `.execute` on a caller-passed `&Connection`
with no transaction in scope, and a multi-write one there is the same gap these three rounds closed.

### Round 89 (executed 2026-12-22) — the transaction vein measured out, three ways

Triaged the population the round-54 detector does not grade (writes on a caller-passed `&Connection`):
six multi-write survivor fns, three test-only seeds, two correct `is_autocommit()` own-or-join callers,
one already cleared. `INSERT OR REPLACE` census (11 sites) clean apart from a latent near-miss in
`tenant_subscription` (omits `api_key`; nothing writes it yet). Five checkers run and green. No defect,
so no fix: the round's deliverable is the measurement, recorded as a register entry + journal note.
Commit `cc37263be`.

Next unit (recorded, not owner design): move the hunt off the transaction vein. The two shapes left
untried this session are (a) the UI/TypeScript surface, where no behavior gate exists and `npm run test`
is the only net, and (b) the money path's *cross-table* invariants (sale total vs tender vs refund
ledger) rather than single-function atomicity. Pick (b) first: it has runnable Red material
(`cargo test -p kasirmu-core --lib money`) and every prior round in this area produced a defect.

This file moves to `docs/plans/_done/done-todo-bug-hunting-procedure.md` only when all
four hold, and each is a command or an artifact, not a claim (AGENTS.md §7.4; a bulk
classification is not an acceptance):

1. one full round executed end-to-end under §3, with its charter in §10;
2. a journal entry appended in the `JOURNAL-part-N.md` shape naming the round;
3. at least one committed `fix(<area>):` commit carrying its regression test, with the
   register entry closed by struck-through text naming that commit;
4. the round's suspect → confirmed → fixed table filled in §10 above.

Until then the procedure is a proposal, and this file stays `todo-`.

**Status 2026-12-10, after round 2:** items 1, 2 and 4 hold — a full round ran end-to-end
under §3 (charter in §10, all ten phases including the Red-before-Green proof), the journal
carries its entry in the required shape, and §10's round-2 table is filled. Item 3 holds
too, with one caveat recorded here rather than in the filename: the `fix(bridge):` commit
`98ae1cf0f` closes **BR-S11** (originally filed as BR-S2; the register's BR-S2 was already
taken by a CLOSED row — the ID roster is read before a row is written), and its register
row is struck through naming that commit.
**BR-S1 is not closed by it** — it was re-graded to an owner decision, so it is the reason
the procedure stays `todo-`. Round 2 also showed the four-item list needs a fifth: a
confirmed defect discovered while repairing a *different* row (BR-S11 through BR-S1) is
still a round's fix, and it earns its ledger rows exactly as a sweep finding does.

**Status 2026-12-10, after round 3:** all four items hold again for round 3, and round 3's
`fix(tooling):` commit `d9612aecd` closes **TG-1** with its register rows struck through
naming it. The fifth lesson round 2 taught was paid forward here: round 3 repaired a
*detector*, and its first delegate (`scripts/run-pre-push.py --self-test`) turned out to be
red on the team's own macOS host, so a second finding (**TG-4**) was found, Red-proved and
closed inside the same commit. A repair that inherits a broken detector has only moved the
tautology — which is now the round's named rule: whatever the repair delegates to must run
green on this machine before the repair counts as done. **BR-S1 still holds the filename at
`todo-`**, alongside SC-2, SC-3 and HAL-MOJIBAKE-01.

### Round 90 (executed 2026-12-22) — the money path was already mined

Cross-table money invariants, read-only: over-refund bound in-tx (COR-25), quantity bound from
`deduction_locations`, refund currency match (COR-26), split-even exact by construction, cash
sufficiency gated in the shell, and the split-tender exponent pair dimensionally consistent
(`tenderedMinor` only read when base === charge currency). One absence found and deliberately NOT
fixed: core has no `tendered >= total` guard, because `tendered_minor` is the cash portion of a
mixed tender (`sales_crud.rs:82-89`). Register entry pinned with a "do not add this" note.

Second null round in a row. Next unit is a NEW shape, not this surface: read-then-write TOCTOU
inside a transaction (no census measures it).

### Round 91 (executed 2026-12-22) — a stale read wrote an absolute money total

The TOCTOU shape from round 90's hand-off, hunted with one subagent (reachable concurrency only).
Winner: `record_receivable_payment` / `record_payable_payment` read the row outside the tx, checked
the balance against that snapshot, then wrote an ABSOLUTE `paid_minor` - two collectors could leave
the stored total short of the payment ledger. Fixed `2f05d8c6e` (relative + bound in the WHERE,
status derived in SQL, `apply_paid_delta_in_tx` extracted so the refusal is driveable), two tests,
3781 passed. Statement-level Red, not a race reproduction - said so in the journal.

Left open with evidence: cloud-server sync push high-water mark (read in its own tx before the
insert tx; needs a per-tenant advisory lock on PG, unverifiable here), purchase-order receive and
`update_stock_count` status guards (same read-outside-tx shape, no shipped surface to interleave
them today).

### Round 92 (executed 2026-12-22) — sync push: verified, recorded, not patched

Confirmed the round-91 hand-off to the statement: the delivery stamp comes from a MAX read in its own
transaction (`tenant.rs:162-186`), the insert is a later transaction (`pg.rs:43`), and the pull filter
skips anything below a peer cursor — a batch can be accepted and never delivered. NOT patched on
purpose: the in-tx read is insufficient at READ COMMITTED, the correct fix is a per-tenant advisory
lock with the restamp moved inside that transaction, and there is no live PG here to verify it. The
acceptance test is also unwritable against today's API (the stale mark is not injectable). Recorded as
SYNC-PUSH-STALE-MARK-01 with a three-step landing plan.

### Round 93 (executed 2026-12-22) — the sync-push skip, fixed on a real PG

Round 92's blocker was "no live PG"; `docker start oz-pg-test-15432` removed it (PG 17.12, :15432).
Landed the plan from the register: pure `restamp_against_mark` + `delivery_ceiling` split out, and
`pg_push_batch_multirow` takes `pg_advisory_xact_lock(hashtextextended($1,0))`, reads MAX inside its
transaction, restamps, inserts. Test manufactures the window instead of racing it (rival holds the
lock, push blocks, rival commits, pull cursored at the rival row must see the batch) - negative
control RUN: `page ids = []` without the lock. 50/50 module green. Commit `e63678d06`.

Lesson for the next rounds: when a finding is blocked on infrastructure, TRY TO START THE
INFRASTRUCTURE before downgrading it to a record. The container was already on this machine.

### Round 94 (executed 2026-12-22) — transitions that overwrote their own guard

Purchase-order receive (both entry points) and `update_stock_count` checked a status outside the
transaction and then wrote unconditionally: a double receive re-adds stock, a completed count can be
overwritten. `3cf003eb1` moves the predicate into the WHERE and treats zero rows as the same
Validation error. Tests: reachable half + a statement pin (explicitly labelled, not a race).

Defence in depth rather than a reachable defect: one connection behind a mutex, no API route. Known
cost this round: two foreign compilation breaks in the shared tree, ~6 minutes of waiting.

### Round 55 (executed 2026-12-14) - bug hunt: the image push counter lost updates, and the census that found it graded 17 phantom doors

**IMG-WORKER-RACE-01 + TOOLING-CWTFQPARAM-01, both closed at 780f03387 / 79071b245.**
`crates/kasirmu-core/src/db/image_refs.rs` `mark_push_attempt` ran the failure bump as an
unlocked read-modify-write, so two retry workers both read `attempts=N` and both wrote
`N+1` - a silent lost update that under-counted the backoff schedule. Repaired with
`BEGIN IMMEDIATE` via `Transaction::new_unchecked` (the only spelling a shared
`&Connection` can reach; `unchecked_transaction()` opens `BEGIN DEFERRED` and would not
have taken the write lock before the read). The Red is a shared-file race test: 8 workers
x 200 rounds, `landed != 8 or attempts != 8` counts as a loss; it reported
`200 of 200 rounds lost` before the repair and passes after, and the existing
corrupted-blob error contract still returns `CoreError::Db`.

The triage that chose this door also found the gate defective: the round-49 param regexes
matched only `&Connection` / `&Transaction` while this repo writes
`&rusqlite::Connection` / `&rusqlite::Transaction`, so **17 of the 104 baselined doors
were phantom** - `_in_tx` / `_on` / `_with_conn` helpers whose own doc comments name the
Deref they were written for. One shared QUALIFIER group moved them (doors 104 -> 87,
conn-param 6 -> 23); the baseline was re-baselined with a round-50 note and a special
per-door note on the surviving success-path autocommit DELETE
(`crates/kasirmu-core/src/db/image_refs.rs:332:.execute`), which is its own transaction
because it is ONE statement. `OWN_TX` learned `Transaction::new_unchecked` too, or the
census would have graded the repair itself as still a door.

Two lessons recorded with it. **A direction that asserts only door membership cannot kill
a bucket-level mutant** - own-tx and tx-handle are both non-doors, so KP2 passed on its
first run and was rewritten to assert `own-tx == 4`. **Clippy is not run by the gate that
every lane runs** - the unused `mut` was invisible to `cargo check` and surfaced only in
`cargo clippy -D warnings`, which is the second instance of TOOLING-GATERED-01 and the
reason this round states the rule as run-clippy-on-touched-crates-before-committing.

### Round 56 (executed 2026-12-13) - tooling: the door shape is counted, so the next triage starts from a count

**Unit:** scripts/check-write-transactions.py + scripts/gates.json (6d655b84b, 2 files,
+133/-19).

The round-50 door triage read all 85 baselined doors by hand and concluded every one
holds exactly ONE write, which SQLite already wraps in its own transaction. The only
shape worth counting is a fn with MORE THAN ONE uncovered write, so the checker now
records that shape per door and prints it - and the next triage starts from a count
instead of a read.

**The count is of DOORS, not of statements.** A statement count re-flagged
mark_push_attempt, whose 3 writes are 2 inside BEGIN IMMEDIATE and only the success
DELETE uncovered. Measured: 85 doors, 83 single, 2 multi, and both multi doors are
crates/kasirmu-core/src/db/staff.rs create_user_in_tx, by design (staff.rs:572-579 -
the caller must already hold a transaction; callers do Store::new(&tx) at
staff.rs:540, profile/user.rs:147, provisioning.rs:846). The shape is a triage pointer,
not a verdict.

**Kill proofs.** KP3 (shape rule reverted to fn_writes > 1): the self-test fails
    "expected (6, 2), got (5, 3)". KP4 (door[chr(34)+chr(115)+chr(104)+chr(97)+chr(112)+chr(101)+chr(34)] deleted): KeyError - the direction that
reads the new field is the only one that can kill that mutant.

**Baseline-key derivation.** The fixture grew twice at the END of WRITE_TX_SOURCE, so
the earlier door line numbers 27/35/54/61/72 held - but the accepted-case baseline_doors
needed the two new doors at fixtures lines 137/138, and the first two attempts counted
newlines from the start of the FILE holding the literal, which is 90 lines off.

**Verification:** self-test 35 directions; census rc 0; the 8 meta checkers;
check-docs-budget, verify-root-policy, the docs-auditor trio, the 3 node citation
gates; json.tool on gates.json; bash -n scripts/check.sh.

### Round 57 (executed 2026-12-12) — tooling: the census could not see a savepoint or a long literal, and both were hiding doors

- **TOOLING-WTXWINDOW-01** — `scripts/check-write-transactions.py:first_arg_sql` sliced its
  argument with `strip = code[at : at + 400].lstrip()`, so a SQL literal longer than that
  window was cut mid-literal, failed both the string and the identifier match at the window
  head, and returned `("opaque", "")`: 53 write sites, 8 of them doors, were invisible to
  the whole census. Proof: `crates/kasirmu-core/src/db/cart.rs:78` `.execute(` takes a
  405-character INSERT. Rewritten as index arithmetic (`_skip_ref` + `_string_end`, both
  new and both documented), with `if char == chr(92): i += 2` so a Rust line continuation
  inside the literal survives, and `IDENT_RE.match(code, at)` instead of a match over a copy.
- **SQL-text savepoint** — `OWN_TX` matched a transaction only as a method/constructor
  spelling followed by an open paren, so `.execute_batch("SAVEPOINT name")`
  (`crates/kasirmu-core/src/db/downgrade.rs:78-80`) was invisible and its whole
  correctly-nested savepoint graded as autocommit. New `SQL_TX`
  (`\bSAVEPOINT\s+[A-Za-z_][A-Za-z0-9_]*`) plus `census_family()` feeding the position
  comparison from BOTH regexes, so a savepoint opened after the write still guards nothing;
  RELEASE / ROLLBACK TO of the same name does not match because neither carries the
  SAVEPOINT word.
- **Measured at HEAD `a62a6a7be`** — modules 55 files / 42 sites / 12 writes / 11
  unresolved — own-tx 5, tx-handle 4, tx-param 3, conn-param 0, door 0. core-db 97 files /
  1261 sites / 364 writes / 387 unresolved — own-tx 195, tx-handle 48, tx-param 0,
  conn-param 30, door 91. The window fix revealed 8 doors and the savepoint fix closed 2
  (`downgrade.rs:83` and `:105`), so the net move is 85 doors to 91 — 87 single / 4 multi,
  and every multi is by design (`staff.rs` `create_user_in_tx` / `update_user_in_tx` per
  `staff.rs:572-579`).
- **Baseline re-taken** — `scripts/write-transactions-baseline.json` holds 91 doors: 7 new
  with the shared round-52 note, 1 stale `downgrade.rs:83` withdrawn. Wire format proven
  first: `json.dumps(old, indent=2, ensure_ascii=False) + chr(10)` is byte-identical
  (`sort_keys=True` is not, so do not sort).
- **Self-test 36 directions** — new fixture fn `sql_text_savepoint_write` at the END of
  `WRITE_TX_SOURCE`, three new directions (own-tx 7, unresolved 4, and "a savepoint opened
  as SQL text through execute_batch is a transaction"), floor numbers and both measured
  docstring lines re-derived.
- **Two kill proofs** — KP5 (SQL_TX removed) rc 1 with 2 new doors in
  `fn sql_text_savepoint_write`; KP6 (400-char slice restored) rc 1 with 312 writes / 84
  doors / 7 stale baseline entries. Both mutants deleted and the file restored
  byte-identical. A first KP6 draft crashed on `STRING_RE.group(1)` (AttributeError),
  which detects nothing — the corrected mutant changes ONLY the window.
- **Unresolved population stays honest** — resolving a first-arg ident against a let-bound
  plain literal resolves exactly 1 of the 524 unresolved sites
  (`crates/kasirmu-core/src/db/products_stock_adjust/ledger.rs:222`), and that fn opens
  `unchecked_transaction()` at `ledger.rs:179`, so it is own-tx and not a door. The rest
  are params!() arguments already graded at their prepare, format!() templates, or
  `rusqlite::params![]`.
- **NEXT** — the remaining 91 doors, triaged by write traffic, with the sales and products
  families first; accepting a repair only when the transaction opens BEFORE the write. The
  4 multi doors are already read and are all by design, so the triage is a by-hand audit
  of the single doors to confirm none is a read-modify-write.

### Round 58 (executed 2026-12-12) — tooling: a BEGIN IMMEDIATE opened as SQL text was
  invisible, so two real transactions graded as autocommit doors


**Round 51 second finding, TOOLING-WTXBEGIN-01.** The triage census of the 91 baselined
doors read every one of them as a SINGLE statement except the four by-design multi doors
(`staff.rs` `create_user_in_tx` / `update_user_in_tx` per `staff.rs:572-579`), so a single
autocommit statement — which SQLite makes its own transaction — is not an atomicity gap and
no door in that tier earns a repair. The census did surface a defect of the opposite
direction: `SQL_TX`
(`scripts/check-write-transactions.py`) matched a transaction opened as SQL TEXT only when it
was spelled `SAVEPOINT <name>`, so a transaction opened as
`execute_batch("BEGIN IMMEDIATE")` was invisible to `OWN_TX` as well and every statement
inside it graded as an autocommit door. Two real doors wore that clothes, both measured over
the graded population with `git grep "BEGIN"`:

- `crates/kasirmu-core/src/db/popularity.rs:982` — `self.conn.execute_batch("BEGIN IMMEDIATE")?;`,
  then a closure at `:984-991` holding the `prepare_cached` UPDATE at `:986`,
  `COMMIT` at `:994` / `ROLLBACK` at `:998`.
- `crates/kasirmu-core/src/db/stock_counts.rs:112-114` — `let owned = self.conn.is_autocommit();`
  `if owned { self.conn.execute_batch("BEGIN IMMEDIATE")?; }`, then the write at `:117` and
  the commit-or-rollback at `:175-180`.

This is the census UNDERCOUNTING protection, not missing a defect — the repair makes the
reader able to see a transaction that was already there.

**The fix** — `SQL_TX` widened to a shared opening-word test:
`r"\bSAVEPOINT\s+[A-Za-z_][A-Za-z0-9_]*"` OR `r"|\bBEGIN(?:\s+(?:IMMEDIATE|DEFERRED|EXCLUSIVE))?\b"`.
The trailing `\b` keeps `BEGINNING` from matching, and a COMMIT / ROLLBACK / RELEASE of the
same name does not match because none carries the opening word. `census_family()` already
feeds the position comparison from both regexes, so a savepoint or a BEGIN opened AFTER the
write still guards nothing. Comments are masked before this runs, so only string contents
reach the regex; the whole-repo `git grep "BEGIN"` census over the graded trees found 51
lines, of which 2 are code and 49 are comment prose.

**Measured before / after over the whole graded population** (both checker versions
snapshotted, each run `--root <repo> --baseline-file scripts/write-transactions-baseline.json
--report-only --json`): core-db own-tx 195 → 197, door 91 → 89, single 87 → 85, multi 4,
and every other bucket identical (97 files / 1261 sites / 364 writes / 387 unresolved,
tx-handle 48, tx-param 0, conn-param 30). No NEW door appeared, so the widening moved
exactly the two intended rows and nothing else.

**Baseline withdrawal** — the two now-stale entries (`popularity.rs:986:.prepare_cached`,
`stock_counts.rs:117:.execute`) were withdrawn from
`scripts/write-transactions-baseline.json`, which holds 89 doors again. The withdrawal
records the real reason in the `_note` (the transaction WAS there and the reader could not
see it) rather than deleting silently. Wire format re-proven first:
`json.dumps(old, indent=2, ensure_ascii=False) + chr(10)` is byte-identical to the HEAD
blob, so the diff is a pure subtraction of two rows plus one appended paragraph.

**Self-test 37 directions** — a new fixture fn `sql_text_begin_write` at the END of
`WRITE_TX_SOURCE`, which opens `execute_batch("BEGIN IMMEDIATE")`, runs one write inside a
closure, then COMMIT on Ok and ROLLBACK otherwise, plus one new direction ("a BEGIN
IMMEDIATE opened as SQL text through execute_batch is a transaction"). The fixture
population expectations moved own-tx 7 → 8 and unresolved 4 → 7, and the module docstring
gained a `ROUND-51 ADDENDUM` paragraph and its measured totals now read 89 doors.

**Kill proof KP7** — the BEGIN alternative alone removed on a scratch copy written IN PLACE
as `scripts/_t.py` (a mutant copied outside `scripts/` dies on its relative import): the
self-test fails with `expected 8, got 7` and `expected (8, 7), got (9, 8)`, and the real
census fails with `2 new door(s)` naming exactly `popularity.rs:986` and
`stock_counts.rs:117`. The mutant was deleted and the checker restored byte-identical
(`cmp` clean) afterwards.

**Committed as `5511effd7`** — `fix(tooling): see a BEGIN IMMEDIATE opened as SQL text as a
transaction`, three files, +67/-22.

**NEXT** — the 89 remaining doors, triaged by write traffic. Every one reads as a single
statement, so a by-hand audit that finds no read-modify-write closes the class: the
census is already at the point where its own detector is the only thing finding work, and
the next round should spend itself on the sales and products families with the
`written`/`read` word lists extended first.
**NEXT UNIT:** the census undercounted protection once already and both blind doors were real
transactions, so the next unit is the same shape-ward: run the census and take the 89
remaining doors (85 single, 4 multi) by write traffic - sales and products families first -
and check each fn for a third opening spelling a Rust-method match could miss
(`execute_batch("BEGIN")` bare, a `SAVEPOINT` whose name is a bind parameter, or a
`with_immediate_transaction` reached through a `&mut Connection`) before accepting any
repair. The rule stays that a repair is accepted only when the transaction opens BEFORE
the write, and that a closure is never graded on its own words.
### Round 59 (executed 2026-12-12) — tooling: no third opening spelling exists, so the reader was widened to the quoted savepoint NAME, and the door gate was promoted to required

**Unit.** The round-58 row queued the same shape-ward run: take the 89 remaining doors
(85 single, 4 multi) by write traffic and check each fn for a third opening spelling a
Rust-method match could miss, before accepting any repair.

**Negative census, and it decided the round.** Every transaction-opening spelling over the
graded trees measures 163 candidate lines, of which 4 carry an opening word in CODE
(three BEGIN, one SAVEPOINT) and all four are the already-known sites
(`downgrade.rs:80`, `popularity.rs:982`, `stock_counts.rs:114`). Walking each of the 89
door fns forward from its header for an unmatched spelling measures 5 hits, ALL of them
comments `mask_comments()` blanks (`image_refs.rs:342`, `:350`, `staff.rs:575`,
`tables.rs:318`). No production site carries a third unmatched spelling, so **no repair
is due** and the unit is a blind-direction reader widening. The three spellings the row
named were dispositioned by measurement: a bare `execute_batch("BEGIN")` string is
already covered by the round-51 optional mode word; a `SAVEPOINT` whose name is a bind is
not valid SQLite (a savepoint name is a name, plain or quoted, never a bind); and
`with_immediate_transaction` is already covered because `OWN_TX` carries no leading
boundary.

**The one real gap.** `SQL_TX` accepted a savepoint name only as a plain identifier, but
the SQLite grammar may name a savepoint with a quoted identifier or a string literal, so
a fn opened that way would grade every statement inside it as an autocommit DOOR — the
undercount direction of TOOLING-WTXBEGIN-01. Fixed in `c93078432`
(`fix(tooling): see a savepoint with a QUOTED name as a transaction`, +91/-4) with the two
quoted-name branches, each carrying an OPTIONAL leading backslash, pinned by the new
fixture fn `sql_text_savepoint_quoted_write` and a new direction; self-test 38 directions.
Kill proof KP8 fails the self-test and leaves the real census unchanged at 89 doors — the
fixture is the detector, the census is the no-collateral evidence.

**Promotion (the fifth arc traversal, `6b6df1f52`).** Two steps added to
`dev-ci.yml#static-gates` (Write transactions + self-test, 0.42s / 0.13s measured
unpiped, placed before the ORDERING RULE comment) and `scripts/gates.json` row
`write-transactions` flipped `advisory` -> `required` with the `ci` block. Proof:
`verify-ci-docs-drift.py` exit 0, plus the whole meta sweep and both new steps executed
verbatim. A NEW uncovered SQL write is now refused at PR time.

**NEXT UNIT:** the reader is now clean in every direction measured — the next unit is to
take the multi doors as the triage tier and prove each caller-held claim by name, since a
single door is its own SQLite transaction and a multi door is the only atomicity risk.
`staff.rs:629`/`:648` (`create_user_in_tx`), `:718`/`:764` (`update_user_in_tx`) and
`:969` (`purge_expired_users`) are baselined by design on the `staff.rs:572-579` note and
three call sites (`staff.rs:540`, `profile/user.rs:147`, `provisioning.rs:846`); the unit
is to re-verify each of those three callers still holds a transaction at HEAD, because
the note is prose and a caller can drift without editing the callee.

### Round 61 (executed 2026-12-12) — tooling: the conn-param bucket records a row per write, and the caller census traces it

The round-54 triage of the `conn-param` bucket measured 30 sites over 10 files, 12 of them
inside four multi-write fns, every call site protected — a negative verdict the census could
not itself deliver, because the bucket is counted in aggregate only. Two blind spots, one
cause: `census_family()` increments `conn-param` and records no row, so no per-site listing
exists, and `--callers` traces `multi_door_fns(doors)`, so a multi-write fn behind a
`&Connection` parameter was invisible to the caller rule. Four fns wear that shape at HEAD:
`loyalty.rs` `earn_points_with_conn` (3 writes), `reverse_loyalty_on_refund` (2),
`assignments.rs` `write_assignment_scope_on` (5), `audit.rs` `set_audit_rate_limit_for_test`
(2, `cfg(test)`) — and the round-54 hand census already read all 14 call sites (10 own-tx,
4 param, 0 unprotected), so the widening had to reproduce that verdict, not invent one.

Repair: `census_family()` records one row per conn-param write (file, line, fn, call, sql)
while the bucket stays counted and NEVER graded — a `&Connection` param may carry a
caller-opened transaction, since rusqlite `Transaction` derefs to `Connection`;
`conn_multi_fns()` mirrors `multi_door_fns()`; `caller_census()` traces the UNION of door and
conn names, tags each site with its shape, and refuses a traced name with no call site in the
walked population. The safety property is a cross-check: the recorder and the aggregate are
fed by the same write, so `conn_recorder_violation()` refuses a tree where they disagree — a
recorder that stopped appending would otherwise report the one ungraded bucket clean without
reading it.

Measured over HEAD `7870f7b54`: the door census is unchanged (core-db own-tx 197, conn-param
30, door 89 = 85 single + 4 multi, 0 new, 0 stale) while the caller census widens from 2
fns / 6 sites to 6 / 14 — `door_fns` `[create_user_in_tx, update_user_in_tx]`, `conn_fns`
`[earn_points_with_conn, reverse_loyalty_on_refund, set_audit_rate_limit_for_test,
`write_assignment_scope_on]`, counts own-tx 10 / param 4 / 0 unprotected — the hand verdict
reproduced, so no repair is earned and the widening is a detector. Self-test 45 -> 58
directions; kill proofs KP8 (recorder disabled — 0 recorded row(s) vs 30 counted, red in both
directions), KP9 (`conn_multi_fns` threshold), KP10 (no-call-site refusal removed).
`scripts/gates.json` row `write-transactions` `_note` gained the round-54 addendum and its
round-53 splice seam was repaired (the sentence it had been spliced into read
`directions.same class as Money`, and `the door belongs to the caller caller` had a doubled
word) — a garbled rationale is a defect nothing fails on.

### Round 62 (executed 2026-12-12) — tooling: the graded bucket never said who opened the handle, and the caller census now traces it

The `tx-handle` receiver bucket was the third direction the transaction census could not
reach, and its blindness runs OPPOSITE to the round-57 / round-58 repairs: those readers
undercounted protection (a transaction opened as SQL text was invisible, so real doors were
baselined as debt), while this one graded a write PROTECTED and stopped, so nothing asked who
opened the handle the callee receives. A callee taking `tx: &Transaction` and writing two
statements through it is caller-owned by the very rule the door census already enforces, and
ten such fns exist at HEAD — including `provisioning.rs` `provision_device_inner`, whose
parameter is `tx: &Connection` and whose ten writes therefore grade tx-handle by the receiver
rule rather than conn-param, because the ladder tests `recv_tx` first. That ordering was the
gap: the bucket was recorded as an aggregate count (48 sites) and never as a row.

Repair, the same shape as the round-54 conn-param widening one bucket further:
`census_family()` appends one row per tx-handle write (file, line, fn, call, sql) when a
recorder is passed, bounded by `tx_recorder_violation()`, which refuses a tree where the
recorded rows and the counted bucket disagree — a recorder that stopped appending would report
the ONE bucket this census GRADES as clean without reading it. `tx_multi_fns()` mirrors
`multi_door_fns()` and `conn_multi_fns()` exactly, `caller_census()` traces the union of door +
conn + tx names, each site carries the shape it came from (tx beats conn beats door, because
one fn can sit in two buckets), and the no-call-site refusal loops over the two handle buckets
so a narrowed population cannot read as a zero-site green.

Measured over HEAD `b6b3ad16d`, reproducing the round-54 hand verdict and closing the one name
it had not reached: 16 traced fns (2 door + 4 conn-param + 10 tx-handle), 53 call sites, 36
own-tx / 17 param / 0 self / 0 no-tx, unprotected `[]`; the tx half is 39 sites (26 own-tx,
13 param) and adds `claim_statutory_number_for_sale` at `fiscal.rs:590`,
`sales_checkout.rs:923`, `sales_lifecycle.rs:741`. The DOOR census is unchanged (core-db
own-tx 197, tx-handle 48, conn-param 30, door 89 = 85 single + 4 multi; modules door 0), so no
baseline row moves — the no-collateral evidence that the tx bucket was protection all along.

The lesson worth carrying out of this round is about the checker and not the code: the kill
proofs initially asserted an EXIT CODE, and exit 2 is shared by the caller floor, the
population floor and the no-call-site refusal, so a direction written for one refusal passed
under a mutant that removed it. `callers_of()` now returns stderr as a third value and the
three directions assert the refusal TEXT. Renaming the refusal labels to the real bucket names
separately broke every run, because the per-site shape tag still carried the short spelling —
the fix decoupled the bucket label the message names from the shape tag the report groups by.

**NEXT UNIT:** the traced population is now doors + conn-param + tx-handle multi-write fns
(16 fns, 53 sites, all protected), so the unit left is the `unresolved` population (387 sites
at HEAD, counted and never graded — 284 unresolvable idents and 240 opaque-or-unknown, already
audited by hand in round 52 where exactly one resolved to a write inside an existing
transaction) and then the recorded conn rows walked BY WRITE TRAFFIC for a real atomicity gap
rather than only tracing multi-write fns. The rule stays that a repair is accepted only when
the transaction opens BEFORE the write, and that a closure is never graded on its own words.


### Round 63 (executed 2026-12-12) — tooling: a bind array is not an SQL argument, so the unresolved population halved without moving a door

The fourth direction the census could not reach, and the first that was bookkeeping rather than a
shape of write. `first_arg_sql()` reads the first argument of a SQL call as the SQL it
runs; when the argument is a rusqlite BIND array — `stmt.execute(params![id])` — there is no
SQL in it, because the SQL was graded at the `prepare`. The census read the bind array as an
unresolvable SQL ident and filed the site UNRESOLVED, so a real WRITE through an already-prepared
Statement handle joined no bucket. The measurement that sized the blind spot: the 284 ident-shaped
unresolved sites inside the 398 collapse to **14 distinct names**, and **235 of them are a bind
array** (`params` 196, `rusqlite` 21, `param_refs` 10, `bound` 4, `binds` 2,
`params_refs` 1, `ids_only` 1) — so three-quarters of the "unresolved" population
was never a SQL question at all.

Two separable changes. `BIND_ARGS` skips a first argument named by one of the seven measured
bind spellings, guarded by `consts.get(sql) is None` so a binding that DOES resolve keeps its
grade — `const_named_params`, a `let params = "INSERT ..."` beside a
`stmt.execute(params)` call, still earns a door. `let_map()` resolves `let <name> = "literal"`
the way `const_map()` already resolved `const|static`, **per function** and not file-scoped:
the first widening folded `let` into `CONST_RE` and the file-scoped map then resolved one fn's
`let params = "INSERT ..."` for a bind call in a DIFFERENT fn (cross-fn shadow; fixture tx-param 0 →
2, conn-param 3 → 4). `const_map()` stays file-scoped because consts are; the let binding gets
its own regex and its own map, merged per fn in `census_family()` as
`consts = {**file_consts, **let_map(body)}`.

Measured with identical args, the HEAD copy of the checker kept as the control: sites 1,303 → 1,068,
unresolved 398 → 162, writes 376 → 377, own-tx 200 → 203, tx-handle 48 → 52, conn-param and tx-param
unchanged, **doors 89 → 89** — no baseline row withdrawn and no new door, the same no-collateral
evidence the last three rounds produced. The one promoted write is
`products_stock_adjust/ledger.rs` (its `let insert_sql = "INSERT INTO stock_movements ..."`
beside the shortfalls loop), moving 0 writes → 1, own-tx. Per-file diffing proved every other mover
lost only unresolved rows.

Kill proofs KP14–KP18, each a throwaway copy at `/tmp/_kpN.py` run against BOTH the self-test
and the real census, all five red with the live checker green: KP14 `BIND_ARGS = frozenset()`
(census sites 1,261 and unresolved 386, +227 each — the inflation defect returns); KP15 the skip moved
back after `sites += 1` (my own shipped defect; exactly ONE fixture direction fails, the sites
column of the new `(44, 10)` pair, which is the proof that column is load-bearing); KP16 the
precedence guard dropped (`const_named_params` loses its door, 9 doors / 8 names); KP17
`let_map()` dropped (the `ledger.rs` write is lost again — writes 365 → 364,
unresolved 159 → 160); KP18 `let` folded into `CONST_RE` (the cross-fn shadow, pinned by
the fixture and by nothing else, because no real file holds a `let <bind-name> = "literal"`).
Self-test 71 → 72 directions; census rc 0; `--callers` unchanged at 16 multi-write fns, 53
protected call sites, 0 without a transaction in the caller.

The framing worth keeping: this round did not find a bug. It removed 236 rows of noise so the next
round reads a population it can judge. What is left of the unresolved population is honest — about
90 ident-shaped sites, of which 9 of the 14 names are `format!`/`Lazy`-built and cannot
be resolved without evaluating the template, plus the opaque tail.

**NEXT UNIT:** the traced population is now doors + conn-param + tx-handle multi-write fns (16 fns,
53 sites, all protected) and the bind-array bookkeeping is closed, so the unit left is the walk of
the recorded conn rows BY WRITE TRAFFIC for a real atomicity gap — never walked, and the 12
conn-param writes inside the four fns are protected by their callers today, which is the claim a
caller can drift away from without the callee changing. The `unresolved` population (162 sites
at the working tree) stays the measured low-yield alternative: round 52 walked it by hand and
exactly one site resolved to a write inside an existing transaction, and 9 of the 14 ident names
cannot be resolved without evaluating a `format!` template. The rule stays that a repair is
accepted only when the transaction opens BEFORE the write, and that a closure is never graded on its
own words.

### Round 64 (2026-12-13) — the conn write-traffic walk, shipped as `--chains`

The recorded unit was the walk of the recorded conn rows **by write traffic** for a real atomicity
gap, rather than only the multi-write fns `--callers` traces. It is now a mode inside the checker:
`python3.12 scripts/check-write-transactions.py --chains --root . --baseline-file
scripts/write-transactions-baseline.json` (implies `--callers`).

**What the traffic probe measured first** (`/tmp/_conn_traffic.py`): conn rows 30 across 22 distinct
fns; every conn fn has exactly ONE call site and every one is `param` (own-tx 0, self 0, no-tx 0);
write traffic `write_assignment_scope_on` 5, `earn_points_with_conn` 3, `reverse_loyalty_on_refund` 2,
`set_audit_rate_limit_for_test` 2, and 18 fns at 1 write. So widening the trace to all 22 adds 18
single-write fns and changes no verdict — `--callers` had already traced the four that matter.

**Why one hop was not enough.** A site whose caller takes `&Connection` is graded `param`, and that
grade is an ASSUMPTION: the door belongs to the caller's caller, and nothing read the frame that
opens it. Round 53 chased one such fn by hand (provisioning.rs:846, whose caller opens the tx at
:419); a chain walk generalises that chase so the assumption becomes something a checker tests.

**The walk.** `CHAIN_DEPTH = 8`; `chain_terminals(name, sites_of, origin, depth, seen, defs_of)`
recurses only while each frame takes the handle as a parameter and stops at five terminals — `tx`
(a caller opens one before the call), `no-tx` (none), `root` (no call site anywhere in the
production population), `cycle`, `depth`. A no-tx chain and a root the baseline does not name are
exit 1; a cycle is **reported and never refused**, because a mutually recursive pair of param frames
proves nothing about a door — the pair in this tree is `products_stock_query.rs`
`create_product_if_absent_in_tx` / `create_product_if_absent_with_tx`. A callee with one own-tx
caller is not walked past that caller, so the walk never grades a frame that was never the callee
door. `chain_census()` walks the same repo-wide production set `--callers` uses (812 files, not the
152 the door census grades) with memoised `sites_of` / `defs_of`; `chain_violation()` refuses an
unnamed root and reports a disappeared one.

**Two silent failures of my own, both worth keeping.** (1) The first implementation printed 17
terminals — 12 tx, 5 cycle, 0 root — which contradicted the hand probe's 3 roots. The cause was a
**dropped backslash**: `re.sub(r"^fns+", "", s["fn"].strip())` matches nothing when the head is
`fn create_owner_in_tx`, so every frame kept its `fn ` prefix and no call site ever matched, so
mutual recursion *and* a genuine root both read as a cycle. The fix is `bare_fn()` — strip the
prefix with `startswith` and slicing, **no regex**, because a regex through the write tool is one
dropped backslash away from matching nothing. (2) `chains_of` first passed the raw doors dict as
the whole baseline and died on "baseline must be an object with a 'doors' object" — read the
loader contract before reusing a helper.

**A root is now actionable.** A dead end that names no file and no line sends the reader to grep a
name, so the terminal carries the DEFINITION of the caller that has no caller of its own (`defs_of`
built from `fn_spans` over the same file set) — the frame the chain stopped at, not the callee the
walk started from.

**Measured over HEAD on 2026-12-13** (rc 0): the door census and the caller census are UNCHANGED —
core-db 97 files / 1034 sites / 365 writes / 159 unresolved, own-tx 198, tx-handle 48, conn-param 30,
door 89 = 85 single + 4 multi; modules 55/34/12/3; 16 multi-write fns (2 door + 4 conn-param + 10
tx-handle), 53 protected call sites, 0 no-tx. **Chain walk: 18 terminals — 16 tx, 0 no-tx, 2 root,
0 cycle, 0 depth.** So the conn-row write-traffic walk discharges with **no atomicity gap in the
tree**. 12 of the 16 tx terminals name their door frame (`adjust_stock_scoped`
bridge/products/stock.rs:76, `apply_remote` sync/queue.rs:623, `apply_remote_atomic_full` :327,
`create_refund` refunds.rs:495 and :427, `issue_tax_invoice_for_sale` fiscal.rs:590,
`create_tax_rate_scoped` kasirmu-api/src/pg/tax_rates.rs:323, `create_kds_order_with_target`
kds.rs:98, `create_user_with_profile` profile/user.rs:147, `earn_points` loyalty.rs:363, `handle`
modules/inventory/src/handlers.rs:254, `provision_device` provisioning.rs:420,
`update_staff_scoped` apps/mobile-tauri/src/commands/staff.rs:429, `write_assignment_scope`
assignments.rs:532).

The **2 dead ends** are baselined with a reason each: `create_product_if_absent_with_tx` reaches
`create_product_if_absent_in_tx` (products_stock_query.rs:230), a caller-owned-tx wrapper with
ZERO production callers — `scripts/verify-quota-coverage.sh:121` already records it as a public
Store create door nothing has wired a caller to yet, so nothing ungated runs today and whoever
wires it up must gate first; and `set_audit_rate_limit_for_test` reaches
`reset_audit_rate_limit_for_test` (audit.rs:383), whose only callers are test code, which
`population()` drops by construction. A root that disappears is reported, never refused.

**Pins.** Self-test 72 → 84 directions (ten chain directions plus one pinning the root location):
`--chains` implies the caller census; a two-hop param chain is followed to the frame that opens the
transaction; that chain is green; the same tree with the door withdrawn is red and names the fn, the
phrase and the frame; a dead end is red until the baseline names it and green once it does; a cycle
terminates as a cycle with rc 0; the own-tx short-circuit yields exactly one terminal. Kill proofs
KP14–KP19, each mutated in place on a scratch copy and the original left byte-identical — M1 the
recursion replaced by `return []` (walk never recurses past one hop), M2 the chain baseline
ignored, M3 the own-tx short-circuit removed, M4 a no-tx caller relabelled `root`, M5 the `seen`
set dropped, M6 the root definition location dropped. Control: 84 directions, rc 0.

The framing worth keeping: a `param` grade is the one claim this family takes on faith, and after
this round every chain in the tree has been walked to the frame that holds its door — the answer
found no gap, which is the result the walk exists to be able to produce.

**NEXT UNIT:** the short-circuit is the blind direction this round left: a callee with one
own-tx caller and one param caller whose chain reaches a no-tx frame is reported as a SINGLE
tx terminal, so the unprotected second path is invisible by design (round-57 direction 10
pins it). The repair is to walk every branch and tag the protected one, so a fn is green only
when EVERY chain it holds reaches a transaction — and to re-measure the 16 traced fns under
it, because the assumption that made the short-circuit safe (a callee with a door has no
undoorned path) has never been tested against the tree. The measured low-yield alternative
stays the `unresolved` population (162 sites at HEAD, ~90 ident-shaped, of which 9 of the 14
names are `format!`/`Lazy`-built and need template evaluation). The rule stays that a repair
is accepted only when the transaction opens BEFORE the write, and that a closure is never
graded on its own words.
### Round 65 (2026-12-13) - the walk now visits every branch, and the branch is where the gap would have been

**The unit.** The blind direction the round-64 row left behind, executed: `chain_terminals` returned on
the first own-tx or no-tx call site it reached, so a callee holding two branches was answered with the
branch the walk happened to reach first. The mode existed to test an assumption (a `param` grade IS an
assumption) and inherited it.

**The repair.** `chain_terminals` now walks EVERY call site of a callee and appends one terminal per
site: an own-tx site IS the door, a no-tx site IS the gap, and a param or self site hands the question
one frame up. Two directions pinned the short-circuit and were rewritten; a third was added in the
direction that stays green (a callee whose two branches each reach a door), because a widening is not
believed only on its refusals. Self-test 84 → 85 directions.

**Measured over HEAD (2026-12-13), before / after:** chain terminals 18 → **89**; reach a transaction
16 → **87**; reach none 0 → **0**; dead-end 2 → **2**; cycle 0 → **0**; deeper than depth 0 → **0**. Every
other census is byte-identical (core-db 97 files / 1034 sites / 365 writes / 159 unresolved - own-tx
198, tx-handle 48, tx-param 0, conn-param 30, door 89 = 85 single + 4 multi; modules 55/34/12/3; caller
census 16 traced fns - 2 door, 4 conn-param, 10 tx-handle - across 53 protected call sites with 0
no-tx). The 18 became 89 because two callees hold every branch in the tree:
`adjust_stock_at_location_with_reason` 25 terminals and `check_stock_threshold_and_alert_in_tx` 25,
then `clear_tier_default` 6, `earn_points_with_conn` 4, nine fns at 3, two at 2, two at 1. The two dead
ends are the pair the baseline already names (`create_product_if_absent_with_tx` →
`create_product_if_absent_in_tx`, products_stock_query.rs:230; `set_audit_rate_limit_for_test` →
`reset_audit_rate_limit_for_test`, audit.rs:383). **The verdict is a measurement, not an assumption:**
no chain in the tree reaches a frame that opens no transaction, and that is now true of every branch
rather than of the branch the walk reached first. The queue.rs arms appearing three times per fn are
by design - two callees are called from BOTH `apply_remote_in_tx` (one hop, param) and the legacy
`apply_remote` mirror, whose stock arms open their own transaction.

**The cycle figure from the earlier probe is retracted.** The round-64 row repeated a hand probe that
reported 5 cycle terminals; that figure was produced by the dropped backslash the round-64 journal
entry records at JOURNAL-part-9.md:4653-4659 (`^fns+` losing its backslash, so no frame name was
stripped and dead ends read as cycles). A fresh probe that recurses only through kind `param`/`self`
and prints any path revisit found **zero** cycles for the six named fns, and the live walk agrees. The
cycle machinery is alive and pinned by direction 16; `adjust_stock_in_tx`
(products_stock_query.rs:436) is called from exactly one production site (appliers.rs:199, inside
`apply_stock_delta_in_tx`), which is itself called by two frames whose transaction opens in queue.rs —
a chain, not a loop.

**The self-defect.** The `chain_terminals` docstring still carried the paragraph the short-circuit was
written under ("A fn with any own-tx caller is protected through that caller, so the walk records the
tx terminal and stops there") for two hours after the repair deleted the behaviour, in a file whose
every number had been re-measured - the round-44 lesson in a new place: nothing fails, and a reader
trusts the sentence. The paragraph now describes the branch walk, including what the widening did NOT
close (a frame reached only from test code is still a root, because `population()` drops tests; a loop
is still a reported cycle rather than a verdict; a door opened outside the traced names is still
ungraded).

**Pins and kills.** Direction 17 expects BOTH terminals of a callee with one protected and one
unprotected caller, sorted, with the refusal naming the fn and the frame; direction 18 expects the same
shape green when both branches reach a door; directions 11 and 16 (root location, cycle) unchanged.
Kill proofs, each mutated on a scratch copy with the original left byte-identical, control rc 0 at 85
directions: **KP20** the no-tx branch never dispatched — direction 13 red (expected (1, 1), got (0, 1))
and direction 17 reports a `root` where a `no-tx` belongs (the silently-wrong direction, the same shape
as the dropped backslash); **KP21** the walk stops at the first door again — directions 17 and 18 red;
**KP22** only the first call site of a callee is walked — directions 17 and 18 red. The tell worth
keeping: direction 12, the green two-hop chain, passes under all three mutants, so only a two-branch
fixture can grade a walk that claims to visit both. A first KP21 attempt died as a SyntaxError and was
redone as a `break` — a mutant killed by a parse error is not evidence.

**Registers.** Journal part-9 gained an entry at EOF ("The walk stopped at the first door it found, and
the other branch was the one it existed to find") with the before/after table, the retraction, the
stale-sentence defect and the kills; gates.json gained a ROUND-58 ADDENDUM pure-appended to the
write-transactions `_note` (160 gates unchanged, every other gate byte-identical, non-ascii preserved
at 28). Re-deriving the index row forced a re-measurement of every row in it: the Lines column of
parts 1-7 was never a measurement but the pre-split range width beside it, so all seven read eight
lines short of their files (part 1 reads 1980 for a 1988-line file). All nine rows now agree with
their file on disk; part 9 reads 4814 lines / 449.7 KB. The stale block below this row is the
superseded round-63 statement, retained as the insertion landmark.

**NEXT UNIT:** the walk now measures every branch it can see, and what it cannot see is named (test
frames, loops, doors outside the traced 16 fns) — so the unit left is the `unresolved` population, 162
sites at HEAD of which ~90 are ident-shaped and 9 of the 14 names are `format!`/`Lazy`-built and need
template evaluation, where the honest unknown is now small enough to walk by hand. The measured
low-yield alternative stays the conn rows, and the rule stays that a repair is accepted only when the
transaction opens BEFORE the write.


### Round 66 (2026-12-13) - nine writes the census could not see were wearing a `format!` head

The recorded next unit was the unresolved population of `scripts/check-write-transactions.py` (398 rows at HEAD). The plan row estimated ~90 ident rows in it; the instrument measured 48 ident (42 `sql` + 2 `query` + 4 `*_sql`), 103 opaque of which 101 are reads and 2 are writes, and 11 transaction-control statements (BEGIN IMMEDIATE / COMMIT / SAVEPOINT / RELEASE / ROLLBACK - openers and closers, no verb). A hand audit of the eight files carrying the ident rows found NINE real writes - the majority of that bucket - filed unresolved because their SQL is assembled.

**The repair, three halves in `scripts/check-write-transactions.py`:** (1) `fmt_let_map(code, taken)` resolves `let NAME = format!("HEAD", ..)` and `let NAME = String::from("HEAD")` to the HEAD literal, merged after `let_map` as a fallback only for names not already bound and never for a `BIND_ARGS` name; the whitespace skip past `m.end()` is load-bearing (`let heal_sql = format!(\n    "SELECT ...` puts the head on the NEXT line and without it only 11 of the 33 rows resolve). (2) `first_arg_sql` grades an inline `format!`/`concat!`/`String::from` argument by the head literal the caller wrote (the old `format`/`concat` -> opaque short-circuit removed). (3) An ident that RESOLVES to a verbless literal joins the unresolved population instead of falling through as a read - `format!("{} WHERE wi.location_id = ?1 ...", base)` puts its verb in the interpolated part, so the head is silent, and three `list_*` reads in `db/workspaces_instances.rs` now fail closed. Refusal text: a verbless head is an `unknown`, never a guess.

**Measured over HEAD** (the Reader reads HEAD blobs, not the working tree): sites 1068 -> 965, unresolved 398 -> 34, writes 376 -> 373, doors 89 -> 90. The site drop is the round-56 `BIND_ARGS` half now measured with its second spelling: 76 `stmt.query_map([], |row| ...)` rows whose SQL was graded at the `prepare`. Every other bucket byte-identical (core-db own-tx 204, tx-handle 49, conn-param 30, tx-param 0; modules unchanged); `--callers` green at 16 traced fns / 53 protected call sites / 0 no-tx and `--chains` green at 89 terminals / 87 reach a transaction / 2 dead-end. No baseline row withdrawn.

**The nine writes now graded:** ledger.rs rebuild_stock_summary_for :257 (INSERT stock_summary), :271 (INSERT inventory), :299 (UPDATE inventory), :244 (DELETE) - all own-tx inside the fn own transaction; kds_lines.rs:430 - own-tx; kds_orders.rs:521 - tx-handle (READ AS tx-handle in this row; graded OWN-TX in round 60, because the SQL is a let-bound format! whose head literal is joined by a backslash NEWLINE and whose fn opens its own transaction at :509 - this row listed nine writes and round 59 graded eight); products_crud.rs:576 - own-tx; receipt_code.rs:375 ensure_entity_index - tx-handle, caller-owned (the read-then-allocate runs inside the caller transaction); profile/user.rs:366 write_user_profile_with - a DOOR. All except the door were already protected and the bucket was hiding them; no atomicity gap was found.

**The one new door:** `crates/kasirmu-core/src/db/profile/user.rs:366 fn write_user_profile_with` runs `self.conn.execute(&sql /* UPDATE users SET {PROFILE_ASSIGNMENTS}, updated_at = ?19 WHERE id = ?20 */, params![... 19 binds ...])` with no tx param and no own tx. Both production callers open a transaction first: `apps/mobile-tauri/src/commands/staff.rs:340` (`db.unchecked_transaction()` at :391, call at :461) and `crates/kasirmu-bridge/src/staff.rs:726` (opens at :773, calls at :837, whose comment says "Single-statement write, safe inside this transaction."). The caller census does NOT trace it (`multi_door_fns` takes `shape == "multi"` only and this fn holds one write), so the baseline row carries the caller evidence by hand - the first single-write door baselined on caller evidence rather than on the single-statement-is-its-own-transaction argument.

**Pinned and killed:** six fixture fns added (`fmt_let_write` a door at line 97, `fmt_let_read`, `fmt_let_read_multiline`, `inline_fmt_write` +1 tx-handle, `inline_fmt_read`, `fmt_fragment_stays_unresolved`), twelve new directions, three re-based. Self-test 84 -> 96. Kill proofs KP23-KP27, one mutant per reader half, each killed by a DIFFERENT direction (a reader returning no format! binding fails the door count; one keeping the empty array fails the unresolved total; one unable to read an inline head fails the tx-handle total; one unable to skip the newline fails the unresolved total again; one reading a verbless head as a statement fails it in the other direction).

**NEXT UNIT:** the 34 unresolved rows that remain are the 11 transaction-control statements and the `namespaced.rs` `sql: &str` facades - the next unit is to grade those eleven by hand (each is an opener or closer whose enclosing fn is already graded), and then re-open the hand question this round settled negatively: whether any read-shaped opaque row is a write in disguise (the 103 opaque rows are 101 reads by fn-name shape, which is a naming argument, not a proof).
### Round 67 (2026-12-13) - a continuation joined two halves of one literal, and a span walk adopted an impl block

The unit was the residue of the round-59 repair: 28 core-db unresolved rows and 1 modules row, the 11 transaction-control statements, and the hand question of whether any read-shaped opaque row is a write in disguise. The hand audit closed both questions and found TWO readers that could not see a spelling the tree writes.

**Repair 1 - the continuation.** `STRING_RE` carried three arms (char class, backslash-any, newline) and NONE matches a backslash followed by a NEWLINE, because the backslash-any arm has no DOTALL. A literal written in the continuation spelling therefore resolved NOTHING for all five readers: `const_map`, `let_map`, `fmt_let_map`, and both `first_arg_sql` branches. Five of the files the round-59 audit walked wear that spelling. A Rust backslash NEWLINE pair is SYNTAX, not content - the newline and the following indentation are not part of the string - so `STRING_RE` now matches the pair and `CONT_RE` removes it, which is the half that makes the head literal the SQL the runtime builds rather than a text holding a stray backslash. Measured over HEAD: core-db 965 sites / 374 writes / 28 unresolved before round 60 (round 59 left 34) against the 965 / 373 / 34 the round-59 registers describe - ONE write made visible (`db/kds_orders.rs:521` `update_kds_status`, whose fn opens its own transaction at :509, so it grades OWN-TX and not tx-handle) and five reads resolved (`products_crud.rs:991`, `:1055`, `tax/assignments.rs:135`, `:206`, `rates.rs:269`). NO new door, so no baseline row.

**The round-59 register row is WRONG, in my own text.** `JOURNAL-part-9.md:4836` and the plan row at :2854 both list `kds_orders.rs:521` among the writes round 59 graded. It was NOT graded then - it was unresolved, which is what the residual table it sits in counted. The honest per-round split is eight writes in round 59 and one in round 60, and both registers now say so. Same class as the round-43 double-escaped `gates.json`: a number reached a register that no measurement behind it had produced.

**Repair 2 - the span walk.** `fn_spans` found a body by `code.find` of the opening brace after a header, with no test that the brace belonged to that header, so a trait method DECLARATION (no body) adopted the next item that opens a brace, which can be an ENTIRE IMPL BLOCK. Measured over the whole population: exactly one file wears the shape today (`db/facade.rs`, four declared methods and one impl block, so ONE span covered six headers) and it holds ZERO SQL call sites, so nothing is mis-graded at HEAD - the defect was LATENT and the repair moves NO census number. The repair is two halves of one fact:

```
gap = code[m.end() : brace]
nxt = matches[i + 1] if i + 1 < len(matches) else None
if ";" in gap or (nxt is not None and nxt.start() < brace):
    continue
```

A declaration ends with a semicolon before the first brace and a header that owns a body never does - so the semicolon decides. The next-header check is the second half and is NOT load-bearing (removing it alone leaves the self-test green); it is recorded here as the secondary half rather than pretended to be a graded one.

**Pinned.** Self-test 96 -> 102 directions, six new ones: a continuation head write is graded rather than filed unresolved; a continuation head read is resolved; `fmt_let_map` on a let-bound `format!` whose head literal is joined by a backslash NEWLINE returns the joined literal; a write inside an impl block keeps its own name; a read inside an impl block is not a door under a trait declaration; a sibling fn transaction does not cover a write in another fn. Fixture carries both spellings (`fmt_let_write_continuation`, `fmt_let_read_continuation`, and a trait `DeclaredOnly` plus impl holding `declared_read`, `sibling_in_tx`, `declared_door`). **Killed.** Three kill proofs: M-A drops the continuation arm from `STRING_RE` - killed; M-B drops the semicolon half - killed, four directions fail; M-C drops the next-header half alone - GREEN, the documented secondary half. Control: OK - 102 direction(s).

**Verdict on the residue.** 28 core-db rows and 1 modules row. All 11 transaction-control statements are openers and closers inside fns whose writes are already graded (`db/downgrade.rs` `persist_over_quota_markers` SAVEPOINT :80 RELEASE :135 ROLLBACK TO :141 RELEASE :151 with writes :83 and :105 own-tx; `db/popularity.rs` `recompute_popularity_batch` BEGIN IMMEDIATE :982 COMMIT :994 ROLLBACK :998 with write :986 own-tx; `db/stock_counts.rs` `create_stock_count_with_next_number` BEGIN :114 COMMIT :175 ROLLBACK :180 ROLLBACK :193 with write :117 own-tx). And no read-shaped opaque row is a write in disguise - MECHANICALLY, not by fn naming: of the 28 rows that remain exactly ONE is an `.execute` (`db/namespaced.rs:310`, the `Namespace::execute` facade taking `sql: &str`, graded at its literal-SQL call sites); the other 27 are `.query_map` / `.query_row` / `.query` / `.prepare` / `.prepare_cached`, which rusqlite cannot write with.

**Census unchanged**: core-db 97 files / 965 sites / 374 writes / 28 unresolved - own-tx 205, tx-handle 49, tx-param 0, conn-param 30, door 90 (86 single + 4 multi); modules 55/32/12/1. `--callers` 16 traced fns (2 door + 4 conn-param + 10 tx-handle), 53 protected call sites, 0 no-tx. `--chains` 89 terminals - 87 reach a transaction, 0 reach none, 2 dead-end, 0 cycle, 0 deeper than 8.

### Round 68 (2026-12-13) - the census walked 152 files and called the other 660 dormant
**Outcome:** the population hole measured, three census defects found inside it, 24 new doors baselined, one real defect repaired.

POPULATIONS was `modules/*.rs` + `crates/kasirmu-core/src/db/*.rs` - 152 of 812 tracked production .rs files. The round-48 deferral rested on the premise that the other 660 are dormant code with no caller; measured, the baselined profile/user.rs door has caller evidence in apps/mobile-tauri/src/commands/staff.rs, which lives in the 660, so the premise was FALSE.

**Three defects found inside the hole:** (1) the population filter was name-shaped only - seven tracked files NAMED tests.rs / testing.rs / test_helpers.rs were graded as production; (2) test code also lives in production-named files - platform/core/src/database/identity_sync.rs holds four #[test] fns whose writes graded as production DOORS (:267/:274 and :307/:314, two writes each); (3) the multi shape counts STATEMENTS, not paths - apps/cloud-server/src/webhooks.rs:771/:786 (branch-exclusive, with the file comment at :750-757) and crates/kasirmu-bridge/src/settings.rs:344/:379 are both labelled multi although no execution runs both.

**The repair:** a third family ("rest", ("." , ":!modules", ":!crates/kasirmu-core/src/db")) with pathspec-exclusion-by-root, so a file under a new crate is graded without editing the list; TEST_SUPPORT_NAMES + is_production() as the ONE filter; _from_disk_files() carries the walk into the fixture tree; the census and the caller population both skip a test fn.

**Measured over HEAD** (the basis the Reader reads): whole tree 1554 sites / 575 writes / 97 unresolved, buckets own-tx 324, tx-handle 75, tx-param 4, conn-param 57, door 115, shapes single 101 / multi 14. Per family: core-db 97 files / 962 sites / 371 writes / 28 unresolved - own-tx 205, tx-handle 49, tx-param 0, conn-param 27, door 90 (86 single + 4 multi); modules 55 / 32 / 12 / 1; rest 653 files / 561 sites / 192 writes / 68 unresolved - own-tx 114, tx-handle 23, tx-param 1, conn-param 30, door 24 (14 single + 10 multi). All 90 baselined doors still found, stale_baseline EMPTY. The isolation proof: an old-signature variant gives sites 1554 / writes 575 / unresolved 97 IDENTICAL either way, only the door count moves.

**Four repairs found while reading the doors:** (a) a callee NAME was matched as a SUFFIX of a longer identifier - the needle `name + "("` matched inside a longer call, producing two phantom rows at crates/kasirmu-core/src/db/recovery.rs:124 and :170, fixed with an identifier-boundary guard (caller census unprotected 42 -> 14 -> 10); (b) a PRAGMA was graded as a WRITE because classify() tests WRITE_WORDS before READ_WORDS and `truncate` in PRAGMA wal_checkpoint(TRUNCATE) matches, which made crates/kasirmu-cli/src/commands/backup.rs:82 fn run_restore a new door; (c) the signature window code[start:start+500] cut a fn whose parameter sits after a six-line comment - crates/kasirmu-api/src/routes/settings.rs:568 fn apply_ops_sqlite graded a closure write as a door while the fn takes a Transaction parameter; (d) the test-frame skip itself.

**THE SELF-DEFECT:** the test-frame skip was a fixed 96-character window, which reaches backwards past a short sibling body into that sibling ATTRIBUTE - in the fixture the distance from #[tokio::test] to fn apply_it is about 66 characters, so a production caller opening its own transaction was skipped and the caller census refused with "the conn-param multi-write fn(s) (schema) have no call site in the walked population" at exit 2. The same window misses #[tokio::test] above an `async fn` because the walk breaks on the word `async`. `is_test_frame(code, start)` walks LINE boundaries instead: from the beginning of the header LINE (an attribute on that line or above is seen) up to the first non-attribute line. Both kill proofs KILLED.

**One real defect repaired:** apps/mobile-tauri/src/commands/updater.rs fn prepare_and_launch_update wrote two settings stamps with both errors DISCARDED while the load-bearing VACUUM beside them IS fail-closed; a discarded error leaves a backup on disk with no settings row pointing at it, so the rollback path finds no previous version and no last backup path. Committed 34d0f943a fix(mobile): refuse an update whose previous-version stamp was not written.

**The 24 new doors are baselined** with per-row written reasons (single-statement autocommit is atomic by itself on both engines, OR IGNORE / OR REPLACE is idempotent so a retry is the repair, the two branch-exclusive pairs, the two conditional tax stamps), and one note names the census shape read as a limitation, not an acceptance of a real gap.

**Self-test 106 -> 112 directions.** Kill proofs: M1 (exclusion-prefix list disabled) KILLED; M2 (is_production returns True) KILLED; M3 (the caller-side test-fn skip removed) SURVIVED and drove the self-defect repair; M4 (identifier guard removed) KILLED; M5 (PRAGMA arm removed) KILLED; M6 (header-line check removed) KILLED; M7 (the walk never stops at a non-attribute line) KILLED.

**NEXT UNIT:** the chain walk now measures 205 terminals over the widened tree - 133 reach a transaction, 60 reach none, 4 dead-end, 8 cycle - while the caller census reports only 10 direct unprotected sites, so about 50 no-tx terminals are deeper frames reached through `param` recursion and have NEVER been enumerated. Each of the 60 must be read before any of them is called a gap; the 8 cycles are the second open question (the round-62 retraction proved a hand probe can report cycles that do not exist).

### Round 69 (2026-12-13) - the walk followed a name, and a name is not a definition

**The unit** was the round-68 NEXT UNIT: the chain walk measured 205 terminals over the widened
population - 133 reach a transaction, 60 reach none, 4 dead-end, 8 cycle - while the caller
census names only 10 direct unprotected sites, so about 50 no-tx terminals are deeper frames
reached through `param` recursion that had never been enumerated. Each of the 60 was read.

**The 60 deduplicate to 16 rows and 8 callees:** ensure_schema_migrations_table 34, write_target
12, record_event_processed 5, create_tax_rate 4, repair_store_db_from_global_rows 2,
get_hardware_settings 1, run_init_db 1, seed_primary_store 1.

**The mechanism** is that the walk holds NAMES and recurses on the CALLER name. write_target has
ONE definition (crates/kasirmu-cli/src/commands/rekey.rs:593) and ONE call site (rekey.rs:584,
fn apply_outcome :573, kind param), whose own caller is `fn record` (rekey.rs:465) - and `record`
is defined SIX times, so the walk followed the call sites of all six: `self.record(` in fn
matches (crates/qris-core/src/notification.rs:402/:412), in fn observe
(platform/sync/src/crdt/version_vector.rs:110), three benches (crates/kasirmu-core/benches/
wal_ondisk.rs:419/:473/:482), audit_middleware, push_handler, spawn_watched_registered and
`fn run` (crates/kasirmu-cli/src/commands/mod.rs:186). Same shape for
ensure_schema_migrations_table: ONE definition (platform/core/src/database/migrations.rs:308)
and TWO call sites in that file (`fn run` :89 and `fn rollback` :266), but `run` is defined EIGHT
times, so 34 terminals reached rate-limit / auth / plan / redirect middlewares,
request_id / security_headers middleware, serve, seed_store_databases, run_migrate, benches
and examples - none of which can open this connection. Def counts measured over the production
population: run 8, record 6, new 168, matches 2, observe 2, create_tax_rate 3,
list_workspaces 4, create_tax_rate_scoped 4, get_hardware_settings_scoped 3.

**The repair:** NEW module-level `frame_attributable(site, name, defs_files) -> bool` before
chain_terminals. Two conditions make a site a genuine call: the site file holds a definition
(a module-local call), or the name is carried by exactly one definition anywhere. Otherwise
the chain stops at a terminal of its own - `ambiguous`, reported and never refused - instead
of guessing. chain_terminals gained a 7th parameter, chain_census builds a FULL holders walk
(name -> every file carrying a definition) separate from defs_of (which stops at the first
def because a root needs one file and one line, not a census), and the census returns and
counts the new terminal kind.

**Measured after, over HEAD:** chain walk 201 terminals - 130 reach a transaction, 20 reach
none, 4 dead-end, 6 cycle, 0 deeper than 8, 41 of them frames the walk cannot name. The 20
no-tx rows deduplicate to 16: the 10 genuine direct sites the caller census already names
(record_event_processed x5 at apps/cloud-server/src/webhooks.rs:376/:394/:426/:596/:687;
repair_store_db_from_global_rows x2 at crates/kasirmu-bridge/src/workspaces.rs:262/:890;
run_init_db at crates/kasirmu-cli/src/commands/mod.rs:163; seed_primary_store at
apps/desktop-tauri/src/state.rs:355; get_hardware_settings at
crates/kasirmu-bridge/src/settings.rs:423), THREE fresh roots (prepare_and_launch_update
reaching itself at apps/mobile-tauri/src/commands/updater.rs:463; schema reaching schema at
platform/core/src/database/identity_sync.rs:150; seed_global_user reaching seed_global_user
at identity_sync.rs:176), the ONE baselined root (create_product_if_absent_with_tx ->
create_product_if_absent_in_tx, crates/kasirmu-core/src/db/products_stock_query.rs:230), and
SIX residual write_target rows still wandering. Every other census number is byte-identical:
the gate rc 0 with core-db 97 files / 962 sites / 371 writes / 28 unresolved - own-tx 205,
tx-handle 49, tx-param 0, conn-param 27, door 90; modules 55/32/12/1; rest 653 files / 561
sites / 192 writes / 68 unresolved - own-tx 114, tx-handle 23, tx-param 1, conn-param 30,
door 24; baseline 114 doors, stale_baseline EMPTY; --callers unchanged (27 multi-write fns,
7 door + 8 conn-param + 12 tx-handle, 59 protected, 10 without a transaction).

**Self-test 112 -> 116 directions:** three pinned count dicts re-based with the new key, plus
FOUR unit directions on frame_attributable. Kill proof M-ATTR (the filter always returns True)
KILLED with expected False, got True; control OK - 116 direction(s).

**The residual, honest:** the walk is still keyed by NAME, so a qualified `self.record(` in a
file that ALSO defines a same-named fn is still followed (crates/qris-core/src/
notification.rs defines `fn record`, so fn matches survives as a write_target frame). The repair
that ends the class is a DEF-KEYED walk: carry (name, file, impl) down every hop and follow
only the call sites whose receiver and impl scope resolve to that definition. That is the next
unit; until then the 10 genuine no-tx rows stay outside the gate the way --callers and
--chains do, and the six wandering rows are recorded rather than accepted.

**NEXT UNIT:** the def-keyed walk (name, file, impl) carried through every hop, then the cycle
terminals re-measured with the ambiguity filter in place (6 now, was 8), then the three
fresh roots (updater.rs:463, identity_sync.rs:150/:176) read and either baselined with a
written reason or repaired - a root the baseline does not name is refused, so they are the
one thing this round leaves actionable.

**NEXT UNIT:** the traced population is now doors + conn-param multi fns, so the unit left is
to widen the same recorder to the `tx-handle` receiver bucket (48 sites at HEAD, also counted
and never graded) and to the `unresolved` population, and then to walk the recorded conn rows
by write traffic for a real atomicity gap rather than only tracing multi-write fns — the 12
conn-param writes inside the four fns are protected by their callers today, and a caller can
drift without the callee changing, which is the claim only a census can keep true.

### Round 70 (executed 2026-12-17) - the chain walk stopped calling a path-qualified same-name wrapper a cycle

**The unit** was the round-69 NEXT UNIT: the def-keyed walk (name, file, impl) carried through every
hop, the cycle terminals re-measured under the ambiguity filter, and the three fresh roots read.
Between the two rounds the def-keyed walk landed on 2026-12-14 — 50b1f9137 keyed each hop to the file
the call site named, 451697016 told an IPC root from a forgotten caller, f6dc49a1d excluded fns
inside a cfg(test) mod from both censuses — so this round took the residual that walk left: one
cycle terminal still standing and one stale baseline root.

**The measurement before the repair** over HEAD: chain walk 198 terminals — 130 reach a transaction,
13 reach none, 1 dead-end, 1 cycle, 0 deeper than 8, 53 frames the walk cannot name — with the caller
census reporting 10 sites without a transaction. The single cycle was `get_hardware_settings ->
get_hardware_settings`: caller_sites graded the Tauri wrapper `fn get_hardware_settings`
(apps/desktop-tauri/src/commands/settings.rs:142) as a `self` call because its enclosing fn shares
the callee's name. The call at :147 is `kasirmu_bridge::settings::get_hardware_settings(&ctx,
&base_dir)` — a call to a different definition (crates/kasirmu-bridge/src/settings.rs), so the
wrapper is a real caller of the bridge door, not recursion.

**The repair** is in caller_sites (`scripts/check-write-transactions.py`): a same-named enclosing fn
no longer grades unconditionally as `self`. The text before the call is matched for a trailing path
head (regex `([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*)::\s*$` over a 200-character
window); only an unqualified call, a dot-receiver call, or a `self::` / `Self::` path names the
enclosing definition itself. Every other module path head falls through to normal grading. Two
self-test directions pin it: the desktop wrapper shape grades `["no-tx"]`, and
`Self::create_user_in_tx(self)` still grades `["self"]`.

**The three fresh roots were read, not repaired:** prepare_and_launch_update at
apps/mobile-tauri/src/commands/updater.rs:463 is no longer a multi-write fn — the two settings
stamps moved into save_pre_update_markers, which wraps them in one unchecked_transaction
(e72de5a4b) — so its baseline row was removed as stale; schema at
platform/core/src/database/identity_sync.rs:150 and seed_global_user at :176 are inside a
`#[cfg(test)] mod`, which f6dc49a1d excluded from both censuses. No other chain_roots row is needed.

**Measured after** (self-test OK - 146 direction(s), gate rc 0, baseline JSON valid, stale_baseline
empty): caller census 24 multi-write fns, 6 door + 6 conn-param + 12 tx-handle, 59 protected call
sites, 11 without a transaction (was 10; the new row is the desktop wrapper at
apps/desktop-tauri/src/commands/settings.rs:147, graded no-tx). Chain walk 198 terminals — 130 reach
a transaction, 14 reach none, 1 dead-end, 0 cycle, 0 deeper than 8, 53 ambiguous. The 14 no-tx rows
are the 11 direct sites the caller census names (the 10 from round 69 plus the desktop wrapper) and
the three write_target rows through run_rekey -> run at crates/kasirmu-cli/src/commands/mod.rs:186.
Those three are a closure-precision limit: write_target is reached only through the closure passed to
walk_at_rest_rows, while the write path rotate_at_rest_rows wraps its calls at rekey.rs:696-697 in one
unchecked_transaction opened at :692-695; the static walk cannot see which closure is supplied, so
the rows stay enumerated rather than accepted. Gate census: core-db 97 files / 963 SQL call sites /
372 writes / 28 unresolved — own-tx 205, tx-handle 50, tx-param 0, conn-param 27, door 90 (86
single, 4 multi); modules 55 / 32 / 12 / 1; rest 664 files / 554 sites / 186 writes / 68 unresolved
— own-tx 116, tx-handle 23, tx-param 1, conn-param 24, door 22 (14 single, 8 multi).

**Kill proof M-PATH:** a scratch copy of the checker with the path-head condition replaced by
`if True:` returns rc 1 — `a path-qualified call inside a same-named wrapper is not a self-call:
expected ['no-tx'], got ['self']`; the unmutated control is OK - 146 direction(s). `bash
scripts/wtree-guard.sh own` -> verify -> check was clean on both committed paths (a5335db14).

**NEXT UNIT:** the three write_target rows through run_rekey are the closure-precision limit of the
static walk — resolving which closure is passed into walk_at_rest_rows is the next unit; until then
the 11 direct no-tx sites stay outside the gate as --callers and --chains themselves do.

### Round 71 (executed 2026-12-22) — gate health: the required comment-citations gate was red at HEAD on three coordinates

**Charter.** When a comment cites `path:line`, the required `comment-citations` gate must resolve that
coordinate to a line that carries something; a citation nobody can follow is a comment lying about
the code, and the gate exists so that class cannot accumulate silently.

**Measurement before.** `node scripts/checks/check-comment-citations.mjs` → **exit 1**: 1,386 comment
citations across 2,237 files, **3 unreachable**. The gate is `required` in `scripts/gates.json`
(id `comment-citations`), run by `scripts/check.sh:1368-1369` as a plain run plus self-test and by
`dev-ci.yml`'s `static-gates` job, so this was a red required gate at HEAD — CI unshippable — not a
cosmetic doc nit.

The three, each read before repair:

1. `crates/kasirmu-core/src/db/provisioning_tests.rs:529` cited `kasirmu-bridge/src/setup.rs:370` for
   `ctx.lock_global()`. Line 370 is blank; `provision_device` is declared at `:382` and its lock is at
   `:386`. The coordinate had drifted when the function grew.
2. `crates/kasirmu-lua/src/lib.rs:482` and 3. `crates/kasirmu-lua/src/lib_tests.rs:368` cited
   `README.md:16` for the `{rate_bps, is_inclusive}` contract. A bare `README.md` resolves
   repo-root-relative, and the root README (432 lines) has a blank line 16. The citation meant the
   crate README (`crates/kasirmu-lua/README.md`, 98 lines), whose line 16 is exactly the
   `calc_line_tax` contract row — the same number, a different file. Both citations were correct
   about the line and silent about the file.

**The repair.** `setup.rs:370` → `:386`; the two `README.md:16` citations → `crates/kasirmu-lua/README.md:16`.
No prose changed: a coordinate that cannot be followed is the defect, and re-deriving it to the line
that carries the claim is the whole fix (`23699371e`, 3 files, +3/−3).

**A trap worth recording.** The gate grades the **committed HEAD blob**, not the working tree — its
self-test has an explicit case named "an uncommitted target edit is invisible". Editing the citation
in the working tree therefore does **not** move the verdict; Red was observed at the old HEAD and
Green only after the commit. A hunter who edits, re-runs, sees the same three findings, and concludes
the edit did nothing is reading a correct gate doing its job. Verify this gate post-commit, or read
`git show HEAD:<path>` rather than the file on disk.

**Verification.** After `23699371e`: gate exit **0** — "1,386 comment citation(s) in 2,237 file(s) at
HEAD; 0 cannot reach what they name (136 historical, 157 unresolvable)"; self-test "SELF-TEST OK (10
cases: graded classes, exemption vocabulary, the HEAD round trip)"; pre-commit gate passed, step 9's
`cargo check` on `kasirmu-lua` included. The gate's own Red on the real finding is the detector proof:
the three coordinates were caught without anyone editing the checker.

**NEXT UNIT:** the **157 unresolvable** citations are the gate's measured blind spot — counted in the
summary line and never graded. A census of those (what shape is unresolvable, and how many are
reachable at all) is the next unit; until then this gate's green means "every citation it could
resolve, resolved", which is a floor, not a certificate.

### Round 72 (executed 2026-12-22) — the unresolvable citation set, and two notes describing deleted files

**Harvest.** Round 71's follow-up named the gate's blind spot: 157 citations the checker cannot resolve, therefore never grades. A census (a patched COPY of the checker in a mirrored dir — the tracked checker is never edited) split them: 89 ambiguous basename, 63 no such file, 5 other. Eight were real defects.

**Red.** `check-cite-lines` went red on `docs/operations/pilot-merchant-onboarding.md` (`seed_demo.rs:308` → `:325`) mid-round, on a doc no lane had touched: another commit had moved the seed code. `check-comment-citations` was green throughout, because it grades HEAD and the unfollowable citations inflate its "unresolvable" counter instead of failing.

**Green.** Six coordinates re-derived and qualified (`seed_demo.rs:325-329`; `crates/kasirmu-core/migrations/20260813_init.sql:1204` and `:310`; `docs/plans/_done/done-plan-payment-resilience-design.md:265`; `ui/src/app/tablet/TabletAppShell.tsx:190-205`/`:255`); two citations deleted along with the files they named (`VariantManagementScreen.tsx`, `ProductManagementScreen.tsx`, both removed 2026-10-25 by `dfce5752d`/`2078454cb`); three notes corrected, including a SUPERSEDED header on `docs/records/audits/archived-product-screen-still-graded.md`.

**Verify.** Proven in a detached worktree before the commit (gate exit 0, 1,385 citations, 151 unresolvable), then at HEAD: comment-citations exit 0 + self-test 10/10, cite-lines 513/513 OK 0 drifted, dead-refs and docs-budget exit 0.

**Commit.** `05d3921ea` — docs(cites): re-point citations that named drifted lines or deleted files (9 files, +38/−19).

**Next unit.** The 151 that remain are structural, not sloppy: 89 ambiguous basenames need a per-citation decision about which file was meant, 63 name nothing at HEAD (mostly fixtures). Do not batch them. A cheaper adjacent unit: give the checker a mode that LISTs unresolved targets, so the next hunt does not need a patched copy in `/tmp`.

### Round 73 (executed 2026-12-22) — the citation gate's silent bucket, and a listing mode so the next census needs no patched copy

**Harvest.** Round 72 left 151 unresolvable citations and a process problem: censusing them required copying `scripts/checks/check-comment-citations.mjs` to `/tmp` and patching the copy, because the tracked checker reports only a count.

**Red.** Patching the copy exposed the real defect one hop earlier: a citation that RESOLVES to a HEAD path whose blob cannot be read (gitlink, failed batch read) hit a bare `continue` — counted on the summary line, filed in no bucket. Fixture proof: a gitlink `t/sub.rs` plus a comment citing `t/sub.rs:1`, graded by HEAD's checker → `citations: 1`, everything else 0, exit 0.

**Green.** `unreadable` is now counted and reported; `--json` carries `unresolvedRows`; self-test 10 → 13 cases (listing, listing target, gitlink counted); flag docstring updated.

**Verify.** Gate exit 0 at HEAD with unchanged counts; `--self-test` 13/13; `check-auditor-selftests.sh` exit 0; `verify-selftest-sweep.py` 17 OK; `--json` on this repo lists 151 rows matching the independent census.

**Commit.** `cccfb4264` — fix(checks): count citations whose target blob cannot be read, and list the unresolvable set (1 file, +45/−9).

**Next unit.** Use the new listing to work down the 151 by decision, not by guess: take the ambiguous-basename clusters one file at a time and qualify the citation that clearly has one referent (round 72 did five in this shape). Cheaper still, and worth considering first: make the gate FAIL on unresolved growth (a ratchet with a recorded baseline), so the set cannot grow while it is being worked down.

### Round 74 (executed 2026-12-22) — the unresolvable set gets a baseline, a red, and a way to say "external"

**Harvest.** Round 73 ended with the observation that the unresolvable count went 151 → 152 from a concurrent commit and nothing said so — recorded as the next unit: a ratchet.

**Red.** Detached worktree at HEAD plus one ghost citation: the new gate exits **1** with RATCHET RED and the grew-row named. At baseline it is silent, below baseline it advises lowering the constant.

**Green.** `UNRESOLVED_BASELINE = 151`; `ratchetVerdict()` wired into text and `--json`; `hasPragma()` split out and consulted before the unresolved counter so an external target can be marked (`crates/kasirmu-cli/src/seed_demo.rs` uses it for the vendored `rusqlite` path); self-test 19 cases with a self-counting banner.

**Verify.** Gate exit 0 at `abea7a952` at exactly baseline; `--self-test` 19/19; `check-auditor-selftests.sh` 0; `verify-selftest-sweep.py` 17 OK; `check-cite-lines.py` 0; `check-docs-budget.py` OK.

**Commit.** `abea7a952` — feat(checks): ratchet the citation gate on the unresolvable set (2 files, +91/−11).

**Next unit.** Spend the ratchet down: take the ambiguous-basename clusters one file at a time (round 72's shape — qualify the cite that clearly has one referent), lowering `UNRESOLVED_BASELINE` with each commit so the progress is recorded where the gate reads it.

### Round 75 (executed 2026-12-22) — first spend of the ratchet: 151 → 137, and the vocabulary gap that was blocking it

**Harvest.** The round-74 ratchet named the next unit: spend it down. Grouping the 151 by citing file put 14 in `scripts/checks/check-citation-drift.mjs` and 11 in `scripts/checks/check-comment-citations.mjs` (fixture strings, inert), and the real code slice was 10 citations inside dated audit stamps plus a handful of unqualified bridge paths.

**Red.** The self-test case for a dated stamp failed on the first attempt (`exempt 0`, want 1) — the stamp test lived in `isHistorical`, which the unresolved branch never reaches. That is the same ordering defect round 74 fixed for the pragma, caught this time by its own test.

**Green.** `AUDIT_STAMP` consulted in `isHistorical` and before the unresolved counter; three live citations qualified with verified coordinates (`products.rs:356`, `sales_lifecycle.rs:41`, `sales_lifecycle.rs:266`); `UNRESOLVED_BASELINE` lowered `151 → 137` with its composition recorded.

**Verify.** Worktree census before lowering: `137 unresolvable / 157 exempt / 0 findings` — zero findings is what proves the qualified coordinates are real. Self-test 21 cases. At `cd3c120e5`: gate exit 0, no ratchet line. `check-cite-lines.py` also went red on a drifted runbook citation and is now green.

**Commits.** `ae9df61a8` (3 files, +35/−12), `cd3c120e5` (1 file, +1/−1).

**Next unit.** The 20 citations "reachable only from another root" — each is a `bridge/…` or `ui/…` path missing its `crates/kasirmu-bridge/src/` or `ui/src/` prefix, so they are mechanical and each one is a real coordinate a reader can follow. Lower the baseline with each batch.

### Round 76 (executed 2026-12-22) — 20 prefixes qualified, 7 dead coordinates exposed: the unresolvable bucket is a hiding place

**Harvest.** Round 75's next unit: the 20 citations reachable only from another root, mechanically prefixable.

**Red.** The first measurement after qualifying them all reported `findings 7` — five past-EOF and two blank-target, into archived documents that had been condensed to 37-66 lines. The gate had never graded them, because before the prefix they were unresolvable.

**Green.** 13 qualified to real lines; 7 had their coordinate dropped and their document kept (searched `locations.rs`'s subject phrase first — it no longer exists in the 944-line target). Baseline `137 → 117`.

**Verify.** Census `1381 citations / 160 historical / 117 unresolvable / 0 findings`; gate exit 0 and silent at `3ed726e1f`; `check-cite-lines.py` clean; `check-docs-budget.py` OK.

**Commit.** `3ed726e1f` — docs(cites): qualify 20 single-referent citations and drop 7 dead coordinates (17 files, +25/−26).

**Next unit.** The 79 ambiguous basenames cannot be regex-fixed — each needs a judgement about which `lib.rs`/`state.rs` was meant. Cheapest first: the ones whose citing file is IN the same directory as exactly one candidate (e.g. `crates/kasirmu-core/src/db/*` citing `state.rs`), where the local sibling is almost certainly the referent.

### Round 77 (executed 2026-12-22) — the heuristic dead end, measured: 1 of 6 same-crate candidates was right

**Harvest.** Round 76's next unit: clear part of the 79 ambiguous basenames by rule (same directory, then same crate, then unique suffix).

**Red / rejected.** Same-directory: 2 hits, 1 wrong. Same-crate: 10 hits, **1 verified** — the other nine failed on content (`migrations.rs:507-511` holds a migration literal, not the `default-warehouse` seed; `edc.rs:336` is past EOF). Suffix: **0**, because `pos/checkout.rs` exists in both the bridge and the tablet app. The rule is rejected on evidence rather than shipped: prefixing on a heuristic would replace a visible ambiguity with an invisible error.

**Green.** The one verified case: `crates/kasirmu-core/tests/integration/loyalty.rs:532` → `crates/kasirmu-core/src/db/customers.rs:400` (the `MAX(total_spent_minor - ?1, 0)` floor). Baseline `117 → 116`, and the rejection is recorded beside `UNRESOLVED_BASELINE` so no later round re-proposes it.

**Verify.** Worktree census `unresolved 116, findings 0`; at `1f6e2902f` gate exit 0 and silent; self-test 21/21.

**Commit.** `1f6e2902f` — docs(cites): qualify the customers balance-floor citation and record the heuristic dead end (2 files, +10/−4).

**Next unit — pivot off citations.** The citation thread has hit its floor for machine work: 116 rows that need a human read of which same-named file was meant, and a ratchet holding them. The hunt returns to product code, in this order: (1) the mobile/desktop `setup_lan.rs` pair, which carry 13 and 12 ignored `let _ =` results respectively and implement the same protocol twice — a divergence there is a LAN pairing defect, and the pair is testable from the Rust side; (2) `apps/mobile-tauri/src/commands/updater.rs`'s ignored flush before a Range resume (the digest check covers it, but a resume from a wrong offset is worth a Red test); (3) the register's `TOP-PIN-01`, which is owner-gated and must not be started without a ruling.

### Round 78 (executed 2026-12-22) — off citations and into the tablet's LAN daemon: a ladder that could only slow down

**Harvest.** Round 77's pivot. The first named lead — the desktop/mobile `setup_lan.rs` "twin protocol" divergence — was killed on inspection in one `diff`: the desktop file is the LAN *server*, the tablet file is the image cache plus the LAN *client*, and `start_lan_client` has one call site. The second lead, the daemon loop, held.

**Red.** Six tests written before the fix, observed failing with `E0425: cannot find function reconnect_delay`. The rule under test: `reconnect_delay(current, had_config, session_lasted)`.

**Green.** The rule lives in `apps/mobile-tauri/src/lan_backoff.rs` (always compiled; `setup_lan` is `#[cfg(not(test))]` and could not host a testable decision). The daemon times each attempt and asks it. A healthy session or an unconfigured peer resets the ladder to 5 s; a flap doubles it to a 30 s cap.

**Verify.** 6/6 new tests, `cargo test -p kasirmu-mobile --lib` → 807 passed / 0 failed, scoped clippy `-D warnings` clean, `cargo fmt --check` clean (the two new files rustfmt'd; the crate otherwise untouched).

**Commit.** `074dddf08` — fix(mobile): reset the LAN reconnect ladder instead of only growing it (4 files, +151/−3).

**Next unit.** The third named lead stays open and is cheap: `apps/mobile-tauri/src/commands/updater.rs:956` ignores `file.flush()` before a Range resume (the SHA-256 check at `:975` covers corruption, but a resume from a byte count the file does not actually hold is worth a Red test). Beyond it, the register's `TOP-PIN-01` needs the owner's ruling before any code moves — do not start it.

### Round 79 (executed 2026-12-22) — the tax-rate snapshot carried eleven of the twelve columns the client reads

**Harvest.** Round 78's named lead (`apps/mobile-tauri/src/commands/updater.rs:956`, an ignored `flush()` before a Range resume) was refuted on inspection: the resume offset comes from `tokio::fs::metadata(&part_path).len()`, and `tokio::fs::File::flush` buffers nothing, so the ignored error is inert. The round moved to the pull path and compared the cloud projection's key set against the client wire struct's fields.

**Red.** Extended `apps/cloud-server/src/sync_store_tests.rs:227` with a hub rate authored `rounding_mode = 'truncate'`; observed `left: Null, right: "truncate"`. Both `sqlite_snapshot_tax_rates` and `pg_snapshot_tax_rates` emitted 11 of `SnapshotTaxRate`'s 12 fields, and the miss was the E1 statutory rounding directive — which the client defaults to `""` and `upsert_tax_rates` then writes over the branch's value unconditionally on every pull.

**Green.** Both backends select and emit `rounding_mode`, empty sentinel included.

**Verify.** `cargo test -p kasirmu-cloud --bin kasirmu-cloud` → 430 passed / 0 failed; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean on the three touched files. The PG half is compile-verified only (PG integration tests are gated on `OZ_TEST_PG_URL`).

**Commit.** `9920ffb31` — fix(cloud): carry the statutory rounding mode in the tax-rate snapshot (3 files, +52/−4).

**Guard.** Built in the same round rather than recorded for later: `sqlite_tax_rate_projection_carries_every_contract_field` compares the projection's emitted keys to a serialized `platform_sync::transport::SnapshotTaxRate`, and was proven by renaming the key (Red: `missing ["rounding_mode"], unexpected [...]`). Commit `7053d61cd`; suite 431 passed / 0 failed.

**Next unit.** Extending the key-set guard to `pg_snapshot_tax_rates` needs a live PostgreSQL (the PG lane, gated on `OZ_TEST_PG_URL`). Otherwise the register's `TOP-PIN-01` still needs the owner's ruling before any code moves, and the desktop/mobile `commands/updater.rs` pair has not been read as twins.

### Round 80 (executed 2026-12-22) — the class, not the instance: every snapshot section pinned to the wire contract

**Harvest.** Round 79 named the durable guard as the next unit. Before building it, the class was measured three ways: both ends of the contract (`core::sync_pull::Snapshot*` vs `platform_sync::transport::Snapshot*` — 17/17 products, 12/12 tax rates, 7/7 users, no field on one side alone), both producers (SQLite and PG optional-key tables identical, seven pairs), and the users section (7 keys, no `pin_hash`). No second instance of the dropped-column defect exists.

**Green.** Product and user key-set tests added, deriving the expected set by serializing the typed structs; the round-79 tax guard refactored onto shared `keys_of` / `assert_key_sets_match` helpers. Detector proven by mutation: deleting the `("store_id", "store_id")` pair fails with `missing ["store_id"], unexpected []`.

**Verify.** 433 passed / 0 failed; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean.

**Commits.** `461ec7af2` — test(cloud): pin every snapshot section to the wire contract's key set (+163/−37). `1b796ddea` — docs(checks): re-point the conflict-detection citation my added lines had shifted (`:1608` → `:1734`; the gate passed on the stale coordinate because a non-blank line is all it checks).

**Next unit.** `TOP-PIN-01` still needs the owner's ruling. Otherwise the desktop/mobile `commands/updater.rs` pair has not been read as twins, and the typed importer's `SNAPSHOT_SCHEMA_VERSION` check has no counterpart on the core pull path (recorded as an observation, not yet a defect).

### Round 81 (executed 2026-12-22) — the refund audit rows were outside the hash chain

**Harvest.** A census, not a hunch: `INSERT INTO audit_log` in production code is four sites, and only `insert_audit` writes `previous_hash`/`hash`. Both refund paths and the sync replayer hand-rolled the eight legacy columns, so their rows are born with `hash = ''` — and `VERIFY_AUDIT_CHAIN_SQL` walks `WHERE hash != ''`, which SKIPS them rather than failing them. The refund's audit record could be edited or deleted with `verify_audit_chain` still reporting a clean log.

**Red.** `a_refund_audit_row_is_visible_to_the_hash_chain_walk` failed with `left: 2, right: 1` (two rows written by one refund, one invisible).

**Green.** Both writers now go through `Store::log_audit_in_tx`.

**Second defect found by the fix.** Routing the rows through the chain turned the pin red again on `is_valid: false`: the chain links entries in `(created_at, id)` order, and `refund.created_at` predates the `stock.adjust` row written earlier in the same transaction, so the chained row landed in the middle of the chain. `AuditEntry::new` (the write moment) is the ordering the chain understands; the invariant is now documented at the call site.

**Verify.** 3775 passed / 0 failed; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean. The legacy-fallback test carries the same chain assertion.

**Commit.** `e3de27e8a` — fix(core): route refund audit rows through the hash chain (3 files, +130/−33).

**The fix re-pointed my own citations.** `check-comment-citations.mjs` went red on one
coordinate this round's added lines had shifted — `refunds_tests.rs:2132` pointed at
`refunds.rs:589`, now a blank line after `5e287684f` moved the qty reader into
`refunds/credit.rs`. Re-pointed to `refunds/credit.rs:84-98` and the historical
coordinate kept in the docstring: `d6d570f87`, gate now **0 findings** (1382 citations,
116 unresolvable).

**Next unit.** `platform/sync/src/queue/appliers.rs:683` stays unchained by design decision, not oversight: replay stamps the event's own backdated timestamp, which the `(created_at, id)` chain cannot represent — it needs a ruling (reject backdated entries, or walk by insertion order). Otherwise `TOP-PIN-01` still needs the owner.

### Round 82 (executed 2026-12-22) — the tablet's LAN client silently downgraded to cleartext on a corrupt PSK

**Harvest.** The plan's top named lead: the `setup_lan` pair. The tablet read the stored LAN key with `.ok().flatten()`, which turns "present but undecryptable" into "never configured". `LanClientConfig.psk = None` is documented as a **cleartext** connection, and the desktop treats the same failure as a loud integrity error that refuses an external bind. The tablet's answer was silence.

**Red.** `setup_lan` is `#[cfg(not(test))]`, so the decision moved into a pinnable `apps/mobile-tauri/src/lan_psk.rs` first (registered beside `lan_backoff` for the same reason). `an_unreadable_psk_is_not_an_absent_psk` → `left: Unset, right: Unreadable`.

**Green.** `Err` classifies `Unreadable`; the client refuses that pass (no config built, no cleartext dial) and logs once per streak. `value()` returns `None` for both `Unset` and `Unreadable`, so no branch can hand a corrupt credential a cleartext config.

**Verify.** 810 mobile lib tests pass; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean; `cargo check -p kasirmu-mobile` compiles the `cfg(not(test))` module. Citation gate: 0 findings.

**Commit.** `3697ffc1e` — fix(mobile): refuse the LAN client's cleartext fallback on an unreadable PSK (4 files, +153/−12, two new files).

**Correction to round 81's closing note.** That entry said `platform/sync/src/queue/appliers.rs:683` stays unchained pending a ruling. The register now records it **closed in `e7cbbeaf5`** by the writer-time rule this lane established: stamp at write time rather than chaining the event's backdated timestamp. My note was right about the shape it described and is superseded, not contradicted.

**Next unit.** `OBS-LAN-PSK-WHITESPACE-01` is the natural follow-up — one shared classifier, both readers, two pins — and it is the only remaining disagreement between the desktop and tablet halves of this pair. Beyond it: `TOP-PIN-01` still needs the owner's ruling, and the desktop/mobile `commands/updater.rs` pair has not been read as twins.

### Round 83 (executed 2026-12-22) — one LAN PSK classifier, and the updater pair that turned out not to exist

**Harvest.** Two units ran in parallel. (a) `OBS-LAN-PSK-WHITESPACE-01` from round 82: the desktop filtered the stored LAN key with `!s.is_empty()` while the tablet filtered with `!s.trim().is_empty()`, so a blank key counted as protection on the server and as "not configured" on the client. (b) A delegated audit of the desktop/mobile `commands/updater.rs` "pair".

**Red (a).** A shared classifier `Settings::lan_psk_state` was added in `platform/core/src/settings/typed.rs` with the desktop's semantics first (no trim, `Err` → `Unset`). Two of the three new pins failed: a whitespace-only key classified `Set`, and shaped-undecryptable bytes classified `Unset`.

**Green (a).** `Err` → `LanPskState::Unreadable`, and blankness decided by trim. The desktop bind guard and the tablet client now call the same function; the tablet's local copy (`lan_psk.rs`, round 82) was deleted rather than kept as a second classifier, which is what made the divergence possible in the first place. A whitespace-only key now refuses an external bind (fail-closed) and never reaches the client.

**Verify (a).** platform-core `--lib` **495 passed**; mobile `--lib` **807 passed**; `cargo clippy --all-targets -- -D warnings` clean on both; `cargo check` clean on `kasirmu-mobile` and `kasirmu-app` (both `cfg(not(test))` modules compile); `rustfmt` clean.

**Commit (a).** `220c2698a` — fix(settings): one LAN PSK classifier so a blank key cannot count as protection (8 files, +96/−126; two deleted).

**Citations the change moved.** Dropping 50 lines into `typed.rs` re-pointed five coordinates in the mixed-generation-read map (`platform/core/src/settings/tests.rs`), and repairing those exposed a second drift the ratchet would not have caught on its own: `keys.rs:345` still described the sync payload key as written "through a bare INSERT into the global identity database (queue.rs:397 -> daemon_tick.rs:292)" — a sink that no longer exists. Rewritten against the current path (`Settings::set_with_policy(.., IngestPolicy::RemoteSync)`, `platform/sync/src/queue.rs:489-498`), with the retired coordinates named so the next reader knows they were real once. `e0630755f` and `26a87c684`; gate **0 findings**.

**Result (b) — the lead is closed by refutation.** There is no desktop `commands/updater.rs`; the desktop runs `tauri-plugin-updater` (pinned minisign key, `tauri.conf.json:74`). The tablet's in-tree updater verifies a SHA-256 taken from the manifest it just fetched — a corruption check, not an authenticity anchor. Recorded as `UPDR-TWIN-ASYMMETRY-01` with the reason it is not a vulnerability (Android signing continuity + strictly-newer gate) so nobody later reads the digest as a signature check.

**Next unit.** `TOP-PIN-01` still needs the owner's ruling. Cheaper unread leads in the register: `TENANT-UNIQUE-01`, `MISC-TAXDIV-NEGATIVE`, and the advisory transaction census named at register :2238. The tablet updater's `.part` cleanup and `sync_all` gap (`UPDR-TWIN-ASYMMETRY-01`, durability row) is reachable in tests and is the smallest next Red.

### Round 84 (executed 2026-12-22) — the tenant-scoping ruling gets an acceptance test, and three censuses come back clean

**Harvest, in order, because the misses are part of the record.** (a) `MISC-TAXDIV-NEGATIVE`: census of every production `RoundingMode::divide` caller — exactly ONE (`crates/kasirmu-core/src/db/sales.rs:735`), fed by `compute_line_tax`, whose own caller validates `qty >= 0` and `unit_price >= 0` (`sales_tax.rs:411-424`) so the numerator is non-negative. No new finding; the observation's stated domain holds. (b) a possible negative-`rate_bps` panic in the inclusive divisor (`10_000 + rate_bps == 0` ⇒ integer divide by zero): closed on all three doors — authoring (`tax/rates.rs:58`), the core pull (`sync_pull.rs:447`), and the typed importer (`platform/sync/src/lib.rs:531`) all bound bps to `0..=MAX_TAX_RATE_BPS`. (c) `line_total` is stored from the caller verbatim with no `qty × unit` consistency check — by design, because a line discount legitimately makes them differ, and the discount door is authorized at the bridge (`pos/cart.rs:70`, `pos/checkout.rs:831` require `SALES_DISCOUNT`).

**Unit landed: the ruling's missing test.** `TENANT-UNIQUE-01`'s owner ruling demands a per-tenant rebuild of six PG unique indexes and names the test gap explicitly — nothing ever put two tenants on one barcode or email, and the old assertion only checked an index EXISTS. The migration is still ask-first (§E6), so this round wrote its **acceptance test** instead: `pg_unique_indexes_follow_the_tenant_scoping_ruling` in `crates/kasirmu-core/src/migrations_tests.rs`, reading the generated `PG_INIT` (a multi-line-aware `pg_index_definition` helper, because two of the definitions wrap) and asserting the six per-tenant indexes carry `tenant_id` while the four global ones do not.

**Red, measured.** Ignored so CI stays green, then run with `--ignored`: `0 passed; 1 failed` — `idx_users_email must be tenant-scoped after TENANT-UNIQUE-01 … Definition: CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email ON users(email);`, the first of the six. Un-ignoring it is part of landing the migration, which is the owner's call.

**Verify.** `cargo test -p kasirmu-core --lib` → **3775 passed, 0 failed, 1 ignored**; `cargo clippy -p kasirmu-core --all-targets -- -D warnings` clean; `rustfmt --edition 2024 --check` clean.

**Commit.** `35219e35e` — test(core): pin the PG unique-index scoping the tenant ruling requires (+71).

**Next unit.** The migration needs the owner's go (§E6), and `TOP-PIN-01` needs the same. Unread remainder: the tablet updater's durability gap (`flush` without `sync_all` before the rename, `let _ =` on every cleanup — reachable only by fault injection, so a weak Red) and the advisory transaction census at register :2238, which is the only named work item with a measurable deliverable that needs no ruling.

### Round 95 (2026-12-22) — the gate suite, and the red it hid

Hunt in the UI money path returned null (`parseMoneyInput` refuses ambiguous shapes rather than
misreading them; `convertMinorUnits` is BigInt with explicit half-up). Fallback instrument: run every
`scripts/verify/*.py` + `scripts/checks/*.py` with real exit codes. Five reds were invocation-only
(`cargo` missing from PATH, missing `--range`, missing recorded command). The sixth was a real red —
`verify-core-size.py`, +146 in the db budget — repaired by `f9e33440c` with a named attribution, and
the limit of that attribution written into the file.

Next unit: run the five invocation-red checkers exactly as `scripts/check.sh` invokes them, and either
prove them green that way or record them as broken invocations — a checker that only works when a
human types its arguments is a checker the CI lane is not running. Then take the next OPEN register
entry with a reachable path.

### Round 96 (2026-12-22) — the invocation reds were mine

All five were correctly wired in `scripts/check.sh` with arguments my bare runs omitted; ten of twelve
checker+self-test invocations are green, one was another lane's transient compile error, one needs a
coverage report by design. The one real red — `verify-core-size.py` at +27 — was UNCOMMITTED db work
(no commit since the raise), i.e. the ratchet measures the working tree.

Next unit: hunt where the round-95/96 sweeps found no gate at all — the UI side has no equivalent of
`check-write-transactions.py` or the core-size ratchet, and `ui/src/features/sales/payment/` is where
money strings are parsed and rounded. Concretely: prove or refute that every `parseMinorUnits` call site
passes a currency-derived exponent, then pick the first one that does not.

### Round 97 (2026-12-22) — bill line tax was an even split

`buildPreCheckoutBillReceipt` divided the tax by the line COUNT: wrong per line, and the column missed
the printed total by the residue. Fixed in `26bedb384` with a largest-remainder allocator; both halves
pinned from the rendered bill. Full UI suite 846 files / 13 482 passed.

Next unit: the completed-sale receipt's POSITIONAL pairing (`completedSale?.lines?.[i]` against
`cartLines[i]`, `completedSale.ts`) — a short or reordered read-back attaches one line's tax to another.
Prove or refute that the read-back order is guaranteed to match the cart order; if it is not, make the
pairing explicit rather than positional.

### Round 98 (2026-12-22) — positional pairing verified, not a defect

Chain traced end to end: `line_position = cart index + 1` (`foundation/src/sales.rs:186-195`), both
readers order by it, `lineItemsInCartCurrency` does not sort, and the only sort in the file is the
kitchen chit's course order. SKU-keying would be a regression (duplicate SKUs). Rationale recorded at the
site; no behaviour change.

Next unit: the tax column's OTHER half — a completed sale whose read-back has FEWER lines than the cart
(a partially materialized sale). Today the trailing lines get no tax at all, so the printed column sums
SHORT of the printed total without saying so. Either pin that degradation as a test or make the receipt
state the shortfall.

### Round 99 (2026-12-22) — the short read-back printed a short column

All-or-nothing per-line tax in `buildCompletedSaleReceipt` (`38f615b64`): a read-back that covers fewer
lines than the cart no longer prints a partial column. Red first, then the full UI suite green.

Next unit: the same builder's `payments` are assembled by the CALLER (two sites in `PaymentModal.tsx`),
and neither derives the printed change from the read-back. Check what a printed receipt shows when the
tender was split — `change` is passed as `null` for gateway sales and computed by the caller for cash;
whether that number can disagree with the sale's own `tendered_minor`/`total` is the question.

### Round 100 (2026-12-22) — the printed cash line understated the tender

`buildCompletedSaleReceipt` passed the applied amount through to a renderer that prints it above `CHANGE:`.
Fixed in `75587bb60` by printing `amount + change`. Split rows untouched (they cannot produce change).

Next unit: the receipt's `payments` are the only place the printed money can disagree with the sale. The
next claim to test is the OTHER direction of the same arithmetic — a tender BELOW the total is refused by
`sufficient` in the shell, but `buildCompletedSaleReceipt` accepts any payments it is handed, so a
programming error that passes an under-total cash row prints a receipt that looks paid. Assert what the
builder does with it, and decide whether it should refuse.

### Round 101 (2026-12-22) — two trust boundaries in the completed receipt

`RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01` and `RECEIPT-UNVERIFIED-PAYMENTS-01`, both OPEN and both pinned by
characterisation (`completedSale.test.ts`, 26/26). Both need an input or a renderer field this builder does
not have, so guessing was refused.

Next unit: close the first one properly — thread `cartTaxExclusive` (already computed in
`PosScreen.tsx:953` and `RetailPosScreen.tsx:1290`) through `PaymentModal` into
`buildCompletedSaleReceipt`, then make the subtotal fallback mode-aware and flip the characterisation test
into a real assertion.

### Round 102 (2026-12-23) — the tax mode reaches the receipt

`RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01` FIXED (`a1c30ddb0`): `cartTaxExclusive` threaded
`PosScreen`/`RetailPosScreen` -> `PaymentModal` -> `buildCompletedSaleReceipt`, fallback now
`total - tax` when exclusive. Full UI suite 846 files / 13 488 passed; three cross-file citations the
edit displaced were re-pointed.

Next unit: `RECEIPT-UNVERIFIED-PAYMENTS-01` is the last OPEN receipt finding. The piece it needs is a
decision, not a mechanism: is a partially paid COMPLETED sale printable as-is (status quo), and if not,
which field carries the shortfall — `outstandingBalance` already exists for pay-later. Ask, then build.

### Round 103 (2026-12-23) — statutory rounding is display metadata

`STATUTORY-ROUNDING-DECLARED-NOT-APPLIED-01` recorded OPEN with the counting evidence (profile field + parse +
template map + receipt header vs ZERO reads in the renderer and no total adjustment). Also spawned
`money-auditor` against `crates/kasirmu-core/src/db/**` allocation/proration arithmetic; its report lands as the
next unit's input.

Next unit: triage `money-auditor`'s suspects against the allocation invariants (parts sum to the whole, no float,
guards judged on the written value), and take the first reachable one to a Red.

### Round 104 — REFUND-SPEND-CONVERSION-WRAP-01 (fixed)

A subagent's sweep of db allocation sites paid off where a heuristic had not: the defect was a sign flip
inside a guard, not a missing guard. `as i64` on a prorated money quotient wrapped negative, turning
`MAX(spend - x, 0)` into a credit. Fixed by clamping (`3541f325c`), pinned by a red-first test.

Next unit: the auditor's second suspect (`refunds.rs:338-339`, the documented per-line `+1` tolerance) stays
OUT of scope — it is documented as intentional and the sale-level bound caps it. The better follow-up is the
same class elsewhere: grep every `as i64` / `as i32` on a value derived from a division, in `crates/`.

### Round 105 — CLOUD-BOM-COST-NOT-FROZEN-01 (fixed), two twins recorded OPEN

The PG-vs-SQLite sweep paid: a documented "mirrors the frozen cost snapshot" comment that had been half-true.
Fixed with a batched BOM query and proven RED against the live dev Postgres. Two more divergences recorded OPEN
(`CLOUD-SALE-VALIDATION-GAP-01`, `REPORT-DAY-BUCKET-DIVERGENCE-01`) because each ends in a policy decision.

Next unit: the PG sale-cost lookup's remaining asymmetry — SQLite's `WHERE sku = ?1` has no tenant filter
(`crates/kasirmu-core/src/db/sales.rs:237-240`) while PG filters by tenant (`pg/sales.rs:146-147`). On a file
carrying two tenants' identical SKU the local terminal freezes the FIRST row's cost with no ORDER BY. That is a
local defect to pin, and it is reachable only under the per-tenant unique rebuild.

### Round 106 — SALE-COST-LOOKUP-IGNORES-TENANT-01 (fixed)

The tenant was passed in and then ignored by the lookup. Fixed deterministically, RED first. The remaining
open question in this family is the CLOUD side of the same value: PG has no tenant-filtered fallback for a
legacy row, which is now a documented deliberate difference rather than an unexplained one.

Next unit: the two OPEN twins from round 105 are policy calls, so take the next cheapest verifiable defect —
the day-bucketing divergence's LOCAL half (does `reports/revenue.rs` handle a location with no offset, and does
its `DATE(...)` agree with the sale's own `created_at` zone?). Pin whatever it does before touching the cloud.

### Round 107 — EOD-HOURLY-COUNTS-VOIDS-01 (fixed), mixed-currency family recorded OPEN

The subagent's report paid twice: one real predicate bug fixed with a RED test, and a whole family
(`REPORT-MIXED-CURRENCY-SUMS-01`, 12 surfaces) captured with file:line instead of guessed at. Also learned that a
pre-existing test had been pinning the bug — corrected in the same commit.

Next unit: the cheapest member of the mixed-currency family to fix without a policy call is a PRINTED total that
has no rate dependency — `SalesReportScreen.tsx:321-338` + `:170` can print one row per currency instead of
summing, which is strictly more correct and needs no conversion decision.

### Round 108 — REPORT-ROW-FORMAT-WORKSPACE-CURRENCY-01 (fixed)

Fixed the exemplar of the mixed-currency family (row carries a currency, so no policy needed), with a real
provider in the test and a proven RED. Remaining members of `REPORT-MIXED-CURRENCY-SUMS-01` are the ones that
need a per-currency bucket or a conversion decision.

Next unit: `SalesReportScreen.tsx:321-338` — the PRINTED report still sums every row into one `totalMinor` and
stamps it with `revenueTotals[0].currency`. Unlike the cards, the print path takes a receipt body, so the fix is
to print one line per currency (the receipt already renders arbitrary items) and total in the FIRST currency
only when a single currency is present — the shape the printer can actually honour.

### Round 109 — REPORT-PRINT-SUMMED-CURRENCIES-01 (fixed)

Printed report now prints one sheet per currency. Remaining members of `REPORT-MIXED-CURRENCY-SUMS-01` are the
on-screen ones (SalesReportScreen's headline, analytics cards, widgets) — each needs a bucket-or-convert decision.

Next unit: `ui/src/features/reports/SalesReportScreen.tsx` itself still displays `revenueTotals[0]` as THE total
while `multiCurrencyPeriod` is true (the screen knows, and the printout now disagrees with the screen). Decide
whether the headline should show every currency's total as a row — that is a display change with a plain correct
answer, no conversion needed.

### Round 110 — REPORT-MIXED-CURRENCY-SUMS-01 (DashboardScreen member fixed)

**Refuted first:** round 109's "next unit" note was wrong — `ui/src/features/reports/SalesReportScreen.tsx:601-603`
already renders every currency joined by ` · ` when `multiCurrencyPeriod` is true (the delta chip is suppressed
for multi-currency). No fix was needed there.

**Fixed (`b9c8a10a2`):** the dashboard category donut. `CategoryBreakdownRow` carries `currency`
(`ui/src/api/reports.ts:96-104`), yet `DashboardScreen.tsx:374` reduced every row into one `total`, shown in the
centre with the workspace currency (`:388`) — IDR 100 000 + USD 5 000 rendered "Rp 105K" — and the
selected-category percentage (`:575`) divided by that same mixed total (24.7% where the truth is 25%). Both now
go through `ui/src/features/reports/dashboardCategoryTotals.ts` (`sumRowsByCurrency`, `joinPerCurrency`,
`shareWithinCurrency`), with 6 tests including a discriminating case asserting the old denominator gives a
different answer.

Next unit: `REPORT-MIXED-CURRENCY-SUMS-01` still lists the analytics cards and widgets
(`analytics-data.ts:643-647`, `RevenueCard.tsx:27,39`, `RevenueTrendChart.tsx:26`, `PaymentsCard.tsx:29`,
`DailyTotalWidget.tsx:53,56`, `RevenueLineChartWidget.tsx:81-84,127-133`, `CategoryPieChartWidget.tsx:122-129`,
`HourlyHeatmapWidget.tsx:124-131`, `analytics-data.ts:447-477`, `:669-694`, `DebtRemindersCard.tsx:93,108`) —
each needs the bucket-or-convert ruling, which is the owner's. A non-money alternative for the next round: the
`analytics-data.ts:669-694` AOV blends before `Math.round`, which is a pure double-rounding defect independent of
the currency ruling (per-currency AOVs rounded, then averaged, ≠ the average rounded once).

### Round 111 — REPORT-MIXED-CURRENCY-SUMS-01 (DailyTotalWidget member fixed)

**Refuted first:** round 110's "next unit" (AOV double rounding at `analytics-data.ts:669-694`) does not exist —
`loadAov` sums per raw `(bucket, currency)` key before rounding and returns `total_minor` / `total_orders` for
the weighted KPI. Someone fixed it before me; the register entry should not be trusted as a to-do list without a read.

**Fixed (`309f87d39`):** `DailyTotalWidget` — rows are one per sale with their own currency
(`ui/src/api/sales.ts:897-904`); the widget reduced them into one number stamped with `summary[0].currency`.
RED proof (render reverted in place) printed "Rp 105.000" for IDR 100 000 + USD 5 000. Now per currency via the
shared `ui/src/utils/moneyByCurrency.ts` (which absorbed the round-110 helpers so the sales feature no longer
imports from `features/reports`). Blank-currency rows are attributed to the day's first real code — the existing
suite caught that skipping them silently dropped money.

Next unit: the analytics cards still on the list (`PaymentsCard.tsx:29`, `RevenueLineChartWidget.tsx:81-84,127-133`,
`CategoryPieChartWidget.tsx:122-129`, `HourlyHeatmapWidget.tsx:124-131`, `DebtRemindersCard.tsx:93,108`,
`analytics-data.ts:447-477`) mostly need the bucket-or-convert ruling, BUT the ones that merely SUM rows already
carrying a currency have the same plain answer as the last three rounds: group per currency and label each group.
Triage each with one read: if the surface reduces `currency`-bearing rows, it is fixable without the ruling.

### Round 112 — REPORT-MIXED-CURRENCY-SUMS-01 (DebtRemindersCard member fixed)

Applied round 111's triage rule: `PaymentsCard.tsx:29` computes shares (`largestRemainderPcts`) over a mixed
total — a different question from a displayed sum, stays on the ruling list. `DebtRemindersCard.tsx:93,108` was
the plain case and is fixed (`41a00f3e5`): receivables and payables "Outstanding" are now one total per currency.
RED proof by reverting the receivables render: `toContain('$')` failed against "Outstanding: Rp 105.000".

Next unit: the AR/AP aging blocks behind the same card's exports. `DebtRemindersCard.tsx:136-150` formats
`report.summary.totalOutstandingMinor` and per-bucket `totalMinor` with the workspace currency, and
`ReceivableAgingBucket` (`ui/src/api/receivables.ts:111-118`) has no currency field — read
`get_ar_aging_report` in `crates/kasirmu-core/src/db/receivables.rs` (or its report twin) to decide whether the
buckets are already summed across currencies; if they are, the defect is in the SQL and the export is its first
victim.

### Round 113 — AR-AGING-MIXED-CURRENCY-01 (fixed, AR + AP)

The backend half of round 112's lead. `get_ar_aging_report` and `get_ap_aging_report` grouped by customer/vendor
only and summed `amount_minor - paid_minor` across currencies, stamping the total with the store default; one
report-level `summary` bucket became one per currency, rows carry their own code, exports emit a `Currency` column
and one TOTAL per currency. RED: dropping `r.currency` from GROUP BY gives `left: 1, right: 2`.
Commit `236ddf373`; core lib 3805 passed; bridge/shells compile; IPC parity OK.

Next unit: with the currency dimension now present on aging rows, the report has no on-screen consumer — the card
only exports it. Two candidate next steps, both bounded: (a) the remaining `REPORT-MIXED-CURRENCY-SUMS-01`
members that reduce currency-bearing rows (`RevenueLineChartWidget.tsx:81-84,127-133`,
`CategoryPieChartWidget.tsx:122-129`, `HourlyHeatmapWidget.tsx:124-131`) fixed with the same per-currency grouping;
(b) `analytics-data.ts:447-477` `heatTotals`, which sums per currency only for intensity (documented intentional)
but feeds tooltips that show the mixed money — check whether the tooltip can show per-currency cells.

### Round 114 — REPORT-MIXED-CURRENCY-SUMS-01 (CategoryPieChartWidget member fixed)

`ui/src/features/sales/widgets/CategoryPieChartWidget.tsx` drew one donut over per-(category, currency) rows and
formatted every slice in the workspace code. Now one donut per currency (each with its own formatter and a visible
code label when there are several), via `groupRowsByCurrency` in `ui/src/utils/moneyByCurrency.ts`. RED by
collapsing the grouping to one group: `to have a length of 2 but got 1`. Commit `8a004b685`.

Next unit: the two remaining widgets on the list — `RevenueLineChartWidget.tsx:81-84,127-133` (a line chart whose
y-axis formatter uses one currency) and `HourlyHeatmapWidget.tsx:124-131` (tooltips over `heatTotals`, which sums
per currency only for intensity). The line chart has a plain answer in the same shape as this round (one series
per currency); the heatmap needs a read of whether the tooltip money can be per-currency without changing the
intensity normalization (`analytics-data.ts:447-477`, documented as intentional).

### Round 115 — REPORT-MIXED-CURRENCY-SUMS-01 (RevenueLineChartWidget member fixed)

Rows arrive per `(date, currency)`; the widget drew them as one series, so two currencies on one date produced two
points under the same `MM-DD` label, both formatted in the workspace code. Now one series per currency (own
formatter, own summary) and a per-currency header total. RED by collapsing the grouping: `to have a length of 2 but
got 1`. Commit `b9d2441ab`.

Also recorded `WIDGET-IDR-INTL-LABEL-01` NEW (not fixed): the canvas widgets format through `Intl('en')`, printing
"IDR 100,000" where the rest of the app prints "Rp 100.000" — a presentation decision for the owner.

Next unit: `HourlyHeatmapWidget.tsx:124-131`, now the last member on the list. It needs a read first: `heatTotals`
(`analytics-data.ts:447-477`) deliberately sums per currency for the intensity normalisation (documented), so the
question is only whether the tooltip's money can be per-currency without disturbing that normalisation — the same
split between "geometry needs one number" and "label must not lie" that the pie widget forced.

### Round 116 — REPORT-MIXED-CURRENCY-SUMS-01 (HourlyHeatmapWidget member fixed)

Rows arrive per `(day, hour, currency)`; the widget keyed cells by day/hour, so a second currency in the same slot
overwrote the first and the tooltip formatted the survivor in the workspace code. Now one grid per currency. RED by
collapsing the grouping: `to have a length of 2 but got 1`. Commit `a67653df1`.

The four sales-dashboard widgets (daily total, category pie, revenue line, hourly heatmap) are now all split per
currency, each with a RED that fails when its split is removed.

Next unit: the analytics *cards* feature, which is a different reader of the same family —
`analytics-data.ts:447-477` (`heatTotals`, per-currency sums for intensity only) and `:643-647` (`loadRevenue`
buckets by day across currencies before `RevenueCard`/`RevenueTrendChart` sum again). Read both before choosing:
the intensity reduction may be correct as-is while the KPI that reads its total is not.

## Round 117 — analytics revenue, per currency (`592823b25`, `82d6755cd`)

**Fixed.** `loadRevenue` keeps `(key, currency)`; `RevenueCard` joins totals and withholds the delta when multi;
`RevenueTrendChart` draws one line per currency and drops compare/area when multi. Separately, the two
`AnalyticsScreen` fixtures that lacked `currency` (red since round 108) were repaired.

**Proven.** RED by restoring `HEAD`'s loader; 77 + 107 tests green; typecheck and eslint clean.

**Open.** The remaining `REPORT-MIXED-CURRENCY-SUMS-01` members (`heatTotals` at
`ui/src/features/analytics/analytics-data.ts:447-477` and the AR/AP aging UI consumers) still mix; `loadAov`'s
range totals were fixed in round 108 and are the model to copy.

## Round 118 — heatmap cells per currency (`3906ee929`)

**Fixed.** `HeatCell.totalsByCurrency`; `AnalyticsHeatmap` formats `fmtIn` per code in tooltips and insights;
`minor` re-documented as the intensity basis. RED by reverting the formatter; 185 tests green, typecheck + eslint
clean.

**Lesson.** A doc comment that names the bug ("every key sums … the per-cell tooltips") plus a test that pins the
sum is how an intentional-looking defect survives review. The comment was the confession; the test was the alibi.

## Round 119 — payment mix per currency (`1a74f35ac`)

**Fixed.** `PaymentsCard` groups rows per currency (`groupRowsByCurrency`): one bar, one legend, one 100 % each;
KPI joined when multi; delta withheld. New `paymentsCardCurrency.test.tsx`; the screen's rounding test and its
payment fixture carry `currency` now. RED: `expected [ 'IDR' ] to deeply equal [ 'USD', 'IDR' ]`; 109 tests green;
typecheck + eslint clean.

**Open.** `REPORT-MIXED-CURRENCY-SUMS-01` still names `analytics-data.ts:669-694` (read next) and
`HOURLY-EXPORT-MIXED-CURRENCY-01` (`SalesByHourRow` has no currency — a shape change, backend).

## Round 120 — AOV per currency (`c3ecfbd3c`)

**Fixed.** `loadAov` keeps `(key, currency)`; `totalsByCurrency` is the new range basis; legacy totals are
single-currency-only and `@deprecated`. `AovCard` joins per-currency averages, hides the delta when multi, and binds
the chart/CSV to the primary code. New `aovCardCurrency.test.tsx`.

**Proven.** RED at both levels (`value: 8571` for the loader; `'IDR 0…'` for the KPI); 187 tests green; typecheck and
eslint clean.

**Open.** Multi-series AOV chart (deferred: mounting N ECharts instances inside the card looped the screen suite);
`HOURLY-EXPORT-MIXED-CURRENCY-01`; `SalesByHourRow` shape change.

## Round 121 — hourly export per currency (`8befb9761`, `e7c34800f`)

**Fixed.** `SalesByHourRow.currency` + `GROUP BY hour, currency`; EOD screen draws one strip per currency; print
sheet one labelled block per currency (`printHourlyGroups`); CSV formats each row in its own code.

**Proven.** Compile-RED on the old row, then 3806 core / 1628 bridge / 194 CLI tests green; UI RED by collapsing the
grouping; 41 EOD tests green; typecheck + lint clean; IPC parity OK.

**Note.** Rust rounds on this host need `/opt/homebrew/bin` and the toolchain bin on PATH for both `cargo` and the
pre-commit hook.

## Round 122 — fixture drift becomes a compile error (`a8fb8570b`)

**Fixed (class, not instance).** `satisfies` on the analytics/EOD fixtures; `makeEodReport` now takes
`Partial<EodReport>` over a `satisfies EodReport` base. Proven by removing `currency` from two fixtures →
`TS2741 … required in type 'TopProductRow'` / `'SalesByHourRow'`; 150 tests green; typecheck + lint clean.

**Recorded** as `FIXTURE-CURRENCY-DRIFT-01` in the register with all four incidents.

## Round 123 — receipt preview rows vs subtotal (`4a07f0fa8`)

**Fixed.** `computeReceiptPreview` sums the ROUNDED rows for the subtotal line (RED: `expected 98198 to be 98199` at
11% PPN). 27 receiptLogic tests + 26 screen tests green; typecheck + lint clean.

**Recorded** as `PREVIEW-ROWS-DO-NOT-ADD-UP-01`.

## Round 124 — preview tax per line (`e3bae5483`), probe vs prose (`6bfcd1e9d`)

**Fixed.** `computeReceiptPreview` extracts tax per line with the DB formula and derives rows as gross − tax; 11%
total now 109.000 (was 109.001), truncate 9.908 (was 9.909). RED: `expected 10802 to be 10801`; 28 receiptLogic +
69 combined suite tests green.

**Also fixed.** The staff-line source probe no longer matches comments.

## Round 125 — grouping toggle reaches the printer (`b8fc30246`)

**Fixed.** Save writes `currency.thousands_separator` (dot for IDR / comma otherwise / none); initial state derives
from `settings.store.thousandsSeparator`; cache only seeds when the store is silent. RED: the save never wrote the key.
101 tests green; typecheck clean; exhaustive-deps gate at 0.

## Round 126 — preview symbols from the printer's table (`58ece6135`)

**Fixed (symbol half).** `receiptCurrencySymbol` mirrors `currency_symbol` (receipt.rs:403-421); parity test parses the
Rust arms. 47 + 88 tests green; typecheck + lint clean.

**Still open:** preview amounts are major units where the renderer uses minor (§3 of the round-124 audit entries).

## Round 127 — preview amounts read as minor units (`b3173ec58`)

**Fixed.** `formatPrice` divides by the currency exponent, prints the real fraction, and never shortens it below the printer's
exponent. 135 receipt/screen/sidebar/settings tests green; typecheck + lint clean.

**Still open:** `PREVIEW-SAMPLE-CASH-BELOW-TOTAL-01` (sample cash < total) and the renderer's missing discount/service lines.

## Round 128 — the sample bill is paid (`73c703072`)

**Fixed.** `PREVIEW-SAMPLE-CASH-BELOW-TOTAL-01`: cash 100.000 → 120.000, change 0 → 11.000, four assertions moved. 99 tests
green; typecheck + lint clean.

## Round 129 — uncounted count lines (`e083ffbc8`) + 11 queued findings

**Fixed.** `STOCK-COUNT-UNCOUNTED-LINE-01`: completion skips `counted_qty = NULL` lines instead of forcing stock to their
snapshot (RED pinned qty 7 -> 10). Core lib 3810 passed.

**Queued from two subagent audits** (all with file:line chains): PO — receive skips line columns + DTO drops them; receive
ignores the location picker; no status machine; free-text SKU; receive+payable unatomic. Cloud — sale reads unscoped under
inert RLS; missing tenant claim becomes `"default"`; terminal hijack; Square webhook has no freshness check; rate limit
keyed on XFF; read gate fails open.

## Round 130 — receive writes the line columns (`cd1c5213b`)

**Fixed.** `PO-RECEIVE-SKIPS-LINE-COLUMNS-01`: simple receive writes `received_qty=qty, damaged_qty=0`, returns the updated
struct, and the DTO carries both fields (bridge test pins the JSON keys). Core 3811 + bridge 1637 passed.

## Round 131 — received is terminal (`d70e1de62`)

**Fixed.** `PO-NO-STATUS-MACHINE-01`: `update_po_status` refuses `-> received` (use the receive verb) and any move out of
`received`; two RED tests pin the phantom receipt (stock unmoved, `received_date` NULL) and the double receipt (stock +4
once, second receive refused). Core 3814 passed.

**Still queued:** receive ignores the location picker; free-text SKU; receive+payable unatomic; the six cloud findings.

## Round 132 — Square webhook freshness (`818bab213`)

**Fixed.** `CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01`: ±300 s window, RFC 3339 parse, unparseable = reject. Two fixtures moved
from a frozen date to `now`. Cloud suite 443 passed (+3 +2).

**Cloud queue still open:** sale reads unscoped under inert RLS; missing tenant claim → `"default"`; terminal-hijack upsert;
XFF-keyed mint throttle; read gate fails open.

## Round 133 — terminal hijack closed (`e1271dd14`)

**Fixed.** `CLOUD-TERMINAL-HIJACK-01` on both stores (SQLite + PG): ownership predicate in the upsert, 409 on a foreign id,
same-tenant rotation preserved. API 393 + cloud 443 passed.

## Round 134 — sale reads scoped by tenant (`d4ea3c0bf`)

**Fixed.** `CLOUD-SALE-ID-UNSCOPED-01`: four statements gained `AND tenant_id = $n`. No offline RED (PG arm is
DB-backed); API 393 + cloud 443 passed.

## Round 135 — unforgeable rate-limit key (`9ccea4c98`)

**Fixed.** `CLOUD-RATELIMIT-XFF-KEYED-01`: public `ConnectInfo` peer wins; forwarded hop only behind loopback/private peers;
both servers install `ConnectInfo`. Cloud 445 + API 393 passed.

## Round 136 — read-gate completeness detector (`1177bb82c`)

**Added.** `every_get_route_is_gated_or_explicitly_public`: source-parsed completeness guard with a reasoned allowlist,
mutation-proved. The absent-claims arm is documented as by-construction. API 394 passed.
