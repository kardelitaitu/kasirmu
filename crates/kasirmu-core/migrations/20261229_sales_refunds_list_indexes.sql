-- 20261229_sales_refunds_list_indexes.sql
-- Keyset indexes for the ADR-87 D1 integration lists.
--
-- `GET /api/v1/sales` pages one tenant's sales by
-- `(updated_at ASC, id ASC)` with an opaque `(updated_at, id)`
-- cursor; `GET /api/v1/refunds` pages by `(created_at ASC, id ASC)`
-- (refunds have no `updated_at` and are never mutated after
-- insert, so creation time is the feed order). Before this
-- migration neither table carried an index leading with
-- `tenant_id` followed by the ordering pair: `sales` had
-- `idx_sales_created_at` and `idx_sales_store_status`, `refunds`
-- had the analytics indexes on `(currency, date(created_at))` and
-- `(processed_by, created_at)` — every list page was a scan plus a
-- sort, and the cursor predicate could not seek.
--
-- Each index leads with the tenant predicate both engines bind,
-- then matches the ORDER BY and cursor tuple exactly, so a page is
-- an index range walk with no sort. `id` is in the index because
-- it is the tiebreaker for same-millisecond rows and half of the
-- frozen cursor. The PG twin regenerates from final SQLite state
-- (scripts/db/generate-pg-migration.py), landing the same two
-- indexes on Postgres.
CREATE INDEX IF NOT EXISTS idx_sales_tenant_updated_id
    ON sales(tenant_id, updated_at, id);
CREATE INDEX IF NOT EXISTS idx_refunds_tenant_created_id
    ON refunds(tenant_id, created_at, id);
