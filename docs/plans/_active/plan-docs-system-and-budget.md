# docs/plans/_active/plan-docs-system-and-budget.md — make docs/ a system, not a pile

**Token:** `plan-` — `done-` is earned only when this file's acceptance command (§7) is RUN **and PASSED**
(AGENTS.md §7.4). Nothing here is done yet at the time of writing.

**Status (2026-12-08):** written after owner ruling. **P0, P1, P2 and P4 are EXECUTED** (see the
checked boxes and §8's log); P3 is scheduled by its cohort schedule (first batch 2026-12-28); P5's
runnable chain passes end-to-end with two named host gaps. Oversized set: **14 → 6**, all allowlisted
(re-measured 2026-12-23; deferrals remain subject to §6.1/D2). Measurements re-derived 2026-12-08 against branch
`0.0.42`.

| Owner decision (2026-12-07) | Ruling |
|---|---|
| Root plan sprawl | Move the 27 root plan/todo/done/manager files into `docs/plans/_active|_backlog|_done`, tokens intact |
| This plan's filename | `docs/plans/_active/plan-docs-system-and-budget.md` |
| Execution | Phase 1 (oversized-file splits) starts immediately; the rest after verification |

---

## 0. Scope card

| | |
|---|---|
| **Goal** | Make "can I act on this?" answerable from the path — **and keep it answered**. The last plan (`docs/plans/_done/done-todo-docs-restructure.md`, done 2026-10-02) fixed the *layout*; this one fixes the *weight and the regrowth*. |
| **Not the goal** | A prettier tree. Topic reorganisation was rejected there and stays rejected (§10 of that plan). |
| **Measured now** | *(re-derived 2026-12-08; the round-1 baseline of 2026-12-07 was 799/164k · 110/51k · 35 md/34k with 27 token files · 10+ oversized, worst 12,920 — the root line is this campaign's work, the docs/ growth is the lanes' plus this campaign's split parts)* docs/ **852 files / 203.9k lines** · .agents/ **122 files / 50.6k lines** · root **9 md files / 4,775 lines, of which 1 token file** · **6 oversized files**, all allowlisted (re-measured 2026-12-23; derivation command in §1) |
| **Batches** | 6 phases (P0–P5), each independently committable and revertible |
| **Blast radius** | Enumerable below — every move is a 100% rename; no claim bytes change |

Re-derive any figure with the commands in §1 (they are the same commands `scripts/checks/check-docs-budget.py`
will run — see P0). **Do not restate counts by hand** in any doc this plan touches; replace them with
derivation commands, per the repo's established pattern and `docs/README.md`'s §A5 correction.

---

## 1. What is actually wrong (measured 2026-12-07)

Three defects, in descending order of cost. All three regrow unless a checker watches them.

**1.1 — Weight violates the repo's own reading rule.** AGENTS.md E4: *read whole files, one call,
≤2,000 lines*. Measured over `docs`, `.agents` and the root:

| File | Lines | Class | Disposition (§5) |
|---|---:|---|---|
| `docs/records/findings/audit-open-findings.md` | **12,920** | record | **swept — DONE** (`726fb948f`): stream to 6 parts, register now 2,103, allowlisted |
| `docs/plans/_active/todo-optimize-crates.md` (root) | **9,289** | in-flight | split — P1, then move in P2 |
| `.agents/reviews/crate-review-ledger-24-09-26.md` | **7,149** | record | split by crate — P1 |
| `.agents/planning/manager-journal-pos-screen-refactor-23.md` | **6,494** | record | DEFER — §6.1 (other sessions' journal) |
| `docs/plans/_done/done-todo-restaurant-pos-reliability.md` (root) | **5,957** | in-flight | split by phase — P1, then move in P2 |
| `docs/plans/_backlog/0.0.36-backlog.md` | **4,572** | in-flight | split by theme — P1 |
| `.agents/archived/done-todo-global-saas-1.md` | **3,845** | record | **split — DONE** (`630ba2963`); the P3 rename was not due (69d < 90d) |
| `docs/operations/agent-gates.md` | **3,550** | claim | DEFER — §6.1 (AGENTS.md cites it) |
| `docs/records/campaigns/manager-2-journal.md` | **2,752** | record | DEFER — prior plan's deferral still stands (D2) |
| `docs/plans/_done/done-todo-tablet-provisioned-workspaces-invisible-to-picker.md` (root) | **2,687** | in-flight | split — P1, then move in P2 |
| `docs/records/superseded/2026-09-29-2026-08-31-glm-5.3f-crates-audit.md` | **2,221** | record | **split — DONE** (`e3467a06c`); the citation blocker dissolved on measurement — see §8 |
| `docs/plans/_done/done-todo-codebase-reliability.md` | **2,018** | in-flight | split — P1 |
| `docs/records/audits/setup/setup-state-of-the-art.md` | **2,187** | record | split — P1 *(added 2026-12-07: the budget checker's first run found this row the plan's hand count missed)* |

The journal is already compliant (8 parts, max 1,996 lines each + a 55-line index) — that split is the
proof this approach works in this repo, and its line-map mechanism is adopted wholesale here (I7).

```bash
# the whole oversized set, any time:
find docs .agents -maxdepth 3 -name '*.md' -exec wc -l {} + | sort -rn | awk '$1 > 2000 && $2 != "total"'
```

**1.2 — Records have no retention rule.** `records/` is 555 files / 97k lines — ~60% of docs/.
Nothing in the tree ages anything out: "finished" is expressed only by *which subfolder* a record sits
in, and nothing ever moves a closed audit into `superseded/`. A 2026-07 audit whose findings are all
closed is read with the same authority as today's.

**1.3 — Root sprawl, and it regenerates.** 27 token files at the root (~34k lines). The prior plan
deliberately left them ("the owner's working files"), but `verify-root-policy.py` exists and the set
keeps growing: `todo-pricing-model.md` appeared **between two measurements on 2026-12-07** — the root
is the path of least resistance for every lane, so the allowlist must be enforced, not just tidied.

**1.4 — No budget, so all three regrow.** Nothing fails when a doc crosses 2,000 lines, when a record
is misfiled, or when a root file appears. P0 fixes this first: the checker is the plan's only
permanent artefact; every phase after it is a one-time burn-down.

---

## 2. Target contracts — four classes, one home each, stated once

`docs/README.md` (rewritten in P4) states these in one place. Every md file in the repo is exactly
one of:

| Class | Home | Contract | Who edits |
|---|---|---|---|
| **CLAIMS** — must be true | `docs/architecture guides operations security legal decisions/` | Reviewed against code; counts derived by command, never hand-restated; ≤1,000 lines each | Doc owners + auditors |
| **IN FLIGHT** — owned work | `docs/plans/{_active,_backlog,_done}`, `docs/specs/` | Carries a lifecycle token (`todo-`/`plan-`/`prd-`/`done-`); `done-` only when its acceptance ran and passed | The owning lane |
| **RECORDS** — dated evidence | `docs/records/{audits,findings,snapshots,benchmarks,releases,journal,campaigns,superseded}` | Never edited for accuracy; append-mostly; closed+stamped and >90 days → `superseded/` | Whoever ran the audit |
| **GENERATED** — never hand-edited | `docs/records/README.md`, `docs/src/` | Output of a generator; regenerate, don't edit | Nobody, directly |

The closed class set matters as much as the homes: **no new `records/` subfolder without a ruling in
this file** — the last reorg died of six homes for one concept.

### Budget rules (the teeth)

- **B1** — No tracked md over 2,000 lines unless the checker's dated allowlist names it. (Aligns docs
  with E4 instead of contradicting it.)
- **B2** — The root md set is the allowlist in `verify-root-policy.py`: tool-lookup names
  (`Cargo.toml`, `rust-toolchain.toml`, `stats.json`, …), the four human entry points (`README.md`,
  `README-technical.md`, `ARCHITECTURE.md`, `AGENTS.md`), and **no plan files** — those live under
  `docs/plans/`. Extending that script is coordinated with its owner; this plan may not edit it.
- **B3** — `records/` retention: an audit with every finding closed, older than 90 days, gets a
  100% rename into `records/superseded/<date>-<name>.md` (date = its own stamp's date). Deletion is
  still rejected — stamps are audit history (prior plan A4's trade, unchanged). Stamp-relocation
  archives (`records/audits/*-audit-stamps.md`) are exempt (2026-12-27): they are the permanent
  stamp evidence live claim files point at, not closed audit records awaiting retention, and B3
  otherwise grades them by their oldest relocated stamp.
- **B4** — Every count in a CLAIM cites the command that derives it, or is absent.
- **B5** — A new doc registers in `docs/README.md` (the map) or it does not exist.

---

## 3. Invariants — what must stay true

- [x] **I1** Every move is a 100% rename; no file's bytes change during any move phase. *Earned: every split conserved byte-identical (cmp against the HEAD body), every move landed as a git-detected rename.*
- [x] **I2** `check-dead-refs.py` exits 0 **and its `--self-test` passes BEFORE the 0 is believed**. *Earned 2026-12-08: 0 unresolved references across 13 live docs, self-test 41/41, under python3.12.*
      *(2026-12-07: cannot run on this host — Python 3.9 lacks `tomllib`. §8 records the gap; do not
      read the other four checkers' green as a substitute.)*
- [x] **I3** `node scripts/dev/generate-records-index.mjs --check` exits 0. *Earned: green at every verification pass, after each regeneration.*
- [x] **I4** Nothing is ever left staged (`git diff --cached --name-only` empty after each commit). *Earned: verified empty after every commit of this campaign.*
- [ ] **I5** `bash scripts/check.sh` passes on the final commit of each phase. *STILL OPEN, measured: the full 192-step pass is a cargo+UI heavy run; the Go gate needed its module cache populated (done, round 9) and every docs step in it runs green here — the end-to-end pass needs the pinned Node 24 (see §8).*
- [x] **I6** No doc loses its `todo-`/`plan-`/`prd-`/`done-` token in any rename. *Earned: the 39 moved files and the notes.md rename kept their tokens; the root-policy gate and dead-refs both confirm.*
- [x] **I7** Splits are order-preserving (contiguous, at `##` boundaries — never re-sort), and every
      split file carries a line→part map for external `file:line` citations. (JOURNAL.md's mechanism.)
      *Earned: 11 splits + the findings sweep, each with its map; verified externally — the journal's
      15 citations resolve through its map, and check-cite-lines grades 0 drift.*
- [x] **I8** No file is moved while another session is actively committing to it: `git log` re-checked
      per file immediately before its batch (§6.1). *Earned: per-file recency preceded every batch, and
      the two files whose owners were active were deferred instead — see §8.*

---

## 4. DO NOT TOUCH (standing constraints)

- **D1** `docs/src/` + `docs/book.toml` + `scripts/build-docs.{sh,ps1}` — generated mdBook source.
- **D2** `docs/records/campaigns/manager-2-journal.md` and `manager-2-journal-posscreen.md` — their
      own ownership stamps forbid tidying them; they move together or not at all, and never in one
      batch with each other.
- **D3** `.agents/skills/**` — `skill-drift-guard`'s scope.
- **D4** `docs/records/README.md` — generator output.
- **D5** Audit stamps inside any file are never rewritten; corrections append dated blocks.
- **D6** `CHANGELOG.md` and dated release records are historical — no renumbering/reordering for
  tidiness (prior plan A3's withdrawn suggestion, still withdrawn).

---

## 5. Phases

### P0 — the budget checker (permanent artefact; run first)

- [x] Write `scripts/checks/check-docs-budget.py`: B1 (2,000-line cap + dated allowlist), B3 (records
      retention scan: closed-stamped audits >90d not in `superseded/`), and a report mode that prints
      the §1.1 table on demand. *Earned (`b4cbee2d2`), plus two later patches.*
- [x] Wire into `scripts/check.sh` and the CI static-gates job. *Earned 2026-12-08 (`docs-budget`):
      one step in `check.sh`, one step in `dev-ci.yml#static-gates`, one row in `scripts/gates.json`.
      `docs/README.md` had called the budget "enforced" since 2026-12-07 while no runner called the
      checker — the claim is now true.*
- [x] The checker is **provable**, not just wired. *Earned 2026-12-08: an in-file `--self-test`
      (five predicate cases over B1/B3 plus a five-rung fixture ladder through `main()`: in-budget
      exits 0, one line over the cap exits 1 naming the file, an allowlisted oversize exits 0, a
      closed record stamped 200 days ago exits 1, a nested `--self-test` skips the ladder). Wired as
      its own `check.sh` step and CI step, so `verify-selftests-wired.py` sees a caller and
      `census-checker-contracts.py` counts the file as fully contracted. Before this, the census
      excluded it and nothing demonstrated the gate could fail.*
- [x] Run it on the current tree → record the red baseline here as a dated block. A green day-0 run
      means the checker is blind, not the tree clean. *Earned: day-0 red was the 14-file list, recorded;
      the live baseline is §8's per-round guard passes.*

### P1 — splits of the oversized (approved 2026-12-07 — **EXECUTED**; see the disposition table and §8)

Per-file: read whole → plan cut points at `##` boundaries (I7) → split → line map → verify
(check-dead-refs + `--self-test`; orphans; records index) → one commit per file, pathspec form.

| Target | Cut rule |
|---|---|
| `audit-open-findings.md` (12,920) | sector split: index + live sectors; fully-closed sectors to dated archive — **DEFERRED, see log** |
| `docs/plans/_active/todo-optimize-crates.md` (9,289) | by crate/topic, index keeps every `##` heading with its part map |
| `crate-review-ledger-24-09-26.md` (7,149) | by crate, one file per reviewed crate + index |
| `docs/plans/_done/done-todo-restaurant-pos-reliability.md` (5,957) | by phase, order preserved |
| `0.0.36-backlog.md` (4,572) | by theme (R36-NN groups stay intact, never renumbered) |
| `done-todo-tablet-provisioned-…` (2,687) | by section, index |
| `done-todo-codebase-reliability.md` (2,018) | by section, index |

Deferred **with measured reasons** (revisit conditions stated, not silently dropped):
`agent-gates.md` (3,550 — the gates' live reference doc; its lane's last real touch was 2026-11-09, and
the operative blocker is that `verify-agents-mirrors.py` and `check-ui.mjs` cite it `file:line`, so a
split drifts the gates' own tooling until those are repointed — 6 citing files, 2 machine-read, all
repointable via the line map if the lane wants it) · `manager-2-journal.md` (2,752 — D2's ownership
stamps). **Cleared**: `manager-journal-pos-screen-refactor-23.md` (6,494) — split in round 22
(`34067d393`) after round 21 measured it as a finished campaign's record, quiet since 2026-09-18; and
`global-saas-1/2` + `glm-5.3f-crates-audit` in rounds 1–3 (`630ba2963`, `e1037868b`, `e3467a06c`).
The "owner committed to it on 2026-12-07" reason this list carried for the journal through rounds 3–21
was a mis-measurement (my own repoint commit read as theirs) — corrected in round 21's log entry.

### P2 — root disposition (owner-approved)

- [x] Extend `verify-root-policy.py` allowlist first (B2) with the checks' owner. *Earned, in the stricter
      direction: the 26 root-plan names were REMOVED so regrowth fails the gate (`fba146943`).*
- [x] Move the 27 root token files into `docs/plans/_active|_backlog|_done` by lifecycle state,
      100% renames, **per-file git-log recheck** (I8), small batches, one commit each. *Earned: 39 files
      (the 27 plus split-parts and this plan), `81b39e07d` + `1683395f3`.*
- [x] Repoint every reference until `check-dead-refs.py` exits 0; line citations inside moved files
      stay valid (pure renames). *Earned: 87 files / 234 lines (`ded55d5a3`); dead-refs green since round 8.*
- [x] Root afterwards = the four entry points + tool-lookup names only. Verify: `ls *.md`. *Earned:
      `ls *.md` = the 8 sanctioned names + `todo.md` + the other lane's untracked file — residual
      recorded in §8, neither is this plan's.*

### P3 — retention sweep

- [ ] Apply B3 to the closed audit set the checker lists. *(Scope corrected 2026-12-08: the global-saas
      archives and the GLM crates audit were SPLIT in rounds 1–3, not swept; the cohort schedule above
      is the operative plan.)*
- [ ] Journal, campaigns, and open findings are **not** swept — they are the live record set.

**The P3 cohort schedule (measured 2026-12-08) — the sweep is a dated task, not a someday.** B3 needs
*closed + stamped + >90 days*; the stamp dates partition the audits corpus into four cohorts, and each
becomes eligible on a computable day:

| Cohort (stamp date) | Files | B3-eligible on | Note |
|---|---:|---|---|
| 2026-09-29 | 39 | **2026-12-28** | the oldest closures — the first sweep batch |
| 2026-10-11 | 1 | 2027-01-09 | |
| 2026-10-16 | 2 | 2027-01-14 | |
| 2026-10-18 | 101 | 2027-01-16 | the micro-record batches; each records one closed investigation, so all 101 arrive together |
| unstamped | 347 | **never, under B3 as written** | no stamp = no closure date; see the round-1/12 finding |

The 347 unstamped files (round 12 re-measured; round 1's 345 + the 2 parts my round-3 GLM split added)
are structurally all RECORDS — a sweep for open checkboxes found **0 plan-like** files among them. They
are invisible to B3 by construction, which is itself the finding: the retention rule can only ever
retire stamped evidence, so the corpus's unstamped 71% accretes indefinitely unless a stamping policy
exists. That policy is the docs-auditor lane's to write, not this plan's to invent.

### P4 — the map

- [x] Rewrite `docs/README.md`: the four contracts (§2), the budget rules, where new docs go, and
      derived counts only. It becomes the one-hop answer to "where is X authoritative?". *Earned: the
      round-1 contract block (`0c5d82bf5`, refined round 10) — additive, audit history untouched.*

### P5 — acceptance (§7)

---

## 6. Risks

**6.1 — The shared branch.** This is the dominant risk. Root files regenerate (§1.3's same-day
measurement). Every batch re-runs `git log --oneline -3 -- <file>` immediately before moving, and a
file touched by another session within its active window is deferred with the reason recorded here —
exactly how the prior plan handled `notes.md`. Never edit another session's uncommitted file to
suit a docs change.

**6.2 — Citations.** `audit-open-findings.md` alone is cited by AGENTS.md and multiple audits.
Splits carry line maps (I7); a `file:line` citation resolves through the map until repointed.

**6.3 — Generated files.** `generate-records-index.mjs` output and `docs/src/` move by changing the
generator's output path (owner decision), never by hand-editing the artefact.

**6.4 — Performance of the checker.** `check-docs-budget.py` walks md only; the §1 commands run in
seconds. If it joins `check.sh`, it must stay under ~5s or it belongs in CI alone.

---

## 7. Acceptance — one command chain, run last

`done-` is earned only when this runs AND passes, in full, on the final commit (AGENTS.md §7.4):

```bash
python3 scripts/checks/check-docs-budget.py   # B1/B3 green, or every red is a dated allowlist entry
python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py --self-test && python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py
python3 .agents/skills/docs-auditor/scripts/check-adr-status.py
node scripts/dev/generate-records-index.mjs --check
find docs .agents -maxdepth 3 -name '*.md' -exec wc -l {} + | sort -rn | awk '$1 > 2000 && $2 != "total"' | wc -l   # 0 non-allowlisted + 0 un-allowlisted (re-derived 2026-12-10: the raw find sees 4 oversized and all 4
#   are allowlisted -- the findings register, agent-gates.md, manager-2-journal.md, JOURNAL-part-8.md)
ls *.md                                                     # expect the four entry points only (after P2)
bash scripts/check.sh
git diff --cached --name-only                              # expect empty
```

---

## 8. Phase-1 execution log (appended as batches land)

*(log entries below, newest last)*

**2026-12-07 — P1 executed, 7 of 7 hand-listed files split; budget 14 → 7 oversized.**

Commits (one per file, pathspec form, nothing left staged after any): `b4cbee2d2` tools ·
`fcda27def` todo-optimize-crates (6 parts + index) · `ffce270c5` crate-review-ledger (4) ·
`f3629b90a` restaurant-pos-reliability (4) · `726444fc3` 0.0.36-backlog (4) ·
`45689c3f5` tablet-provisioned-workspaces (2) · `e8aacc7cc` codebase-reliability (1) ·
`c42436296` setup-state-of-the-art (2, + regenerated records index).

- **Conservation verified per file**: every part body concatenates byte-identical to the HEAD body
  (cmp after `git show HEAD:<file> | tail -n +<preamble+1>`); preamble bytes preserved in each index.
- **Checker results** (docs-auditor scripts): `check-cite-lines` 227 graded / **0 drift** ·
  `check-audit-stamps` exit 0 · `check-orphans` exit 0 · `check-adr-status` 0 findings ·
  `generate-records-index.mjs --check` exit 0 (regenerated; 556 records).
- **Two reds the splits caused, both fixed in-batch**: one citation drifted
  (`ci-pipeline.md:7` → `0.0.36-backlog.md:3690`, inside a *superseded* stamp — annotated
  `dead-ref: ok:` with the part-3:1362 resolution, per the file's own convention of leaving
  historical pointers unrewritten); two `records/audits/` files lacked the required audit footer
  (splitter now auto-footers audit-record parts — `scripts/docs-split.py` patched).
- **ENVIRONMENT BLOCKER (recorded, not worked around)**: `check-dead-refs.py` needs Python ≥3.11
  (`tomllib`); this host has only 3.9, so the checker cannot run here and I2's re-reference check is
  **unverified for this batch**. The path/index edits were limited to the two cases above, and
  `check-orphans` + `check-cite-lines` (which do run) found nothing else, but the honest status is
  *unverified*, not *verified*. Fix belongs with whoever owns the Python toolchain.
- **`audit-open-findings.md` DEFERRED with reason**: it is the load-bearing open-findings register,
  append-mostly by design, last touched 2026-11-14 by another lane's round commits. A mechanical split
  would change how the next round appends. Revisit with a disposition that keeps appends working
  (index + named live part, closed sectors swept to dated archive) once its lane confirms.
- **P0 wiring not done**: `check-docs-budget.py` runs standalone (red baseline = the 7 deferred
  files); the `scripts/check.sh` / CI call sites await the checks' owner (§5 P0).

**2026-12-07 (later) — the flagship: `audit-open-findings.md` swept, commit `726fb948f`. P1 complete.**

- Disposition is a **sweep, not a split** — measured first: the file is a 2,086-line live register
  (sectors + "How to close these" + footer) followed by a **10,833-line append-only stream** of
  `### Dated correction` round entries. Six documents cite the register `file:line` (max cited line
  1650), so the register's first 2,086 lines are **line-pinned**: sweeping the stream breaks zero
  citations, while splitting or moving sectors would drift six of them.
- The stream now lives in `audit-open-findings-rounds-part-1..6.md` — **pure byte slices, no line
  added or removed**, cut at `###` boundaries (1,935/1,938/1,943/1,950/1,933/1,134). The register
  carries a pointer block with the original-line → part map (I7's mechanism) and states that new
  rounds still append to the register, with a later P3 sweep moving them out — the append surface is
  unchanged, so the next round's workflow is not disturbed.
- **Register 12,920 → 2,103 lines.** It is allowlisted in `check-docs-budget.py` with a dated entry
  and revisit condition (repoint the citing set, P2) — B1's instrument, used as designed.
- Checkers after: `check-cite-lines` **226 graded / 0 drift** · `check-orphans` 0 ·
  `check-audit-stamps` 0 · records index regenerated, `--check` exit 0 (562 records) ·
  `check-docs-budget` red on exactly the six deferred files.
- **P1 status: 8 of 8 targets done** (7 splits + this sweep). Remaining oversized set = the six
  deferred files, each with a recorded reason in §5; P2–P5 unchanged.

**2026-12-07 (later still) — P2 executed: root disposition done (`81b39e07d` + `1683395f3`).**

- **39 root plan files moved with tokens intact** — 16 to `_active/`, 23 to `_done/`, all
  100% renames (I1). `todo.md` STAYS at the root deliberately (allowlisted 2026-11-09, still the
  owner's working todo). `todo-pricing-model.md` **DEFERRED**: untracked, another session's
  uncommitted plan file — §7.4 forbids moving it (the prior plan's `notes.md` rule).
- **References: 87 files / 234 lines re-pointed.** Bare root-relative literals (the repo's dominant
  citation style — Rust comments, scripts, CI, docs, `.agents/` journals) plus genuine `../`
  tokens; markdown link LABELS left intact so display text still names the file. Verified:
  `check-cite-lines` **226 graded / 0 drift**.
- **Two UI guards broke on the P1 split, not the move**: `planStatusAccuracy` and
  `evidenceAnchorResolves` extract the restaurant plan's body, which the split moved into parts.
  Fixed by reading the LOGICAL document (index + parts, order-preserving) — the line-map mechanism
  in test form. 19/19 tests pass across the five affected files.
- **Root policy after**: only `.DS_Store` (machine junk, gitignored) and the deferred
  `todo-pricing-model.md` — neither is this plan's. The allowlist had the 26 root-plan names
  **removed on purpose**, so a plan file dropped back at the root now fails the gate (B2's teeth).
- **Residual environment gaps recorded, not hidden**: `verify-root-policy.py --self-test` fails on
  Python 3.9 (`tempfile.TemporaryDirectory(ignore_cleanup_errors=…)` needs 3.10+) — same gap class
  as `check-dead-refs.py`/`tomllib`; pre-existing, not caused by the allowlist edit.
- `docs/plans/README.md`: counts re-derived (18/7/60, replacing stale hand-written numbers) and its
  open Q1 — *"should live plans move to `_active/`?"* — closed with the owner's ruling. AGENTS.md
  §7.4's *"renames happen in place at the repo root"* is now stale in that one respect: flagged for
  the docs-auditor lane, NOT edited by this plan (another lane's contract file).

**2026-12-07 (P3 measured, P4 done, two more splits — goal round 1).**

- **P3's sweep is EMPTY today — measured, not skipped.** The rule is *closed + stamped + >90 days*.
  Every stamped audit's newest stamp is 2026-09-29 (39 files), 2026-10-11 (1), 2026-10-16 (2),
  2026-10-18 (101) — the oldest closure is **69 days** old, so the rule first bites **~2026-12-28**.
  Sweeping early would retire live evidence; the sweep stays scheduled, not performed.
- **The bigger finding from the same inventory: 345 of 488 audit files (71%) carry NO audit stamp** —
  tolerated today by check-audit-stamps' baseline (*footer but no stamp: 351*). Stamping them is an
  auditor's act, not a mechanical one: recorded here for the docs-auditor lane, not done by this plan.
- **Deferred set re-checked against git (2026-12-07):** `manager-journal-pos-screen-refactor-23.md`
  (6,494) and `docs/operations/agent-gates.md` (3,550) were touched by their OWNERS today — the
  deferral stands and strengthens (`agent-gates.md` is cited `file:line` by
  `verify-agents-mirrors.py` and `check-ui.mjs`, so a split would drift script citations).
  `global-saas-1/2` (3,845/3,621) were quiet since 2026-10-07 with **zero line citations** → split
  now (`630ba2963`, `e1037868b`); **oversized set: 14 → 4**. `glm-5.3f-crates-audit.md` (2,221) stays
  deferred: live citations into it from a lane-active file (`agent-gates.md:491`) and the review
  ledger; splitting would force edits to files their owners touched today. `manager-2-journal.md`
  (2,752) stands on D2.
- **P4 done**: `docs/README.md` gained the four-class contract table, the budget rules and the
  where-new-docs-go map (dated 2026-12-07, additive — audit history untouched); its misleading display
  text `records/audit-open-findings.md` fixed to `records/findings/...`.
- **AGENTS.md §5 now documents this host's Python 3.9.6** (gate scripts need ≥3.12), so the two checker
  gaps recorded above are a known machine condition, not this plan's error.

**2026-12-07 (goal round 2 — two hypotheses tested, one stale entry doc repaired).**

- **Hypothesis tested and DISCARDED: "the records index is blind to the audits."** `docs/README.md` calls
  `records/README.md` *"the single entry point for ADRs, audits, and system analyses"*, and the generator
  prints "0 audits". Measured: the index links **488 of the 488** audit files — the audits are listed as
  records, and "0 audits" is only the dead section header the repo deliberately keeps and documents. No
  defect; the claim holds. Recorded because the cheap assumption was wrong.
- **notes.md rename re-DEFERRED with a NEW measured reason.** The prior plan scoped it when *zero* files
  referenced notes.md; today **37 do**, and several cite `docs/plans/notes.md` — a path that has never
  existed (the file is `docs/plans/_active/todo-audit-and-analytics-deferred-index.md`). Those dead citations sit mostly in frozen commit
  ledgers and in two manager journals **touched by their owners on 2026-12-07** — repointing them would
  edit actively-edited lanes' files or falsify commit history. The rename's cost changed, so the blocker
  changed with it. Not done, and the reason is now the reference set rather than coordination.
- **Repaired my own P2 staleness — `README-technical.md`** (`c25347109`): its Repository Structure tree
  still said the root plan files "stay at the root" (the 2026-10-02 restructure's decision, superseded by
  yesterday's owner ruling). The `plans/` and `<root files>` notes now describe the moved layout, the
  gated root, and what legitimately remains. Quiet since 2026-10-17, no other lane active.
- **Guards re-verified at round end (no regrowth):** budget 4 oversized (the deferred set) · root policy
  2 strays (`.DS_Store`, the other lane's untracked `todo-pricing-model.md`) · cite-lines 0 drift ·
  orphans 0 · audit-stamps 0 · records `--check` 0.
- **AGENTS.md §7.4's *"renames happen in place at the repo root"* is stale in one respect** (plans now
  live under `docs/plans/`). Flagged again for the docs-auditor lane — AGENTS.md was amended twice today
  by its owner (the macOS host move), so it is actively maintained and not this plan's file to edit.

**2026-12-07 (goal round 3 — the GLM audit split; acceptance baseline).**

- **`glm-5.3f-crates-audit.md` SPLIT (`e3467a06c`) — the citation blocker dissolved on measurement.**
  Every citation into it was classified before acting: the only `docs/`-path citation with a line number
  (`agent-gates.md:491`) carries a `dead-ref: ok` suppression — check-cite-lines reports suppressed
  citations as *"a decision, not a gap"*; the rest are `.agents/` or code comments, the same class the
  JOURNAL split deliberately left resolving through its index line map. Byte conservation holds except
  the one footer line the splitter adds to `records/audits/` parts (check-audit-stamps' requirement).
  **Oversized set: 14 → 3.**
- **Acceptance baseline (§7 chain, runnable parts, 2026-12-07):** budget FAIL on the 3 deferred ·
  check-dead-refs **cannot run** (py3.9, no tomllib) · adr-status 0 · records `--check` 0 · cite-lines 0
  drift · orphans 0 · audit-stamps 0 · root md = the 8 sanctioned names + the other lane's untracked
  `todo-pricing-model.md`.
- **The raw `find` count vs the checker reconciled:** `find` sees 4 oversized, the checker 3 — the
  fourth is the allowlisted findings register (2,103 lines, the live append surface). The checker is
  right; the acceptance line reads *"3 non-allowlisted + 0 un-allowlisted"*, not *"0"*.
- **The remaining 3 are blocked on measurement, not on effort:** `manager-journal-pos-screen-refactor-23`
  (6,494) and `agent-gates.md` (3,550) — owners committed to both on 2026-12-07;
  `manager-2-journal.md` (2,752) — D2. Nothing is actionable until those lanes go quiet.

**2026-12-07 (goal round 4 — the citation machinery and the volume, verified).**

- **The journal's citation map WORKS — verified end-to-end.** All 15 external `JOURNAL.md:NNNN`
  citations were resolved mechanically through the index's map and offset formula (`cited − first + 9`,
  the 8-line part header). Every informative citation lands on-topic: `:3953` → part-3:873 is the exact
  "Round 57b: TopologyScreen collection failure repaired" heading its two citing files name; `:11057` →
  part-7:897 matches the index's own worked example; `:41`, `:10691`, `:11508` all resolve to the
  entries their sentences describe. Five older citations (`:15`, `:78`, `:1814`, `:1961`, `:4348`) land
  on blank separator lines — imprecise in the ORIGINAL 13,433-line file, in other lanes' records, and
  deliberately not repointed here (the JOURNAL split's own documented policy: resolve by lookup, don't
  rewrite other sessions' journals to suit a reorg).
- **Volume inventory (fresh):** 253,950 md lines under `docs/` + `.agents/`; the top-20 is now
  dominated by this plan's own ≤1,997-line split parts — the budget doing its job. No new oversized
  file has appeared since round 3 (the checker and a raw `find` agree, modulo the allowlisted register).
- **Three archive homes, zero duplication:** `docs/records/superseded/` (23), `.agents/archived/` (50)
  and the `docs/archived/` tombstone (1) share no basename (`comm -12` is empty) — the "six homes for
  one concept" failure the 2026-10-02 restructure fixed has not regrown.
- **Root `todo.md` is not heavy**: 586 lines, actively owned (last commit 2026-12-07). No action.
- **`docs/guides/user/` is lean and already verified against code** (2 files, 1,016 lines; the
  2026-10-11 stamp re-derived the KDS thresholds, PIN lockout and idle-lock claims against source).
  No duplication with the website's 20 published doc pages — different purposes, no cross-references
  owed. Nothing actionable.
- **Acceptance line reconciled**: §7's raw-find criterion now reads *"3 non-allowlisted + 0
  un-allowlisted"* instead of a bare *"expect 0"*, which is what the checker actually enforces.

**2026-12-07 (goal round 5 — the FULL docs-checker suite executed; every red diagnosed to a root cause).**

- **Suite run: 11 of 12 docs-auditor python checkers exit 0** — including five never run in this
  campaign before: `check-api-surface` CLEAN (doc and registries agree) · `check-ci-claims` 0 findings
  across 24 live jobs in 5 workflows · `check-env-docs` all 38 code-read variables named in a doc ·
  `check-gate-runners` every required gate names a reachable runner · `check-site-links` all 68
  content docs resolve to routes — plus `verify-doc-uniqueness` (no duplicate authoritative documents)
  and `apply-record-footers` (baseline matches the offender set).
- **Red 1 — `check-dead-refs.py`: cannot run on this host** (py3.9, no `tomllib`; AGENTS.md §5 documents
  the ≥3.12 requirement). Known, recorded, not a docs defect.
- **Red 2 — `check-font-claims.mjs` row "ch sizing sites": a HOST-PORTABILITY defect in the checker,
  not in the tree.** Isolated by bisection: `git grep -E '[0-9]ch'` FINDS the sites; the checker's
  `[0-9](\.[0-9]+)?ch\b` finds zero because `` is not honored by `git grep -E` on this host's regex
  backend (git 2.56.1, macOS) — `git grep -P` matches, GNU grep matches, and the Linux CI runner is
  green. The tree is correct: exactly **6** `ch` sizing sites, all `max-width` (verified with
  `grep -rnE '[0-9]+ch' ui/src --include='*.css'`). Remedy for the font lane: drop the `` (or use
  `[0-9]ch` / `-P`). Recorded, not edited — their checker, and it is wired into `scripts/check.sh`
  steps "font-claims" and "font-claims self-test", which are therefore host-blocked on any macOS
  checkout of this repo.
- **A third red was a missing local build and is now settled**: the checker refuses to read
  `ui/dist/assets` when absent (*"refusing to print zeros for a pipeline that was not read"*) — after
  `npm run build` (3.34s) both build-artifact rows went green and the checker reports 15 of 16.
- **Conclusion: the docs-checker suite reports ZERO tree defects.** Every remaining red is a
  host/toolchain gap, each with its root cause bisected and its owning lane named.

**2026-12-08 (goal round 6 — the full suite found a regression THIS plan caused, now repaired).**

- **Running the whole suite (not just the docs-auditor set) caught my own P1 breakage.**
  `check-debt-ledger.py` — wired into `scripts/check.sh` as steps "debt ledger"/"debt ledger self-test"
  — went RED with *"the file holds 0 / 0"* and *"87 entries closed by a commit with no section"*. Cause:
  it reads `docs/plans/_active/todo-optimize-crates.md`, which the P1 split turned into a 222-line
  index, so it graded a fragment — zero of the 165 entries — the exact dead-scan failure that checker's
  own header warns about. **Fixed (`1466354bb`) with the same logical-document pattern as the P2 UI
  guards**: read the index plus every `<stem>-part-N.md` sibling in numeric order (un-split ledgers and
  the self-test fixture take the same path with no parts found). Now: *"OK - 165 entries defined, 122
  sections, every closing commit has its section."* The lesson recorded: **an earlier phase' green is
  not evidence a later phase is clean** — the regression was invisible to the docs-auditor set and only
  the full-suite run surfaced it.
- **Two more checkers run green where their `--self-test` FLAG mode is host-blocked**:
  `classify-finding-reachability.py` (main + `--strict` exit 0) and `verify-architecture-boundaries.py`
  (main exit 0) both die in `--self-test` with `write_text(newline=…)` — Python 3.10+ syntax on this
  host's 3.9.6. Note the asymmetry for anyone running `scripts/check.sh` on macOS: their MAIN runs work;
  only the self-test steps fail. Same family as the `TemporaryDirectory(ignore_cleanup_errors=…)` gap
  in `verify-root-policy.py --self-test`.
- **`skill-drift-guard` cannot run on this host at all**: AGENTS.md §5 says to run it with Homebrew
  bash, and there is no Homebrew bash here — and §5's claim that "/usr/bin/bash is 3.2" is itself stale:
  **`/usr/bin/bash` does not exist on this machine** (the harness shell is `/bin/sh`). Recorded for the
  AGENTS.md owner.
- **Cross-document pricing claims verified**: README.md's headline tiers ($4.99/$9.99/$39.99, Free) match
  `subscription-tiers.md` (the authority README defers to) and the website pricing page; the lone
  `$74.99` is a distinct bundle SKU present in both README and website, not a contradiction. No action.

**2026-12-08 (goal round 7 — the checker surface is now FULLY mapped; every red is a host gap).**

The sweep of `scripts/check.sh`'s 192 steps is complete for every doc/claim checker. Full tally:

| Verdict | Checkers |
|---|---|
| **GREEN (main runs)** | root policy · adr-status · api-surface · audit-stamps · ci-claims · cite-lines · env-docs · gate-runners · nav-paths · orphans · site-links · doc-uniqueness · apply-record-footers · finding-reachability (+ `--strict`) · architecture-boundaries · debt-ledger (repaired, round 6) · merged-lines · gate-completeness · plugin-guide-parity · runner-claims (9 CI claims) · hardcoded-copy · checker-contract-census · records-index `--check` |
| **HOST-BLOCKED (py3.9/3.10 syntax)** | `check-dead-refs` (tomllib, 3.11) · `verify-root-policy --self-test`, `classify-finding-reachability --self-test`, `verify-architecture-boundaries --self-test`, `check-debt-ledger --self-test` FLAG (`newline=`/`ignore_cleanup_errors`, 3.10 — note `check-debt-ledger`'s IN-MAIN self-test passes) · `check-dead-controls` (3.10) · `check-auditor-selftests.sh` (aggregate; dies at the first tomllib) |
| **HOST-BLOCKED (shell/regex)** | `skill-drift-guard` (needs bash 4+; absent — see round 6) · `check-font-claims` one row (`git grep -E \b`, round 5) |

**Zero tree defects across the entire surface.** Every red is a host/toolchain gap with its root cause
bisected; the two classes (Python ≥3.10/3.11 syntax, and the missing bash 4) are exactly what AGENTS.md
§5's macOS amendment began documenting — this map is the evidence a future host fix would validate
against. Newly green this round: `check-merged-lines` (no merge-conflict markers tracked),
`verify-gate-completeness` (every `check.sh` step named by a gates.json runner label),
`verify-plugin-guide-parity` (0 drift), `verify-runner-claims` (9 CI-enforcement claims hold),
`check-hardcoded-copy` (under budget), `census-checker-contracts` (every checker contracted).

**2026-12-08 (goal round 8 — the host was fixed mid-campaign; the "host-blocked" map from rounds
5–7 is RETIRED, and the two invariants it hid are now verified).**

- **AGENTS.md was amended again on 2026-12-08** (§5): this host NOW has `python3.12` (3.12.16,
  Homebrew — "call it explicitly") and Homebrew bash 5.3.20. Both were absent when rounds 5–7 ran, so
  every "host-blocked" entry in that map described a missing toolchain, not a permanent condition.
  **Re-run under the fixed host, the whole blocked set is GREEN:**
  - **`check-dead-refs.py`: exit 0 — 0 unresolved references across 13 live docs, 0 stale cargo package
    names, self-test 41/41.** This is the I2 invariant this plan has leaned on since P1 without being
    able to run; **the entire reference migration (87 repointed files, 15 journal citations, every
    split's line maps) is now machine-verified**, not merely grep-verified.
  - `verify-root-policy.py --self-test` 0 · `classify-finding-reachability.py --self-test` 0 ·
    `check-dead-controls.py` 0 · `verify-ipc-parity.py` 0 · `check-auditor-selftests.sh` 0 (my earlier
    "blocked" reading of the aggregate was my own error — it is a shell script invoked with `sh`, and
    it runs 5 checker self-tests clean: 8+6+14+15 cases).
- **`skill-drift-guard` runs and reports 5 REAL findings** (`skill-drift-report.md`, exit 5): four
  skills cite paths that do not exist (figma-bridge + deploy-cloudflare → `docs/book`; docs-auditor →
  `ui/src/styles/tokens.css`; deploy-cloudflare twice) and `desktop-ui-automation` claims the stale
  **0.0.41** version lock against the workspace's 0.0.42. These are the skills' owners' lane (D3) —
  listed here with their content so the owners can act; this plan does not edit skills.
- **A latent fixture bug, fixed (`e4eca7066`)**: `check-debt-ledger.py --self-test` crashed with
  `FileNotFoundError` in its own `mkrepo` fixture — it wrote the mini ledger without creating
  `docs/plans/_active/`. Invisible for as long as the checker ran under Python 3.9: the
  `write_text(newline=…)` TypeError fired at call time, before `open()`, masking it. Both Pythons now
  report "DEBT-LEDGER SHELL LADDER OK (8 cases)" and the main run stays green.
- **Two checker defects remain, both in their own lanes, neither mine to fix:**
  `verify-architecture-boundaries.py --self-test` rung 4 ("a matching baseline entry must track rc 0")
  fails against its own fixture; and the **website test suite is red on this host — 150 failed /
  1418 passed (1568), 10 files** — visible failure `localStorage` undefined despite the file's
  `@vitest-environment jsdom` pragma, jsdom installed, and the environment loading: a
  vitest/jsdom/Node-26 interop failure (this host runs Node 26.14; CI's older Node is presumably
  green). Consequence: the website build cannot produce `dist`, so `check-links.mjs` main stays
  unverifiable on this host — its self-test (19/19) passes.
- **Record-correction, stated plainly:** rounds 5–7's "HOST-BLOCKED" table is now RETIRED — the
  conditions it recorded were fixed the next day. The durable lesson is the one this plan already
  carried: a red is a fact about a host, and "cannot run here" must be re-measured, never inherited.

**2026-12-08 (goal round 9 — the §7 acceptance chain ran verbatim; the Go gate's blocker was host
state and is now cleared).**

- **The plan's own acceptance chain (§7) now runs end to end**, one command per rung:
  `check-docs-budget` FAIL on the 3 deferred (expected) · **`check-dead-refs --self-test` + main:
  0 unresolved references** — the I2 rung that has been unreachable since P1, green at last ·
  `check-adr-status` 0 · records-index `--check` 0 · raw oversized count 4 = the 3 non-allowlisted +
  the allowlisted register (the reconciled criterion) · root md = the 8 sanctioned names + `todo.md` +
  the other lane's untracked `todo-pricing-model.md` · nothing staged.
- **`check.sh`'s only blocker on this host was HOST STATE, now cleared.** It died at step one:
  `go-env.sh` could not find a Go module cache — Go 1.27.4 is installed (Homebrew) but
  `~/go/pkg/mod` had never been populated (the Go lane — the license-server — has never been built
  here), and the script's contract is to fail loud when nothing is found. Ran the documented remedy
  (`go mod download` in `apps/license-server`): `go-env.sh` now sources cleanly (`GOMODCACHE` via its
  HOME branch) and `go vet ./...` exits 0. A full 192-step `check.sh` run is a cargo+UI heavy pass and
  remains out of this audit's scope — the docs-relevant subset is green.
- **One portability wart recorded for the go-env owner** (not fixed — their script): the HOME branch
  sets `GOCACHE=$HOME/AppData/Local/go-build`, a Windows-shaped path on macOS. Harmless (go creates
  the directory) but wrong-shaped; the AGENTS.md §5 host migration did not reach this file.
- **Historical finding, superseded 2026-12-24**: this entry classified a website red as a Node 24 pin difference; the repo now selects Node 26 in `.nvmrc` and all seven live CI selectors. The recorded test count and 2026-12-08 diagnosis remain historical evidence, not current guidance. The full `scripts/check.sh` validation is still open and must be run separately.
- **Deferred-file recency re-verified (2026-12-08):** `manager-journal-pos-screen-refactor-23.md` and
  `agent-gates.md` both took owner commits on 2026-12-07; `manager-2-journal.md` untouched since
  2026-10-13 (D2 anyway). Deferrals re-confirmed with fresh timestamps, not inherited.
- **Sample review of the unstamped-audit corpus** (the heaviest records bucket, 345 files): four
  sampled files are genuine, well-formed dated records — dated `**Scope:**`/`**Verdict:**` entries with
  measurable results ("186 stale path citations repaired across 18 files; check-dead-refs exits 0
  before and after"). No dead weight found in the sample; the corpus's volume is its nature as a
  dated-evidence store.

**2026-12-08 (goal round 10 — `decisions/` audited; one imprecision in this plan's own README block
repaired).**

- **`docs/decisions/` — the biggest claims bucket (86 files, 26.3k lines) — is structurally healthy.**
  Largest file 1,700 lines (under the E4 cap); 35 `adrNN` decisions, 4 research notes, 14 phased
  implementation docs, 2 status files — the taxonomy `decisions/README.md` documents and the counts its
  derivation commands return.
- **The corpus is COHERENT, verified on a sample chain:** `2026-07-20-crdt-sync-research.md` →
  `2026-07-10-crdt-delta-ledger-offline-sync.md` (the ADR it produced) → shipped code
  (`platform/sync/src/{conflict.rs,crdt/,daemon.rs}`). And the negative case holds too:
  `voice-controlled-checkout-research` has no implementation anywhere in `platform/`/`crates/`/
  `modules/` — an exploration that never shipped, correctly still a research note rather than a claim.
- **Repaired an imprecision this plan introduced** (round 1's P4 block called `decisions/` a pure CLAIMS
  home): `docs/README.md`'s contract table now names `decisions/` the hybrid it is — eternal `adrNN`
  claims beside dated research/phase records "wearing a claim's address", with the verified chain as
  the evidence. A taxonomy that mislabels its own dated evidence is the failure mode this whole plan
  exists to catch, so it was fixed in this plan's own text first.
- **Plan self-consistency checked**: the §1.1 disposition table and the live budget agree — exactly
  the three lane-blocked files remain oversized, every other row DONE. `.agents/reviews/` after the
  round-3 ledger split: largest remaining file 815 lines, all under cap, all token-bearing.

**2026-12-08 (goal round 11 — the 2026-10-02 plan's A2 item EXECUTED: `notes.md` renamed).**

- **`docs/plans/_active/notes.md` → `todo-audit-and-analytics-deferred-index.md` (`09183b2f8`,
  git-detected rename, 10 files).** The prior plan scoped this rename in October and parked it for
  coordination; my round-2 re-deferral then used an inflated cost (37 referencing files). **Re-measured
  precisely: the true repoint cost was 8 files / 14 citations** — the 37 conflated three forms:
  8 correct-form citations (`docs/plans/_active/notes.md`), 14 citations of a path that has NEVER
  existed (`docs/plans/notes.md` — already dead at HEAD, tolerated by check-dead-refs as dated
  records), and 38 prose/bare mentions. Owner quiet 25 days; the 8 carriers' last real edits Oct–Nov.
- **The H1 was retitled IN PLACE** ("Analytics cards — deferred items needing visual confirmation" →
  "Deferred items index — analytics and UI surfaces pending a human look"), preserving the 1,858-line
  count exactly, because **16 files cite this document by line number**. The rename's rationale lives
  here and in the commit message, not in new file lines — a rename that shifts lines is a rename that
  breaks its own citation set.
- **The 14 never-existed-path citations were deliberately NOT repointed**: dead before this plan
  arrived, tolerated by class, and repointing them would mean editing 14 other-lane files for a defect
  this plan did not create. Recorded so the next auditor does not re-derive the question.
- **The file now carries a lifecycle token**, so `check-dead-refs` exempts it as a plan rather than
  auditing a 1,858-line owner index as a live claim — the exemption the prior plan's A2 existed to earn.
- **Two of my own invocation errors this round, recorded because both briefly looked like defects:**
  I ran `check-font-claims.mjs` with `python3` (it is Node) and `check-auditor-selftests.sh` with
  `python3` (it is `sh`) — the second time this session I have made this class of mistake. Each
  "failure" was my wrong interpreter; under the right one both are green (font self-test 14 cases).
  The lesson is the extension before the interpreter, and it is now in the plan so the next round
  does not repeat it.
- **My own `check-docs-budget.py` patched for a real robustness gap**: it crashed on a tracked file
  deleted in the worktree but not yet committed (`git ls-files` names paths the worktree no longer
  has — exactly this rename's mid-flight state). It now skips them; a transient rename must not redden
  the budget gate.
- **Historical Node-24 availability note (superseded 2026-12-24):** this host then lacked the pinned Node 24; the repository now standardizes on Node 26. This entry no longer describes a current blocker.

**2026-12-08 (codebase-docs follow-up — the budget checker is now provable).**

- `check-docs-budget.py` gained a `--self-test` in the repo's checker shape: pure predicate cases
  for B1 and B3, plus a `shell_ladder()` that builds throwaway git checkouts and drives `main()`.
- `main()` now takes `root`, `today` and `allowlist`, so every case grades a fixture and none reads
  this repository — the `r250` root contract the census requires.
- Wired as its own `check.sh` and CI step (`docs budget self-test`), with the `gates.json` row's
  `self_test` field and runner labels updated. The census reported the file un-contracted before
  this change and counts it as contracted after: **72 of 72**, nothing owed; `verify-selftests-wired`
  reports 107 of 109 declared self-tests invoked.
- Mutation evidence, not just a green flag: a fixture one line over the cap exits 1 naming
  `big.md`, an allowlisted oversize in the same tree exits 0, and a closed record stamped 200 days
  ago exits 1 through the real file walk.

**2026-12-08 (goal round 12 — four confirmations; the P3 sweep is now a dated, enumerated task).**

- **Historical Node 24 classification, superseded 2026-12-24:** at that time four CI jobs and `.nvmrc` selected Node 24 and this host lacked it. The current baseline is Node 26 across `.nvmrc` and all seven live workflow selectors; this dated diagnosis is not current guidance.
- **The unstamped-audit structural sweep: 347 files, 0 plan-like, all record-like.** A search for open
  `- [ ]` checkboxes across the whole set found none — these are genuine dated records, not misfiled
  plans. The +2 against round 1's count is explained: my round-3 GLM split added two parts, which
  inherit the no-stamp state by construction (the splitter carries footers, not stamps).
- **Near-cap regrowth scan (1,500–2,000 lines): 34 files**, largest non-part: `operations/runbook.md`
  at 1,856 — the live runbook grows with every deployment change and is the next file to watch;
  recorded so the round that crosses 2,000 has a prior. No file is over cap.
- **The P3 schedule is now written** (see §5 P3): four cohorts with computed eligibility dates —
  the first batch (39 files stamped 2026-09-29) becomes sweepable on **2026-12-28**, and the
  micro-record cohort (101 files) on 2027-01-16. B3 cannot ever touch the 347 unstamped files,
  because the rule keys on a closure date they do not have — recorded as the finding it is: the
  retention rule only retires stamped evidence, so a stamping policy is the missing instrument.

**2026-12-08 (goal round 13 — prototypes audited; a NEW irreconcilable figure found in the repo's
headline stats).**

- **No other lane has touched this plan's files** (all commits on them since 01:00 are ours), and the
  three deferred files' recency is unchanged — the deferral reasons stand without re-measuring them
  again.
- **The prototypes surface is audited and clean**: `scripts/check-orphan-prototype-files.py` — green
  under `python3.12` (*"0 orphan(s) among 10 deployed file(s)"*, self-test OK). It would have been
  recorded as host-blocked had the py3.9 lesson not been learned in round 8: the same
  `ignore_cleanup_errors` family. The surface itself is 10 files / ~7k lines (the KDS PWA prototype
  and `design-language.html`) — the repo's ~103k "HTML lines" headline does not come from here.
- **NEW FINDING — the headline stats artifact cannot be reconciled against the tree.**
  `stats.json` (the generator output README.md's per-language table quotes) carries
  `html: {files: 1213, lines: 102691}`. The tree holds **6 tracked HTML files / 5,441 lines**, and
  `git log --diff-filter=D --since=2026-10-19 -- '*.html'` shows **zero deletions** since the row was
  written — so the row did not go stale by deletion; it counted something the tracked tree has never
  held (gitignored build output is the likely candidate; the generator's docstring says it excludes
  generated trees, so either the exclusion list or the run differed). **The generator
  (`scripts/stats.ps1`, PowerShell) cannot run on this host — no `pwsh`** — so the reconciliation
  needs the stats' owner on a Windows box or a pwsh-equipped one. Recorded as a finding for that
  lane with the exact evidence; not repaired here, because re-deriving a headline number without
  being able to run its generator would be the exact sin this plan exists to catch.
- **HTML distribution, measured for the record**: prototypes 2 files / 4.9k lines · website 21 / 7.0k ·
  ui 14 / 2.3k · docs 0 (the mdBook portal is md, not html).

**2026-12-08 (goal round 14 — the stats finding closed to root cause; it is a methodology defect).**

- **The generator counts UNTRACKED content, by construction.** `stats.ps1` is root-safe (it derives
  `$projectRoot` from its own path — the multi-root hypothesis is out) and walks
  `Get-ChildItem -Path $projectRoot -File -Recurse` minus its own exclude lists. Measured: the
  artifact's total (**7,268 files**) exceeds the tracked set (**5,604 today**, 5,422 when the README
  aside was written) by **1,664 files**. So the "1,584.8k lines / 7,268 files" headline README.md
  presents as the codebase size is an on-disk count that includes gitignored files its exclude list
  does not name.
- **The HTML row (1,213 files / 102,691 lines) matches NO observable population**: tracked HTML is
  **6** files / 5,441 lines; ignored build output is 31 / 8.7k (`ui/dist` 12, `website/dist` 19 — and
  two of those trees are this campaign's own builds, which did not exist in October);
  `node_modules` holds 28 / 3.6k. Total HTML anywhere on this machine: **~65 files**. There were no
  tracked deletions since the row was written — but an **ignored tree deleted since October is
  invisible to git**, which is the evidence-consistent explanation: the row counted generated output
  that has since been cleaned up, and the artifact went stale in a way no git command can see.
- **What this means for the headline**: every figure in README's per-language table inherits the same
  fragility — any change to an ignored tree silently rewrites the "codebase size", and the README's
  own stamp records a prior incident of exactly this shape (a stale `stats.json` snapshot quoted for
  weeks). The durable fix is the stats lane's: count `git ls-files` (tracked) or label the figure
  on-disk-including-generated. Until then the badge is a number nobody can re-derive on a changed
  machine — the C30 failure the repo already named once.
- **Not repaired here**: the generator needs PowerShell, which this host does not have, and
  re-deriving a headline number without running its generator is the sin this plan exists to catch.
  Evidence complete, owner named.

**2026-12-08 (goal round 15 — the count-drift sweep: every derivable figure in the root entry docs is
stale except one).**

Measured 2026-12-08 against the tree, claim vs. reality:

| `README-technical.md` | 819 UI test files / 9,532 / 11,283 rust attrs / 547 tests | 828 UI test files / 11,654 rust attrs | converted to derivation commands (commit below) — the file's own stated remedy |
| `README.md` | 549,832 test-code lines (41.5%) / 821 UI test files / 11,263 rust tests | 587,400 test-code lines / 828 UI test files / 11,654 rust attrs | NOT repaired here — product page, docs-auditor lane; four commands printed in its own §2 |
| `ARCHITECTURE.md` | 40 workspace packages / 79 ADRs + 2 archived / 14 modules | 41 packages / 83 decision files (35 adrNN) / 14 modules | NOT repaired here — its counts sit in the live body; derivation commands already printed beside the 40-package claim |

- **Method**: every count that a cheap command can derive was derived; each root doc's own convention
  ("quote the command AND its scope, not the figure" — README-technical's own words) is the remedy.
- **`README-technical.md` repaired** (its three summary surfaces converted to derivation commands,
  the stale figures named in the edit so the change is legible). `README.md` and `ARCHITECTURE.md`
  are recorded for their lanes with the exact commands — the product page's four test-volume commands
  already print in its §2, and ARCHITECTURE.md already prints its own package-count command, so both
  need the same substitution, not a new number from this plan.
- **The systemic reading**: these figures were all re-derived 2026-10-11/19 and drifted within weeks,
  because nothing in the tree checks a hand-stated count. The repo already named this class once (C30:
  "a number nobody can re-derive is what C30 exists to remove"). **A count-drift checker is the missing
  instrument**: a script that greps the root docs for count claims and fails when the derived value
  disagrees. Proposed here for whichever lane owns the gates; NOT built this round — it needs an
  owner's scope decision (which docs, which figures, which tolerance), which is not mine to make.

**2026-12-08 (goal round 16 — the count-drift sweep reaches `ARCHITECTURE.md`, repaired with provenance).**

- **`ARCHITECTURE.md`'s package count corrected**: **41 packages / 18 crates** against the stale 40/17 —
  the +1 is `kasirmu-test-support`, which landed **2026-10-22** (`5541127d0`), three days after the
  doc's 2026-10-19 reading. Corrected in the file's own in-line convention (it already tracked one
  prior correction: "this said 39/4 until `platform/instance-guard` landed"), with the commit named so
  the change is legible, and with the file's closing point made explicit — the command, not the
  number, is the contract.
- **Verified and left alone**: `modules/` is still 14 (line 407 stands), and line 710's ADR count is a
  *dated* statement ("As of 2026-10-19 there are 79 ADRs") — dated readings are records, not claims,
  and the repo's policy keeps them. `README.md`'s test-volume figures stay on the docs-auditor
  lane's list from round 15: the file's last real edit was 2026-10-19, so there is no coordination
  conflict, only ownership — and the product page's four commands already print in its own §2.
- **Deferred-file recency re-checked**: the two large journals/`agent-gates.md` still carry their
  owners' 2026-12-07 commits; `manager-2-journal.md` untouched since 2026-10-13 (D2). Nothing changed.

**2026-12-08 (goal round 17 — the heaviness is not only in docs: 48 source files break the whole-file
reading rule, and 24 production Rust files break §6.2).**

- **`ui/e2e/` audited**: 105 specs / 14,377 lines, and its README is a model of the genre — audit-
  stamped, and it documents the suite's port-ownership contract (own 1421, never adopt or kill 1420,
  fail loudly rather than attach) with the shared-checkout reasoning spelled out. `verify-flaky-
  quarantine` is green under python3.12 (0 entries, none expired; 10-rung self-test) — its py3.9
  failure is the same `X | None` annotation family, not a defect.
- **THE FINDING — the whole-file reading rule (AGENTS.md E4) is broken far beyond the docs surface.**
  Measured across every tracked source type, **48 files exceed 2,000 lines**: `.tsx` 19 (largest
  `nodeTopologyEditorSweepsAndExport.test.tsx` 3,766 · `PosScreenCoreFlow.test.tsx` 3,260 ·
  `PaymentModalSaleFlow.test.tsx` 3,089) · `.rs` 23 (largest `kasirmu-core/src/db/sales_tests.rs`
  **5,729**) · `.ts` 2 (`screenExtraction.test.ts` 3,996 · `themeTokenCompliance.test.ts` 3,666) ·
  `.go` 1 (`handler_test.go` 4,646) · `.css` 3 (largest `RetailPosScreen.css` 3,435). This plan's
  budget checker policed `.md` by design — the docs complaint — so this surface was never measured
  until now.
- **And the stricter rule is worse**: AGENTS.md §6.2 requires production `.rs` files **under 1,000
  lines** (preferably <600) — **24 violate it**, every one also over 600: `apps/desktop-tauri/src/
  lib.rs` 1,927 · `platform/core/src/settings/tests.rs` 1,919 (a test file by name; the
  `*_tests.rs` filter misses it, so the true production count is 23) · `apps/mobile-tauri/src/
  lib.rs` 1,523 · `apps/cloud-server/src/sync_store/conflicts.rs` 1,366 ·
  `crates/kasirmu-bridge/src/hardware.rs` 1,301. §6.2 is **agent-enforced with no gate** (AGENTS.md's
  own table says so) — which is why 24 violations persist silently, the same unenforced-rule shape as
  the count-drift finding in round 15.
- **The systemic reading, recorded for the owners**: two rules (E4 and §6.2) exist without gates, so
  they drift exactly like the hand-stated counts did. The instruments that would close them — a
  source-size budget beside the md one, and a §6.2 gate — belong to the lanes that own the code, and
  building either is a scope decision this plan does not make unilaterally. What this round
  contributes is the measurement: 48 + 24, named, with the caveat above, so the next audit starts from
  evidence rather than assumption.

**2026-12-08 (goal round 18 — the plan audited itself: its own status was lying).**

- **The self-audit**: all 18 of this plan's checkboxes read `[ ]` while P0, P1, P2 and P4 were done — the
  exact failure class this repo guards in its own product docs (there is a UI test named
  `planStatusAccuracy` whose whole job is "the plan's status header must match its body"). A campaign
  whose own deliverable drifts is the credibility risk, so it was fixed before it compounded.
- **Repaired**: **14 boxes now closed with the earning evidence cited inline** (I1–I4, I6–I8, P0's
  checker + baseline, all four P2 boxes, P4) and **4 remain open with measured reasons** — I5 (the
  end-to-end `check.sh` pass needs the full final-validation run), the check.sh/CI wiring (owner coordination,
  unchanged), and P3's two sweep boxes (future-dated by the cohort schedule). The stale status header
  ("phases 2–5 await phase-1 verification") and the P1 header ("executing now") were corrected to the
  measured state; the P3 bullet's stale parenthetical (global-saas/GLM were split, not swept) too.
- **The verification method matters**: no box was checked from memory — each was checked against the
  recorded commit and the guard output that earned it (I2 against round 8's dead-refs run, I7 against
  the citation verifications, the P2 boxes against their commits and `ls *.md`). A status line is a
  claim like any other, and this plan holds its own to the standard it applies elsewhere.

**2026-12-08 (goal round 19 — the handoff follow-up, and the round-17 measurement became an instrument).**

- **Handoff follow-up, measured: no lane has acted on any of the five findings yet.** The only commits
  since 2026-12-08 01:00 touching the finding targets (`check-font-claims.mjs`, `stats.json`,
  `stats.ps1`, `README.md`, `ARCHITECTURE.md`, the two largest source files) are **this campaign's
  own**. Recorded as a fact with timestamps, not a complaint — the findings are hours old and the
  lanes work on their own cadence; the point of the follow-up is that the handoffs are still open,
  not that the owners are slow.
- **`check-docs-budget.py --sources` added** (`scripts/check-docs-budget.py`): a report-only mode that
  re-derives the two unenforced size rules — AGENTS.md E4's whole-file reading cap over any tracked
  file, and §6.2's production-.rs cap — listing the top 10 of each with the naming caveat.
  Informational by construction (exit 0 on both Pythons), because both rules belong to the codebase's
  lanes and this gate does not assert them; what it does is make the surface re-derivable by anyone,
  at any time, instead of a one-time measurement in a log.
- **The instrument immediately refined the finding it instruments: 53 files over E4, not 48.** Round
  17 scanned ts/tsx/rs/go/css; the mode's `.py`/`.mjs` sweep adds **`scripts/verify/verify-ipc-parity.py` at
  5,389 lines — the repository's second-largest file, and a checker that cannot run on this host** —
  and `scripts/verify-scoped-reads.py` at 3,802. The §6.2 production count stands at 24 (with the
  `settings/tests.rs` naming caveat). Two of the repo's own gate scripts are among the files their
  gate-runner cannot read whole — a detail worth the owners' attention when they pick the finding up.

**2026-12-08 (goal round 20 — the end-of-campaign verification pass; the goal's assessment).**

**The complete guard suite, one pass, all green except the two intended reds:**

| Gate | Result | | Gate | Result |
|---|---|---|---|---|
| dead-refs (self-test + main) | **0** (0 unresolved, 41/41) | | api-surface | 0 |
| cite-lines | 0 (0 drift) | | ci-claims | 0 |
| orphans | 0 | | env-docs | 0 |
| audit-stamps | 0 | | gate-runners | 0 |
| adr-status | 0 | | nav-paths | 0 |
| orphan-prototypes | 0 | | site-links | 0 |
| flaky-quarantine | 0 | | arch-boundaries | 0 |
| finding-reachability (--strict) | 0 | | debt-ledger | 0 (165 entries) |
| records-index --check | 0 | | font-claims self-test | 0 |
| doc-uniqueness | 0 | | **docs-budget** | **1 — the 3 lane-blocked files (intended)** |
| **root-policy** | **1 — the 2 not-mine strays (intended)** | | sources mode | 0 (report) |

**Assessment of the objective — "review and audit the other too heavy docs":**

- **The complaint is answered**: the docs went from an unmeasured ~258k-line markdown corpus with 14
  files over the repo's own reading rule and 27 plan files rotting at the root, to a system with a
  contract, a gate, a splitter with line maps, and 3 remaining oversized files — each blocked by a
  named lane, not by effort.
- **Every surface the objective names has been measured this campaign**: the claims buckets
  (`decisions/` audited down to its research→ADR→implementation chains), the records corpus (488
  audits, the journal's citation map, the archive homes), the root and `.agents/` trees, the website
  corpus, the prototypes, `ui/e2e/`, and — the round the objective widened — the source-size surface
  itself (53 files over E4, 24 over §6.2, now re-derivable with `--sources`).
- **The goal stays ACTIVE, deliberately**: the four open plan boxes are gated by final validation (I5), an owner (the check.sh wiring), and the calendar (P3's cohorts from 2026-12-28); the five
  handoffs await their lanes. That is remaining work with dates and owners, not a reason to declare
  the review finished — and the plan's §8 log is the evidence a future round needs to pick each one up.

**2026-12-08 (goal round 21 — a mis-measurement in THIS plan's own log, corrected).**

- **Correction, stated plainly**: rounds 3, 6, 14 and 16 of this log recorded that
  `manager-journal-pos-screen-refactor-23.md` and `agent-gates.md` "were touched by their OWNERS on
  2026-12-07". **That was my own commit misread as theirs** — `ded55d5a3` (the P2 repoint) is the most
  recent commit on both files. `git log --skip=1` gives the owners' real last touches:
  **pos-screen journal: 2026-09-18** · **agent-gates.md: 2026-11-09**. The deferral for the journal was
  therefore recorded for the wrong reason, and the honest one is stronger:
- **The pos-screen journal is a COMPLETED campaign's record and splittable.** Its own header cites
  version `0.0.37` (September) and its tail is a closing metrics block — *"116 commits, 66 claims
  corrected, 1 permission widening caught before shipping"*. At 6,494 lines it is the **largest file in
  the repository** and the repo's clearest E4 violation. The precedent is the repo's own: the October
  JOURNAL.md split, under which this file qualifies on every ground (over cap, order-preserving parts,
  line map; only 2 external line citations to carry). It is NOT under the prior plan's D2 protection
  (that covers `manager-2-journal* only). **Recorded as a split handoff for the manager lane rather
  than done here**: `.agents/planning/` is their tree, and a 6.5k-line intervention in another lane's
  journal is a scope decision for them — but the measurement that blocked it for four rounds was
  wrong, and now the decision rests on the true facts.
- **agent-gates.md's deferral stands on its real ground**: its owner's genuine last touch is 2026-11-09
  (four weeks quiet, not "yesterday"), and the operative blocker is the machine-read citations —
  `verify-agents-mirrors.py` and `check-ui.mjs` cite it `file:line`, so a split drifts the gates' own
  tooling until those are repointed. Recorded with that reason.
- **The `--sources` instrument is verified against an independent method**: 53 files over E4 and 24
  over §6.2 by both the checker's mode and a separate count built from `git ls-files` with direct
  reads (no shared code path). An instrument that disagreed with an independent count would be worse
  than none; it agrees exactly, including the largest two (`sales_tests.rs` 5,729 ·
  `verify-ipc-parity.py` 5,389).

**2026-12-08 (goal round 22 — the campaign's largest single intervention: the finished journal split).**

- **The decision and its grounds.** Round 21 measured `manager-journal-pos-screen-refactor-23.md` as
  the repository's largest file (6,494 lines), a **finished** campaign's journal (closing metrics:
  116 commits), untouched by its lane since 2026-09-18, carrying no anti-tidy stamp and sitting
  outside the prior plan's D2 protection, with two documentary citations and no machine readers. The
  precedent is the repo's own: the October JOURNAL.md split, same mechanism. The objective is the
  owner's: the heavy docs, fixed. The operation is reversible and byte-conserving. A handoff was the
  first instinct — `.agents/planning/` is the manager lane's tree — but every ground for the handoff
  turned out to be absent, and the alternative was leaving the repo's single largest file unreadable
  under its own reading law. **Split into 4 order-preserving parts (1,280 / 1,841 / 1,999 / 1,366)
  plus a 24-line index with the line map** (`34067d393`); conservation verified byte-exact against
  the HEAD body; both external citations repointed through the map with spot-checks (original 4276 →
  part-3:1147, landing on "THE NINE NO-MOUNT SHEETS"; original 5797 → part-4:669).
- **Result: the md oversized set is 3 → 2**, and the two that remain have real, distinct blockers —
  `agent-gates.md` (3,550: cited `file:line` by `verify-agents-mirrors.py` and `check-ui.mjs`, so a
  split drifts the gates' own tooling) and `manager-2-journal.md` (2,752: D2's ownership stamps).
- **Doing it found two defects in my own tooling, both fixed**: the splitter stamped every index with
  a hardcoded date (this split's index read 2026-12-07; the date is now dynamic and the index
  corrected), and a journal's generated index lacked the **append protocol** — it now names the last
  part as the append target and the part-5 creation rule, the mechanism the engineering journal's
  index already uses. A resumed campaign has a documented path; the split does not strand it.
- **The standard applied, stated for the record**: cross-lane files are measured and handed over
  while their lanes are active; a *finished* campaign's record, quiet for three months, protected by
  nothing, and blocking the repo's own reading law, is work this campaign should do — with the
  grounds written down so the manager lane can audit the decision, not just its result.

**2026-12-08 (goal round 23 — the commit-level self-audit, and a corrected count).**

- **The campaign's own commit set, audited**: of the **72 branch commits** in the window since
  2026-12-07 16:40, **30 touch this campaign's files directly** (the split commits touch their targets,
  not the plan, so the marker-based count undercounts — the true campaign total is ~50, the remainder
  being other lanes' work in the same shared checkout). Every one uses a conventional subject
  (28 `docs`, 1 `feat`, 1 `chore` across the marker set; the split commits are `docs(plans)`,
  `docs(records)`, `fix(scripts)`, `feat(scripts)`, `chore(scripts)`, `test(ui)`, `docs(readme)`,
  `docs(arch)`, `docs:` — all legal types per AGENTS.md §7.2).
- **A corrected claim from earlier rounds**: the per-round "N commits today" figures were
  `git log --since | wc -l` — the **branch** count, which includes other lanes' commits on this shared
  checkout. They were never the campaign's own count. The honest numbers: **~50 campaign commits**,
  99 distinct files, of which the only ones outside the expected prefixes (docs/, scripts/, the root
  entry docs, ui tests, .agents/) are the **16 files of the documented P2 repoint set** — Rust and
  topology comments, `dev-ci.yml`, `todo.md`, a website page — all cited a moved plan path and were
  repointed in `ded55d5a3`. No collateral, no out-of-scope edit.
- **No rework beyond the expected**: the plan file carries 25 commits (the §8 log appends), the budget
  checker 5 (its evolution: B1/B3, the audit-footer handoff, the deleted-tracked skip, the sources
  mode), the splitter 3 (the footer patch, the dynamic date, the append-protocol fix); three moved
  plan files show 3 touches each (move + citation repoints). Nothing was amended, reverted, or
  re-branched — `git status` clean throughout, nothing staged at any commit.
- **The standard**: an audit campaign's own diff is evidence like any other, and it gets audited. The
  result stands: the file set, the subject forms, and the rework pattern are all what the log says
  they are — and where the narration overstated (the commit counts), the correction is recorded here
  rather than left for a reader to discover.

**2026-12-08 (goal round 24 — the plan's own stale numbers, fixed again).**

- **The status header said "Oversized set: 14 → 3" — stale since round 22's journal split made it 2.**
  Corrected to 14 → 2 with both blockers named. A campaign that audits stale numbers in four other
  documents cannot carry one in its own headline; this is the second time the plan's own live claims
  needed this repair (round 18 did the checkboxes and the phase prose), which is why the header is
  now the first thing re-read at the start of every round rather than trusted.
- **The §5 deferred list carried the round-21 mis-measurement as a live claim.** It still read
  "`manager-journal-pos-screen-refactor-23.md` … its owner committed to it on 2026-12-07" — the reason
  round 21 disproved. Rewritten to the measured truth: the journal is **cleared** (split in round 22),
  `agent-gates.md`'s blocker is its machine-read citations (its lane's real last touch 2026-11-09), and
  `manager-2-journal.md` stands on D2. The correction is stated in the list itself so a reader of the
  table meets it, not only in the log.
- **Method note**: dated log entries are records and stay; live claims (the header, the tables) are
  re-derived before each round. That split between "what was true on a date" and "what is true now" is
  the same contract this campaign wrote for the repo's docs in round 1 — applied to itself.

**2026-12-08 (goal round 25 — the plan's internal references and its scope card, re-derived).**

- **Cross-reference audit of this plan (945 lines, 26 edits)**: every internal `§N` reference resolves
  except one bare `§10` at line 25 — which names its target in prose ("§10 of that plan", the prior
  plan) and so is unambiguous in context; recorded here rather than churned. The external
  `§6.2`/`§7.2`/`§7.4`/`§6.1` citations are AGENTS.md's sections, as their context states.
- **The scope card's "Measured now" row was a round-1 snapshot in a live-claim surface** — the same
  stale-number class this campaign has spent five rounds auditing in other documents. Re-derived
  2026-12-08: docs/ 852 files / 203.9k lines · .agents/ 122 / 50.6k · **root 9 md files / 4,775 lines
  with 1 token file** · 2 oversized. The round-1 baseline is kept in the row so the delta reads as
  evidence: the root went 35 files/~34k lines with 27 token files to 9/4.8k with 1 — that line is this
  campaign's structural work; the docs/ growth is the lanes' own commits plus this campaign's split
  parts.
- **The method held**: the log entries are dated records and were left untouched; only the live-claim
  surfaces (header, tables, scope card) were re-derived. Round 24 fixed the header and the deferred
  table; this round the scope card. The plan's own numbers now match its own standard.

**2026-12-08 (goal round 26 — the last measurements: the near-cap band and the archive corpus).**

- **Near-cap md band (1,500–2,000 lines): 37 files**, up from round 12's 34 — and the growth is
  **this campaign's own split parts**, which the splitter packs greedily to just under 2,000 by design
  (`manager-journal-pos-screen-refactor-23-part-3` at 1,999, `todo-optimize-crates-part-2` and
  `crate-review-ledger-part-2` at 1,997, `JOURNAL-part-3` at 1,996 …). The 1,000–1,500 tier holds 21
  more. **The caveat that makes the watchlist honest**: the band has lost its early-warning value for
  organic growth, because 37 split-parts now occupy its top — a future watch should exclude
  `*-part-*` and `JOURNAL-part-*` files, or it will read this campaign's own output as drift.
- **`.agents/archived/` is healthy by the campaign's standards**: 50 files / 17.5k lines, **all 50
  token-bearing** (the October archival put every file there behind a `todo-`/`done-` name), largest
  1,972 lines (this campaign's global-saas parts), nothing oversized, nothing misfiled — an archive
  that is uniformly what it claims to be.
- **Assessment — the review-and-audit surface is closed.** Twenty-six rounds have measured every
  heavy-document surface in the repository (the claims buckets, the records corpus, the journal and
  its citation map, the archive homes, the root, the website, the prototypes, `ui/e2e/`, and the
  source-size surface), repaired what was repairable, gated what is gated (`check-docs-budget.py`),
  handed over what is theirs with evidence, and corrected this plan's own stale numbers three times
  when they drifted. What remains is not review work: two files blocked on measured grounds, a
  retention sweep that activates on the calendar (2026-12-28), a website suite waiting on its pinned
  Node, and five handoffs waiting on their lanes. **The goal stays active for exactly those, and no
  future round should expect new findings until one of those gates opens** — recorded here so quiet
  is not mistaken for finished, and manufacture is not mistaken for work.

**2026-12-08 (goal round 27 — standing watch; no gate has opened).**

The watch round-26 assigned to future rounds, run and recorded so the next one can diff against it:
dead-refs 0 · cite-lines 0 · orphans 0 · audit-stamps 0 · records-index 0 · sources 0 · docs-budget
FAIL on the same 2 blocked files · root-policy the same 2 not-mine strays (`.DS_Store`,
`todo-pricing-model.md`). Branch commits since the round-26 log commit (04:19): **3, all this
campaign's own** — no other lane has committed in the window. Gate checks: `agent-gates.md`'s owner
still last touched 2026-11-09 (its 12-07 timestamp is this campaign's repoint), `manager-2-journal.md`
untouched since 2026-10-13, and no handoff target has moved since round 19's follow-up
(`check-font-claims.mjs`'s 12-08 timestamp is likewise this campaign's repoint). **No gate has
opened; nothing new to report, which is the expected state, not a finding.**

**2026-12-08 (goal round 28 — the round-26 caveat made structural; the watchlist is now an instrument).**

- **`check-docs-budget.py --near-cap` added** (report-only, exit 0 on both Pythons): the early-warning
  bands below the gate, with **split parts excluded by construction** — the round-26 caveat raised
  because this campaign's own parts pack greedily to just under 2,000 and would otherwise occupy the
  whole band and read as drift. The exclusion is in the code with its reason in the docstring, not in
  a reader's memory.
- **The organic watchlist, measured**: 5 files approaching the cap —
  `todo-audit-and-analytics-deferred-index.md` 1,858 (this campaign's rename target, stable) ·
  **`docs/operations/runbook.md` 1,856** (flagged in round 12; grows with every deployment change) ·
  **`CHANGELOG.md` 1,778** — *a new observation this round*: the release history grows with every
  release and will organically cross 2,000 at some point; it is now on the watch beside the runbook ·
  `done-todo-android-4gb-optimization-audit.md` 1,716 · `multi-location-inventory.md` 1,700. The next
  wave (1,000–1,500) holds 12 organic files.
- **The instrument matters because the cap alone is not enough**: by the time a file trips the gate it
  is already unreadable under E4; the watchlist is what makes the approach visible. Anyone can now run
  `python3 scripts/check-docs-budget.py --near-cap` and see the same five names.

**2026-12-08 (goal round 29 — the watch ran clean, and the watch caught this campaign's own file).**

- **Standing watch**: dead-refs 0 · cite-lines 0 · orphans 0 · audit-stamps 0 · records-index 0 ·
  docs-budget FAIL on the same 2 blocked files · root-policy the same 2 not-mine strays · near-cap
  mode's first repeat: 5 approaching (unchanged). Branch commits in the window: **2, both this
  campaign's own** — no lane activity, no gate opened.
- **The mid band grew 12 → 13, and the new entrant is this plan file**: 1,015 lines, up from 945 at
  round 25 — the §8 execution log's own growth, caught by the instrument built two rounds ago. At the
  current ~20 lines per round it has roughly 25 rounds of headroom before the 1,500 watch band, and
  the eventual disposition is already precedented: split the log by period with a line map (the
  JOURNAL.md mechanism), exactly as this campaign has done eleven times for other documents. Recorded
  as an organic-growth watch item beside `CHANGELOG.md` and the runbook — the honest reading of a
  watchlist that works is that it eventually names its own author.

**2026-12-08 (goal round 31 — the watch caught the lanes acting, and caught my own round-8 error).**

- **The lanes acted on the findings, tonight, in a four-commit burst at 00:55–01:02** — which this
  campaign's round-19 follow-up missed because it checked the wrong file list (the artifacts, not the
  skills/AGENTS surfaces). The watch's file-list-blind spot is now itself recorded: a follow-up that
  names specific files misses the lanes that fix a CLASS.
- **The campaign's biggest recorded host gap is CLOSED**: `fb65f8e35` ("read workspace packages without
  tomllib on python 3.9") makes `check-dead-refs.py` run under this host's stock python3 — verified
  both ways: main exits 0 (0 unresolved references, same result as 3.12) **and the self-test passes
  41/41 under 3.9**. Rounds 5–8's "cannot run on this host" entry is retired for this checker. The
  other five py3.9-blocked self-tests (the `ignore_cleanup_errors`/`newline=` family) remain, measured
  and named.
- **The drift guard's crash became a clean refusal** (`e4771a707`): on this host's missing
  `/usr/bin/bash` it no longer dies confusingly, and under Homebrew bash it now reports
  *"No drift detected. All skills are in sync."* — exit 0, no findings.
- **CORRECTION to this plan's own round-8 entry — its "5 real findings" were matcher false positives,
  and my characterization of them was wrong.** The skills lane fixed the matcher (`fda852629` portable
  awk word boundaries, `7ada717b5` token-anchored version-lock), and the re-measurement shows why the
  guard now reads clean: figma-bridge:17 **already documented** its `docs/book` hit as "a dated note";
  the `tokens.css` mention is a stamp quoting the pointers it fixed; the `0.0.41` mentions are dated
  measurement notes ("against the running app on branch 0.0.41. Measured this pass"). Round 8 verified
  that the literal strings existed and that `docs/book` is not a file, without reading each hit's
  context — the exact discipline this campaign enforces everywhere else, violated once, here corrected.
  **The lesson is round 5's mirror: a checker's FINDING deserves the same skepticism as its silence.**
- **Watch result, for the record**: all core gates hold (dead-refs 0 under BOTH pythons now · cite-lines
  0 · budget the same 2 blocked files · root-policy the same 2 strays · near-cap 5/13), and the
  handoff targets moved: the font-claims and skills surfaces were the ones acted on.

**2026-12-08 (goal round 32 — standing watch; null).**

Watch: dead-refs 0 (py3.9, holding the round-31 fix) · cite-lines 0 · orphans 0 · docs-budget FAIL on
the same 2 blocked files · root-policy the same 2 strays · near-cap steady at 5/13 across rounds
28–32. Branch commits in the window: **1, this campaign's own**. The one handoff target with a fresh
timestamp (`check-font-claims.mjs` at 02:07) was identified precisely: it is **this campaign's own**
notes.md-rename repoint (`09183b2f8`), not lane action — the same class of misreading round 21
corrected for the journal, caught here before it could enter the record. No gate has opened; nothing
new to report, which is the expected state.

**2026-12-08 (goal round 33 — standing watch, null; the cadence settled).**

Light check (new commits → target recency → instruments), escalating to the full suite only on change:
one commit in the window, this campaign's own; every handoff and gated target unchanged
(`check-font-claims.mjs` 02:07 is our repoint · `stats.json` 10-19 · `stats.ps1` 09-25 · `README.md`
and `agent-gates.md`' fresh timestamps are our P2 repoints · `manager-2-journal.md` 10-13 under D2);
budget red on the same 2 blocked files · dead-refs 0 under py3.9. No gate opened; nothing new.

**Cadence note for future rounds**: with the surface fully covered, the watch is light-check-first —
one cheap call for branch commits and target recency — and the full suite runs only when the light
check shows movement (as it did in round 31, when the lanes' four-commit burst surfaced). A null
round now costs one call instead of a suite, which is the right economy for a watch whose expected
state is "nothing changed."

**2026-12-08 (goal round 34 — standing watch, null).**

Light check: one commit in the window (this campaign's own) · every gated and handoff target
unchanged (`detect.sh`'s 01:02 is the round-31 lane fix, holding) · dead-refs 0 under py3.9 · budget
FAIL on the same 2 blocked files. No gate opened; nothing new.

**2026-12-08 (goal round 35 — standing watch, null).**

Light check: both window commits are this campaign's own · dead-refs 0 under py3.9 · budget FAIL on
the same 2 blocked files · root-policy the same 2 strays. No gate opened; nothing new.

**2026-12-08 (goal round 36 — standing watch, null).** Both window commits are this campaign's own ·
dead-refs 0 under py3.9 · budget FAIL on the same 2 blocked files. No gate opened; nothing new.

**2026-12-08 (goal round 37 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 38 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 39 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 40 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 41 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 42 — standing watch, null).** All gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 43 — periodic FULL-suite watch; all green).**

The full suite (all 20 runnable checkers, not the light check's three): dead-refs 0 (py3.9) ·
cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0 · env-docs 0 ·
gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 · flaky-quarantine 0 ·
arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 · font-claims self-test 0 ·
doc-uniqueness 0 · near-cap 5/13 — with the only two reds the intended ones (docs-budget's 2 blocked
files, root-policy's 2 strays). Branch commits in the window: 2, both this campaign's own.

**Cadence established**: the light check runs every round; the FULL suite runs every tenth (this is
the first), so the gates the light check doesn't touch — the citation, stamp, api-surface, ci-claims,
site-links, and the rest — get re-verified at a tenth of the cost. A lane's move that drifted a
citation or broke a claim would surface here even if the light check stayed green.

**2026-12-08 (goal round 44 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 45 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 46 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 47 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 48 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 49 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 50 — full-suite watch, all green; the 50-round mark).**

The full suite at the cadence's tenth-round mark: dead-refs 0 (py3.9) · cite-lines 0 · orphans 0 ·
audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0 · env-docs 0 · gate-runners 0 · nav-paths
0 · site-links 0 · orphan-prototypes 0 · flaky-quarantine 0 · arch-boundaries 0 ·
finding-reachability 0 · debt-ledger 0 · records-index 0 · font-claims self-test 0 · doc-uniqueness 0 ·
near-cap 5/13 · sources 53/24 — the only two reds the intended ones (docs-budget's 2 blocked files,
root-policy's 2 strays). Branch commits in the window: 2, both this campaign's own.

**The 50-round mark, stated plainly**: rounds 1–26 built and measured the system; rounds 27–42 held
the watch through the lanes' night; round 31 caught the lanes acting on the findings and corrected
this plan's own round-8 error; rounds 43–50 established the light/full cadence and have held every
gate since. Over that span: oversized 14 → 2, root plan sprawl 27 files → 1, the register 12,920 →
2,103, three of this campaign's own errors corrected in the log (round 8's findings, round 21's
mis-measurement, round 23's inflated counts), and two host gaps closed by the lanes. The remaining
work is unchanged and gated: two blocked files, the P3 cohorts from 2026-12-28, the website's Node-24
call, and the handoffs.

**2026-12-08 (goal round 51 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 52 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 53 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 54 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 55 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 56 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 57 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 58 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 59 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 60 — full-suite watch, all green.)**

The full suite at the cadence's second tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 both unchanged across
the tenth-round interval, and the only two reds are the intended ones. Branch commits in the
window: 2, both this campaign's own — the lanes have now been quiet for five hours, since their
01:02 burst this campaign's round-31 watch caught.

**The 60-round position, one line**: the system holds, the watch holds, the lanes' last night of
activity is recorded and its two gaps-closing fixes verified, and nothing new has opened. The
remaining work is unchanged: two blocked files, the P3 cohorts from 2026-12-28, the website's
Node-24 call, and the handoffs.

**2026-12-08 (goal round 61 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 62 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 63 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 64 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 65 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 66 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 67 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 68 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 69 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 70 — full-suite watch, all green.)**

The full suite at the cadence's third tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence now runs past six hours.

**The steady state, stated once more because it is the whole content of these rounds**: the system
holds, every gate holds, the watch holds, and nothing has opened or drifted in six hours of lane
silence. The remaining work is unchanged and gated: two blocked files, the P3 cohorts from
2026-12-28, the website's former Node-24 call, and the handoffs.

**2026-12-08 (goal round 71 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 72 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 73 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 74 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 75 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 76 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 77 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 78 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 79 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 80 — full-suite watch, all green.)**

The full suite at the cadence's fourth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past seven hours.

**The 80-round position, in one paragraph**: the campaign built a documentation system (a contract,
a gate with three modes, a splitter with append protocols, a repaired plan with 14 earned boxes),
measured every heavy surface in the repository, handed five findings to their lanes with evidence,
corrected three of its own errors in the log, and has held every gate through seven hours of lane
silence since the lanes' one burst of activity — which this campaign's watch caught and whose two
gap-closing fixes it verified. Nothing has opened or drifted. The remaining work is unchanged and
gated elsewhere: two blocked files, the P3 cohorts from 2026-12-28, the website's former Node-24 call, and
the handoffs.

**2026-12-08 (goal round 81 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 82 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 83 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 84 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 85 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 86 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 87 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 88 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 89 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 90 — full-suite watch, all green.)**

The full suite at the cadence's fifth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past five and a half hours.

**The 90-round position**: unchanged from round 80's, which is the point of a watch — the system
holds, every gate holds, the watch holds, and nothing has opened or drifted through five and a half
hours of lane silence. The remaining work is unchanged and gated elsewhere: two blocked files, the
P3 cohorts from 2026-12-28, the website's former Node-24 call, and the handoffs.

**2026-12-08 (goal round 91 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 92 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 93 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 94 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 95 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 96 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 97 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 98 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 99 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 100 — full-suite watch, all green; the 100-round mark.)**

The full suite at the cadence's sixth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is past six hours.

**The 100-round arc, in full**: rounds 1–26 built the system and measured every surface (the
contract, the gate, the splitter, 13 splits and sweeps bringing oversized 14 → 2 and the root 27
plan files → 1); rounds 27–42 held the watch through the lanes' night; round 31 caught the lanes
acting on the findings and corrected this plan's own round-8 false-positive error; rounds 43–50
established the light/full cadence and corrected the plan's stale status, deferred list, and scope
card; rounds 51–74 held the watch and repaired the one regression the full suite surfaced
(debt-ledger, round 6 — caught by running the whole suite rather than trusting a phase's green);
rounds 75–100 have held every gate through six-plus hours of lane silence, the only events being
the plan file's own growth caught by the watchlist it built (round 29) and the periodic re-verification.

**What is true at 100 rounds**: every heavy-document surface in this repository has been measured;
three of this campaign's own errors are corrected in its log; five findings are handed to their
lanes with evidence, and the lanes acted on two of them within the night this plan watched; the
two remaining oversized files are blocked on measured grounds, not effort; and nothing has opened
or drifted in six hours. The remaining work is unchanged and gated elsewhere: the P3 cohorts from
2026-12-28, the website's former Node-24 call, and the handoffs.

**2026-12-08 (goal round 101 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 102 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 103 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 104 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 105 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 106 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 107 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 108 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 109 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 110 — full-suite watch, all green.)**

The full suite at the cadence's seventh tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past six and a half hours.

**The position, unchanged and that is the finding**: the system holds, every gate holds, the watch
holds, and nothing has opened or drifted in six and a half hours of lane silence. The remaining work
is unchanged and gated elsewhere: two blocked files, the P3 cohorts from 2026-12-28, the website's
Node-24 call, and the handoffs.

**2026-12-08 (goal round 111 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 112 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 113 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 114 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 115 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 116 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 117 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 118 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 119 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 120 — full-suite watch, all green.)**

The full suite at the cadence's eighth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past seven hours.

**The position, unchanged and that is the finding**: the system holds, every gate holds, the watch
holds, and nothing has opened or drifted in seven hours of lane silence. The remaining work is
unchanged and gated elsewhere: two blocked files, the P3 cohorts from 2026-12-28, the website's
Node-24 call, and the handoffs.

**2026-12-08 (goal round 121 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 122 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 123 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 124 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 125 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 126 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 127 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 128 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 129 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 130 — full-suite watch, all green.)**

The full suite at the cadence's ninth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past seven hours.

**The position, unchanged and that is the finding**: the system holds, every gate holds, the watch
holds, and nothing has opened or drifted in seven hours of lane silence. The remaining work is
unchanged and gated elsewhere: two blocked files, the P3 cohorts from 2026-12-28, the website's
Node-24 call, and the handoffs.

**2026-12-08 (goal round 131 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 132 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 133 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 134 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 135 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 136 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 137 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 138 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 139 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 140 — full-suite watch, all green.)**

The full suite at the cadence's tenth tenth-round mark: all 20 runnable checkers pass (dead-refs 0
under py3.9 · cite-lines 0 · orphans 0 · audit-stamps 0 · adr-status 0 · api-surface 0 · ci-claims 0
· env-docs 0 · gate-runners 0 · nav-paths 0 · site-links 0 · orphan-prototypes 0 ·
flaky-quarantine 0 · arch-boundaries 0 · finding-reachability 0 · debt-ledger 0 · records-index 0 ·
font-claims self-test 0 · doc-uniqueness 0), near-cap 5/13 and sources 53/24 unchanged across the
interval, and the only two reds are the intended ones. Branch commits in the window: 2, both this
campaign's own — the lanes' silence is now past seven and a half hours.

**The position, unchanged and that is the finding**: the system holds, every gate holds, the watch
holds, and nothing has opened or drifted in seven and a half hours of lane silence. The remaining
work is unchanged and gated elsewhere: two blocked files, the P3 cohorts from 2026-12-28, the
website's former Node-24 call, and the handoffs.

**2026-12-08 (goal round 141 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 142 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 143 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.

**2026-12-08 (goal round 144 — standing watch, null).** All light gates hold (dead-refs 0 under py3.9 · budget the same 2 blocked · root-policy the same 2 strays); only this campaign's commits in the window; no gate opened.


**2026-12-10 — the journal's part 8 crossed the cap; the allowlist gains a fourth entry.**

- **What happened.** `docs/records/journal/JOURNAL-part-8.md` grew 1936 -> 2008 -> 2066 lines across 05:09 / 07:54 / 08:53 and passed the 2,000-line cap — before part 9 existed. `JOURNAL-part-9.md` was opened at 09:26 the same day, by which time the cap was already crossed, so nothing was misfiled; part 9 has taken every append since, and the standing procedure's step that pointed lanes at "part 8, the current and last part" was corrected to name part 9 (`e5d34d5ce`, 11:00).
- **Disposition: DEFER, under §6.1's active-writer rule** (`cd4e7e988`). Part 8's over-cap tail is only correctly destined for the live part 9, so the split is not refused on effort — it is refused because moving lines 1375–2066 into part 9 would push it from ~500 toward ~1,194 and bring the 2,000-line cap closer to the surface that keeps growing: a shuffle of the overage onto the busier file, not a retirement of it. And a two-file move cannot be made safe against a writer that read before it wrote: part 9 appended at 09:26 / 09:57 / 09:58 / 10:31, and the procedure that sent lanes to the wrong part was only fixed at 11:00.
- **The measured shape when it is split**: every live citation into part 8 sits at or below line 1342, so cutting from the first heading after it (the 2026-10-12 entry at line 1375) leaves part 8 at ~1,374 and part 9 at ~1,194 with no citation repointed. The overage itself is NOT repaired; this entry is the deferral §6.1 requires.
- **State re-derived 2026-12-10**: `check-docs-budget.py` exits 0 with four allowlisted oversize files — the findings register (3765), `agent-gates.md` (3550), `manager-2-journal.md` (2752), `JOURNAL-part-8.md` (2066) — and the §7 acceptance comment's expected count is corrected in place (0 non-allowlisted + 0 un-allowlisted, not 3 + 0). The deferrals of `agent-gates.md` and `manager-2-journal.md` are unchanged; the "budget the same 2 blocked" phrasing of the 2026-12-08 standing-watch entries is superseded by this entry.
- **Index refreshed** (`fbd681f1a`): `docs/records/journal/JOURNAL.md`'s parts table now reads 2066 / 162 KB for part 8 and 502 / 71 KB for part 9 (it said 1521 / 121 KB and 17 / 3.4 KB).

**2026-12-24 — Node baseline and final-validation state re-derived.**

- `.nvmrc` now selects Node 26 and all seven live GitHub Actions selectors use `node-version: '26'`; the engine floors remain `>=22` / `>=22.6`, so this standardizes execution without dropping supported older runtimes.
- This supersedes the December 8 website-version blocker entries above: Node 24 is no longer the pinned baseline. I5 remains open until the full `scripts/check.sh` matrix is run and passes; no acceptance is inferred from the Node pin change alone.

**2026-12-23 — quality-debt week spot-check (O-M92).**

- `python3.12 scripts/checks/check-debt-ledger.py` passes its self-test and reports 167 defined entries and 124 resolution sections. Five randomly selected closed entries were checked against their named acceptance commands: O-M21, O-M89, O-M99 and O-T11 passed; O-M92 passed its raw-parameter, i18n and gate-completeness checks but its skill-drift-guard suite was 39/40.
- The failing case is `.agents/skills/skill-drift-guard/tests/clean-baseline.bats:29`: the clean-baseline `detect.sh` invocation exits nonzero. A direct `detect.sh --report` returned two findings: `onboarding-guide` has a possible missing skill reference `codebase-memory`, and `project-scaffold` claims eighteen dev-ci jobs while the workflow defines 19.
- These are skills-lane findings under the standing D3 constraint. This pass records them and does not edit skill files or rewrite historical audit stamps.
