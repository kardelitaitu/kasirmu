# Optimize our own crates — census (round 1)

**Status:** LEDGER CLOSED (167/167), ARCHIVED 2026-12-25 — acceptance: `python3.12 scripts/checks/check-debt-ledger.py` PASS (167 defined, 124 sections); archive closes this as a debt ledger, not as proof every axis completed — census round complete (§1–§6); scale-review journal appended 2026-09-25
(§7, §8, §9); §9 also closes the verification backlog and records the first pass over the test
mass; §10 is the instrument round — first measurements in the todo (crate graph, cycle check,
test-sleep floor). No code touched, no axis chosen.
**Date:** 2026-09-25 · **Branch:** `0.0.40` · **Recorded against:** `c7767e73e` (§8). §1–§7 recorded against HEAD at their own time of measurement.

### Status snapshot — re-measured 2026-10-21

**131 entries are defined. 28 were closed by a `## §11*` journal heading. A further SIX were
found already paid and are now marked ✅ PAID inside their own entry — they had been ranked as
open work in every downstream reading this journal supplies.**

| Tier | Defined | Marked closed (heading or in-entry) | Still open |
|---|---|---|---|
| **High** | 26 | **26** | **0** |
| Medium | 101 | **101** | **0** |
| Low | 23 | 23 | **0** |
| Test (O-T) | 17 | 17 | **0** |
| **Total** | **167** | **167** | **0** |

> The table read `143 / 76 / 24` until 2026-10-23 (round 34). It is now RECOMPUTED from the
> file rather than carried forward: these counts come from `check-debt-ledger.py`'s own
> `defined_entries()`, `entries_marked_inline()` and `sections()`, so the table and the gate
> cannot disagree. The old numbers were not wrong when written — 22 entries were added to
> the file afterwards and only the per-round notes recorded them, which is how a summary
> table rots while every individual entry stays correct.

> **Acceptance re-run 2026-12-25 (Doc Auditor):** `python3 scripts/checks/check-debt-ledger.py`
> PASS (167 defined, 124 sections); `check-query-plans.py` and `check-rbac-citations.py` PASS;
> 21-entry spot-sample overwhelmingly present in tree. **Not archived yet**, deliberately:
> no whole-file acceptance command was ever named (the 2026-12-08 full `check.sh` in O-M101 is
> stale evidence, not this file's acceptance), archiving must repoint `check-debt-ledger.py`'s
> hardcoded path + 20 referencing files in the same change, and two post-closure regressions
> need disposition first — both named regressions have since cleared (Specta bindings
> lint silenced in `34b991007`; core ceiling rebalanced under policy E, measured
> 40415 vs 40419 with db/non-db inside their splits), so the remaining blockers are
> procedural: name the whole-file acceptance command and land the repoint sweep with
> the archive move. Binary-size and
> dead-code-volume axes remain unearned; O-M43 Android JNI remains PAID, UNEXERCISED. This file
> closes as a debt ledger when archived, not as proof every optimization axis completed.

**Updated 2026-10-23 (round 34). 143 defined, 143 closed, 0 open.** O-M77 closed by `1924c7851`: the scoped workspace picker DOES repair from the global rows now, so the ledger was the last place still calling it open — the code and its test were already closed, and this entry lagged behind them (§11CS). The round-33 note follows, unchanged. **Earlier: 143 defined, 142 closed, 1 open.** O-M76 closed: read gate passed topology replication pull route through unchecked; mapped to `topology:write` with `pii: false` (§11CQ). O-M77 opened: cross-store workspace picker has no read-repair, left open deliberately as data-ownership decision (§11CR).

**Updated 2026-10-23 (round 31). 141 defined, 141 closed, 0 open.** O-M75 closed: an `#[ignore]` reason that
said "needs python3 + cryptography" was FALSE — both are installed, and the test passes in 1.57 s. Un-ignoring
it then exposed 77 fixtures rooted in an unwritable `C:\WINDOWS\TEMP` (§11CP).

**Updated 2026-10-23 (round 30). 140 defined, 140 closed, 0 open.** O-M74 closed: the workspace picker
repair swallowed its own failure, and once surfaced the real cause was a SCHEMA RENAME the store DB had
applied and the global DB had not (§11CO). The test that measured this had been `#[ignore]`d; it now runs.

**Updated 2026-10-23 (round 29). 139 defined, 139 closed, 0 open.** O-M73 closed: `20261023` added
`sale_id` and NEVER backfilled it, so every pre-migration row paid the slow probe forever. The backfill's
closing-quote guard was derived by measurement — the naive `substr` writes garbage like
`","inner":{"sale_id":"NOT-THIS-ONE-A` on a nested payload, and a wrong id is worse than a NULL (§11CN).

**Updated 2026-10-22 (round 28). 138 defined, 138 closed, 0 open.** O-M72 closed: **UI lint is at ZERO** —
0 errors, 0 warnings across the whole tree, down from 111. The 44 remaining were two shapes and neither was
the one the entry assumed (§11CM).

**Updated 2026-10-22 (round 26). 138 defined, 137 closed, 1 open: O-M72 (Low).** The UI gates were verified
this session for the first time: typecheck, lint and **13,121 Vitest tests** all pass. O-M72 records that the
ESLint autofix for the 44 remaining warnings is DESTRUCTIVE — it deleted an `eslint-disable` guard in 13 files.
Left open rather than fixed, because a hand conversion of 44 type annotations has not been done and a
destructive autofix is worse than the warnings.

**Updated 2026-10-22 (round 25). 137 defined, 137 closed, 0 open.** O-M71 opened and closed as
NOT-ACTIONABLE in the same round: `list_gift_cards`' four scanning shapes are a leading-wildcard `LIKE`, a
mutable range, and the unfiltered default page — none of which an index can serve, and one of which (a
balance index) would put a maintain cost on the hottest write path to serve a rare filter.

**Updated 2026-10-22 (round 24). 136 defined, 136 closed, 0 open.** O-M70 opened and closed in the same
round: the legacy outbox probe's residual cost, measured twice wrongly before being measured right.

**Updated 2026-10-22 (round 22). 135 defined, 135 closed, 0 open.** O-M69 resolved (`8a1e68b12`) — and the
interesting part is not the index, it is that **the falsification corrected my own diagnosis**: my first
test asserted the cursor page, which already seeked, so it passed while testing the healthy path. The
defect was on the FIRST page. §11CG records it. The probe's own blind spot found it:
`audit_log` has no index leading with `outcome`, so filtering the audit screen by outcome is WORSE than not
filtering — a full scan where the unfiltered query at least walked an index. Measured, with a measured fix
already known; open only because the migration is the remaining step.

**Updated 2026-10-22 (round 20). 134 defined, 134 closed, 0 open.** O-M68 closed (§11CE) — and it is the
first entry in this file ever FOUND BY TOOL rather than by reading, which is the point: `scripts/check-query-plans.py`
now probes 27 production queries and fails when one scans a large table. **The ledger no longer needs to be
the source of performance debt.** O-M68 was found by the
same kind of measurement that produced §11CB — `EXPLAIN QUERY PLAN` over a seeded table — and it is left OPEN
on purpose: fixing it means adding an index to a table that grows one row per product search, which is a
write-amplification trade-off the read-side measurement does not settle. **Recording a deliberate open item
is the opposite of the failure this ledger kept producing** (entries marked closed that were never done, and
entries marked open that were already done).

Round 19 did NOT add entries. It swept the ledger one more time in the direction nobody had checked —
**"says closed but is not"** — and then went looking for work in the CODE instead of the document.

### The audit: 22 weakest-evidence closures traced, zero false

Targeted the 48 `Fixed:` lines with no commit hash plus the bulk prose paragraphs. Every one resolved to a
live symbol, wired at the claimed call site. **No entry claimed a fix that was absent.** The document does not
lie about completion; it is unreliable about *why*, *where*, and *whether the work was worth doing*, and those
are the parts a reader acts on. §11CA records the three PROSE defects it did find (O-H03 named the wrong
collaborator, O-T05's "every sleep replaced" was overstated, O-L16's citation had drifted).

### The work: a measured table scan found by probing, not by reading the ledger

`refunds` had exactly one index (`sale_id`) and no `created_at` index at all, so all three revenue report
CTEs planned `SCAN rf1`. §11CB records the fix, and the two attempts that did NOT work first (the index alone
was insufficient; only restructuring the CTE makes SQLite seek). It also records the money risk that
restructuring introduced and the test that closes it by passing against BOTH shapes.

**The recurring lesson, now three rounds old:** every entry that said "open" was over-described, and the
defect worth fixing was found by planning queries rather than by reading a journal. That is the argument for
collecting debt from CODE, and §11CB is the first one collected that way.
**Round 17's headline is a test that was red and nobody had noticed.** Closing O-T15 meant replacing four
300 ms sleeps; running the FULL suite found a FIFTH site the ledger never listed — the `void_sale` race —
failing under load while passing 6/6 in isolation. I measured it rather than guessing, and the measurement
said exactly what the ledger suspected of the whole class: A had read `Completed`, so it never reached the
compare-and-set the test exists to defend. **A green command is evidence the command ran, not that the
interleaving happened.** The replacement asserts that A blocked, so the run now proves its own premise.

**Two of this round's three fixes are of a kind worth naming: the type did the work.** O-M27's transaction
was falsified by *trying to reintroduce the bug* — passing `&db` where `&Transaction` is required now fails
to COMPILE, so the defect is unrepresentable rather than merely tested. O-M43 hit the opposite, a prescribed
fix that could not exist (`jni::JavaVM` is not `Clone` on 0.21), and needed an invariant change —
`set_java_vm` is now SET-ONCE — before an `unsafe` pointer could cross a lock soundly.

**And one of them is not verified the way the others are.** O-M43 records plainly that NOTHING executed the
Android path: `--target aarch64-linux-android` fails before `kasirmu-hal` is built (no NDK sysroot), so the
file was never type-checked by a target build. A host test calling `vm_pointer()` and asserting the no-VM
error would have been a false green over code it never runs, and was not written.

**The round's lesson is about GATES, and it cost a whole round to learn.** I ran
`cargo check --workspace --all-targets` for the first time as a deliberate step, and it failed immediately:
O-L11 had narrowed `VersionVector::iter` to `(&str, &Counter)` and broken
`apps/cloud-server/src/conflict_resolution.rs` — a DIFFERENT crate, so the commit that caused it
(`cargo check -p platform-sync`) passed. The workspace had not compiled for a round and nothing noticed.
**A per-crate check cannot see a cross-crate break.** That gate now runs clean at `WS=0`, zero warnings.

**O-M27 was attempted and reverted, and the attempt found something worth keeping.** The ledger names only
the Postgres path as non-atomic. The SQLite path has the same defect: `crates/kasirmu-api/src/routes/settings.rs:469` passes a plain
`Connection`, not a `Transaction`, and three `execute` calls autocommit independently. So a partial settings
save is possible on BOTH backends — and one observed run returned **HTTP 200 with all three keys written**
after a write that was meant to fail. The attempt left the crate uncompilable and had begun deleting
pre-existing tests, so it was reverted; the verified call-site analysis is recorded on the entry for the
next attempt.

**O-M46 is genuinely resolved now, and how it was resolved is the round's lesson.** The previous commit
said "resolve" while the crate HUNG: two tests that could never pass, one of them asserting a BLOCKING
property on a SYNCHRONOUS trait method — a property that does not exist. Behind that test sat a real
defect (`send().await` on a closed channel never resolves and parked a spawned task forever), and behind
THAT sat a third fact: a process-wide 1000/min audit rate limit that returns `Ok` without writing. Three
problems, one test failure, and the test had to be renamed because its name was itself the false claim.

**A note on my own record this round.** I misdiagnosed O-M51 twice — once calling a `0xffffffff` abort a
spinning eviction loop, once reading `left: 0 right: 1` as "nothing evicted". Both times the lane measured
and corrected me: the abort was its own multi-megabyte `eprintln!` inside a tokio worker, and the count was
a per-peer drop counted on the wrong side. **A symptom I have seen before is not a diagnosis.**

Counting rule unchanged — a `## §11*` heading or an in-entry marking verb; never a commit message alone.

**A correction that cost this round: THREE Test entries I opened as work were already paid**
(O-T01, O-T03 and O-T04's prescribed fix), and one (O-T04) understated its own blast radius by 43%
(787 call sites where the true count is 1,394). The Test tier was the last place I expected census
rot, which is the argument for re-verifying a tier before believing its own open list. §11AW records
what each one actually was.

**Updated 2026-10-21 (round 5).** O-M34 closed. The `platform/sync` Medium cluster it belonged
to was ALREADY complete — O-M35 through O-M39 all said "Fixed:" in their own text and I verified
three of them against symbols in the tree (`DEFAULT_MAX_OUTBOX_BATCH_ITEMS`, `get_last_synced_at`,
`DEFAULT_CRL_POLL_INTERVAL_SECS`). The ledger was accurate; my earlier reading of that block as
"five stale entries" was wrong, and the recount script agrees with the doc.

**THE HIGH TIER IS EMPTY as of 2026-10-21.** All 26 High findings are closed: 21 fixed, 3 verified
already paid by other lanes, 2 moot because their target files were deleted.

The last two closed this way:

- **O-H12** — keyset product paging with an always-present `has_more`/`next_after`, and the
  correlated stock subquery replaced by `LEFT JOIN LATERAL` (§11AN).
- **O-H17** — the checkout no longer holds the process-wide DB mutex across the RSA verify; the
  lock is released after the LOAD and the two pure-CPU checks run outside it (§11AQ). A cache was
  attempted first, failed on an untestable revocation hazard, and was rejected and reverted
  (§11AO/§11AP).

**The remaining work is Medium-and-below.** The largest coherent block is the `platform/sync`
Medium cluster (O-M34 to O-M39), which is the same round-trip shape O-H10 and O-H20 already have a
proven template for.

The earlier form of this table split "closed by a heading" from "marked PAID in-entry" and read 97
open. That split was misleading: the two conventions are equivalent evidence, and separating them
made the total look worse than the tree.

**Closed today, and how:** O-H01, O-H03, O-H04, O-H08, O-H09, O-H10, O-H11, O-H13, O-H18, O-H19,
O-H20, O-H21 fixed; O-H23, O-H24, O-H26 verified already paid by other lanes; O-H25, O-M57, O-M58
**moot** because their target files were deleted and the ledger had not noticed.

(Counted by script over the entry headers, not by eye — a first pass of this very table said
"Medium 47 defined / 21 closed", which is wrong in both columns and is exactly the census-rot
this journal keeps warning about. The numbers above reproduce.)

The six in-entry marks are **O-H03, O-H04, O-H08** (verified 2026-10-21 by naming the symbol each
fix introduced and confirming it exists at HEAD) and **O-H23, O-H24, O-H26** (verified the same
way — see the entries themselves for the exact function, line and commit).

**Why this table exists.** §11E already recorded the failure mode once: *"This is the fourth time
today that work recommended from a dated plan doc turned out already paid."* It then happened again
— O-H23/O-H24/O-H26 were paid on 2026-09-27, before this journal was told, and the §9 funding list
kept ranking all three at the head of the queue until this pass corrected it. **A reader who needs
the live list should trust this table, not the ranking in §9, which is history.**

**How to add to it.** Never tick an entry because a commit message claims a fix. Name the symbol
the fix introduced, `git grep` for it, and cite the line — that is the check that caught the
three "Fixed:" entries this journal had left ranked as open work.

---


---

**Index — this file was split into 6 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./done-todo-optimize-crates-part-1.md) | 205–1402 | 16 |
| [part-2](./done-todo-optimize-crates-part-2.md) | 1403–3399 | 34 |
| [part-3](./done-todo-optimize-crates-part-3.md) | 3400–5348 | 92 |
| [part-4](./done-todo-optimize-crates-part-4.md) | 5349–7276 | 164 |
| [part-5](./done-todo-optimize-crates-part-5.md) | 7277–9225 | 163 |
| [part-6](./done-todo-optimize-crates-part-6.md) | 9226–9289 | 7 |

Preamble (original lines 1–204) is kept in this index above.
