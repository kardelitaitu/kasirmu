# Audit stamps relocated from `docs/decisions/2026-09-30-adr62-module-seam-taxonomy.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 62
area: architecture
title: "ADR-62: Module Seam Taxonomy — command contributors, projection subscribers, and the reporting-facade exception"
status: Accepted (2026-09-30) — the taxonomy is written and grounded in the Phase 0 handler census; the check that enforces it IS BUILT (scripts/verify-namespace-governance.py, Rule 2, registered as `namespace-governance` in scripts/gates.json). Amended 2026-10-07: this line and the body said the gate "is not built" and that it "must be registered when built" — both were true on 2026-09-30 and stale by 2026-10-05, when the gate was registered.
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 3 minor) · Re-audit of the seam taxonomy. THE DECISION IS SOUND AND ENFORCED, and this file is unusually good at correcting itself — it already carries two dated amendments (2026-10-02 T5, 2026-10-07) that fix its own stale claims, so the re-audit's job was the remaining present-tense drift. ·
  MAJOR — CONTEXT §4 AND THE CONSEQUENCES DESCRIBED A DEBT THAT HAS BEEN PAID. Both said `modules/reporting/src/repository.rs` 'issues its OWN raw SQL' / 'still issues raw SQL' and framed it as debt deliberately recorded rather than fixed. That file is GONE: `modules/reporting/src/` now holds only `handlers.rs`, `lib.rs` and `lib_tests.rs`, and the module's own doc records the retirement as 2026-10-03 (Phase 3 P3.1) — zero non-test callers, its one query was the LAST reporting facade-bypass edge, and because the method had no callers 'the migration is the deletion'; the frozen cross-vertical edge count drops 2 -> 1 (the loyalty gift-card read remains). Corrected in all four places, with the retirement recorded rather than the history rewritten. ·
  MINOR 1 — `todo-modular-scaffolding.md` has MOVED to `docs/plans/_done/done-todo-modular-scaffolding.md`; five citations named it at the repo root and resolved to nothing. Repointed. ·
  MINOR 2 — line coordinates in `sales_lifecycle.rs` and `event_handlers.rs` had aged on grown files: `complete_sale_with_resolved_shortfalls` `:152` -> `:183` (its `get_recipe_ingredients` call `:287`), `finalize_sale` `:86` -> `:117`, `finalize_sale_in_tx` `:110` -> `:141`, the `BEGIN IMMEDIATE` transaction `:180` -> `:118`, `LoyaltyEarnHandler` `:439` -> `:446`. Every SYMBOL was correct; only the numbers drifted. ·
  MINOR 3 — `acknowledge_stock_alert` is at `reports/product_sales.rs:356` (cited `:355`); the file grew one line, the D5 amendment's substance is unchanged. ·
  VERIFIED AND LEFT ALONE: D4 is enforced — `scripts/verify-namespace-governance.py` and `scripts/handler-classification.json` both exist and `namespace-governance` is registered in `scripts/gates.json`; `get_recipe_ingredients` really is `recipes.rs:25`; the four `reports/` submodules are still exactly the `mod` list in `reports.rs`; the checkout/loyalty contributor-vs-subscriber split the taxonomy describes is real. ·
  NOT re-measured: whether the namespace-governance gate currently passes, and the Phase 0 census's own figures — the census is a dated measurement and stays a reading of its day. ·
  NOTE ON THE FRONT MATTER: the status line says the gate landed 'in the same round' while the body says the gate was 'false from 2026-09-30'; both amendments agree the gate IS built and registered, which is the fact that matters, so the wording difference is left as the two authors wrote it. ·
-->

> last audited 30-09-26 by docs-auditor
