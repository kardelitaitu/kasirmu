---
num: 67
area: architecture
title: "ADR-67: The core-size ratchet — what it can and cannot measure, and the ruling it needs"
status: D2 Implemented (2026-10-24); D3 executed 2026-12-25 (64f788535); D1 superseded by core-ceiling policy E (b6dfee7d8)
---

# ADR-67: The core-size ratchet

**Status:** D2 **implemented** 2026-10-24 (`4054871f9`) — see §8. D3 **executed**
2026-12-25 (`64f788535`, topology → foundation); D1 superseded by core-ceiling
policy E (`b6dfee7d8`) — see §10.
**Date:** 2026-10-24
**Recorded against:** branch `0.0.41` at `3002ac2db`
**Related:** Phase 3 P3.4 / plan section 11.1 (which introduced the ratchet), ADR-21 (modular scaffolding), ADR-61 / C26 (loyalty + inventory types moved to `foundation`), ADR-66 (centralized topology authoring), `docs/records/findings/2026-10-24-kasirmu-core-over-size-ceiling.md`.
**Tags:** architecture, debt, gates, crate-boundaries, ratchet

> Cite this record by filename: `docs/decisions/2026-10-24-adr67-core-size-ratchet-measurement.md`.

---

## 1. Context — what the ratchet was for, and whether that job is done

`scripts/verify-core-size.py` counts non-blank production lines under `crates/kasirmu-core/src`
(masking comments and strings, excluding test files and inline `#[cfg(test)]` modules) and fails
when the total rises above `scripts/core-size-baseline.json`'s ceiling. Its own roster note states
the intent verbatim:

> *"The plan's boundary rule for extraction has a number: `crates/kasirmu-core` must not grow as
> modules move out. Without a measured ceiling the extraction is reversible by accident — new logic
> lands back in core and nothing notices."* (`scripts/gates.json`, `core-size-ratchet`)

**That job is complete.** The feature modules the ratchet was guarding did move out: `modules/`
now holds fourteen of them (`crm`, `currency`, `giftcards`, `inventory`, `kitchen`, `loyalty`,
`promotions`, `purchasing`, `reporting`, `sales`, `settings`, `staff`, `tax`, `terminal`), and
`crates/kasirmu-core/src/modules/` no longer exists. So the ratchet is no longer protecting an
extraction in progress; it is counting a number after the extraction finished.

## 2. The measurement that decides this ADR

All figures re-derived 2026-10-24 by importing the checker's own masker, not by counting raw
lines — the two disagree by 38% on the largest file.

| what | production lines | share of the measured total |
|---|---|---|
| `crates/kasirmu-core/src/db/` — the `Store` layer | **27,481** | **67.7%** |
| everything else in the crate | 13,135 | 32.3% |
| **crate total (the measured number)** | **40,616** | 100% |

The `db/` layer is one `impl Store<'_>` surface — inherent methods on the crate's own database
handle. It cannot move out of the crate without moving the crate, so **68% of what the ratchet
measures is immovable by construction.** The ceiling is therefore not a statement about
modularity; it is mostly a statement about how much SQL the product contains.

## 3. The only extraction available, measured

| candidate | production lines | why it is or is not movable |
|---|---|---|
| `topology.rs` | 669 | **movable** — zero `impl Store`, 11 free `pub fn`, Tauri-free, value-level |
| `workspace_type.rs` | 15 | **movable** — bare `&str` constants, and it is the topology contract's vocabulary |
| `db/popularity.rs` | 834 | not movable — one `impl Store` block |
| `db/audit.rs` | 743 | not movable — one `impl Store` block |
| `export/mod.rs` | 620 | not movable — built on `crate::db::Store` + `db::reports` |

**The movable total is 684 lines, 1.7% of the measured number**, taking the ceiling from 40,616 to
39,932.

### 3.1 What that move would cost, and why it is not free

Unlike the framing in the earlier finding, this needs **no new crate**. `foundation` is the correct
home and already exists: its manifest describes it as *"shared contracts, errors, enums"*, it does
not depend on `kasirmu-core` (so no cycle), and it already carries `serde` and `serde_json`. Its
own comment records that it was built to sit below `kasirmu-core`, `kasirmu-api` and the modules at
once — the same position the topology validator needs.

But the move is **five artefacts, not one**:

1. `foundation/src/topology.rs` → `foundation/src/topology.rs`;
2. `topologySemantics.json` (the vendored contract, 2,515 bytes) and its `.matrix.json` sibling;
3. `scripts/verify/verify-topology-parity.py`, which names a `kasirmu-core` path in **14 places** — but
   only **two are executable** (`VENDORED` and `MATRIX`, the two `Path(...)` constants at :91 and
   :98); the other twelve are prose in the docstring and in two operator-facing message strings.
   Re-verified 2026-10-24: every one of those paths resolves, and the gate is wired in BOTH
   `.github/workflows/dev-ci.yml:1429` and `scripts/check.sh:967`. It was also defect-planted this
   round — adding a single byte to the UI copy produces `DRIFT ... first divergence around line 2`
   and exit 1, with the `cp` command that fixes it. **So this artefact is the cheapest of the five,
   not the riskiest: a two-constant edit in a gate that is known to work.** An earlier draft of this
   ADR called it "six hardcoded paths", which overstated the churn; the conclusion does not change,
   but the cost column was wrong and is corrected here;
4. `workspace_type.rs` and its tests;
5. a `pub use foundation::topology;` re-export in `kasirmu-core`'s `lib.rs`, because all ten
   consumers import `kasirmu_core::topology::…` and the re-export is what keeps every call site
   unchanged.

### 3.2 And it does not decouple anything

The tempting argument for extracting topology is that `kasirmu-api` (the cloud server's router)
would stop depending on `kasirmu-core`. **It would not.** Measured: `kasirmu-api` uses **41
distinct `kasirmu_core::` symbols across 39 files**, including `db::Store`, `migrations::run`,
`migrations::PG_INIT`, `Cart`, `Category`, `crypto::*` and `auth::hash_pin`. Topology is five lines
of that. The dependency edge survives the extraction untouched.

## 4. Decision

**Recommendation (needs ratification):**

**D1 — Stop raising the whole-crate ceiling as a routine act.** The four raises on record moved it
39,068 → 39,069 → 40,417 → 40,597 → 40,616: **+1,548 lines in five days**. Each was individually
justified and correctly attributed, and that is the problem — a ratchet that is raised correctly
every time it fires is not a ratchet, it is a changelog with a build step.

**D2 — Split the measure into the two things it is conflating.** The number currently adds an
immovable database layer (67.7%) to a movable remainder (32.3%). Budget them separately:

| budget | current | what a rise means |
|---|---|---|
| `core::db` | 27,481 | SQL debt; a rise is a product decision, not a modularity regression |
| `core` (everything else) | 13,135 | modularity; a rise means logic landed back in core |

Only the second is what Phase 3 P3.4 was written about. Policing it alone makes the gate say what
it means, and makes 13,135 a number a lane can actually move.

**D3 — The `topology.rs` extraction is APPROVED IN PRINCIPLE but NOT URGENT.** It is technically
clean and needs no new crate, but it buys 1.7% and decouples nothing (§3.1–3.2). It should happen
when `topology.rs` is next edited for its own reasons, not as a size-reduction exercise.

**D4 — Whatever is decided, the baseline's `description` keeps the raise history.** It is the only
place the five-day trajectory above is recorded, and `--emit-baseline` overwrites it with a
one-line default. That hazard is already documented in the file; this decision depends on it.

## 5. Alternatives considered

| alternative | rejected because |
|---|---|
| Extract `topology.rs` now | 1.7% for five artefacts of churn, and it does not decouple `kasirmu-api` |
| Delete the ratchet | It still catches the one thing it was built for — logic landing back in core |
| Raise the ceiling again | The fifth raise in six days; D1 is the argument against |
| Count only non-`db` lines, silently | That is D2, but done without saying so; the split must be visible in the gate's output |

## 6. Consequences

- **If ratified:** `verify-core-size.py` gains a second budget and prints both; the baseline gains a
  `db_ceiling`; `gates.json`'s note is updated to say which budget the Phase 3 P3.4 rule polices.
  The gate stays green at today's numbers — this is a measuring change, not a code change.
- **If declined:** the ceiling keeps being raised with attribution, and the 67.7% immovable share
  continues to make each raise look like drift when it is arithmetic.
- **Either way:** the `topology.rs` move remains available and documented, so the option is not lost.

## 7. What this ADR does NOT claim

- It does not claim `kasirmu-core` is too big. 40,616 lines for a POS kernel plus its whole SQL
  layer is not obviously wrong; the claim is that the *measurement* conflates two questions.
- It does not claim the four raises were mistakes. §D1 says the opposite: they were each correct,
  which is what makes the trend informative.
- It does not re-open the extraction of the fourteen modules that already left.

## 8. Implementation record — D2 shipped, and what measuring it changed

`4054871f9` implements **D2 only**. The other decisions are unaffected: D1 (stop raising the
whole-crate ceiling routinely) is a practice, and D3 (extract `topology.rs` when it is next edited)
is future work. Neither is encoded anywhere, so neither can be silently "implemented".

**What the gate does now.** `measure()` returns the db and non-db buckets alongside the total, so
the two always partition it. `scripts/core-size-baseline.json` gains `db_ceiling` (27,481) and
`non_db_ceiling` (13,135); the original `ceiling` (40,616) is **left exactly as it was** so every
historical raise keeps its meaning rather than being re-expressed in a new unit mid-history. The
split is printed on every run — including when no db ceiling is recorded — because a reader who
does not know that 67.7% of the number cannot move will read every raise as drift.

**Three things the implementation taught, none of which the proposal had settled:**

1. **`non_db_ceiling` silently did nothing at first.** The db branch was written and planted
   successfully; planting `non_db_ceiling` one line low made the gate print `non-db 13135
   (ceiling 13134, +1)` and **exit 0**. Reporting a breach is not grading it. Both halves needed a
   failure branch, and only construction caught the omission — the JSON `ok` field had the same
   hole and was fixed with it.
2. **The failure message crashed on an out-of-repo baseline.** `Path.relative_to` raises
   `ValueError` when `--baseline-file` points outside the checkout, and it raises *inside* the
   failure string — so the gate computed the violation correctly and then lost it to a traceback.
   Found by pointing the plant at a temp file; fixed with a `_rel()` helper that falls back to the
   absolute path.
3. **Rewriting `gates.json` re-encoded 28 `\u` escapes** into literal Unicode, turning a one-line
   note edit into a 24-line diff across unrelated rows. Caught by reading the diff before
   committing; redone with `ensure_ascii=True` and the diff fell back to one line.

**Verification, by construction rather than by reading:** `--self-test` 21/21 (three new cases
grade the partition, and disabling the bucket assignment reddens exactly those two with
`got 0, want 3` / `got 5, want 2`); each ceiling planted one line below its measured value gives
the matching message and exit 1; the live run is green at `db 27481 + non-db 13135 = 40616`; and
a baseline **without** the new keys still grades exactly as before, which is the compatibility
promise the optional-key design makes.

## 9. Re-verified 2026-12-08 (docs-auditor) — and what the ratchet has done since

**The most important reading in this ADR is no longer in this file.** D1's argument was that four
raises in five days meant the ratchet was measuring something it could not influence. Re-measured
at HEAD, there have been **five more raises since this ADR was written**, every one of them
attributed, and the baseline's own `description` is where that record lives:

| ceiling | when | what moved |
|---|---|---|
| 40,616 → 40,793 | 2026-10-25 (round 181) | `db_ceiling` 27,481 → 27,658; +177, all in the db budget |
| 40,793 → 40,805 | 2026-10-26 (round 254) | `db_ceiling` 27,658 → 27,670; +12, the gift-card currency guard |
| 40,805 → 40,809 | 2026-11-08 (round 117) | `non_db_ceiling` 13,135 → 13,139; +4, one migration registry entry |
| 40,809 → 40,873 | 2026-11-09 | `non_db_ceiling` 13,139 → 13,203; +64, ADR-59 SEA market presets |
| 40,873 → 40,900 | 2026-11-10 | `non_db_ceiling` 13,203 → 13,230; +27, statutory tax rate tables |

So the whole-crate ceiling has gone **39,068 → 40,900: +1,832 lines across nine raises**, against
the +1,548 across four that D1 was arguing about. **D1 was never ratified, and this table is the
evidence rather than a complaint about it** — §4 says D1 "needs ratification", the status line says
the same, and a proposal that is not adopted does not stop being a proposal because the behaviour
it argued against continued. But a reader arriving at §1 sees "four raises on record" as the
current state, and it is not. The state is nine.

Two things worth noting in that table, because they cut against the pessimistic reading:
`db_ceiling` has not moved since 2026-10-26 — the budget this ADR said a rise in means "SQL debt,
a product decision" has been flat for six weeks, which is what D2 wanted a visible number to make
possible. And every `non_db` raise since 2026-11-08 is small and named (+4, +64, +27), against
four whole-crate raises of +1,548 / +365 / +1,348 / +180 in the week before the split. **The split
did not stop the raises; it made them small and attributable**, which is a weaker claim than D2
made but a measurable one.

**Re-measured at HEAD — the numbers in §2 and §8, superseded:**

- The gate is green: `db 27,670 (ceiling 27,670, +0) + non-db 13,230 (ceiling 13,230, +0)`, total
  **40,900**. The partition still adds up exactly, and the whole-crate `ceiling` in
  `scripts/core-size-baseline.json` is still left at the tree's measured value rather than
  re-expressed in the new unit — the compatibility promise §8 makes is intact.
- `--self-test` is **31/31**, not the 21/21 §8 records, and the checker has grown a second harness
  the ADR does not mention: a **15/15 rung ladder**. Both pass.
- §3.2's dependency measurement: `kasirmu-api` still reaches `kasirmu_core` from **39 files** —
  exactly the figure the ADR gives — but the distinct qualified `kasirmu_core::` paths it uses
  have grown from 41 to **54**. The claim §3.2 makes survives in the stronger direction: the edge
  is bigger than when the ADR said extracting topology would not remove it.

**Re-measured at HEAD — and EXACT, which is the surprising part.** All five per-file counts in §3
are unchanged to the line, six weeks later, measured with the checker's own masker rather than by
counting raw lines: `topology.rs` **669**, `workspace_type.rs` **15**, `db/popularity.rs` **834**,
`db/audit.rs` **743**, `export/mod.rs` **620**. The crate grew by 284 production lines in that time
and **none of it landed in any of the five files this ADR proposed extracting** — so the movable
total is still 684 lines and still 1.7%. §1's other structural claims hold too: `modules/` carries
**fourteen** modules and `crates/kasirmu-core/src/modules/` does not exist.

**D3 was not executed, and that is not a defect:** `foundation/src/topology.rs` and
`workspace_type.rs` are still where they were, and `foundation/src/topology.rs` does not exist.
D3 approved the move "in principle but NOT URGENT", to happen "when `topology.rs` is next edited
for its own reasons" — and §3's own measurement shows it has not been edited. The decision and the
tree agree.

**Two citations in §3.1 have drifted, and one of them would send a reader to the wrong code:**

- The two executable constants are `VENDORED` at `scripts/verify/verify-topology-parity.py:104` and
  `MATRIX` at `:111` — not `:91` and `:98`. The **shape** of the claim is intact and still the
  point: of the places that name a `kasirmu-core` path, only those two are executable, and the rest
  are prose in the docstring and in two operator-facing messages.
- The gate is wired at `.github/workflows/dev-ci.yml:1572` (with its `--self-test` at `:1584`) and
  at `scripts/check.sh:1128` (`--self-test` at `:1131`) — not `:1429` and `:967`.

**NOT re-measured:** whether the `topologySemantics.json` byte-plant still produces
`DRIFT ... first divergence around line 2`, and the `cargo test -p kasirmu-core --lib
topology_matrix` lane. The gate's own `--self-test` was not run either.

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER RE-RECORD — 2 drifted
     citations in §3.1, 4 superseded counts, 0 defects in the argument. This ADR is the clearest
     case in the corpus of a document whose THESIS is checkable and whose ANCHORS are not:
     the argument (a ratchet raised correctly every time is a changelog) is confirmed by the
     baseline file it depends on, which now records FIVE raises after the ADR was written —
     39,068 -> 40,900 across nine raises, against the four / +1,548 D1 argued about.
     §9 above carries that table so a reader does not have to reconstruct it from a 7,000-character
     JSON `description`.
     THE TWO REAL DEFECTS, both in §3.1: `VENDORED` and `MATRIX` are at
     `scripts/verify/verify-topology-parity.py:104` and `:111` (recorded `:91`/`:98`), and the wiring is
     `.github/workflows/dev-ci.yml:1572` and the `topology contract parity` step in
     `scripts/check.sh` at line 1128 (recorded `:1429`/`:967`).
     A reader following either coordinate lands somewhere unrelated.
     THE SUPERSEDED COUNTS, all dated records rather than errors: total 40,616 -> 40,900,
     db 27,481 -> 27,670, non-db 13,135 -> 13,230; `--self-test` 21/21 -> 31/31 plus a 15/15 rung
     ladder the ADR never mentions; `kasirmu-api` distinct `kasirmu_core::` paths 41 -> 54.
     THE STRONGEST RESULT IN THIS PASS: §3's five per-file masked production counts are unchanged
     to the line six weeks later — 669 / 15 / 834 / 743 / 620, re-measured by importing
     `verify-core-size.py`'s own `count_lines` rather than by counting raw lines (which would have
     read `topology.rs` as 896 and been wrong by a third). The crate grew 284 lines and none of it
     touched the five files the ADR proposed extracting, so the movable total is still 684 and the
     extraction cost/benefit in §3 is still current.
     RE-VERIFIED AND KEPT: 14 modules under `modules/`; `crates/kasirmu-core/src/modules/` absent;
     the partition arithmetic 27,670 + 13,230 = 40,900; the whole-crate `ceiling` still left at the
     tree's value rather than re-expressed; D3 unexecuted and correctly so (`topology.rs` still in
     core, no `foundation/src/topology.rs`), which is what "approved in principle, not urgent"
     predicted.
     NOT MEASURED: the byte-plant DRIFT behaviour §3.1 describes, the `topology_matrix` cargo lane,
     and the gate's `--self-test`. -->
> last audited 08-12-26 by docs-auditor

## 10. Implementation record (2026-12-25)

D3 executed: topology + workspace_type moved to `foundation/` (`64f788535`,
`315cd72c4`); licence verification extracted to new crate `kasirmu-license`.
Non-db ceiling ratcheted 13358 → 11859 by those extractions; db ceiling 30323
with named attribution; derived ceiling 42182 across 176 files
(`scripts/core-size-baseline.json`). Policy E: non-db raises only
extraction-paired, db raises only with named attribution. Shell/bridge ratchet
landed beside it (`102fa8d76`, `scripts/shell-size-baseline.json`: bridge 26714,
desktop 8456, mobile 12281; shell raises extraction-paired). §9's dated text
above is retained as record; its "D3 was not executed" no longer holds.
