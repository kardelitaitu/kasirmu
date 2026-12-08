# Global SaaS POS — Phase 2: P1 Product Maturity

Phase 2 of 3. Sibling phases:
[`done-todo-global-saas-1.md`](done-todo-global-saas-1.md) (Phase 1 — P0 platform
foundations; carries the shared contract: baseline, access contract, canonical
hierarchy, adopted policy §A/B/E/F/G/H/I, and the decisions list) ·
[`done-todo-global-saas-3.md`](done-todo-global-saas-3.md) (Phase 3 — P2 scale &
operations).

This file holds the P1 work list and the domain specs it implements: Memo
lifecycle, Shifts, downgrades, entitlements beyond tiers, the offline outbox,
audit baseline, and Locations/Topology navigation. Phase 1 gates this work:
the P0 review checkpoint in the Phase 1 file must be complete and verified
before the full Tools redesign and this phase's deeper features begin.

Supersedes the single-file `todo-global-saas.md` (split into phases
2026-09-05).


---

**Index — this file was split into 2 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./done-todo-global-saas-2-part-1.md) | 19–1958 | 17 |
| [part-2](./done-todo-global-saas-2-part-2.md) | 1959–3621 | 41 |

Preamble (original lines 1–18) is kept in this index above.

> **ARCHIVED, NOT EARNED — recorded 2026-12-08 so the prefix is not read as a passed acceptance.**
> Nothing in this file records an acceptance: what sits above is an index only — the body was split
> into `done-todo-global-saas-2-part-1.md` / `-part-2.md` on 2026-12-07 — and it carries no phase
> box, no command and no test count. **The `done-` prefix on the filename is not this plan's
> acceptance** — `d21cac53a` (2026-09-13, *"docs: rename completed todo files with 'done-' prefix"*)
> renamed the completed-todo corpus in one batch (`todo-global-saas-2.md` →
> `done-todo-global-saas-2.md`, `R100`), and `c503f1454` (2026-09-14, *"chore(agents): archive 3
> finished global-saas plans into .agents/archived"*) then moved it here. A batch rename cannot have
> run each file's own acceptance, so the prefix records an archival classification, not a pass.
