# Audit stamps relocated from `docs/decisions/2026-07-19-payment-capture-ordering.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 20
area: payments
title: ADR #20: Payment-Capture Ordering — Stock Reservation Before Payment Capture
status: Implemented (2026-07-19)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Fresh full audit; the 2026-09-29 body and the 2026-07-26 marker it retains are merged below as original evidence. · The one recorded divergence is RE-CONFIRMED, not inherited: the ADR text specifies `create_pending_sale` and a `PendingSale` Rust struct, and neither exists — `grep -rn 'create_pending_sale' crates/` returns ZERO matches, `struct PendingSale` returns ZERO anywhere, and `PendingSale` survives only as a TypeScript interface in `ui/src/api/sales.ts`. The behaviour the ADR specifies (reserve stock → capture → finalize or void) is what the code does, under different names (`complete_sale_scoped` → `finalize_sale` / `void_pending_sale`), so this remains a naming divergence rather than a design gap, and the companion `.status.md` documents the as-built mapping explicitly. · VERIFIED AND LEFT ALONE, re-measured: the three-phase lifecycle is real — `finalize_sale` (`crates/kasirmu-core/src/db/sales_lifecycle.rs:117`) and `void_pending_sale` (`:645`) both open `TransactionBehavior::Immediate`; `find_stale_pending_sales` (`:836`) and `reap_stale_pending_sales` (`:860`) back the 60-second reaper registered at `platform/startup/src/lib.rs:554`; the front-end wrappers `finalizeSale`/`voidPendingSale`/`PendingSale`/`overrideCartDeductionLocation` are live in `ui/src/api/sales.ts`. · Left as written: the `crates/oz-core` / `apps/desktop-client` references and the numbered migrations from the retired sequential series — the record is the decision as taken, and the current names are recorded in the companion status file. · NOT re-measured: the §8 acceptance criteria's runtime behaviour and the 30-minute timeout policy, which need a live run. · Prior stamps retained verbatim below. -->

> last audited 19-07-26 by docs-auditor
