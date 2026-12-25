# Plan: ARCH-01 — the cloud drains `offline_queue` into the sales tables

<!-- Status: BACKLOG (deferred past 0.0.42 freeze window 2026-12-15 → 2026-12-31) · Owner: cloud/sync lane
     · Target: January 2027. The ruling is ADR-69 (2026-12-08); this file is the implementation plan for
     ADR-69 §6, not a new decision. -->
<!-- Created: 2026-12-22 · Recorded against: branch 0.0.42 (HEAD 677afa90a) -->
<!-- Governing ADRs: docs/decisions/2026-12-08-adr69-cloud-owns-the-drain.md (D1–D5, §6 sketch, §7 status);
     finding: docs/records/findings/audit-open-findings.md — ARCH-01 -->

> **Status update 2026-12-25:** Slices 0+1 landed (`64f550ab46`): payload contract + re-derive validator in `apps/cloud-server/src/sync_store/materialize.rs`, unwired. ADR-79: enrich producer (D-A(ii)), PG only (D-B), refund/void-before-sale retryable (D-C), slices 2–4 post-freeze. ARCH-01 stays OPEN until dispatch lands.

**Acceptance Command:** `cargo test -p kasirmu-api --lib pg::sync` (plus the REST sale tests) — a queued
`complete_sale` pushed to `/api/sync/push` appears in the cloud daily-revenue aggregate, a retried push does
not double it, a malformed item rejects only its own item, and a foreign tenant cannot land a sale under
another tenant's id.

## Why

Terminals push `offline_queue` items to `/api/sync/push` and the cloud stores them store-and-forward with **no
runtime drain** into `sales` / `sale_lines` / `refunds`. Cloud email reports therefore only see REST-created
and cutover-copied sales. ADR-69 rules that the cloud owns the drain, inside the push transaction, idempotent
on the terminal's sale id through `sale_idempotency`, via the same materializer `POST /api/v1/sales` uses.
ARCH-01 stays OPEN until that lands and is proven.

## Work (ADR-69 §6)

1. Extract `materialize_sale(tx, tenant_id, payload)` from the `POST /api/v1/sales` path so both callers
   share one money/line/stock implementation (ADR-69 D4).
2. In `push_batch`'s transaction, dispatch `complete_sale` → `materialize_sale`, `refund_sale` and `void_sale` → the refund
   path (D2).
3. Idempotency: the terminal-generated sale id checked through `sale_idempotency (tenant_id, key, sale_id)`
   so a retried push is a no-op, not a duplicate (D3, D5 at-least-once).
4. Tests: queued sale appears in the daily-revenue aggregate; retried push does not double it; a malformed
   payload rejects its own item and leaves the rest of the batch intact; a foreign tenant cannot land a sale
   under another tenant's id.
5. Close ARCH-01 in `docs/records/findings/audit-open-findings.md` once the acceptance command passes and the
   report aggregate shows the queued sale.

## Out of scope

- No backfill of historical `offline_queue` rows (ADR-69 §5).
- No refund-semantics change beyond routing `void_sale` through the existing refund path (ADR-69 §5).
- Not under the 0.0.42 freeze: schema and money invariants make this post-freeze work (freeze §4).
