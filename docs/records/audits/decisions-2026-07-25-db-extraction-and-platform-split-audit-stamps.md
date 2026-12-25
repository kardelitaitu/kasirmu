# Audit stamps relocated from `docs/decisions/2026-07-25-db-extraction-and-platform-split.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 32
area: database
title: ADR #32: DB Layer Extraction (R2) & Platform File Split (R5)
status: Implemented (amended 2026-12-08)
---
<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 0 minor) · Repaired this pass: the verdict is now Implemented (amended 2026-12-08) in the front matter, the in-body Status line and the decisions-index row, with a dated amendment appended to the 2026-10-11 note. The measurements that justify it — the §R5 split shipped and the §Context premise false — are that pass's and are not restated here. -->

<!--  STAMP MERGED INTO THIS ONE (2026-12-08) — the superseded 2026-09-29 body follows as blockquote text; it is NOT nested inside an HTML comment, because nesting closes the outer comment early:
>  Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · Fresh full audit; the 2026-09-29 stamp is merged below as original evidence. · MAJOR (the record describes a plan whose work is done): the §Context premise "the DB query layer was never migrated … modules/sales/src/repository.rs … is a duplicate … not a replacement" is now FALSE, and the §R5 split is fully SHIPPED. Measured 2026-10-11 — `crates/kasirmu-core/src/db/` holds 153 files with per-domain files split by concern (`sales.rs` + `sales_crud.rs`/`sales_checkout.rs`/`sales_lifecycle.rs`; `products.rs` + `products_crud.rs`/`products_stock_adjust/`; `inventory.rs` + `inventory_seam.rs`/`locations.rs`); every module in the §R2 phase table carries a real repository/service pair; and `platform/core/src/settings.rs` + `platform/kernel/src/kernel.rs` no longer exist, replaced by exactly the `settings/` (mod/raw/keys/typed) and `kernel/` (mod/types/lifecycle/dependency) directories §R5 specified. The only §R2 file genuinely gone is `db/store_profiles.rs` → `db/locations.rs` (`list_store_profiles`/`count_store_profiles`). · A dated correction NOTE was added above the body rather than rewriting the plan: an ADR is the plan as written, and the note is the measured present. Front matter left `Proposed` deliberately — marking a Completed Proposed record Accepted is the decisions-index owner's convention, not an audit's (same judgment recorded for ADR #14 in this campaign). · VERIFIED AND LEFT ALONE: the `Related Documents` links resolve (ADR #30, ARCHITECTURE.md); both R5 target splits exist; the test modules were extracted to sibling `*_tests.rs` files rather than inside the directories, which matches the repo-wide test-file convention (AGENTS.md §6.2) that post-dates this plan. · NOT re-measured: the per-file line counts in both tables (3,521 / 2,131 / 1,558) and the "Estimated Call Sites" column — point-in-time 2026-07-25 measurements and forecasts; restating them as current would be the drift this pass fixes. · Prior stamp retained verbatim below.
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 256 lines, with a prior marker re-verified rather than replaced. Its front matter reads `status: Proposed`, and that is the honest reading — unlike most ADRs in this directory it is a plan awaiting a decision rather than a record of one taken, and nothing in the tree contradicts it. · WHAT IT PROPOSES is the R2/R5 half of ADR #30's five-phase extraction: take the per-domain database files out of the core crate and split the platform layer. The measurement table it opens with is the useful part — per-file line counts for the database modules being redistributed, with the destination module named for each — and it is a document whose claims are about a PLAN rather than a shipped state, so the honest audit is that the plan's inputs remain readable and its outputs are not yet claims anyone should verify. · THE ADR IT EXTENDS WAS AUDITED IN THE SAME ROUND. `docs/decisions/2026-07-24-domain-module-extraction.md` (ADR #30) records Phase 4 complete, with the currency extraction landed and `modules/currency` verified present in this pass. Read together the pair shows the division of labour: ADR #30 owns the domain-module extraction, this one the database-layer and platform-file halves, and the R2/R5 numbering in both titles is what ties them. That relationship appears in neither document's front matter, and a reader arriving at either cold has to infer it. · STALE PATHS, LEFT AS WRITTEN: the extraction table is expressed in `crates/oz-core/src/db/…` terms and the context paragraph names `crates/oz-core` directly. The crate is now `kasirmu-core`, and its database layer has since been split by concern — this campaign separately recorded helpers like `adjust_stock_with_reason` and `rebuild_stock_summary` moving into `db/products_stock_adjust/`. The file's source paths are therefore doubly dated, first by the crate rename and then by the module split. For a Proposed plan that is a fact about the plan, not a defect in it. · NOT re-measured: the line counts in the extraction table, which are point-in-time measurements of a tree that has since been both renamed and restructured. · Prior marker retained; footer re-dated to match the new stamp.
>
-->


> **Correction (2026-10-11): both tracks this record proposes have since SHIPPED, and the
> front matter still reads `Proposed`.** The body below is the plan as written and is kept
> verbatim; this note records the measured present so a reader does not act on a plan whose
> work is done.
>
> **R5 — Platform File Split: DONE, exactly as specified.** Every file the §R5 table names
> now exists and both oversized sources are gone: `platform/core/src/settings.rs` →
> `platform/core/src/settings/{mod,raw,keys,typed}.rs`, and
> `platform/kernel/src/kernel.rs` → `platform/kernel/src/kernel/{mod,types,lifecycle,dependency}.rs`.
> The test module was extracted to a sibling `*_tests.rs` rather than living inside the
> directory, matching the repo-wide test-file convention (`AGENTS.md` §6.2) that post-dates
> this plan.
>
> **R2 — DB Query Migration: the "never migrated" premise is now FALSE.** The §Context says
> "the DB query layer was never migrated" and "`modules/sales/src/repository.rs` … is a
> duplicate … not a replacement". Measured 2026-10-11: `crates/kasirmu-core/src/db/` holds
> **153 files** and the monolithic per-domain files have been split by concern — `sales.rs`
> now sits alongside `sales_crud.rs`, `sales_checkout.rs` and `sales_lifecycle.rs`;
> `products.rs` alongside `products_crud.rs`, `products_categories.rs`,
> `products_stock_query.rs`, `products_images.rs` and a `products_stock_adjust/` directory;
> `inventory.rs` alongside `inventory_seam.rs` and `locations.rs`. Every module named in
> §R2's phase table now carries a real repository/service pair. The one §R2 file genuinely
> gone is `db/store_profiles.rs`, replaced by `db/locations.rs`
> (`list_store_profiles`/`count_store_profiles`).
>
> **WHAT WAS NOT RE-MEASURED:** the per-file line counts in both tables (3,521 for
> `sales.rs`; 2,131/~908 for `settings.rs`; 1,558/~686 for `kernel.rs`) are point-in-time
> 2026-07-25 measurements of a tree that has since been restructured, and the §R2
> "estimated call sites" were forecasts. They are left as the dated snapshot they are.
>
> **FRONT MATTER LEFT AS `Proposed`** — whether a completed Proposed record is retroactively
> marked Accepted is the decisions-index owner's convention, not an audit's call.
>
> **Amendment 2026-12-08 (docs-auditor):** that ruling has now been exercised — the front matter, the
> in-body `Status:` line and the decisions-index row all read `Implemented (amended 2026-12-08)`.
> The measurements above are what justify it and are not restated here.

> last audited 08-12-26 by docs-auditor
