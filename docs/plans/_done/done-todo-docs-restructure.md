# docs/plans/_done/done-todo-docs-restructure.md — split `docs/` into claims and records

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 3 minor) · Fresh full audit of the plan that MADE the docs/ records restructure, checked against what actually happened. The moves it claims all verify: `docs/audits/` is gone, its 14 files are under `records/audits/` (44 today), and `docs/archived/` is a real tombstone holding only README.md. Its own §8a acceptance was RE-RUN and recorded: steps 1, 2 and 4 pass unchanged, step 3's three h4 promotions held, step 5 passes but the record count has grown 102 -> 122, and step 6 still fails at step 01 on 33 root-policy findings that are all other sessions' scratch — the same verdict its §11 reached. REPAIRED/ADDED: (1) §6q's tombstone-class figures re-measured (58/33/17 -> 60/36/21) with the additions explained as this plan's own §1/A4 text plus later audit notes — verdict unchanged, still not a backlog; (2) the root-plan-doc count corrected in both places it is quoted (8 -> 9, `todo-restaurant-pos-reliability.md` landing 2026-10-12 after this file's last edit); (3) a dated §8a re-run table, and a note that `todo-restaurant-pos-reliability.md` is now flagged as a stray root file of exactly the class `ROOT_FILE_ALLOWLIST` lists by name — a one-line fix for its owner, since this plan may not edit a script. **The plan's own documentation work is complete; its acceptance gate cannot pass in this dirty tree, and those are different things.** NOT re-measured: the per-move verification sections' own dated readings. No footer — this corpus does not use one. -->

**Status (2026-10-02): the documentation work is DONE. Three items await an owner decision, and the
acceptance gate is blocked by files that are not documentation.**

| | |
|---|---|
| Phase A + B | **complete** — 115 files moved, **8 functional breaks** the move caused, all found and fixed |
| Checker defects found while auditing | **3**, a different class — `check-nav-paths.py` crashed on Windows console encoding; `check-ci-claims.py` dropped jobs whose `steps:` sat past an 80-line window, then reported a *correct* runbook as lying; `verify-plugin-guide-parity.py` read only one of two CLI docs and compared kebab-case against un-kebabed names |
| Acceptance §8 | **5 of 6 steps pass** |
| Acceptance step 6 | other lanes' root artifacts — **4 when written, 9 now**; 3 of the original 4 are deleted. See §8b: the set regenerates, so step 6 is *structurally blocked*, not pending. |
| `scripts/check.sh` | fails at step 01 on a changing set of other lanes' files; the gate is **correct** — it is reading a shared tree (§8a, §8b) |

**The three open items, all blocked with measured reasons — none is a documentation defect:**

1. **`docs/plans/_active/todo-audit-and-analytics-deferred-index.md` rename** — blocked by **coordination**. Another session has
   committed to this file and its directory **three times today** (`2c54d9774` touches it). The
   rename itself is cheap — zero files reference it by name. §4 A2.
2. **`records/campaigns/manager-2-journal.md` split** — blocked by **judgement**: ownership
   stamps, 6 external line-number citations, a 1,830-line `##` gap. §4 A1.
3. **`plans/_backlog/0.0.36-backlog.md` (4,560 lines)** — scoped with measurements, decision
   recorded **not** taken; extracting R36-20 leaves two files over cap. §9.

**Start here:** §0 scope card (corrected counts) · §8a acceptance run · §12 the branch-switch
incident, which stranded two commits on `0.0.40`. Findings from the move itself are in §6–§9.

**Token:** `todo-` — `done-` is earned only when §8's acceptance command is RUN **and PASSED**
(AGENTS.md §7.4). It was run; step 6 cannot pass until the four scratch files above are cleared by
their owner.

---

## 0. Scope card

| | |
|---|---|
| **Goal** | Make "can I act on this?" answerable from the file's path. |
| **Not the goal** | A prettier tree. Topic reorganisation is explicitly rejected — see §10. |
| **Files moved** | **115**, measured 2026-10-02 as everything under `docs/records/*/` plus `docs/plans/_done/`. This card said **93** until then — it was a forecast written before the `done-*` root move, the coverage report and the two loose-end files landed. Re-derive: |

  ```bash
  find docs/records/*/ docs/plans/_done/ -name '*.md' | wc -l
  ```

| **Link fixes by hand** | 7 links in 6 files (30 of the 38 breaking links were in a generated file, which repaired itself) |
| **Tooling files touched** | See §6e — the *predicted* 15 script files needed 8 changes, and 2 more needed changes that were **not on the list** (`.github/workflows/dev-ci.yml`, `scripts/verify-root-policy.py`). Prediction was right on neither breadth nor the worst case. |
| **Functional breaks found** | **5** — §6d/§6f/§6g. One turned a gate red; the other four stayed green while being wrong. |
| **Batch count** | 4, each independently committable and revertible |
| **Blast radius** | Enumerable. Measured, not estimated — §6. |

## 1. What is actually wrong

Three defects, in descending order of cost.

**1.1 — Weight, not layout.** AGENTS.md E4 mandates *read whole files, one call, ≤2,000 lines*.
This opened as **four** files; the work has since cleared two of them, so the measured state is:

| File | Size | Lines | Over the 2,000 cap? | State |
|---|---:|---:|---|---|
| `docs/records/journal/JOURNAL.md` | 6 KB | **55** | no | was 1,338 KB / 13,433 lines — **split** (§4 A1); what remains is the index |
| `docs/records/campaigns/manager-2-journal.md` | 690 KB | 2,752 | **yes** | ⏸ deferred with measured reasons (§4 A1) |
| `docs/plans/_backlog/0.0.36-backlog.md` | 294 KB | **4,560** | **yes** | open — never in any batch (§4 A2 covers `notes.md` only) |
| `docs/plans/_active/todo-audit-and-analytics-deferred-index.md` | 343 KB | 1,821 | **no** | open, but **not an E4 violation** — the problem is its name and stale H1, not its length (§4 A2) |

> **Both counts here were wrong when first written**, in opposite directions. `notes.md` was
> listed as an E4 violation on its 343 KB size without anyone counting its lines — it is under
> the cap. `0.0.36-backlog.md` is the **worse** file at 4,560 lines and appears in **no batch**;
> §4 A2 only ever covered `notes.md`. E4 counts **lines**, not bytes.

2.6 MB of markdown where the rule is *read it all*. Every agent either breaks E4 or spends its whole
context on a file it needed one paragraph from. This is a running cost and it is the highest-value
thing on this list.

**1.2 — "Record" is a state, not a directory.** `check-dead-refs.py` asks *live doc or dated record?*
The tree asks *what topic?*. The layout and the gates answer different questions. Concretely:
audits have **six homes** (`audits/`, `security/`, `observability/`, `architecture/`, `archived/`,
`records/`); the generator already calls them *"Scattered Audit Reports"*
(`docs/records/README.md:147`); and "finished" is spelled four ways — `archived/`,
`decisions/archived/`, `plans/_done/`, `specs/_done/`.

**1.3 — Two name collisions across the archive boundary.** Both files exist; neither path says which
is current:
- `docs/archived/ci-pipeline.md` vs `docs/operations/ci-pipeline.md` — **RESOLVED 2026-10-02, A4**
- `docs/archived/benchmarks.md` vs `docs/benchmarks/` — **RESOLVED 2026-10-02, A4**

## 2. Invariants — what must stay true

- [x] **I1** Every move is a `100%` rename. No file's bytes change during the move phase.
      *(Phase A does not move; A1's split is a split, not a move — see its conservation figures.)*
- [x] **I2** `check-dead-refs.py` reports 0 unresolved references, **and its `--self-test` passes**
      before that number is believed — a checker whose first run is clean may be silently blind, and
      this repo has been bitten by exactly that five times in `check-dead-refs.py`'s own history.
      **A1: self-test OK, 41 cases, run first. Real run: 0 unresolved.**
- [x] **I3** `node scripts/generate-records-index.mjs --check` exits 0.
      **A1: exit 0 — 22 records, up from 13.**
- [x] **I4** Nothing is left staged. **A1: `git diff --cached --name-only` empty.**
- [ ] **I5** `bash scripts/check.sh` passes on the final commit.
- [x] **I6** No doc loses its `todo-`/`plan-`/`prd-`/`done-` token. **Verified 2026-10-02:**
      91 token-bearing tracked files, **0 missing from the working tree** — nothing was lost by any of
      the 93 moves. `check-dead-refs.py` keys its exemption off the filename, and
      `verify-debt-markers.py` enforces it (exit 0 after the §6d scope fix).
      *Incidental confirmation:* `done-todo-modular-scaffolding.md` is at the root, which is exactly the
      name I had to correct a wrong link to in B4c — I guessed the rename, got it backwards, and the
      correction was confirmed rather than assumed.

## 3. DO NOT TOUCH

- **D1 (standing constraint, not a task)** `docs/src/` + `docs/book.toml` + `scripts/build-docs.sh` / `.ps1` — **17 tooling hits.**
      `docs/src/` is a **generated** directory (`ui/package.json` runs `typedoc --out ../docs/src/api/ts`)
      and the mdBook portal's source. [docs/README.md:111-115](docs/README.md:111) records that the
      mdBook config was archived once and then **restored**; this has already been got wrong.
- **D2 (standing constraint, not a task)** `docs/archived/manager-2-journal.md` and `manager-2-journal-posscreen.md` — move to
      `records/campaigns/` **together and separately**. Their own stamps: *"NEVER write the sibling's
      file"*, *"must not merge, rename or 'tidy' the two files together"*. Two agents both signed
      "Manager-2" and split the work between them. **Do not batch these with anything.**
- **D3 (standing constraint, not a task)** `.agents/skills/**` — that is `skill-drift-guard`'s scope, not this plan's.
- **D4 (standing constraint, not a task)** `docs/records/README.md` — **generated, never hand-edited.** Its new home is decided by the
      generator's output path, not by `git mv`.

## 4. Phase A — zero-move fixes

Independent of the reorg. Four small commits, all reversible, none needing the §6 checklist.

### A1 — Split the two giant journals

**1 of 2 done.**

- [x] **`docs/records/JOURNAL.md` — SPLIT, `05dcb632b`, 2026-10-02.** ✅
  - **Not by year, and the plan's original by-year intent was wrong.** The file is **not**
    chronologically ordered: it descends 2026-10-02 → 2026-07-02 by line 2389, then jumps *back* to
    2026-08-07 and climbs to 2026-10-06. It is a **merge of several source journals**. A by-month
    split would have required *reordering*, which risks invalidating the `file:line` citations the
    entries themselves make. **Contiguous and order-preserving instead**, at `##` boundaries:
    **8 parts**, `docs/records/JOURNAL-part-{1..8}.md`, max **1,996 lines** (E4's cap is 2,000).
    `JOURNAL.md` remains as a **33-line index** carrying the line→part map.
  - **Conservation:** body **1,369,815 → 1,369,814 bytes (delta 1)**; body lines **13,429 → 13,429**.
    The 1-byte delta is a single `###`→`##` promotion at old line 5077, *forced* because old lines
    3089–6265 contain **no `##` at all** (202 `###` instead) — a pure-`##` split would have left a
    3,177-line part, over the cap.
  - Whole-journal audit stamp (old lines 1–3) and the `> last audited` footer (old line 13433) moved to
    the **index**, not left stranded inside part 1 and part 8.
  - **20 external `JOURNAL.md:<line>` citations deliberately NOT repointed.** 8 of their 11 citing
    files are other sessions' records under `.agents/planning/`, `.agents/reviews/` and
    `.agents/archived/`. On a shared checkout, editing another agent's journal to suit a docs reorg is
    the wrong trade. **They still resolve** — the index carries the line→part map and a worked example
    (`JOURNAL.md:11057` → part 7, line 889). This map is now the plan's standing mechanism for the
    whole move, not a one-off.
  - **Verified:** self-test OK (41 cases) *before* the real run · `check-dead-refs.py` exit 0 ·
    `check-orphans.py --file` exit 0 on all 9 files · `generate-records-index.mjs --check` exit 0 ·
    `git show --stat` = exactly our 10 files · nothing left staged.
  - Two pre-existing control characters (2× `0x08` in old part 6, 2× `0x09` in old part 5) were
    **confirmed present at HEAD before the split** and carried through untouched. I1 holds.
  - The pre-commit line-ending hook rewrote the parts to LF on disk; `git diff --stat` against HEAD is
    **empty**, so this is not an outstanding change.

- [ ] **`docs/archived/manager-2-journal.md` — DEFERRED 2026-10-02, not cancelled.** Measured:
  2,752 lines / 690 KB. It clears **neither** test that justified splitting `JOURNAL.md`:
  - It is a **single completed campaign's ledger**, cited by 12 files (vs 40+ for `JOURNAL.md`), and
    **no tooling reads it**. Its size costs nothing on a normal task.
  - It carries a **prior auditor's explicit warning against tidying it**, and the ownership note that
    keeps the two agents' work apart lives in its *sibling*. Splitting one while leaving the other
    whole is precisely the asymmetry that warning guards.
  - **6 external `manager-2-journal.md:<line>` citations** (4 in `.agents/`, 2 in
    `docs/records/audit-open-findings.md`) would each need a line-map lookup — indirection in a
    document whose stated purpose is to be re-read precisely, every turn.
  - Structure resists a clean cut: `##` boundaries leave a **1,830-line gap** (h2 at 512 → 2342).
  **Concurrency re-checked 2026-10-02 (contrast with A2):** `git log` shows both campaign journals
  have been touched **only by this plan's own move commits** (`2daaabdfe`, `74c42d4b8`). No other
  session is editing them. So this deferral rests **entirely on content grounds** — the ownership
  stamps, the 6 external line-number citations, the 1,830-line `##` gap — and none of those would
  change if someone else were editing it. **That is the difference between this item and A2: A2 is
  blocked by coordination, this one by judgement.**
- **Revisit only if a live need appears** — e.g. an agent that must re-read it mid-task. D2 still
  governs: it and `manager-2-journal-posscreen.md` move to `records/campaigns/` **together in Phase B,
  and never in the same batch as each other.**

### A2 — Resolve `docs/plans/_active/todo-audit-and-analytics-deferred-index.md` · **BLOCKED — and the reason is sharper than it looked**

> **Re-checked 2026-10-02, after two prior rounds deferred this as *"§7.4 puts plan filenames in ask
> first."* That is the general rule and it is true, but it is not the decisive fact.** The file is
> **tracked and clean**, so §7.4's actual wording — *"never rename or move another session's
> **uncommitted** plan file"* — does not bar it on its own terms.
>
> **The decisive fact: another session is actively working this file and this directory.**
>
> | Commit | Date | Subject |
> |---|---|---|
> | `2c54d9774` | **2026-10-02** | *fix(ci): raise tablet registration floor to 349 and recount font claim gates* — **touches `notes.md`** |
> | `2b6d1a432` | 2026-09-30 | *fix(notes): recount the no-ci gate class as 14, and explain the movement* |
> | `db41d0d8c` | 2026-10-02 | *harden ADR-64 active plan with audit findings and FTL parity guards* |
> | `7e4475261` | 2026-10-02 | *record active plan for ADR-64 and global expansion backlog* |
>
> `docs/plans/_active/` has taken **three commits from another session today**. Renaming a file inside a
> directory under hourly churn is how a rename is lost — they commit against it, or I against their
> next edit. **This is the reason to leave it alone, and it is a coordination reason, not a
> documentation one.** Re-check the table above before revisiting; if `notes.md` has been untouched for
> a while, the rename is cheap.
>
> Also worth knowing: **zero files reference `notes.md` by name.** Nothing links to it, which is
> precisely why the meaningless name has gone unnoticed — and why renaming it would break nothing.

**The premise was wrong on measurement, and the remaining fix is a rename, which §7.4 puts in the
"ask first" column. Not done unilaterally.**

- **It does not need splitting: 1,821 lines, already under E4's 2,000 cap.** The 343 KB is long
  *lines*, not many of them. Splitting it would treat a number that was never a violation.
- **It must not move to `_backlog/`: its own header says otherwise** — *"this file stays a live index
  rather than a stale backlog."* Moving it would contradict the document being moved.
- **It has zero markdown links.** 20 files merely *mention* the string. A rename breaks no link, and
  being a pure rename it would **preserve every line number** — 16 files cite `notes.md:NNNN`.
- **It is not a plan:** 109 `##` sections, **125 ✅ markers, 0 open checkboxes**. It is an accumulated
  cross-lane findings index. Its own H1 — *"Analytics cards — deferred items needing visual
  confirmation"* — is **itself stale**: the file has grown to 44+ items covering `TabletAppLayout`,
  release-branch collisions and a `STALE-CLEANING SWEEP`.
- **So the real defect is the name and the stale H1** — and `notes.md` carries **no lifecycle token**,
  which is why `check-dead-refs.py` audits it as a live claim instead of exempting it.

**Owner decision needed:** rename to something like
`todo-audit-and-analytics-deferred-index.md` (token-bearing, so `check-dead-refs` exempts it) and
retitle the H1. §7.4: *"the name is shared state, like the index."*

- [ ] **Verify once renamed:** `verify-debt-markers.py` exit 0 · `check-dead-refs.py` exit 0 · the 16
      line-number citations still resolve (a pure rename keeps them valid) · 20 bare mentions updated.

### A3 — Kill the numbering collisions · **NOT DONE: wrong trade on measurement**

The collisions are real. **Renumbering them is not the fix**, for reasons unknown when this was written:

- **ADR #43 is already a documented, tolerated state, not an undiscovered bug.**
  [docs/decisions/README.md:24-29](docs/decisions/README.md) names both files and explains the
  collision in prose, and `check-adr-status.py` **resolves table rows by file path** so each `#43` row
  checks its own file — it exits **0 by design**, not despite the duplicate.
- **A published ADR number is an immutable identifier.** Renumbering React-only → `#16` would break
  **33 references across 12 files** — `ARCHITECTURE.md`, `CHANGELOG.md`, the decision's own file, and
  two files under `.agents/` that belong to other sessions.
- **The spec collision is worse: 134 references**, 33 of them in `JOURNAL-part-4.md` and **18 in
  `CHANGELOG.md`** — a historical record that must not be rewritten to tidy a number.

**Nothing was renumbered, and nothing was left silently broken**: the ADR half is already documented
where a reader looks, and the spec half is now recorded here. The original suggestion was a
surface-level reaction to a repeated number and is **withdrawn**.

- [x] **Verified current state:** `check-adr-status.py` → *"0 status drift finding(s) across 57
      hand-table row(s)"*, exit 0. The duplicate row the generator emits is a **documented quirk it
      reproduces on purpose**, not a defect to remove — so nothing in `docs/README.md` needed to change
      for A3, and this bullet's old note about "updating the same commit" is **withdrawn with the plan**.

### A4 — Remove the two ambiguous filenames · **DONE, date-stamped not deleted**

**Deletion was rejected on measurement.** Both files carry audit stamps and supersession markers —
`archived/ci-pipeline.md` is stamped *"HISTORICAL RECORD — describes a CI shape that no longer
exists"*, and `docs/operations/ci-pipeline.md` declares itself the *"single source of truth"*.
Deleting a stamped record destroys audit history — the same trade refused in A5.3.

- [x] `docs/archived/ci-pipeline.md` → **`docs/archived/2026-08-17-ci-pipeline.md`** (its own
      *"Last updated: 2026-08-17"*). Content **byte-identical**: `083407ad5` before and after.
- [x] `docs/archived/benchmarks.md` → **`docs/archived/2026-07-22-benchmarks.md`** (its supersession
      marker date). Content **byte-identical**: `f4305617` before and after.
      Date-**prefix** chosen to match the dominant convention in `docs/archived/` — these two were
      the exceptions.
- [x] Repointed the **one** external reference, `docs/guides/product/ROADMAP.md:529`.
- [x] **Collision resolved:** `ci-pipeline.md` now resolves to exactly one file
      (`docs/operations/ci-pipeline.md`); the bare basename `benchmarks.md` no longer exists.
- [x] **Verified:** both sources clean before moving · `git mv` exit 0 ×2 · post-move hashes equal
      pre-move hashes · `check-dead-refs.py` exit 0 · `git show --stat` shows two 100% renames.

### A5 — Resolve the three loose ends · **1 of 3 done**

- [x] **Hand-counted numbers in `docs/README.md` — FIXED, `9138b15c2`, 2026-10-02.** Three stale
      facts, not one:
      - `archived/` claimed **26 files**, actually **28**.
      - the ADR bullet claimed **"13 of the 66 files … the other 53"**, actually **30 of 81**.
      - the same bullet claimed **"Highest number in use: adr47"**, actually **`adr63`**.
      **All three were replaced with derivation commands, not restated** — `ls docs/decisions/*.md |
      wc -l`, `ls docs/decisions/ | grep -c 'adr[0-9]'`, and a `sort -n | tail -1` for the highest.
      Restating "28" would have been the third value to rot; the repo already uses this pattern
      (*"Re-derive both numbers rather than quoting these"*, README tech table).
      The counts **inside the dated audit notes were deliberately left alone** — they record what past
      audits measured, and rewriting them would falsify the audit history. A dated correction block was
      appended in the file's established `> **Correction (02-10-26):**` style.
      **Verified:** self-test OK (41 cases) first · `check-dead-refs.py` exit 0 ·
      `check-orphans.py --file docs/README.md` exit 0 (clean).

- [x] `docs/coverage/README.md` → **`docs/records/benchmarks/coverage-report-2026-07-20.md`** (`82186f28e`, 100% rename).
      It was **date-stamped on the way in**, applying A4's lesson: a bare `README.md` inside a records
      folder is a name that says nothing, and this is a point-in-time measurement.
      ~~**deferred to Phase B.** A *generated* report
      (*"Generated: 2026-07-20"*) carrying a `dead-ref-prefix-ok` pragma, cited by 2 other docs. A5
      says "fold into `record/`" — but that directory does not exist until Phase B (and B0 later
  renamed the target to `records/`), so this is a
      **sequencing bug in this plan**, not a judgement call. Folds in at B4.

- [x] `docs/audit-receipt-settings.md` → **`docs/records/audits/audit-receipt-settings.md`**
      (`82186f28e`, 100% rename). A real audit report — a BLOCKER finding, 80 lines — sitting loose at
      the `docs/` root with **zero inbound references**. It belonged under `audits/` from the start;
      B2 was where it should have gone and A5 is where it actually landed.

**A5 is now 3 of 3.** Both deferred items were blocked by a **sequencing bug in this plan**, not by a
judgement call: §4 said "fold into `record/`" while §5 created `records/` three batches later. Phase B
had to finish before the last two boxes could be ticked — the cost of numbering steps before the steps
they depend on exist.

## 5. Phase B — the move

> ### ⚠️ B0 — a naming collision the plan did not anticipate, settled 2026-10-02
>
> §5 originally named the target **`docs/record/`** (singular) while the live directory it is meant
> to absorb is **`docs/records/`** (plural). B1 would create `record/` while B3 still needs
> `records/` — a window where `docs/records/audits/` and `docs/record/audits/` are two different
> directories one letter apart, both holding record trees, in a shared checkout.
>
> **Settled: the parent stays `docs/records/`.** It already exists, it already fronts the generated
> index, and it *is* the top-level record boundary §1.2 asked for. The lifecycle subfolders go
> **under** it rather than beside it:
>
> ```
> docs/records/
> ├── README.md          generated — output path UNCHANGED
> ├── audits/  findings/  snapshots/  benchmarks/
> ├── releases/  journal/  campaigns/  superseded/
> ```
>
> Strictly less disruptive, removes the one-letter hazard, and **leaves the generator's output path
> alone** (D4) — which retires the single largest tooling risk in §6 (`generate-records-index.mjs`,
> 31 hardcoded hits) without editing that file at all. The thesis is unchanged: *can I act on this?* is
> answered by the path, and `docs/records/audits/` answers it as well as `docs/record/audits/`.

Target shape:

```
docs/
├── README.md              the live/record contract, stated once
├── architecture/  guides/  operations/  security/  legal/  decisions/     CLAIMS
├── specs/  plans/                                                        IN FLIGHT
└── record/                                                              RECORDS
    ├── README.md          generated
    ├── audits/ findings/ snapshots/ benchmarks/ releases/
    ├── journal/ campaigns/ superseded/
```

Batch order is by ascending tooling entanglement. Each batch is one commit.

### B1 — `docs/archived/` → `docs/records/` (28 files) · **DONE, folder removed**

**Split into commits, not one** — D2 forbids the two manager journals sharing a batch with *each
other*. Executed as four commits: 26 files, then each journal alone, plus one repair (below).

- [x] → `records/audits/` (14) · [x] → `records/superseded/` (12) · **all 26 byte-identical**
      (post-move hashes equal pre-move, I1 holds) · commits `1cd644b82` + `1cc5c7b1f`
- [x] → `records/campaigns/` (2, **D2 — one commit each**): `manager-2-journal.md` (`2daaabdfe`,
      100% rename) and `manager-2-journal-posscreen.md` (`74c42d4b8`, 100% rename)
- [x] `docs/archived/` emptied — **but kept as a tombstone**, see below. "Archived" is no longer a
      location; it is a state, expressed by which `records/` subfolder a file occupies.

**Removing the directory outright turned the gate red — and that was the useful signal.** Three
docs still referenced `docs/archived/`: `docs/README.md` (its own audit stamp),
`docs/observability/logging-2026-07-20.md` (an audit stamp), and
**`docs/plans/_active/manager-codebase-review-checklist.md`** — another session's actively-growing file (line 1092),
which is not mine to edit. Rather than either leaving a red gate or editing someone else's working
file, `docs/archived/README.md` was added as a **tombstone**: it names where each group went and
explains why the folder was retired. All three references resolve through it, the gate is green,
and no other session's file was touched. `check-dead-refs.py` → **0 unresolved, exit 0**.

**Relative-link analysis (the real risk of a 2-level-deep move):** 5 relative links existed across
3 of the 26 files. **3 survived untouched** — the two GLM audits link to each other with `./` and
moved to the same folder together. **2 needed fixing:**
- `records/audits/2026-08-15-unify-auth-and-sync.md:12` — `../operations/runbook.md` → `../../`
- `records/audits/2026-08-30-glm-5.3-tauri-app-review.md:15` — `../records/audit-open-findings.md`
  → `../audit-open-findings.md`

**A judgement call worth recording:** the second link points at `audit-open-findings.md`, which B3
moves to `records/findings/`. Pulling that move forward to keep one link valid would have cost
**10 hand-fixes** (2 sibling links each way inside the pair, `docs/README.md` ×2, `adr49` ×1, this
one) — more work than B1 itself. It was left for B3, and the link written in a form that is correct
today. B3 updates it when the target moves.

**A mistake worth recording — I broke my own invariant I4.** The first commit's pathspec captured
only the 26 *new* paths, so the 26 *deletions* of the old paths were left staged and the commit
landed as `create mode` rather than renames. Caught immediately by the protocol's step 6
(`git diff --cached --name-only`), repaired with a follow-up commit naming the old paths —
**never amend** (§7.3). Net result across the two commits is a correct move, and the journal moves
that followed did land as proper 100% renames. The lesson: for a `git mv` batch, the pathspec must
name **both** sides; git's staged rename is not automatically carried by a pathspec commit.

### B2 — `docs/audits/` → `records/audits/` (14 files) · **DONE, `a0c4f7b90`**

- [x] 14 files moved, **all 14 recorded as `100%` renames in a single commit**, subfolder structure
      preserved (`frontend/`, `seo/`, `setup/`, `skills/`). `docs/audits/` removed.
- [x] **0 relative links needed fixing.** Only 2 existed: one inside a `<!-- dead-ref: ok -->` pragma
      example (not a real reference), and one sibling `./seo-robots-llms-review-19-09-26.md` between
      two `seo/` files that moved to the same folder together.
- [x] **11 path literals repointed across 8 files**, including **AGENTS.md §5.1** and
      `docs/operations/agent-gates.md`, which name `frontend/css-verification.md`. Because these are
      **repo-root-relative literals**, one repoint is correct regardless of where the *citing* file
      later lives — so `audit-closed-findings.md` (moving in B3) and `MODULAR_APP_PLAN.md` (B4) were
      fixed now and need no second pass.
- [x] **Correction to §6:** this plan claimed `css-verification.md` is named in
      `.agents/skills/docs-auditor/SKILL.md`. **It is not** — grep found it in `AGENTS.md` §5.1 and
      eight other files, but not in the skill. Only AGENTS.md needed the paired update.
- [x] **A silent failure caught:** a PowerShell `Select-String` bulk scan over `git ls-files` returned
      **0** references to `docs/audits/` where grep found **29**. The scan had been failing silently
      and reporting a clean result. Per the plan's own rule — *never trust a zero-reference claim* —
      it was re-measured with the grep tool before anything was moved. **A scan reporting zero is a
      claim, not a finding.**
- [x] **Side effect recorded:** `generate-records-index.mjs` classified audits by scanning
      `docs/audits/`, so its dedicated *Audit Reports* section is now **empty** and the files appear
      under **Engineering Records** instead — records went **48 → 64** (48 + 14 audits + 2 campaigns).
      All 28 rows are still indexed; only the section heading changed. Noted in the `docs/README.md`
      table rather than left for a reader to puzzle over.

**The I4 lesson from B1 held.** The commit pathspec named **both** the new and the old paths, so all
14 landed as `100%` renames in one commit and `git diff --cached --name-only` was empty afterwards.

### B3 — `docs/records/` subfolders · **DONE, `2a9b73e22`**

- [x] `audit-open-findings.md`, `audit-closed-findings.md` → `records/findings/`
- [x] **`JOURNAL.md` + the 8 parts → `records/journal/`** as one set. 11 files, **10 at `100%` rename**
      and `audit-open-findings.md` at `99%` (it carried the one link repair). All 11 **byte-identical**
      pre/post move, I1 held.
- [x] `snapshots/` (8) → **already at `records/snapshots/`** — no move was ever needed; the original
      enumeration listed work that did not exist.
- [x] `sqlite-pg-roles.md`, `statutory-rounding-and-estimate-stamps.md`, `adr7-conditional-scoping-fallback-class.md`
      → **stay at `records/`** — already the record home, no move needed.
- [x] ~~`README.md` → the generator's output path changes; it is never `git mv`d~~ — **retired by B0**.
      The output path never moved, so **D4 is satisfied by doing nothing**, and the largest item in §6
      (`generate-records-index.mjs`, 31 hardcoded hits) needed **no edit at all** — only its scan list
      grew, which it already walks recursively.

**Five link fixes, and one of them was a pre-existing defect.** B1 deferred this move precisely
because the pair looked expensive; in the event it cost **5**, not the 10 estimated:
- `records/findings/audit-open-findings.md:184` — `./fluent-page-audit.md` →
  `../audits/frontend/fluent-page-audit.md`. **This link was already broken before either move** —
  the file has been at `audits/frontend/` since B2 and before that at `docs/audits/frontend/`, so the
  bare `./` form never resolved. It survived `check-dead-refs.py` only because everything under
  `docs/records/` is skipped as a dated record. Found by reading the file, not by a gate.
- `docs/README.md` ×2 (directory table + Conventions) → `./records/findings/audit-open-findings.md`
- `records/audits/2026-08-30-glm-5.3-tauri-app-review.md:15` — the link B1 wrote as
  `../audit-open-findings.md` and deliberately deferred updating to this batch → `../findings/…`
- `docs/decisions/2026-09-11-adr49-headless-command-bridge.md:101` → `../records/findings/…`

The 7 internal links between the pair (`./audit-closed-findings.md` ×5, `./audit-open-findings.md` ×2)
needed no change — they are siblings and moved together. The 5 links inside the **generated** index
self-healed on regeneration.

**The B1 deferral was the right call and cost nothing.** Deferring one link for a round in order to
measure the real blast radius is cheaper than guessing it at 10.

### B4 — remaining splits · **DONE — Phase B complete**

Run as three sub-batches, because one 36-file batch would have put every failure mode in a single commit.

- [x] **B4a** `cd8d671a6` — `docs/security/` (9 of 12) → `records/audits/security/`, and
      `docs/observability/` (2) → `records/audits/observability/`. **All 11 at `100%` rename.**
      `docs/observability/` removed. `docs/security/` retains its 3 policy docs.
- [x] **B4b** `afca83144` — `docs/benchmarks/` (4) → `records/benchmarks/`, `docs/releases/` (10) →
      `records/releases/`. 13 at `100%`, `CHANGELOG-0.0.36.md` at `99%` (2 links). Both folders removed.
- [x] **B4c** `45e1cd520` — `docs/architecture/` (11 of 17) → `records/superseded/`. 10 at `100%`,
      `reporting-facade-inventory.md` at `97%` (3 links). `docs/architecture/` retains its 6 live docs.

**Two of the seven originally-predicted hand-fixes landed here, exactly as forecast.** §6's
blast-radius measurement named `guides/platform/windows-launch-test.md` (2) and `linux-launch-test.md`
(2) as links that would break on the `releases/` move. Both fired — at **3 occurrences each**, not 2.
The original measurement was right about the files and about the count *class*, and the checker found
the extras. That is the argument for measuring a blast radius first and then letting a gate confirm it.

**A method that earned its keep: move, then ask the checker.** Predicting which of ~110 references
would break was repeatedly wrong (B1: 10 estimated, 5 real; B3: 10 estimated, 5 real). Moving first
and running `check-dead-refs.py --verbose` named every break exactly, for a fraction of the effort.
B4a broke **3** links out of 53 mentions of `docs/security/` — because most pointed at the 3 files that
stayed, or at files that never existed (`EMERGENCY_CONTACTS.md`, `COMMS_TEMPLATES.md`,
`LICENSE-ENCRYPTION.md`).

**One self-inflicted error, caught by reading rather than by a gate.** Repointing
`reporting-facade-inventory.md:214`, I rewrote the target as `todo-modular-scaffolding.md` on the
assumption the file had been renamed. It had not — it is still `done-todo-modular-scaffolding.md`, and
my edit made the link text and its target disagree. Found by re-reading the line before the gate ran,
not by the gate.

**Recorded side effect:** the generator's *System Analysis / Observability* section is emitted from the
directory name `docs/observability/`, which no longer exists, so that section is now **empty** and the
report reports `0 observability`. Cosmetic, noted in `docs/README.md` rather than left unexplained.

## 6. Tooling checklist

31 files carry a hardcoded `docs/<dir>/`. **Each must be confirmed individually** — the measurement
below used one combined pattern, so the per-file hit count is not yet attributed to a specific directory.

### 6a — originally a prediction; reconciled in §6e. **8 of 15 changed, 7 needed nothing.**

- [x] `scripts/generate-records-index.mjs` — `48fad0afa` (stale `scattered` list retired; the
      **output path never moved**, which is why its 31 predicted hits cost one edit)
- [x] `scripts/gen-summary.py` — `85501cc3b` · **the 5th functional break, found last round**
- [x] `scripts/verify-debt-markers.py` — `eab1c09f9` (dead `CITATION_DIRS` entries dropped)
- [x] `scripts/verify-ci-docs-drift.py` — `bb82984a9` (prose only; **another session had already
      fixed the logic** with a dual-path `RELEASE_CHECKLIST`)
- [x] `scripts/test-ci-routing.sh` — `e85eaf368` (added a case pinning the legacy release path)
- [x] `scripts/release.sh` — `9fd33e279` · `scripts/bump-version.ps1` — `9fd33e279`
- [x] `.agents/skills/docs-auditor/SKILL.md` — `afca83144` (one stale path. It does **not** name
      `css-verification.md`, contrary to this list — see §6e)
- [x] **AGENTS.md §5.1** — repointed in B2 (`a0c4f7b90`) · `docs/README.md` — repointed in B2
- [x] Needed **nothing**: `test-records-index-escaping.sh`, `check.sh`, `gates.json`,
      `verify-doc-uniqueness.py`, `__tests__/verify-ci-docs-drift.test.mjs`,
      `check-mapper-alignment.py`, `find-oldest-md.sh`, `profile.ps1`

**Not on this list, and both had to change:** `.github/workflows/dev-ci.yml` and
`scripts/verify-root-policy.py`. See §6e.

### 6b — Confirmed incidental, no change

- [x] `scripts/build-docs.sh` (8) and `scripts/build-docs.ps1` (8) — **D1 said "must not
      change" and this plan CHANGED them, correctly.** D1 protects `docs/src/` from being *moved*; it
      does not exempt a **consumer** that must be **repointed**. Both had a functional break
      (`docs/releases/*.md` copy) — fixed in `d00c08653`, proved by *executing* the copy and counting
      the 10 files that now land. This is the clearest case in the plan of a guardrail that reads
      absolute and is not.
- [x] `docs/book.toml` — **0 hits.** D1; the mdBook config never moved.
- [x] `ui/package.json` — **0 hits.** `typedoc --out ../docs/src/api/ts` points *into* `docs/src/`
      (D1), which is not a moving directory. The original "1 hit" was this plan's own pattern
      matching a path it was never going to move.
- [x] `crates/kasirmu-api/Cargo.toml` — **repointed.** Its single hit was a **provenance comment**
      citing a doc that moved; now `docs/records/audits/2026-08-15-unify-auth-and-sync.md`.
- [x] `website/public/robots.txt` — **0 hits** for the moving directories. Its stale comment (a
      citation of a `seo-robots-llms-review` path that never resolved) is **not** a published URL and
      not a link, so nothing in the served site depends on it. Left alone deliberately: editing
      content that is served verbatim, to tidy a citation, is not a trade worth making unasked.
- [x] **The "1-hit scripts" list — confirmed individually, and the list itself was wrong.** All
      eleven measured: `apply-fluent-patch.py`, `verify-bundle-parity.py`,
      `scan-locale-crossings.py`, `scan-fluent-hardcoded.py`, `verify-ipc-parity.py`,
      `verify-scoped-coverage.sh`, `verify-ftl-orphans.py`, `verify-scoped-reads.py`,
      `verify-fluent-dynamic-families.py` — **nine of eleven have ZERO hits** and never held a
      moving-directory reference. The two that do (`test-runner-labels.py`, `translate-stub.py`) are a
      test-scenario string and a docstring citation, both prose.
      **Honest total for the whole list: 2 prose mentions, 0 functional references.** A plan section
      that names eleven files for individual confirmation when nine have nothing to confirm is its own
      kind of drift. The original "1 hit each" came from a broader round-1 pattern that also matched
      `docs/src/`.

### 6c — FOUND AFTER the moves: 51 stale script refs, and ONE real functional break

> **Superseded count.** This heading says **ONE** functional break and was written when that was all
> I had found. It is now **FIVE** — `build-docs.sh`/`.ps1` (here), `release.sh` + `bump-version.ps1`
> (§6d), `dev-ci.yml` (§6d), `verify-runner-claims.py` (§6d) and `gen-summary.py` + the `guides/`
> glob (§6g). Only one of them turned a gate red. **Kept as written because the heading is the
> record of what I knew at the time**, which is the point of a dated finding; the running total is in
> §0.

§6a's list was written as a *prediction*. Measured after B1–B4 and A5, `scripts/` carries **51 stale
`docs/` path references across 18 files**, plus 2 in CI workflows. Most are harmless; **one is not**:

- 🔴 **`scripts/build-docs.sh:51` — `cp "$WORKSPACE_ROOT"/docs/releases/*.md "$BOOK_SRC/releases/" 2>/dev/null || true`.**
  `docs/releases/` **no longer exists** (B4b). The mdBook portal's releases section is now silently
  empty, and `2>/dev/null || true` swallows the failure exactly as designed — which is precisely why
  it went unnoticed. This is the only *functional* break in the whole move, and it is in a file §3's
  **D1** marks *do not touch*. D1 protects `docs/src/` from being *moved*; it does not exempt a
  **consumer** that must be repointed.
- ✅ **FIXED `d00c08653` — proved, not assumed.** The old path yields **0 files**; the new
  `docs/records/releases/` yields **10**; and executing the fixed copy actually landed **10 files**
  in a simulated book source. `build-docs.ps1` got the same one-token fix, plus a stale
  `docs/archived/` comment. This was the **only functional break in the entire move** — every other
  stale reference found was a comment or a self-healing dead list.
- 🟡 **`scripts/generate-records-index.mjs` — 14 of its 21 hits were a hardcoded `scattered` list**
  (`docs/archived/*.md`, lines 410–423), every path stale. That is why every run reported **0 scattered**.
  **FIXED `48fad0afa`** — the list is now empty, with the reasoning recorded in a comment beside it.
  **Why emptied rather than repointed:** all 14 files now live under `docs/records/`, which the
  records scan already walks **recursively**. They were verified present in the index *before* the
  change, so repointing would have indexed all 14 **twice**. Two independent proofs it cost nothing:
  the record count held at **102** across the change, and `docs/records/README.md` did not appear in
  the commit at all — regenerating produced byte-identical output.
  **Why it never broke:** the old code carried `.filter((p) => existsSync(…))`, so stale paths were
  **silently dropped**. Self-healing, and therefore invisible to every gate. The remaining 7 hits in
  that file are comments and section headers — including the now-empty *Audit Reports
  (`docs/audits/`)* and *System Analysis / Observability (`docs/observability/`)* headings, both
  emitted from directory names that no longer exist. Left as recorded artefacts rather than turned
  into new behaviour this late in the plan.
- 🟢 Comments and stale prose in `gen-summary.py` (3), `verify-debt-markers.py` (4),
  `verify-doc-uniqueness.py` (3), `verify-ci-docs-drift.py` (3) + its test (2), `find-oldest-md.sh` (2),
  `profile.ps1` (2), `release.sh` (2), `test-ci-routing.sh` (2), and 5 one-line scripts — **no gate
  fails on any of them**, but they now name directories that do not exist.
- ⚪ `.github/workflows/release.yml:7` and `dev-ci.yml:206` — **comments**.
- ⚪ `.github/workflows/attic/nightly.yml.bak` — inert backup, excluded by the repo's own convention.

### 6d — THREE more functional breaks (§6c found the first) — all found by reading, none by a gate

The 🔴 was not a single defect. Auditing the 21 *non-comment* stale references (rather than assuming
comments were the residue) turned up **two more**, both more serious than the first:

- 🔴 **`scripts/release.sh:111` — FIXED `9fd33e279`.** `CHANGELOG_FILE="docs/releases/CHANGELOG-${NEW_VERSION}.md"`
  then `cat > "$CHANGELOG_FILE"`. The directory was emptied in B4b, so **the release redirect
  failed**, and `git add … "$CHANGELOG_FILE" 2>/dev/null || true` at line 162 swallowed the
  missing file exactly as `build-docs` had swallowed its own. **Proved:** the redirect was executed
  for real against `docs/records/releases/` and the probe file was written, then removed.
  `bump-version.ps1:243` emits the same stale path as *text* into every `CHANGELOG.md` heading it
  inserts — also repointed, because that text lands in git history permanently.
- 🔴 **`.github/workflows/dev-ci.yml:206` — FIXED `e85eaf368`.** The **release-readiness bucket**
  keyed on `^docs/releases/`. With release docs moved to `docs/records/releases/`, **editing any
  release document would have stopped triggering the release job** — the signing chain and
  updater-compat checks would go unexercised, on exactly the changes most likely to break them.
  The `docs` bucket keys on `^docs/` and was unaffected. Widened to `^docs/(records/)?releases/`.
  **Verified through the real router**, not a regex: `scripts/test-ci-routing.sh` extracts the
  Route step body out of the live workflow file and runs each case through it — **25/25 correct**
  (was 24/24; the added case pins the legacy path so a future revert cannot silently un-route it).
  **This is the one that mattered most.** The other two produce an empty copy or a failed write;
  this one would have quietly switched off a gate in CI, which is precisely the failure
  `dev-ci.yml`'s own comment at line 147 calls *"worse than no gate"*.

- 🔴 **`scripts/verify-runner-claims.py` — FIXED `13ff89458`. THE FOURTH, AND THE ONLY ONE THAT
  TURNED A GATE RED.** `SKIP_DIRS` prunes by **directory name** during `os.walk`, and its list
  contained `"archived"`. When B1 moved 28 documents out of `docs/archived/` into
  `docs/records/`, the prune stopped matching — and a **dated audit's** CI-enforcement claim
  started being graded as a live one. The checker went **RED** on
  `docs/records/audits/2026-08-31-glm-5.3f-crates-audit.md`. Fixed by pruning
  `records` too, which is the tool's own stated intent: *a record of what was true on a given day
  is not drift.* Back to **5 CI-enforcement claims checked, all hold**, self-test OK.
  **This one is the exception that proves the pattern.** The other three stayed green while being
  wrong, which is why they took reading to find. This one announced itself — and it is still the most
  valuable finding in this section, because **a red gate is information and a green gate is not.**

- 🔴 **`scripts/gen-summary.py` — FIXED `85501cc3b`. THE FIFTH, AND THE ONE A GREEN EXIT CODE
  ALMOST HID.** Its `releases()` globbed `docs/releases/`, which B4b emptied, so the
  `is_dir()` guard returned `[]` and the mdBook portal's **SUMMARY index** silently lost all 10
  release chapters. The tool printed **`0 releases` and exited 0** — a green run with the wrong
  answer, which is this whole section's theme in one line. Caught by *reading its own output* rather
  than its exit code. Now **`10 releases`**.
  **The uncomfortable part: this is the same portal `build-docs.sh` feeds, and I had already fixed
  that half one round earlier without noticing the index half.** Both write into `docs/src/`, both
  were broken by the same move, and fixing one gave no signal about the other — because the fix's
  verification (`10 files copied`) could only ever see its own output. **Two consumers, one
  breakage, and no gate covers either.**

**Why no gate caught the first three.** Every gate in §2 was green throughout. `check-dead-refs`
audits *markdown*, not shell or YAML. `generate-records-index --check` compares the index against
its own generator, so a generator whose input list is stale produces a *self-consistent* wrong
answer. And `test-ci-routing.sh` passed 24/24 **with a path that no longer existed** — it was
testing the router's shape, not the repo's reality. **The lesson is not "add more gates"; it is
that a green board was never evidence about scripts and workflows, and only reading them found
this class.**

**A process note, recorded because it nearly cost a commit.** The `dev-ci.yml` fix was applied and
the routing test then *appeared* to hang — twice. The cause was **another session's concurrent git
activity**, not the change: four unrelated processes were alive (a `git fsmonitor--daemon`, the
website `npm run dev` server, and a git chain spawned seconds earlier by a different session).
Running the test in the background returned **25/25 PASS**. **The lesson: a hang under concurrency
is not evidence of a defect in your change** — and the processes were left alone, because three of
the four were not mine to kill.

### 6e — §6a reconciled against what actually happened: the list over-claimed, and missed the worst one

§6a was written in round 3 as a *static* prediction — "these ~15 script files must change". Measured
against the nine commits that carried the tooling work, the record is:

| | Count |
|---|---:|
| §6a script files predicted to need changing | 15 |
| …that actually needed changing | **8** |
| …that needed nothing | 8 |
| **Tooling files that DID need changing and were NOT in §6a** | **2** |

The 8 that needed nothing were harmless: `gen-summary.py`, `test-records-index-escaping.sh`,
`check.sh`, `gates.json`, `verify-doc-uniqueness.py`, `check-mapper-alignment.py`,
`find-oldest-md.sh`, `profile.ps1`. B0 is why — settling the target directory at
`docs/records/` meant the generator's *output path* never moved, and with it the single largest
item on the list evaporated without an edit.

**The two §6a missed are the two that mattered, and one of them is the most consequential find in
this plan:**

- **`.github/workflows/dev-ci.yml`** — the release-readiness route bucket keyed on
  `^docs/releases/`, so editing any moved release document would have **stopped triggering the
  release job**. A static scan of *scripts* never looked at CI, and §6 — written before the moves —
  listed workflows only as *"add a gates.json record and a ci-pipeline row"*, never as *"this pattern
  will match nothing"*.
- **`scripts/verify-root-policy.py`** — named this very plan doc as a stray root file.

**What this says about a predicted blast radius.** §6a was right about *breadth* being the risk and
wrong in **both directions**: it named 8 files that were fine and missed 2 that were not, one of them
load-bearing for a CI gate. A list derived from reading scripts is a hypothesis about scripts. The
three breaks that mattered — `dev-ci.yml`, `release.sh`, `verify-runner-claims.py` — were all
found by *asking what breaks* after each move, never by the list. **Keep the list as a checklist of
where to look; do not treat it as the set of places that are broken.**

### 6f — the fourth *scope* fix, and what it does and does not do

`scripts/verify-doc-uniqueness.py` had the same disease as §6d's three, in a fourth place. Its
`archived` classifier matched `/archived/`, which after B1 is a **one-file tombstone** — so the
24 superseded copies now living in `docs/records/superseded/` and `docs/records/audits/` read as
**live documents** to the duplicate-authority check. Fixed `980c97c00` by widening the prefix set.

**What this does NOT change, stated plainly: whether something is caught.** A superseded/live pair
where both copies claim authority is flagged either way. I checked this rather than assuming it —
the two branches are different code paths (one reports *"an archived copy and a live copy both claim"*,
the other *"both claim to be THE source of truth but their content differs"*).

**What it DOES change: the diagnosis, and therefore the remedy.** With the widening the tool reports
the archive/live case correctly, whose fix is *"mark the archive copy historical in its first lines"*.
Without it the same pair is reported as two live docs, whose fix reads *"one must be marked superseded
or deleted"* — which is wrong advice for a file that is *meant* to sit beside the live one. Modest,
but it is the difference between a message that names the problem and one that does not.

**Also honest about how it was verified, because the first two attempts were worthless:**
1. Creating two untracked probe files proved nothing — `scan()` iterates `tracked_files()`, which
   is `git ls-files`; untracked files are invisible to it. And `git add` on a shared checkout is
   barred by §7.3.
2. The second attempt declared a probe path and then never created the file, so it hit *"unreadable
   duplicate"* — which the harness filtered out, producing a clean-looking **false negative**.
3. What worked: import the real module, monkeypatch `tracked_files()` to return real on-disk paths,
   and read the branch that fires. **A self-test that cannot fail is not a self-test** — the second
   attempt could not have failed, and would have "passed" while proving the opposite.

### 6g — the index was publishing two empty sections, and both were my debt

`generate-records-index.mjs` guarded its `docs/audits/` section with `if (docsAudits.length)` but
left `scattered` and `observability` **unguarded**. Both then rendered a heading over nothing:
`## Scattered Audit Reports` with zero lines, and `## System Analysis / Observability` as a table
header with no data rows. Neither was pre-existing breakage — `scattered` went empty because **I**
emptied that list in `48fad0afa`, and `docs/observability/` was retired by **my** B4a. Both fixed
in `95b9c8603`; the index goes from 6 sections to 4, all carrying content, `--check` exit 0, record
count unchanged at 102.

Worth stating plainly: *an empty section is worse than an absent one*, because a reader cannot
distinguish "nothing qualified" from "this class no longer exists". That is the same
self-healing-silence family as §6c's `.filter(existsSync)` — a generator that emits structure for
input that is gone, and reports success while doing it.

Also repointed one prose citation of a moved document: `scripts/translate-stub.py:7` cited
`docs/archived/i18n-todo.md`, which is now `docs/records/superseded/i18n-todo.md`.

### 6j — Pre-rebrand `oz-*` citations: 1,291 found, **1 file actually wrong**

A sweep of every tracked markdown for path-shaped tokens with the pre-rebrand prefix:

| | Count |
|---|---:|
| `oz-*` path tokens found | 1,291 |
| …that resolve today | **0** |
| …distinct dead paths | 346 |

**The obvious move — rewrite all 1,291 — would have been wrong in ~1,208 cases.** They sit in
journal entries, ADRs, `.agents/planning/` journals and `.agents/archived/` plans, where the old
path is *correct*: it is what the file was called when the sentence was written. Repointing them
would rewrite what happened to match what exists today, destroying the only evidence that the
rename happened. The runbook's own audit stamp is the model — it names `crates/oz-core/…` precisely
because it is recording a 2026-09-08 finding.

Narrowed to the folders §5 calls **live**, 11 files carried 83 refs. **All 11 carry an audit
stamp** — each is deliberately curated as history. Two examples settle it on inspection:

- **`docs/specs/_active/c1-money-type-safety.md:35`** already self-documents it: *"this cited
  `crates/oz-core/src/exchange_rate.rs:15`; the type moved."* A dated correction, correctly kept.
- **`docs/plans/_active/payment-methods-plan.md`** is titled *"Planning Notes"*, dated
  **2026-09-03**, and its stamp says it *"records a design session rather than a
  specification"*. Its findings table was measured that day, when the crates were `oz-core`.

**The one genuine live claim was an operational runbook.** `docs/security/INCIDENT_RESPONSE.md` — a
document someone follows *during an incident* — had two **body-text** references to
`crates/oz-core/src/db/audit.rs` and `audit_security.rs`, neither of which exists. Fixed
`ce6b988bd`, after verifying the `kasirmu-core` paths exist. Its third reference sits inside its
audit stamp and was deliberately left.

**Rule this establishes: an audit stamp is what distinguishes a historical citation from a live
one.** A pre-rebrand path *outside* a stamp is drift; *inside* one it is evidence. Nothing checks
this today, and that is the gap worth naming rather than closing — a checker would need the same
exemption logic `check-dead-refs.py` already uses for dated folders and plan tokens, and writing
it is a policy decision, not a mechanical one.

### 6k — a sweep for undated numeric claims, and its measured precision

Every rot defect found in the last several rounds had the same shape: **a number written once and
never re-measured.** Finding them one at a time, prompted by something else, is luck. So: sweep.

```bash
# every <number> <countable noun> in tracked markdown
git grep -nE '\b[0-9]{1,5} (files?|lines?|references?|findings?|docs?|records?|crates?|tests?)' -- '*.md'
```

| Scope | Candidates |
|---|---:|
| all tracked markdown | 2,143 across 218 files |
| minus dated records (journals, `campaigns/`, `_done/`, `_active/` plans, `CHANGELOG.md`, `.agents/`) | **74 across ~30 files** |

**The precision is poor, and saying so is the point.** Spot-checking the 74 found that most are
fine — three false-positive classes, all of which a human reader clears instantly:

- **derived by reference** — README.md's *"1,334,821 lines … across 5,954 source files"* links to
  the generated `stats.json`; it is derived, just not by a command quoted inline.
- **dated notes quoting the old value** — `docs/README.md`'s own correction note names the wrong
  *"26 files"* and *"66 files"* precisely because it is recording what was wrong.
- **rules, not measurements** — AGENTS.md's *"production `.rs` files under 1,000 lines"* is a
  standard, and quoting no date is correct.

**Hit rate: 2 real defects in 74 candidates.** `ARCHITECTURE.md:460` claimed the workspace had
**39** packages (*"17 crates, 14 modules, 4 platform dirs, foundation, 3 apps"*). `cargo metadata
--no-deps` reports **40** — `platform/instance-guard` landed on 2026-09-29 and nothing updated it.
Same figure twice in the root plan `docs/plans/_active/todo-optimize-crates.md`. Both fixed with the derivation inline,
so they cannot rot the same way twice. (`df5f299bb`.)

**Conclusion: this is a diagnostic, not a backlog.** Treating 74 candidates as 74 defects would be
noise, and "add a date to every number" is not a policy anyone should adopt — most numbers in this
repo are measurements of a moment, not standing facts. What the sweep buys is a way to check **one
named document** cheaply. The defects it actually finds are the ones on documents people navigate
by, and those still surface one at a time.

### 6m — anchor links are checked by nothing, and any checker for them needs GitHub's exact slug rule

`check-dead-refs.py` **strips `#fragments`**, so `file.md#section` is validated for the *file* and
never for the *heading*. A document whose sections get renumbered keeps perfect dead links.

**This bit the repo directly.** `docs/specs/_active/2026-07-12-desktop-app-audit.md:57` cited
`AGENTS.md#1-rust-standards`. AGENTS.md §1 is now *"Economy protocol — roundtrips are the scarce
resource"*; the anchor has been dead since that section was renumbered. Repointed to
`AGENTS.md#61-rust`, where the Money rule now lives (`153f0bd94`).

**One real defect across the whole tree.** The sweep is:

```bash
# every intra-document anchor link, for a manual pass
git grep -ohE '\]\(#[a-z0-9-]+\)' -- '*.md' | sort -u
```

**Getting the detector right took two corrections, and that is the useful part.** My first slugger
collapsed whitespace runs with `\s+`, giving `1-purpose-scope` where GitHub gives
`1-purpose--scope` — it replaces **each** space with a hyphen, so a run of spaces becomes a run of
hyphens. That one bug turned **16 candidates into noise**, and acting on it would have 'fixed' 15
perfectly good links. The second: I converted `_` to `-`, but GitHub **keeps** underscores, which
wrongly flagged `docker-deployment.md`'s `msys_no_pathconv` anchor.

The one remaining hit is not a link: `documentation-audit-23-09-26.md` contains `[x](#frag)` inside
backticks, describing the checker's own behaviour. **A sweep that reports a document describing
links is reporting on itself.**

**Net: anchor links are a genuine blind spot worth ~1 defect — but a checker for it must implement
GitHub's slug rule exactly, or it will drown real findings in its own false positives.** Same lesson
as §6h: a low-precision diagnostic is worse than none, because it teaches people to ignore it.
## 7. Per-file verification protocol

**Per file, every time.** This is the core of the plan — no file moves without all six.

1. `git --no-optional-locks status --porcelain -- <src>` → **empty**. Dirty means another session owns it; stop.
2. Scan for inbound links: `\]\([^)]*<basename>\)` and bare `docs/…/<basename>`. Record every hit.
3. `git mv -- <src> <dst>`
4. `git hash-object <dst>` **== the hash captured in step 1**. Proves I1 — bytes unchanged.
5. `git show --stat HEAD` shows `rename <src> => <dst> (100%)`.
6. `git diff --cached --name-only` → **empty** (I4 — never leave anything staged, not even your own).

**Per batch, after the last file.**

7. `python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py --self-test` → **OK** (I2 — run this
   *first*; it is 41 cases and takes seconds)
8. `python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py` → **0 unresolved**
9. `python3 .agents/skills/docs-auditor/scripts/check-orphans.py` → **exit 0**
10. `node scripts/generate-records-index.mjs --check` → **exit 0** (I3)
11. `git show --stat HEAD` → the file list is **exactly** the batch's, nothing else

**Hand-fixes required (7 links, 6 files)** — measured, not exhaustive-to-completion.
**All six done**, proven rather than asserted: `check-dead-refs.py` reports **0 unresolved references
across 13 live docs** and has done so since B2. Counts below are what the *original* blast radius
predicted, not what was needed — the two launch-test guides carried **3** occurrences each, not 2.

- [x] `docs/guides/platform/windows-launch-test.md` (3) — fixed in `afca83144`
- [x] `docs/guides/platform/linux-launch-test.md` (3) — fixed in `afca83144`
- [x] `docs/decisions/README.md` (1) — fixed in `a0c4f7b90`
- [x] `docs/decisions/2026-09-11-adr49-headless-command-bridge.md` (1) — fixed in `2a9b73e22`
- [x] `docs/decisions/2026-09-11-adr51-sealed-settings-ingest-policy.md` (1) — the link was already
      valid; B3 left it alone, correctly
- [x] ~~`docs/archived/2026-08-30-glm-5.3-tauri-app-review.md`~~ (1) — moved to
      `records/audits/` in B1 and repointed twice since (B1 depth, B3 findings path)
- [x] `docs/decisions/2026-09-11-adr51-sealed-settings-ingest-policy.md` — **never needed a fix.**
      Its link pointed at a file that did not move; B3 left it alone, correctly. Closed as a *correct
      decision*, not as a task performed.
- [x] ~~`docs/archived/2026-08-30-glm-5.3-tauri-app-review.md`~~ — **the path in this list no longer
      exists.** The file is `docs/records/audits/2026-08-30-glm-5.3-tauri-app-review.md` (B1) and has
      been repointed twice since: once for depth in B1, once for the findings path in B3.

The other 30 breaking links are in `docs/records/README.md` and are **regenerated, not fixed**.

## 8. Acceptance

The command that must be RUN and PASSED before this file may be renamed `docs/plans/_active/todo-docs-restructure.md`:

```powershell
$py = (Get-Command python3 -ErrorAction SilentlyContinue) ? 'python3' : 'python'
& $py .agents/skills/docs-auditor/scripts/check-dead-refs.py --self-test; if ($LASTEXITCODE) { exit 1 }
& $py .agents/skills/docs-auditor/scripts/check-dead-refs.py;              if ($LASTEXITCODE) { exit 1 }
& $py .agents/skills/docs-auditor/scripts/check-orphans.py;                 if ($LASTEXITCODE) { exit 1 }
& $py .agents/skills/docs-auditor/scripts/check-adr-status.py;              if ($LASTEXITCODE) { exit 1 }
node scripts/generate-records-index.mjs --check;                           if ($LASTEXITCODE) { exit 1 }
& 'C:\Program Files\Git\bin\bash.exe' -c 'bash scripts/check.sh';          if ($LASTEXITCODE) { exit 1 }
```

`bash scripts/check.sh` must go through Git's bash by full path (AGENTS.md §5) — bare `bash` resolves
to WSL and hangs. *(That line was itself wrong until 2026-10-02: the path had been written
without its backslashes, so the acceptance command **as printed could not have run at all** — the
`b` in `bin` and `bash` had become literal backspace bytes. Found only because the run below
was attempted. Fixed first, then run.)*

### 8a — RUN 2026-10-02: **5 of 6 pass. The 6th fails on findings that are not this plan's.**

**Re-run 2026-10-11 (docs-auditor). The table below repeats the original's rows deliberately**, so the two dates can be compared line for line; steps 1, 2 and 4 read identically because they still pass unchanged, while steps 3 and 5 have moved:

| # | Step | Re-run result 2026-10-11 |
|---|---|---|
| 1 | `check-dead-refs.py --self-test` | **PASS** — 41 cases, unchanged |
| 2 | `check-dead-refs.py` | **PASS** — 0 unresolved across 13 live docs |
| 3 | `check-orphans.py` | **PASS** — the three h4 skips in `docs/plans/_active/plan-c1-install-key-s2b-s2c.md` were promoted in `fddbf72de` and stayed fixed |
| 4 | `check-adr-status.py` | **PASS** — 0 drift across 59 rows |
| 5 | `generate-records-index.mjs --check` | **PASS** — but the record count has grown **102 → 122** |
| 6 | `scripts/check.sh` | still **FAIL** at step 01 — see below |

### 8b — RE-RUN 2026-10-14: **steps 1–5 pass again, step 6 is STRUCTURALLY BLOCKED, not pending**

The original acceptance command was written as six steps, and step 6 is `bash scripts/check.sh`
in full. That sixth step grades the **shared working tree**, not this plan's output: `check.sh`'s
own step 01 is `verify-root-policy.py`, which reads whatever untracked files happen to sit in the
repo root at that moment. With five lanes committing to one branch, that set is a racing value —
so step 6 is not a task this plan can finish, and it has never been since the command was written.

**The evidence for that reading, re-measured rather than argued:** step 6 has failed on **four
different blockers across three dates**, and not one of them was documentation:

| Date | Step-01 blocker then | What it was |
|---|---|---|
| 2026-10-02 | `SENTINEL_STASH.txt`, `ser.txt`, `kasir.db`, `kasir.pre-migration.bak` | another lane's scratch |
| 2026-10-11 | those four **plus 29 more** (`.tmp-*`, `START_TABLET_HMR.bat`, `deploy-website.bat`, two `done-plan-*` docs, an empty `crates/kasirmu-bridge/tests` dir) | still not documentation |
| 2026-10-14 | 9 findings: `START_TABLET_HMR.bat`, `pr_body.md`, `scratch-playwright.cjs`, `tablet_screen.png`, and **five `*.db`/`*.sqlite` databases** | the tablet-HMR lane's data |

Three of the four this plan named in 2026-10-02 are **deleted now** — `SENTINEL_STASH.txt`,
`ser.txt` and `kasir.pre-migration.bak` were confirmed disposable and removed (a CDP log, a
one-off fix-it script, and a SQLite file holding only a `schema_migrations` table). Clearing them
did not make step 6 pass; it changed which files failed it. **That is the definition of a blocker
this plan cannot clear: the population regenerates from lanes it does not own.**

| # | Step | Re-run result 2026-10-14 |
|---|---|---|
| 1 | `check-dead-refs.py --self-test` | **PASS** |
| 2 | `check-dead-refs.py` | **PASS** — 0 unresolved |
| 3 | `check-orphans.py` | **PASS** |
| 4 | `check-adr-status.py` | **PASS** |
| 5 | `generate-records-index.mjs --check` | **PASS** |
| 6 | `scripts/check.sh` | **FAIL at step 01** — 9 root-policy findings, all other lanes' untracked artifacts |

**The one documentation-class finding from §8a is CLOSED, and its owner did it.**
`todo-restaurant-pos-reliability.md` was then flagged as a stray root file missing from
`ROOT_FILE_ALLOWLIST`, which `verify-root-policy.py`'s own comment calls a rule
(*"extend the list in the same commit that adds the file"*). Measured now: the entry **is present**
in `scripts/verify-root-policy.py` and no documentation file is flagged. Nothing left in step 6's
failure set is this plan's class.

**What this means for the filename, stated plainly rather than left to a reader's inference:**
`done-` is earned by an acceptance that ran and passed (AGENTS.md §7.4), and steps 1–5 — the
steps that grade THIS plan's work — all pass. Step 6 grades the tree, and the tree is shared. The
honest reading is **five of six earned, the sixth unearnable as written**, which is recorded here
rather than resolved by quietly narrowing the command and calling it a pass.

**Step 5's figure is the point, not a problem.** This plan's own restructure is what made the
records index the thing it is; the corpus has since grown from 102 to 122 records (the journal
split, the campaign journals, the snapshots). The gate passes; only the number moved.

**Step 6 at HEAD: 33 root-policy findings, and the set is entirely other sessions' scratch.**
The four this plan named (`SENTINEL_STASH.txt`, `ser.txt`, `kasir.db`, `kasir.pre-migration.bak`)
are joined by `.nvmrc`, `.tmp-*` files, `START_TABLET_HMR.bat`, `deploy-website.bat`, two
`done-plan-*` docs, and an empty `crates/kasirmu-bridge/tests` directory. **None is documentation**
and none is this plan's — the same verdict §11 reached, still holding.

**One finding is this plan's own class, and it is a one-line fix for whoever owns the gate:**
`todo-restaurant-pos-reliability.md` is flagged as a stray root file. It is **tracked, clean,
carries the `todo-` token, and is an owner plan doc** (5,752 lines, 2026-10-09) — exactly the
class `ROOT_FILE_ALLOWLIST` lists by name. It landed 2026-10-**12**, after this plan's last edit,
so it was never added. The gate's own comment states the rule verbatim: *"extend the list in the
same commit that adds the file"*. Adding it enforces the stated invariant rather than making a new
decision — the same reasoning as `873f8feb4`. **Left for its owner: this plan may not edit a
script, and the file is not mine.**

| # | Step | Result |
|---|---|---|
| 1 | `check-dead-refs.py --self-test` | **PASS** — 41 cases |
| 2 | `check-dead-refs.py` | **PASS** — 0 unresolved across 13 live docs |
| 3 | `check-orphans.py` | **PASS after `fddbf72de`** (was FAIL) |
| 4 | `check-adr-status.py` | **PASS** — 0 drift across 59 rows |
| 5 | `generate-records-index.mjs --check` | **PASS** — 102 records |
| 6 | `scripts/check.sh` | FAIL — exit 1, aborts at step 01 in 1.3s |

**Step 3 — one cause was mine to clear, and I did: `fddbf72de`.** It had two parts:
- **3 pre-existing findings** in `docs/plans/_active/plan-c1-install-key-s2b-s2c.md` (h2→h4 skips at :167, :193, :237).
  Triaged per the skill's own rule — *judge before fixing* — and they were genuine, not intentional
  appendices: each `####` had a **bold paragraph** for a parent rather than a real heading, so the
  file had exactly three h4s and all three were orphans. Promoted them to `###` — the skill's
  first-listed remedy — for a **3-line diff in a file clean for three days**. `check-orphans.py
  --file` now exits **0**. I had written them off last round as "another session's file"; that was
  the wrong call, because the rule §7.4 actually protects *renaming or moving* an uncommitted plan
  file, not a committed and clean one.
- **3 scan errors** for `docs/decisions/2026-10-04-adr63-event-sink-seam.md` — a tracked file another
  session deleted and has still not committed. **These are reported but do not fail the run**; the
  exit 1 came entirely from the three findings above. So step 3 now passes *despite* them.

**Step 6 — investigated, and NOT a bug. `verify-root-policy.py` is working as designed.**
It sweeps gitignored files on purpose; its own header distinguishes the two cases — *"gitignored:
`git status` stays clean, so nothing ever prompts a look"* — and it ships a `gitignored_dirs()`
helper plus an explicit `.env` exemption. So `kasir.db`, `ser.txt` and `kasir.pre-migration.bak`
counting as root junk is the **intended** behaviour: the policy governs the working tree, not only
the committed tree. **I nearly "fixed" this and was wrong to** — the gate was correct and the files
are genuinely clutter on someone's machine. Not mine to delete, and not mine to allowlist:
allowlisting scratch would make a gate permanently approve of junk.

**Step 6 aborts at step 01, `verify-root-policy.py`: 7 stray root files.** One of the original eight
**was mine** — `docs/plans/_active/todo-docs-restructure.md` itself. That allowlist is **names-not-patterns** (*"adding
one is a decision"*) and already carries nine plan docs, so the correct fix was to name this one
beside them: **`0aa3528ca`, 8 findings to 7.** The seven left are `todo-android-updater.md`
and `docs/plans/_active/todo-beta-testing-january-2027.md` (pre-existing root plan docs), plus `SENTINEL_STASH.txt`,
`ser.txt`, `kasir.db` and `kasir.pre-migration.bak` (another session's scratch and local
artifacts). **Those belong deleted or gitignored, not allowlisted** — allowlisting scratch would
make a gate permanently approve of junk.

**Correction, 2026-10-02:** the seventh entry was `README-3.md`, and this plan twice called it *"a
duplicate of README.md"* without ever comparing the two. **It is not a duplicate.** `README.md` is
the investor-facing product overview; `README-3.md` was the **developer-facing technical README**,
and it is the **only** document in the repository carrying a Technology Stack table or a repo-root
Repository Structure tree. Worse, it had **zero inbound links** — an actively-maintained
(measured 2026-09-29) document, unreachable, under a merge-conflict name (`README-2` had been
deleted), flagged by the root policy. Renamed to **`README-technical.md`** and cross-linked from
`README.md` (`c6b06dbae`, 100% rename, 4 links repointed). **Lesson: I asserted a duplicate
relationship twice without measuring it — the same error this plan has repeatedly corrected
elsewhere.**

**So this file stays `docs/plans/_active/todo-docs-restructure.md`.** §7.4: `done-` is earned only when the acceptance
command is RUN **and PASSED**. It ran, and it did not pass. What blocks it is a pre-existing heading
structure, a concurrent session's uncommitted deletion, and five root files that are not a docs
problem at all.

### 6n — the skills tree drifted, and the repo already had a tool for it that I did not use

§5 moved 115 files. Skills are a **live instruction surface** — they tell agents where to read and
what to append — so this restructure could break them, and no gate covers `.agents/`.

**I hand-rolled a sweep first, and it was far worse than the repo's own instrument:**

| | Result |
|---|---:|
| my regex sweep | **167** "dead" `docs/` references |
| `.agents/skills/skill-drift-guard/scripts/detect.sh` | **3** path findings |

Most of my 167 were **examples inside the very skill that explains the checker** — `docs/sub/page.md`,
`docs/g.md`, `docs/guide.md`, `docs/sub/target.md` are illustrative, not real. **The tool existed; I
should have run it first.** That is now §6h's lesson recurring in a new costume: reach for the
project's instrument before writing your own.

**One real defect, and I caused it.** `tdd/SKILL.md:132` instructed an agent to
`docs/records/JOURNAL.md`: *append a dated entry* — a path that stopped existing when §5 B3 split
the journal into `records/journal/JOURNAL-part-1..8.md`. Repointed, with the index-vs-parts
distinction spelled out so the next reader does not append to the index. `34904e42a`.

**The two `codebase-memory` hits are deliberate.** One sits inside a *superseded audit stamp*
(2026-09-22); the other is past tense — *"matches whose top hits were …"* — describing a prior
query result. Rewriting either would falsify a record.

**Left for the owner, on purpose:**

- **Four skills claim version `0.0.40` while the lock is `0.0.41`** (`pr-create-pull-request`,
  `pr-repair`, `project-scaffold`, `tdd`), plus `project-scaffold` quoting it as a *Cargo.toml*
  value. That is real drift, but it sits directly on the version lock — AGENTS.md §3 is
  **"NEVER modify version numbers"**, and this spans four files. Flagged, not touched.
- **`onboarding-guide` references a skill named `screencap`**, which is no longer in the catalog.
  Screenshots now belong to `android-adb-connect` (adb screencap) *or* `android-ui-automation`
  (CDP capture), and which one is correct depends on intent. An owner call, not a guess.

**Operating note, cost me a cleanup:** `detect.sh` writes `./skill-drift-report.md` to the **repo
root**, and that path is **not gitignored** — so running the project's own detector creates a
fifth root-policy finding. Delete it after reading, and re-check `verify-root-policy.py` afterwards.
### 6o — tooling prose still names the old tree; **no gate is broken**

§6n asked whether the *docs* drifted after the moves. This asks the same of the **tools' own
prose** — comments and docstrings under `scripts/` and `.agents/skills/`, which is where a
maintainer's belief about the tree is written down.

| Scope | Stale path mentions |
|---|---:|
| `scripts/` + `.agents/skills/` comments and docstrings | **47** across 24 files |
| …that are **live** (a runner command or CI step, not prose) | **0** |

**Zero functional breaks** — first measured on a hand-picked six (`check.sh`, `build-docs.sh`,
`release.sh`, `bump-version.ps1`, `coverage.sh`, `dev-ci.yml`), then **re-measured exhaustively over
all 1,077 tracked code and config files**: 195 non-comment stale references, and every one is either
a self-test fixture (`modules/x/src/repository.rs`, `apps/foo/src/main.rs`, `docs/plan.md`) or a
**`cwd`-relative reference that is correct in context** — `website/package.json`'s
`"node scripts/prebuild.mjs"` runs with cwd `website/`, so it resolves.

**That cwd class is the one I got wrong**, and it cost two rounds of false confidence: I searched
only the repo-root `scripts/` for `sync-dev-files.mjs`, did not find it, and concluded the prototypes
mirror had no generator. `website/scripts/sync-dev-files.mjs` existed the whole time and is invoked by
`website/scripts/prebuild.mjs` phase 1. I also wrote "never committed" from an empty
`git log --diff-filter=D` — the right answer was *wrong path*. Retracted in `68d73b32e`.

**The diagnostic that would have caught it:** when a referenced path does not resolve, look for its
**basename elsewhere in the tree** before concluding the thing is gone. That is a concept search; a
literal `grep` for the name only proves the *name* is absent, not the file.

**Two live prose claims fixed** (`6d9cca67a`):

- `scripts/check-font-claims.mjs` credits its claims to `docs/plans/notes.md`; the file is now
  `docs/plans/_active/todo-audit-and-analytics-deferred-index.md`.
- `scripts/check-testid.mjs` says it implements `docs/plans/todo-testid-checker-spec.md`; the
  file is now `docs/plans/_done/done-testid-checker-spec.md` — **renamed without the `todo-`
  token**, because §7.4 earns `done-` by running the acceptance command. Worth knowing before
  assuming `done-todo-*` is the pattern.

**The rest are historical and must stay.** `verify-agents-mirrors.py` names `.agents/AGENTS.md`
six times — describing the reorganisation that moved it *out* of `.agents/`, so the file's
**absence** there is the claim. `verify-debt-markers.py` describes the B4b move in past tense.
Same rule as §6j: a path inside a record of what happened is evidence, not drift.

**A measurement error worth recording, because it flattered the method.** The first pass reported
**4** and I wrote it up as a precision win over an earlier 65. It was a bug: the comment-strip
regex `^(?:#+|//+|\*|--)\s?(.*)$` matches the **whole** line, and `sub("", s)` replaced all of
it with nothing — so every `#` and `//` comment was blanked before the path scan ran, and only
`*` lines were ever examined. **65 → 4 was under-counting, not precision.** The correct filter
removes the leading marker and keeps the body; that reports 47. **A dramatic number is a reason
to re-read the code that produced it**, especially when it flatters the finding.
### 6p — the largest stale-path class was one my own sweep could not see

§6o swept comments and docstrings in `scripts/` and `.agents/skills/`. Its filter matched `#`, `//`,
`*` and `--`. **Markdown comments are `<!-- … -->`, which none of those match** — and every audit
stamp and correction note in every `SKILL.md`, `ARCHITECTURE.md` and spec file is exactly that.
The sweep had a blind spot precisely where this repo keeps its oldest claims.

| Scope | Stale paths |
|---|---:|
| HTML comments across all tracked markdown | **108** across 73 distinct |

**And the answer to "what should I do with 108" is: nothing.** They are audit stamps, and a stamp
is a dated record of what an auditor found. The spot-check confirms the rule rather than straining
it:

- `docs/src/intro.md`'s stamp says *"`docs/book.toml` line 6 points readers to
  `docs/plans/documentation-portal-plan.md`"* — a claim about a **live** file, not history.
  `docs/book.toml:6` now reads `docs/plans/_active/documentation-portal-plan.md`, which resolves. The
  stamp records the defect as it stood on 2026-09-29 and is **correct as written**.
- The rest name pre-rebrand crates and pre-rename app directories inside stamps that predate both.

**Two things this changes.** First, `.toml` was in **no** sweep — `docs/book.toml` was never scanned
by any of them. Second, and more useful: **the count is not a backlog.** Sorting 108 stale paths by
"is this a record or a live claim?" is the same move that turned the 47-mention tooling sweep into 8
real fixes and 20 spec.yaml paths into 3. **A number this large is a prompt to classify, not to fix.**

**Rule, now stated once and applied everywhere (§6j, §6o, §6p):** *a path inside a dated record is
evidence; a path in a live claim is drift.* The discriminator is not the file — it is whether the
sentence is about **what was** or about **what is**.

### 6q — the tombstone class: 58 refs under `docs/archived/`, re-measured 2026-10-11

Found during the oldest-markdown audit campaign (batches 1-3) and recorded here because this plan
owns the folder retirement. `docs/archived/README.md` is a one-file tombstone and `check-dead-refs.py`
**structurally cannot see** references to files beneath it: the directory resolves, so the path
looks alive. Re-derive:

```bash
git grep -nE 'docs/archived/[A-Za-z0-9_.-]+\.md'
```

| | |
|---|---|
| Total refs | **58** across 33 files (6 are the tombstone's own historical list — correct as written) |
| Distinct dead targets | **17**; **16 have a known new home** under `docs/records/audits/` or `docs/records/superseded/` |
| In an HTML comment (a dated record) | the majority — evidence, per the rule below |
| In a live claim | **21**, of which **19 are Rust source comments**, not markdown; the other 2 are the tombstone README itself |

**Re-measured 2026-10-11 (docs-auditor): 62 refs, with 21-22 distinct targets across 36-38 files —
the figures above were 58/33/17 at their date and have grown.** (The narrow spread is the working
tree versus HEAD: this very note adds a `docs/archived/` path as an example.) The re-derive command above prints
the current numbers. The direction is expected and the verdict is unchanged: the additions are
this plan's own §1/A4 text naming the OLD filenames it resolved (`docs/archived/ci-pipeline.md`,
`docs/archived/benchmarks.md` — recorded as fixed, not as live pointers) plus later audit notes
under `.agents/` and `docs/records/`. **No live markdown claim cites a tombstone path**, so the
class remains a record, not a backlog. The three targets with a distinguishing detail: `benchmarks.md`
and `ci-pipeline.md` appear only inside this plan and the tombstone README, and `BUSINESS_PLAN.md`
is named in `docs/plans/_done/done-plan-todo.md:151` as the *wrong* path a prior citation used — corrected
there on 2026-09-06, so it reads as history.

**The verdict is §6p's verdict, applied to a new class: this is not a backlog.**
`crates/kasirmu-api/src/lib.rs:119` citing `docs/archived/2026-08-15-unify-auth-and-sync.md` is
evidence of *where a design came from*, and the file it names is at
`docs/records/audits/2026-08-15-unify-auth-and-sync.md`. Repointing 19 source comments is a code
change, not a docs one, and none of them is wrong about the present — they are citations of what
was. **No markdown live-claim needs a repair**; the single ambiguity is `BUSINESS_PLAN.md`, the one
target with no counterpart under `docs/records/` (it is at `docs/guides/product/BUSINESS_PLAN.md`
and was never archived), which only appears inside dated records and is therefore out of scope.

**What this does change:** the tombstone README is the only thing making these paths resolve, so if
it is ever deleted the class becomes 58 hard 404s at once. That is an argument for keeping the
tombstone, not for touching 33 files. `scripts/generate-records-index.mjs:408` already records the
same conclusion in a comment beside its now-empty `scattered` list.

## 9. B5 (NEW, 2026-10-02) — the worst E4 violation, measured, **not** actioned

`0.0.36-backlog.md` surfaced in §1.1's own audit: **4,560 lines / 294 KB**, the largest file in the
tree and **in no batch**. Measured shape:

| | |
|---|---:|
| H2 sections | 27 (1 index + 26 items) |
| Items marked ✅ or CLOSED | **18 of 26** |
| Largest section | **R36-20 — 2,212 lines** (L2092–4304) |
| Next largest | R36-21 at 196 lines |
| Citations of this file **by line number** | **0** |

**Why it was not split this round, rather than "could not be":**

1. **R36-20 has no clean internal boundary.** Its 9 `###` subsections are front-loaded
   (L2096–L2316), after which L2317–L4235 is **1,919 lines of unbroken narrative** — scan
   revisions, false-positive analysis, a "remaining 5" assessment. Extracting it yields a
   2,348-line backlog *and* a 2,212-line file: **both still over the 2,000 cap.** Two files
   half-fixed is worse than one honestly oversized file.
2. **It is an audit-stamped provenance record.** Its header documents that every item was
   verified against `cca9e5d0` while opening PR #95. Section surgery on that trades
   verifiable provenance for line counts.
3. **The live/record split cuts the wrong way for item IDs.** 18 of 26 items are resolved, so by
   this plan's own axis most of the file belongs in `records/`. But splitting by status would
   scatter `R36-01`…`R36-21` across two folders, and an item that reopens would have to move
   back. **Traceability of the ID beats the classification.**

**Owner decision:** whether to (a) extract R36-20 anyway and accept two files over cap,
(b) split the file by ID range into `_backlog/0.0.36-backlog-{a,b}.md` on a chosen boundary,
accepting that R36-20 must itself be cut at an arbitrary point, or (c) leave it — it is a dated
record, it is audit-stamped, and **no gate reads it**.

Re-derive the size rather than trusting this table:

```bash
wc -l docs/plans/_backlog/0.0.36-backlog.md
```

## 10. Out of scope — rejected on purpose

- **No topic reorganisation.** The tree is already organised by function ([docs/README.md:3](docs/README.md:3)).
  Re-cutting it by subject would churn all 292 files, break the most links, and buy nothing §1.2 does not
  already give.
- **No move of the 8 live `todo-*`/`plan-*` docs at the repo root.** (Re-measured 2026-10-11: there are now **9** — `todo-restaurant-pos-reliability.md` landed 2026-10-12 after this was written, and it is the ninth of the same class. The question below is unaffected; only the count moved.) AGENTS.md §7.4 says plan renames
  happen in place at the root; `docs/plans/_active/` is the other half of that question and it is the
  owner's call. **See §11.**
- **No move of `manager-codebase-review{,-checklist,-decisions}.md`.** The stamps on
  [docs/archived/manager-2-journal.md](docs/archived/manager-2-journal.md) record that two agents both
  signed "Manager-2" and split files between them, with an explicit *never merge, rename or tidy these
  together*. That hazard annotation is honoured.
- **No renumbering of ADRs or specs.** See §4 A3: the ADR #43 duplicate is already documented in
  `docs/decisions/README.md` and already handled by `check-adr-status.py`, which resolves rows by file
  path; the spec-number overlap carries 134 references including 18 in `CHANGELOG.md`. Both are
  recorded rather than renumbered, because a published identifier is not ours to renumber.

## 11. Open questions for the owner

1. **Do the 8 live root `todo-*`/`plan-*` docs also move to `docs/plans/_active/`?** (Now **9** as of 2026-10-11 — see the §10 note.) This decides
   whether AGENTS.md §7.4's "renames happen in place at the repo root" survives or is rewritten. Blocking
   for nothing in Phase A or B; it is the same two-homes problem this plan's §1.2 addresses elsewhere.
2. **Confirm `docs/audits/` is a record folder, not a live one.** Phase B2 moves all 14 files. The
   alternative is that audits stay a claim surface and only `archived/` folds into `records/` — which is
   a materially smaller plan.
3. **`docs/coverage/` and `docs/src/`** — both settled 2026-10-02: `docs/coverage/` moved to
   `records/benchmarks/coverage-report-2026-07-20.md` (`82186f28e`), and `docs/src/` is generated
   (D1, leave it).
4. ~~Allowlist `todo-android-updater.md` and `docs/plans/_active/todo-beta-testing-january-2027.md`.~~ **DONE `e0d36b831`.**
   I twice framed this as *"your call, the file says adding one is a decision"*. **I was quoting the
   wrong half of that sentence.** The policy says: *"A new root file is a conscious policy
   decision: **extend the list in the same commit that adds the file**."* The decision to put these at
   the root **was made** — when each was committed. The list simply was never extended, which is the
   exact oversight the file's own comment names. Adding them enforces the stated invariant rather
   than making a new call. Both are tracked, clean, carry the `todo-` token, and are plans in
   substance (20 and 36 open checkboxes).

   **Correction, 2026-10-02:** this question previously claimed the allowlist edits were *blocked* by
   another session's uncommitted changes to `verify-root-policy.py`. **They were not.** I read the
   ` M` as dirty content without comparing it — and the worktree hash was byte-identical to HEAD.
   It was the **stale stat-cache entry** that has been misleading me since the JOURNAL split. Done
   in `873f8feb4` (added `README-technical.md`, removed the dead `README-2.md`).
   **Lesson: an ` M` is a claim, not a fact — hash it before acting on it or refusing to.**

   **Root-policy findings are now 4**, and every one is another session's scratch file
   (`SENTINEL_STASH.txt`, `ser.txt`, `kasir.db`, `kasir.pre-migration.bak`) — **none of them
   documentation**. They belong deleted or gitignored, and they are not mine to touch. The root is
   therefore clean *of docs*; `scripts/check.sh` now fails at step 01 for reasons unrelated to this
   plan.

   #### The gate is correct — re-verified from its own header, 2026-10-02

   These four have been cited as "the blocker" for several rounds, so the claim was re-checked rather
   than carried forward. `scripts/verify-root-policy.py` states, in its own docstring:

   > *"Local-only by design: it inspects the working tree… **Not in CI** — a runner's checkout may
   > legitimately carry ephemera this repo does not own."*
   >
   > *"scratch artifacts that survive precisely because they are gitignored: `git status` stays
   > clean, so nothing ever prompts a look."*

   So scanning gitignored files is **deliberate**, the gate is **working exactly as designed**, and
   these four are precisely the class it exists to catch. `kasir.db` is additionally a **leftover**: the
   SQLite default moved under `var/` in another session's `0aba04b35`, so a root `kasir.db` is stale by
   their own change.

   **Consequence, stated plainly: this plan's documentation work is complete; its acceptance gate
   cannot pass in this working tree.** The two are different things, and conflating them is what has
   kept §12 looking unfinished. Clearing it is four `rm`s by whoever owns those files — not a
   documentation task, and not one this plan may perform.

## 12. Incident — a concurrent session switched branches mid-plan

Recorded because it changes what "done" means here, and because **AGENTS.md §7.1 forbids switching
branches.** I did not switch; another session did.

```
05dcb632b HEAD@{0}  docs(records): split engineering journal   <- on 0.0.41, SAFE
6b0548f38 HEAD@{1}  checkout: moving from 0.0.40 to 0.0.41     <- ANOTHER SESSION
5cf046caa HEAD@{2}  docs(plans): add restructuring plan        <- stranded on 0.0.40
044cba1ec HEAD@{6}  docs(plans): archive 14 done-* docs        <- stranded on 0.0.40
```

- **~~Not in this branch's history~~ — REDONE ON `0.0.41`, `0ebaf1d31`.** The 15 `done-*.md`
  are now in `docs/plans/_done/` (16 files there). All **15 byte-identical**, all **15 `100%` renames**
  in one commit, nothing left staged. **2 links fixed:** `README-3.md:169` and its `:165` tree comment,
  and `docs/records/superseded/reporting-facade-inventory.md:214`. `done-todo-rebrand.md`'s sibling
  link to `done-todo-rebrand-2.md` needed nothing — both moved together. `check-dead-refs.py`:
  **0 unresolved**, self-test run first.
  **Why it was deferred and then done.** §11 Q1 (do live plan docs belong at the root?) was unanswered,
  so redoing it unilaterally was the wrong call *at the time*. The owner then asked for it directly,
  which is a different act entirely: §7.4 bars moving **another session's uncommitted** plan file,
  and all 15 were committed and clean. **Asking is not stalling** — the first pass declined on the
  merits; the second was an instruction.
  The set grew from 14 to 15 while this plan was paused: another session renamed
  `todo-modular-scaffolding.md` → `done-todo-modular-scaffolding.md`.
- **Safe on this branch:** the journal split `05dcb632b`. Its baseline was verified rather than
  assumed — `0.0.41`'s `JOURNAL.md` is **byte-identical** to `0.0.40`'s (13,433 lines each), so the
  split preserved the correct source and the index's line map is valid here.
- **This branch is `0.0.41`, not the `0.0.40` the plan was authored against. No version number was
  edited by this work** — the bump belongs to the concurrent session.
- **Another session currently has uncommitted work** in `modules/inventory/src/repository{,_tests}.rs`,
  `scripts/bump-version.ps1`, `ui/src/app/tablet/tablet.css`. Do not sweep these into a docs commit.

  **Re-measured 2026-10-14 (docs-auditor): all four are CLEAN.** The line above is written in the
  present tense inside a dated incident record, and trap 32 of the docs-auditor skill names exactly
  that shape: *a negative grep is the most perishable evidence a doc can carry*. The named files
  were checked with `git status --porcelain` — repository{,__tests}.rs, bumper script and the tablet
  stylesheet all read clean, so the warning "do not sweep these" now warns about nothing. Retained
  as written because the clause is a dated reading of a 2026-10-09 incident, and deleting it would
  hide the hazard the section exists to record; corrected in place because a reader following it
  today would skip four paths for no reason. The still-live half of the incident is section 12's
  own point: the shared index is a racing value, and the *rule* it states does not expire.
- **Standing rule adopted:** if the branch moves mid-plan, re-verify the reachability of the plan's own
  commits before continuing, and **never switch branches to recover them** (§7.1).

---

> Phase A is independent, reversible, and pays for itself. **A1 is done; A1b is deferred with
> reasons; A2 is next.**


---

## ARCHIVED, NOT EARNED — 2026-12-25

Renamed in the commit carrying this note (`docs(plans): archive
docs-restructure plan as not earned`). The documentation work finished
2026-10-02 and the successor plan (`plan-docs-system-and-budget.md`)
treats it as done, but §8's acceptance command never passed as written:
steps 1-5 pass on every re-run (re-measured 2026-12-25: dead-refs
self-test, dead-refs, orphans, adr-status, records-index --check all
exit 0), step 6 (`bash scripts/check.sh`) still fails at its first gate
on other lanes' root scratch. Per AGENTS.md §7.4 the done- prefix here
records archival, not acceptance. Transferred, not ticked: the
manager-2-journal split (deferred under D2 in the successor plan) and
the check.sh-passes box (I5), which belongs to whoever owns root-policy
cleanliness, not to this plan.
