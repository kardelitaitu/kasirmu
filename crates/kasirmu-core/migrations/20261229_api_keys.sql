-- 20261229_api_keys.sql
-- Named, long-lived API keys for the local integration surface
-- (ADR-87 D4/D5, sub-slice 4A: schema + key store).
--
-- A key is `kasir_` plus 64 hex characters from 32 CSPRNG bytes.
-- Only the SHA-256 hex digest is stored (`key_hash`, unique-indexed
-- for the per-request lookup) — at 256-bit entropy a slow KDF buys
-- nothing and would be a self-inflicted denial of service on a
-- loopback server; the licence-server and `sync_terminals`
-- precedents hash the same way. `key_prefix` (the first 12
-- characters, `kasir_` plus 6 hex) is the display handle lists and
-- audit rows name; the plaintext is shown exactly once at creation
-- and is never stored, logged, or returned by a list.
--
-- `store_id` binds the key to one store, checked fail-closed
-- against the currently served store by the verifier (sub-slice
-- 4B), so switching the served store never silently re-points a
-- key at another branch. `permissions` is a JSON text list of
-- permission keys validated through the ADR-87 D8 mint allowlist
-- at creation; keys synthesize claims with permissions always
-- `Some(list)`, never legacy `None`, never a `terminal_id`.
-- `expires_at` NULL is explicit never-expire (the creation door
-- defaults to 365 days); `revoked_at` NULL is live. Rotating the
-- install secret revokes every live key (D5), and keys never
-- travel in exports or restores (export arms exclude this table,
-- restore wipes it — wired with the IPC doors in sub-slice 4C).
--
-- Placement: the shared migration registry runs this file in EVERY
-- database file — the global DB, each store DB, and cloud SQLite —
-- but the table is authoritative ONLY in the global DB, where the
-- key store opens its dedicated WAL connection. In store and cloud
-- SQLite files it stays empty and unused. The Postgres twin
-- regenerates from final SQLite state
-- (scripts/db/generate-pg-migration.py, the repo convention the
-- pre-commit PG drift guard enforces), so the table also exists,
-- empty, on Postgres; that is DDL presence, not an auth surface —
-- cloud key auth is absent and `kasir_...` bearers are simply
-- invalid on the cloud mount (ADR-87 section 5).
CREATE TABLE IF NOT EXISTS api_keys (
    id           TEXT PRIMARY KEY,  -- UUID v4
    name         TEXT NOT NULL CHECK (length(name) > 0),
    store_id     TEXT NOT NULL CHECK (length(store_id) > 0),
    -- SHA-256 hex digest of the full `kasir_...` plaintext (never the plaintext).
    key_hash     TEXT NOT NULL CHECK (length(key_hash) = 64),
    -- First 12 characters of the plaintext: the display/audit handle.
    key_prefix   TEXT NOT NULL CHECK (length(key_prefix) = 12),
    -- JSON text list of mint-allowlisted permission keys.
    permissions  TEXT NOT NULL,
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    expires_at   TEXT,              -- NULL = explicit never-expire
    revoked_at   TEXT,              -- NULL = live
    last_used_at TEXT,              -- throttled touch, off the request path
    created_by   TEXT NOT NULL CHECK (length(created_by) > 0)
);

-- The verifier's lookup: one index seek by hash, constant-shape for
-- unknown keys. UNIQUE is also the duplicate-hash impossibility.
CREATE UNIQUE INDEX IF NOT EXISTS idx_api_keys_key_hash
    ON api_keys(key_hash);
