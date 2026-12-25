# Audit stamps relocated from `docs/decisions/2026-07-10-data-scope-guard.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 7
area: architecture
title: ADR #7: Data Scope Guard & Query Enforcement
status: Implemented (2026-07-10)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Full audit on branch 0.0.41. **Repaired:** one correction note recording that the ADR's announced backward-compatibility deprecation period has ENDED — the unscoped command twins were REMOVED, not preserved. \`list_products\`/\`adjust_stock\`/\`list_sales\`/\`void_sale\`/\`complete_sale\` are absent from \`apps/desktop-tauri/src/lib.rs\` generate_handler! and from the sources; **0** \`#[deprecated]\` markers exist under apps/desktop-tauri/src/; the registry carries **394** \`_scoped\` entries. The guard still passes (\`bash scripts/verify-no-raw-params.sh\` → exit 0, wired into scripts/check.sh:122) but now reports **15** \"deprecated command(s)\" — an artifact of its own heuristic counting a _scoped function's domain params, not 47 real twins. **Verified and left alone:** \`resolve_scope\` live at apps/desktop-tauri/src/state.rs:712 AND duplicated in the bridge at crates/kasirmu-bridge/src/ctx.rs:366 (the 2026-09-29 stamp already flagged the duplication); \`ui/src/contexts/WorkspaceContext.tsx\`; \`list_products_scoped\` at commands/products.rs:69; \`listProductsScoped\` at ui/src/api/products.ts:59; the guard script itself. **NOT re-measured:** the historical 84-command migration table (a dated record). · Prior stamps merged below. -->

[[ STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence.
     Rendered as blockquote text (not nested HTML comments) so the outer comment cannot be closed by their delimiters. ]]

>
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the one ADR in this batch whose central mechanism is still exactly where the record says it is. `resolve_scope` is live at `apps/desktop-tauri/src/state.rs:649` with a dedicated regression test beside it (`state_tests.rs:77`, `resolve_scope_isolates_store_databases`), and the same function now also exists in the bridge layer at `crates/kasirmu-bridge/src/ctx.rs:366` — a second implementation that did not exist when this ADR was written, following the command-body move under ADR #49. That duplication deserves a reader's attention: the store-scoping resolution this ADR defines now exists in two places and the ADR says nothing about it. Not a finding against this document — it is the expected consequence of a later architectural decision — but it belongs somewhere, and this is the document that states what the guard IS. · The guard script the stamp verified, `scripts/verify-no-raw-params.sh`, still exists, and the `_scoped` migration pattern it protects is now load-bearing well beyond this ADR: the conditional-scoping record audited in this campaign inventories 19 ternary fallback sites and six ungated calls of exactly this class, which is this ADR's subject matter one layer up. The two documents should be read together. · `WorkspaceContext` exists at its current path, and the deprecated unscoped variants the stamp confirmed are still deprecated rather than removed. · Body left as written with its `apps/desktop-client` and `crates/oz-core` references intact, for the same reason as its siblings: this is the record of a decision, not a map of the tree. The prior stamp is retained and the stacked footer collapsed.

> last audited 10-07-26 by docs-auditor
