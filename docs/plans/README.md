# Plans

A **plan** here is a task list with an owner and an acceptance command — *how* to build something,
and how to know it is done. Specs state *what* should exist ([`../specs/`](../specs/)); records
capture what was true on a date ([`../records/`](../records/)).

Written 2026-02 for the same reason `../specs/README.md` was: this directory had no index, and the
lifecycle rule below is enforced by tooling, not by convention anyone can see.

## Layout — the lifecycle

| Folder | Meaning | Files |
|---|---|---|
| [`_active/`](./_active/) | Being worked right now | 19 |
| [`_backlog/`](./_backlog/) | Recognised, not started | 7 |
| [`_done/`](./_done/) | Finished; acceptance command passed | 61 |

*(Counts re-derived 2026-12-08 with `ls docs/plans/{_active,_backlog,_done}/*.md | wc -l` — the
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
   skipped or the acceptance never ran.
2. **The token is what exempts a plan from `check-dead-refs.py`** — a plan is allowed to name files
   that do not exist yet, because a plan names what it *intends* to create. Renaming a plan to
   something without a token makes the checker audit it as a live document and report those
   forward references as dead.

## Where live plans live

**Q1 is answered (owner ruling 2026-12-07): live plans live HERE, in `_active/`.** The 39 root-level
plan docs — every token-bearing `todo-`/`plan-`/`done-` file plus the manager review set — moved
into `_active/` and `_done/` with their tokens intact (`81b39e07d`, `1683395f3`; plan and
rationale in `_active/plan-docs-system-and-budget.md`, P2). Root regrowth is now *gated*:
`scripts/verify-root-policy.py`'s allowlist had the moved names **removed** on purpose, so a plan
file dropped back at the root fails the gate instead of joining the pile.

The earlier state — live plans at the root, only completed ones collected here — is kept as the dated
record it was: AGENTS.md §7.4 still says *"renames happen in place at the repo root"*, and that
sentence is now stale in that one respect. The AGENTS.md owner (docs-auditor lane) owns the fix; this
page does not rewrite another lane's contract file. `todo.md`, the owner's working todo, stays at the
root deliberately (allowlisted 2026-11-09).

## Related

- [`../specs/`](../specs/) — design specs, with their own numbering conventions
- [`../records/`](../records/) — dated records and the engineering journal
- [`../README.md`](../README.md) — the documentation index
