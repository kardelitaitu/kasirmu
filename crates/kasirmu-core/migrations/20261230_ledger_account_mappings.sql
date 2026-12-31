-- Tenant and currency scoped account mappings for automatic ledger posting.
-- Purpose is revenue, returns, or tender; tender rows require a normalized method.
CREATE TABLE IF NOT EXISTS ledger_account_mappings (
    id            TEXT PRIMARY KEY,
    tenant_id     TEXT NOT NULL,
    currency      TEXT NOT NULL CHECK (length(trim(currency)) > 0),
    purpose       TEXT NOT NULL CHECK (purpose IN ('revenue', 'returns', 'tender')),
    method        TEXT NOT NULL DEFAULT '',
    account_id    TEXT NOT NULL REFERENCES ledger_accounts(id),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    CHECK (
        (purpose = 'tender' AND length(trim(method)) > 0)
        OR (purpose IN ('revenue', 'returns') AND method = '')
    ),
    UNIQUE (tenant_id, currency, purpose, method)
);

CREATE INDEX IF NOT EXISTS idx_ledger_account_mappings_lookup
    ON ledger_account_mappings(tenant_id, currency, purpose, method, active);
