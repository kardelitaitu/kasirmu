-- 20261229_webhook_endpoints_local.sql
-- Local outbound-webhook endpoint registry (ADR-89 D4).
--
-- Placement: the shared migration registry runs this file in EVERY
-- database file — the global DB, each store DB, and cloud SQLite —
-- but the table is authoritative ONLY in the global DB, exactly as
-- `api_keys` is (ADR-87 D4). In store and cloud SQLite files it
-- stays empty and unused; the cloud must not deliver from it. The
-- Postgres twin regenerates from final SQLite state
-- (scripts/db/generate-pg-migration.py, the repo convention the
-- pre-commit PG drift guard enforces), so the table also exists,
-- empty, on Postgres — DDL presence only, no RLS, no cloud
-- delivery surface. There is deliberately NO `tenant_id`: this is
-- a desktop-local registry bound to one `store_id`, never a
-- tenant-scoped cloud table (the cloud `webhook_endpoints` table
-- from 20260903 is a different surface and is not reused).
--
-- Registry rows never travel and never sync: no export arm, no
-- kasirpkg arm, no sync to peer terminals or the cloud, and every
-- database copy that can leave the install (backup snapshot,
-- staged restore candidate) is stripped of these rows — a restored
-- endpoint is a planted destination and a restored secret is a
-- credential transplant (ADR-89 D4, the ADR-87 D5 treatment).
--
-- The signing secret is `whsec_` plus 64 hex characters from 32
-- CSPRNG bytes, shown exactly once at creation/rotation and stored
-- only as ciphertext under the webhook-secret at-rest family in
-- kasirmu-crypto (`secret_ciphertext`); the desktop must USE the
-- secret on every send, so unlike an API key it cannot be a hash.
-- `secret_prefix` (the first 12 characters, `whsec_` plus 6 hex)
-- is the display/audit handle lists name. `destination_class` is
-- the ADR-89 D5 opt-in recorded on the row: `public_https` (the
-- default) or `private` (explicit per-endpoint LAN opt-in).
-- `event_types` is a JSON text array drawn from the v1 vocabulary
-- (sale.completed / sale.voided / refund.created / ping),
-- validated by the store. `active = 0` parks the endpoint (with
-- `pause_reason` naming why: operator, licence, gone, dead
-- letters); parked deliveries resume on re-enable inside their
-- age window, events captured while parked are not backfilled.
CREATE TABLE IF NOT EXISTS webhook_endpoints_local (
    id                       TEXT PRIMARY KEY,  -- UUID v4
    store_id                 TEXT NOT NULL CHECK (length(store_id) > 0),
    name                     TEXT NOT NULL CHECK (length(name) > 0),
    url                      TEXT NOT NULL CHECK (length(url) > 0),
    destination_class        TEXT NOT NULL
        CHECK (destination_class IN ('public_https', 'private')),
    -- JSON text array of v1 event types, store-validated.
    event_types              TEXT NOT NULL,
    -- Sealed signing secret (never the plaintext, never a hash).
    secret_ciphertext        TEXT NOT NULL CHECK (length(secret_ciphertext) > 0),
    -- First 12 characters of the plaintext: the display/audit handle.
    secret_prefix            TEXT NOT NULL CHECK (length(secret_prefix) = 12),
    active                   INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    pause_reason             TEXT,              -- NULL while active
    created_at               TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at               TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    created_by               TEXT NOT NULL CHECK (length(created_by) > 0),
    last_success_at          TEXT,              -- last 2xx delivery
    last_failure_at          TEXT,              -- last failed attempt
    consecutive_dead_letters INTEGER NOT NULL DEFAULT 0
        CHECK (consecutive_dead_letters >= 0)
);

-- The registry reads by bound store: list/count for the doors and
-- the fan-out lookup for a store's events.
CREATE INDEX IF NOT EXISTS idx_webhook_endpoints_local_store
    ON webhook_endpoints_local(store_id);

-- The fan-out and cap reads filter to live endpoints of one store.
CREATE INDEX IF NOT EXISTS idx_webhook_endpoints_local_store_active
    ON webhook_endpoints_local(store_id, active);
