-- 20261230_webhook_disabled_intervals.sql
-- Local outbound-webhook disabled intervals (ADR-89 D4, residual 1).
--
-- Placement: the shared migration registry runs this file in EVERY
-- database file — the global DB, each store DB, and cloud SQLite —
-- but the table is authoritative ONLY in the global DB, beside the
-- `webhook_endpoints_local` registry it describes. In store and
-- cloud SQLite files it stays empty and unused; the cloud must not
-- deliver from it. The Postgres twin regenerates from final SQLite
-- state (scripts/db/generate-pg-migration.py), so the table also
-- exists, empty, on Postgres — DDL presence only, no RLS, no cloud
-- surface. There is deliberately NO `tenant_id`, matching the
-- registry table.
--
-- Why intervals, not a watermark column: D4 says events captured
-- while an endpoint is disabled are not backfilled on re-enable,
-- while deliveries parked before the disable resume and events
-- captured while active but not yet fanned out must not be lost.
-- Fan-out runs on a 15 s poll, so disable, capture and re-enable
-- can all land between ticks; a single `fanout_not_before`
-- watermark moved at re-enable cannot tell a pre-disable event
-- from a during-disable one, and the registry door holds no
-- store-DB handle to materialise the pre-disable rows at disable
-- time. Recording each disabled interval [disabled_from,
-- disabled_until) in the registry — the one seam every disable
-- passes through, operator and `410` auto-disable alike — lets
-- fan-out classify by the event's `occurred_at` whenever it next
-- runs, across any number of disable cycles between ticks.
-- `disabled_until` is NULL while the endpoint is still disabled.
-- Licence pause (D9) records no interval: pause materialises and
-- parks, it does not exclude.
--
-- Rows carry no URL and no secret — endpoint id, bound store and
-- two timestamps only — so a database copy that somehow kept them
-- after the registry strip holds inert orphans: endpoint ids are
-- UUIDs and fan-out joins intervals through a live registry row.
-- There is deliberately no foreign key to
-- `webhook_endpoints_local`, matching `webhook_deliveries`'
-- endpoint reference, so the credential wipe's registry delete
-- can never be refused by this table; the registry delete door
-- removes an endpoint's intervals in its own transaction.
-- Intervals are retained for the endpoint's life: fan-out scans
-- the store's retained events every tick, and an event kept alive
-- by another endpoint's pending delivery must stay excluded
-- however old it gets. One small row per operator disable.
CREATE TABLE IF NOT EXISTS webhook_disabled_intervals (
    id             TEXT PRIMARY KEY,  -- UUID v4
    endpoint_id    TEXT NOT NULL CHECK (length(endpoint_id) > 0),
    store_id       TEXT NOT NULL CHECK (length(store_id) > 0),
    disabled_from  TEXT NOT NULL,
    disabled_until TEXT,              -- NULL while still disabled
    CHECK (disabled_until IS NULL OR disabled_until >= disabled_from)
);

-- Fan-out reads one endpoint's intervals in disable order.
CREATE INDEX IF NOT EXISTS idx_webhook_disabled_intervals_endpoint
    ON webhook_disabled_intervals(endpoint_id, disabled_from);
