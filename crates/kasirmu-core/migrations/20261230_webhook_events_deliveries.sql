-- 20261230_webhook_events_deliveries.sql
-- Local outbound-webhook capture and delivery ledger (ADR-89 D3/D4).
--
-- Placement: the shared migration registry runs this file in EVERY
-- database file — the global DB, each store DB, and cloud SQLite —
-- but both tables are authoritative ONLY in a store DB, because
-- capture must join the store mutation transaction (ADR-89 D3) and
-- delivery state belongs with the data it describes. In the global
-- and cloud SQLite files they stay empty and unused. The Postgres
-- twin regenerates from final SQLite state
-- (scripts/db/generate-pg-migration.py, the repo convention the
-- pre-commit PG drift guard enforces), so the tables also exist,
-- empty, on Postgres — DDL presence only, no RLS, no cloud
-- delivery surface, and the cloud must not deliver from them.
-- There is deliberately NO `tenant_id`: these are desktop-local
-- store tables bound to one `store_id`, never tenant-scoped cloud
-- tables.
--
-- Events and deliveries never travel and never sync: no export
-- arm, no kasirpkg arm, no sync to peer terminals or the cloud,
-- and every database copy that can leave the install (backup
-- snapshot, staged restore candidate) is stripped of these rows
-- by the credential wipe, which already covers both tables — a
-- restored pending delivery would resurrect sends to an endpoint
-- this install never consented to (ADR-89 D4).
--
-- `webhook_events` is the capture ledger: one row per money
-- mutation, inserted inside the mutation transaction at the
-- originator seat, always — capture never reads the endpoint
-- registry (which lives in the global DB and cannot join the
-- store transaction), so a till with no endpoints pays one indexed
-- insert and fan-out is the delivery daemon's job. `body` is the
-- canonical envelope JSON (`{id, type, occurred_at, store_id,
-- entity_id, data}`, ADR-89 D2 minimised summary) stored at
-- capture and byte-identical on every attempt; only the signature
-- timestamp changes. `endpoint_id` is NULL for the three money
-- events and names the target endpoint for `ping`, which is
-- created only by an explicit operator action. There is no url
-- and no secret column anywhere in either table: fan-out and
-- sending resolve both from the global registry at send time, so
-- disabling or deleting an endpoint reaches in-flight deliveries
-- and no queued row carries credential material (the cloud
-- surface's self-contained-payload flaw, deliberately not copied).
-- The partial unique index makes capture exactly-once per
-- (type, entity_id) — a second door naming the same sale is a
-- no-op — while `ping` is exempt because testing an endpoint
-- twice is legitimate.
CREATE TABLE IF NOT EXISTS webhook_events (
    id            TEXT PRIMARY KEY,  -- evt_<uuid v7>
    type          TEXT NOT NULL
        CHECK (type IN ('sale.completed', 'sale.voided',
                        'refund.created', 'ping')),
    entity_id     TEXT NOT NULL CHECK (length(entity_id) > 0),
    -- Ping target only; NULL for the three money events. No FK:
    -- the registry is authoritative in the global DB, so this
    -- store-DB copy of that table is empty by design.
    endpoint_id   TEXT,
    store_id      TEXT NOT NULL CHECK (length(store_id) > 0),
    occurred_at   TEXT NOT NULL,
    -- Canonical envelope JSON, byte-identical on every attempt.
    body          TEXT NOT NULL CHECK (length(body) > 0),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- Exactly-once capture per (type, entity_id), ping exempt.
CREATE UNIQUE INDEX IF NOT EXISTS idx_webhook_events_type_entity
    ON webhook_events(type, entity_id) WHERE type <> 'ping';

-- The fan-out scan walks events in capture order.
CREATE INDEX IF NOT EXISTS idx_webhook_events_occurred_id
    ON webhook_events(occurred_at, id);

-- `webhook_deliveries` is the per-endpoint send ledger the daemon
-- claims from: one row per (endpoint, event) pair, created by
-- fan-out, leased while an attempt is in flight (`lease_until`),
-- retried with backoff until `delivered`, `dead_letter`, or
-- `cancelled` (endpoint deleted). `window_started_at` anchors the
-- age cap that ends a delivery's claim on the machine;
-- `last_error` carries a stable code, never a resolved address or
-- response content. No url, no secret, no boolean columns.
CREATE TABLE IF NOT EXISTS webhook_deliveries (
    id                TEXT PRIMARY KEY,
    -- Registry row id in the global DB; no FK for the same reason
    -- as webhook_events.endpoint_id above.
    endpoint_id       TEXT NOT NULL CHECK (length(endpoint_id) > 0),
    event_id          TEXT NOT NULL REFERENCES webhook_events(id),
    status            TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'delivering', 'delivered',
                          'dead_letter', 'cancelled')),
    attempts          INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at   TEXT NOT NULL,
    lease_until       TEXT,  -- NULL unless claimed (delivering)
    last_error        TEXT,  -- stable code only, never response content
    window_started_at TEXT NOT NULL,
    delivered_at      TEXT,  -- NULL until a 2xx lands
    created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

-- One delivery per (endpoint, event): fan-out re-runs cannot
-- queue a second send for the same pair.
CREATE UNIQUE INDEX IF NOT EXISTS idx_webhook_deliveries_endpoint_event
    ON webhook_deliveries(endpoint_id, event_id);

-- The daemon's due scan: claimable rows in attempt order.
CREATE INDEX IF NOT EXISTS idx_webhook_deliveries_due
    ON webhook_deliveries(status, next_attempt_at);
