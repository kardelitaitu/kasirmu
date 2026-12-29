-- 20261230_webhook_stock_product_events.sql
-- Local outbound-webhook v1.1 event vocabulary (ADR-89 section 9):
-- stock.changed, stock.low, product.updated, product.deleted join
-- the three money types and ping in `webhook_events`.
--
-- SQLite cannot ALTER a CHECK constraint, so this rebuilds the
-- table (precedent: 20261107_payments_gift_card_method.sql),
-- preserving every column and row, including events a delivery
-- row already references — `PRAGMA defer_foreign_keys` lets the
-- parent DROP + RENAME swap run inside the runner's transaction
-- without tripping `webhook_deliveries.event_id`.
--
-- The partial unique index narrows from `type <> 'ping'` to the
-- three money types: money capture stays exactly-once per
-- (type, entity_id), while the four v1.1 types repeat per entity
-- (latest-state payloads; receivers dedupe on the event id and
-- apply the latest occurred_at). Pre-fan-out coalescing of a
-- repeatable capture into its undelivered row is capture-core
-- behaviour, not schema. Ping stays exempt, as before.
--
-- Table and index counts are unchanged: the rebuild recreates
-- idx_webhook_events_type_entity (narrowed) and
-- idx_webhook_events_occurred_id under their existing names, so
-- the schema surface pins move by zero. The Postgres twin
-- regenerates from final SQLite state
-- (scripts/db/generate-pg-migration.py): DDL presence only, no
-- RLS, no cloud delivery surface, as with the v1 tables.
--
-- Re-applying against the final schema rebuilds the same shape
-- again and preserves rows, so a drift re-apply is safe.

PRAGMA defer_foreign_keys = ON;

CREATE TABLE webhook_events_new (
    id            TEXT PRIMARY KEY,  -- evt_<uuid v7>
    type          TEXT NOT NULL
        CHECK (type IN ('sale.completed', 'sale.voided',
                        'refund.created', 'ping',
                        'stock.changed', 'stock.low',
                        'product.updated', 'product.deleted')),
    entity_id     TEXT NOT NULL CHECK (length(entity_id) > 0),
    -- Ping target only; NULL for money and v1.1 events. No FK:
    -- the registry is authoritative in the global DB, so this
    -- store-DB copy of that table is empty by design.
    endpoint_id   TEXT,
    store_id      TEXT NOT NULL CHECK (length(store_id) > 0),
    occurred_at   TEXT NOT NULL,
    -- Canonical envelope JSON, byte-identical on every attempt.
    body          TEXT NOT NULL CHECK (length(body) > 0),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

INSERT INTO webhook_events_new
    (id, type, entity_id, endpoint_id, store_id, occurred_at, body, created_at)
    SELECT id, type, entity_id, endpoint_id, store_id, occurred_at, body, created_at
    FROM webhook_events;

DROP TABLE webhook_events;

ALTER TABLE webhook_events_new RENAME TO webhook_events;

-- Exactly-once capture per (type, entity_id) for the money types
-- only; the v1.1 types repeat per entity and ping stays exempt.
CREATE UNIQUE INDEX idx_webhook_events_type_entity
    ON webhook_events(type, entity_id)
    WHERE type IN ('sale.completed', 'sale.voided', 'refund.created');

-- The fan-out scan walks events in capture order.
CREATE INDEX idx_webhook_events_occurred_id
    ON webhook_events(occurred_at, id);
