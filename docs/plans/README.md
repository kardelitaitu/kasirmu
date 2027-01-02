# Plans

A **plan** here is a task list with an owner and an acceptance command — *how* to build something,
and how to know it is done. Specs state *what* should exist ([`../specs/`](../specs/)); records
capture what was true on a date ([`../records/`](../records/)).

Written 2026-10-02 for the same reason `../specs/README.md` was: this directory had no index, and the
lifecycle rule below is enforced by tooling, not by convention anyone can see. *(Corrected
2026-12-08: this read "Written 2026-02" — the file's first commit is `28bea2bff` on 2026-10-02, and
the specs README it names says the same date.)*

## Layout — the lifecycle

| Folder | Meaning | Files |
|---|---|---|
| [`_active/`](./_active/) | Being worked right now | 13 |
| [`_backlog/`](./_backlog/) | Recognised, not started | 9 |
| [`_done/`](./_done/) | Finished; acceptance command passed | 77 |

*(Counts re-derived 2027-01-02: `_active` 13, `_backlog` 9, `_done` 77 — the boolean-check migration plan archived to `_done/` since the 2026-12-30 derivation below. Earlier: counts re-derived 2026-12-30: `_active` 14 (boolean-check and coverage-seams plans joined since the 2026-12-26 derivation below), `_backlog` 9, `_done` 76. Earlier derivation, 2026-12-26, with `ls docs/plans/{_active,_backlog,_done}/*.md | wc -l` — active rose 10 → 12 with `plan-january-2027-successor.md` and `plan-security-remediation-0.0.43.md`, and done rose 75 → 76 with `done-plan-coverage-completeness.md` (its acceptance command ran and passed 2026-12-26); the
hand-written numbers this table carried before were stale, which is the drift the table exists to
prevent. Re-derive rather than restating them.)*

**A plan moves `_active` → `_done`, never `_active` → `_backlog`.** `_backlog` is for work that
has never started; `_done` is for work that finished.

## The naming rule is a tool contract, not a style preference

AGENTS.md §7.4:

> - **`done-todo-*` is earned ONLY when that file's own acceptance command was RUN and PASSED.**
>   Anything else stays `todo-`. Parked/superseded states belong in a dated header line, never the
>   filename.
> - **A tool reads the name:** `check-dead-refs.py` exempts any doc whose name contains `todo-`,
>   `plan-`, or `prd-` — keep the token wherever the file lives.

So a plan is **renamed in place**, keeping its token:

- in progress → `_active/todo-foo.md`
- finished and verified → `_done/done-todo-foo.md`

Two consequences worth knowing:

1. **A plan in `_done/` without a `done-` prefix is a bug**, not a variant. It means the rename was
   skipped or the acceptance never ran. *Checked 2026-12-08 (61 files then; 76 at 2026-12-26): all files in `_done/` carry the
   prefix, so there are zero live violations of this rule.*
2. **The token is what exempts a plan from `check-dead-refs.py`** — a plan is allowed to name files
   that do not exist yet, because a plan names what it *intends* to create. Renaming a plan to
   something without a token makes the checker audit it as a live document and report those
   forward references as dead. *Measured 2026-12-08: four files in `_active/` carry no token — the
   three `manager-codebase-review*.md` files, which the section above accounts for as "the manager
   review set", and `website_carousel.md`, which it does not. Update 2026-12-25: the review
   itself is archived earned as `_done/done-manager-codebase-review.md`; the checklist and
   decisions were archived 2026-12-25 by owner ruling (`9aa5daa5b`, D10-A transferred to the findings register), so only `website_carousel.md` is token-less in `_active/`.*

## Where live plans live

**Q1 is answered (owner ruling 2026-12-07): live plans live HERE, in `_active/`.** The 39 root-level
plan docs — every token-bearing `todo-`/`plan-`/`done-` file plus the manager review set — moved
into `_active/` and `_done/` with their tokens intact (`81b39e07d`, `1683395f3`; plan and
rationale in `_active/plan-docs-system-and-budget.md`, P2). Root regrowth is now *gated*:
`scripts/verify/verify-root-policy.py`'s allowlist had the moved names **removed** on purpose, so a plan
file dropped back at the root fails the gate instead of joining the pile.

The earlier state — live plans at the root, only completed ones collected here — is kept as the dated
record it was: when this page was written AGENTS.md §7.4 still said *"renames happen in place at the
repo root"*, which was stale in that one respect. **That sentence has since been repaired** — §7.4
now reads "Renames happen in place, wherever the file lives", naming the 2026-12-07 move and
`ded55d5a3` (`934ba8381`, 2026-12-08). The contract file and this page now agree, so a reader who
finds the two disagreeing is looking at one of them having moved. `todo.md`, the owner's working
todo, stays at the root deliberately (allowlisted 2026-11-09).

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR — 1 MAJOR (a defect
     this page reported as open had already been fixed), 2 minor. Every count on the page is exact;
     the one thing wrong with it was a status claim about another file.
     MAJOR: §"Where live plans live" said AGENTS.md §7.4 "still says *'renames happen in place at
     the repo root'*, and that sentence is now stale", and deferred the fix to the docs-auditor lane
     as the contract file's owner. That deferral was honoured — `934ba8381` on 2026-12-08 rewrote
     §7.4 to "Renames happen in place, wherever the file lives", naming the move and `ded55d5a3`.
     The page was therefore telling a reader that the contract file contradicts it, months-of-drift
     style, when the two had agreed since the same day. The paragraph now records the repair and
     names the commit. This is a distinct failure mode from the usual stale number and worth naming:
     a deferral note ages into a false alarm, because the thing it deferred got done and nothing
     went back to retire the note. A page that says "someone else owns this" needs an owner who
     comes back.
     VERIFIED EXACT, and all three counts were re-derived rather than read: `_active/` 19,
     `_backlog/` 7, `_done/` 61 (`ls docs/plans/{_active,_backlog,_done}/*.md | wc -l`). The
     "39 root-level plan docs" moved on 2026-12-07 is exact too — `81b39e07d` moved 16 files and
     `1683395f3` moved 23, 16+23=39, and `ded55d5a3` is the reference repoint, all three dated
     2026-12-07 as claimed. `_active/plan-docs-system-and-budget.md` exists. `scripts/verify/
     verify-root-policy.py` runs clean ("allowlist holds, no empty directories") and contains ZERO
     of the moved names, so the regrowth gate is real. `todo.md` is still the only plan-ish file at
     the root.
     MINOR 1: the head line said "Written 2026-02". The file's first commit is `28bea2bff` on
     2026-10-02 and the specs README it names says 2026-10-02, so the month was wrong by eight.
     Corrected, with the evidence inline.
     MINOR 2: consequence 2 stated the token rule but named no file it currently bites. Measured:
     four `_active/` files carry no token — the three `manager-codebase-review*.md` files (which the
     page's own move paragraph accounts for as "the manager review set") and `website_carousel.md`
     (which it does not). Consequence 1 was likewise given a live reading: 0 of the 61 `_done/`
     files lack the `done-` prefix.
     NOT MEASURED: whether each `_active/` plan is genuinely in progress, and whether each `_done/`
     plan's acceptance command was actually run — the latter is the §7.4 earning question and this
     page already points at AGENTS.md for it. No plan file was opened or classified. -->

## Related

- [`../specs/`](../specs/) — design specs, with their own numbering conventions
- [`../records/`](../records/) — dated records and the engineering journal
- [`../README.md`](../README.md) — the documentation index

> last audited 08-12-26 by docs-auditor
